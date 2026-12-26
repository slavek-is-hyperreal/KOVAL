// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWARog for assembly (docs/assembly.md): an ELF streamer for LLVM's assembler that
// replaces single x86 instructions the target CPU lacks by a sequence with the same
// effect on every register, on memory and on the flags. LLVM parses the file (macros,
// .rept, conditions, AT&T and Intel syntax) and computes labels, jumps, relocations and
// unwind information; this streamer only sees the finished instructions.
//
// A file is read twice. The first pass (Plan) replaces nothing: it finds the
// instructions and everything in the file that depends on the size of its code. The
// second pass (Write) replaces the sites the plan allows.
#pragma once
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringExtras.h"
#include "llvm/ADT/StringMap.h"
#include "llvm/ADT/StringRef.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/BinaryFormat/ELF.h"
#include "llvm/MC/MCAsmBackend.h"
#include "llvm/MC/MCCodeEmitter.h"
#include "llvm/MC/MCContext.h"
#include "llvm/MC/MCDwarf.h"
#include "llvm/MC/MCDisassembler/MCDisassembler.h"
#include "llvm/MC/MCELFStreamer.h"
#include "llvm/MC/MCExpr.h"
#include "llvm/MC/MCInst.h"
#include "llvm/MC/MCInstPrinter.h"
#include "llvm/MC/MCInstrInfo.h"
#include "llvm/MC/MCObjectWriter.h"
#include "llvm/MC/MCRegisterInfo.h"
#include "llvm/MC/MCSectionELF.h"
#include "llvm/MC/MCSubtargetInfo.h"
#include "llvm/MC/MCSymbolELF.h"
#include "llvm/Support/Casting.h"
#include "llvm/Support/ErrorHandling.h"
#include "llvm/Support/MathExtras.h"
#include "llvm/Support/SMLoc.h"
#include <functional>
#include <map>
#include <optional>
#include <string>
#include <vector>

namespace swarog_asm {
using namespace llvm;

enum : unsigned { CF = 1, PF = 4, AF = 0x10, ZF = 0x40, SF = 0x80, OF = 0x800 };
enum : unsigned { CondE = 4, CondNE = 5, CondA = 7 };
enum GPR { AX, CX, DX, BX, SP, BP, SI, DI, NumLow = 8, NoGPR = -1 };

/// One rule of layer `asm` (rules/asm.automagicon, compiled by automagicon.py).
struct Rule {
  const char *Id, *Mnemonic, *Feature, *Function, *Oracle;
};

/// What an instruction without a rule needs (generated from matrix/x86/inventory.json).
struct Need {
  const char *Mnemonic;
  int Encoding; // 0: legacy, 1: VEX, 2: EVEX and mask registers
  int Width;    // 128, 256, 512; 0: any
  const char *Features; // "a+b"; "": always there
};

/// Opcode and register numbers by name: LLVM does not install their enums.
class Names {
public:
  Names(const MCInstrInfo &MII, const MCRegisterInfo &MRI) : MII(MII) {
    for (unsigned I = 0; I < MII.getNumOpcodes(); ++I)
      Ops[MII.getName(I)] = I;
    static const char *Low[8] = {"AX", "CX", "DX", "BX", "SP", "BP", "SI", "DI"};
    for (unsigned R = 1; R < MRI.getNumRegs(); ++R) {
      StringRef N = MRI.getName(R);
      if (N == "CH")
        CHReg = R;
      if (N == "CL")
        CLReg = R;
      unsigned X;
      if (N.starts_with("XMM") && !N.drop_front(3).getAsInteger(10, X) && X < 16)
        Xmms[X] = R, XmmNum[R] = X;
      static const char *Bytes[] = {"AL", "CL", "DL", "BL", "SPL", "BPL", "SIL", "DIL", "AH", "CH", "DH", "BH"};
      for (int I = 0; I < 12; ++I)
        if (N == Bytes[I])
          ByteNum[R] = I < 8 ? I : I - 8, I < 4 ? void(LowByte[I] = R) : void();
      if (N.size() > 2 && N[0] == 'R' && N.back() == 'B' && !N.drop_front(1).drop_back(1).getAsInteger(10, X) && X < 16)
        ByteNum[R] = X;
      if (N == "RIP" || N == "EIP")
        PC.insert(R);
      for (int I = 0; I < 8; ++I) {
        if (N == Low[I]) set(R, I, 0);
        if (N == (Twine("E") + Low[I]).str()) set(R, I, 1);
        if (N == (Twine("R") + Low[I]).str()) set(R, I, 2);
      }
      for (int I = 8; I < 16; ++I) {
        std::string B = "R" + std::to_string(I);
        if (N == B + "W") set(R, I, 0);
        if (N == B + "D") set(R, I, 1);
        if (N == B) set(R, I, 2);
      }
    }
  }
  unsigned op(StringRef Name) const {
    auto I = Ops.find(Name);
    if (I == Ops.end())
      report_fatal_error("swarog-as: this LLVM has no opcode " + Twine(Name));
    return I->second;
  }
  unsigned reg(int G, unsigned Bits) const { return Regs[G][Bits == 16 ? 0 : Bits == 32 ? 1 : 2]; }
  /// The number (0..15) of a 16, 32 or 64-bit general register, else NoGPR.
  int gpr(unsigned Reg) const {
    auto I = Num.find(Reg);
    return I == Num.end() ? int(NoGPR) : I->second;
  }
  /// xmm0 to xmm15; -1 for any other register.
  int xmm(unsigned Reg) const {
    auto I = XmmNum.find(Reg);
    return I == XmmNum.end() ? -1 : I->second;
  }
  unsigned xmmReg(int X) const { return Xmms[X]; }
  /// Byte registers: the number of the register a byte is part of, and al, cl, dl, bl.
  bool isByte(unsigned Reg) const { return ByteNum.count(Reg); }
  int byteOf(unsigned Reg) const { return ByteNum.find(Reg)->second; }
  unsigned byte(int G) const { return LowByte[G]; }
  bool isPC(unsigned Reg) const { return PC.count(Reg); }
  const MCInstrInfo &MII;
  unsigned CHReg = 0, CLReg = 0;

private:
  void set(unsigned R, int G, int S) { Regs[G][S] = R; Num[R] = G; }
  StringMap<unsigned> Ops;
  unsigned Regs[16][3] = {};
  DenseMap<unsigned, int> Num, XmmNum, ByteNum;
  unsigned Xmms[16] = {}, LowByte[4] = {};
  DenseSet<unsigned> PC;
};

/// What an instruction of the file is to us.
struct Site {
  const Rule *R = nullptr;  // null: seen, but no rule replaces it
  std::string Mnemonic;     // "shlx"
  std::string Form;         // "64rr"
  std::string Refused;      // why it stays; empty: replaced
  int AfterRun = -1;        // raw bytes before it that end like a prefix
  SMLoc Loc;
};

/// What the first pass learnt; the second pass obeys it.
struct Plan {
  DenseMap<unsigned, Site> Sites; // by the number of the instruction in the file
  std::vector<Site> Raw;          // instructions written as raw bytes; never replaced
  std::string FileRefused;        // the whole file stays as it is
  SMLoc FileRefusedLoc;
  std::string Mismatch;           // the second pass met another file than the first
  uint64_t Hash = 0;              // of everything the file emits
  unsigned Instructions = 0;
};

class Rewriter final : public MCELFStreamer {
public:
  struct Config {
    const Names &N;
    ArrayRef<Rule> Rules;
    ArrayRef<Need> Needs; // sorted by mnemonic
    MCInstPrinter &Printer;
    const MCDisassembler &Disassembler;
    const MCSubtargetInfo &Target; // the CPU the result must run on
    bool Is64;
    bool All;   // also what the target has (tests)
    bool Write; // second pass
    Plan &P;
    std::function<SMLoc(SMLoc)> Outer; // the place in the file of a line of a macro
  };

  Rewriter(MCContext &Ctx, std::unique_ptr<MCAsmBackend> TAB, std::unique_ptr<MCObjectWriter> OW,
           std::unique_ptr<MCCodeEmitter> CE, const Config &C)
      : MCELFStreamer(Ctx, std::move(TAB), std::move(OW), std::move(CE)), C(C), N(C.N) {}


  // ---- what the file contains -------------------------------------------
  void emitInstruction(const MCInst &I, const MCSubtargetInfo &STI) override;
  // Every one of these is part of the hash both passes must agree on: a file can choose what it
  // emits by the size of its code. LLVM calls some from others: only the outermost counts.
  void emitLabel(MCSymbol *S, SMLoc Loc = SMLoc()) override {
    Outermost Q(*this);
    if (Q) {
      mix(1), mix(S);
      here().Pending.push_back(S);
      if (!C.Write && isExec(getCurrentSectionOnly())) {
        std::vector<Entry> &Code = Flow[getCurrentSectionOnly()];
        if (LabelAt.try_emplace(S, std::make_pair(&Code, Code.size())).second)
          LabelOrder.push_back(S);
      }
      if (Subsections())
        refuseFile("the order of the code is changed by subsections", Loc);
    }
    MCELFStreamer::emitLabel(S, Loc);
  }
  void emitBytes(StringRef D) override {
    Outermost Q(*this);
    if (Q) {
      mix(2), mix(D);
      data(D, D.size());
    }
    MCELFStreamer::emitBytes(D);
  }
  void emitValueImpl(const MCExpr *V, unsigned Size, SMLoc Loc = SMLoc()) override {
    Outermost Q(*this);
    if (Q) {
      mix(3), mix(V), mix(Size);
      use(V, Loc, Use::Data);
      int64_t X;
      char B[8];
      if (isa<MCConstantExpr>(V) && Size <= 8 && V->evaluateAsAbsolute(X)) {
        for (unsigned K = 0; K < Size; ++K)
          B[K] = char(X >> (8 * K));
        data(StringRef(B, Size), Size);
      } else {
        data({}, Size, /*Computed=*/true);
      }
    }
    MCELFStreamer::emitValueImpl(V, Size, Loc);
  }
  void emitULEB128Value(const MCExpr *V) override {
    Outermost Q(*this);
    leb(Q, 4, V);
    MCELFStreamer::emitULEB128Value(V);
  }
  void emitSLEB128Value(const MCExpr *V) override {
    Outermost Q(*this);
    leb(Q, 5, V);
    MCELFStreamer::emitSLEB128Value(V);
  }
  void emitFill(const MCExpr &NumBytes, uint64_t V, SMLoc Loc = SMLoc()) override {
    Outermost Q(*this);
    if (Q) {
      mix(6), mix(&NumBytes), mix(V);
      filled(NumBytes, 1, V, Loc);
    }
    MCELFStreamer::emitFill(NumBytes, V, Loc);
  }
  void emitFill(const MCExpr &Num, int64_t Size, int64_t V, SMLoc Loc = SMLoc()) override {
    Outermost Q(*this);
    if (Q) {
      mix(7), mix(&Num), mix(Size), mix(V);
      filled(Num, Size, V, Loc);
    }
    MCELFStreamer::emitFill(Num, Size, V, Loc);
  }
  void emitNops(int64_t Bytes, int64_t Max, SMLoc Loc, const MCSubtargetInfo &ST) override {
    Outermost Q(*this);
    if (Q)
      mix(8), mix(Bytes), mix(Max), padding();
    MCELFStreamer::emitNops(Bytes, Max, Loc, ST);
  }
#if LLVM_VERSION_MAJOR >= 22
  void emitValueToAlignment(Align A, int64_t V = 0, uint8_t Len = 1, unsigned Max = 0) override {
#else
  void emitValueToAlignment(Align A, int64_t V = 0, unsigned Len = 1, unsigned Max = 0) override {
#endif
    Outermost Q(*this);
    if (Q)
      mix(9), mix(A.value()), mix(V), mix(Len), mix(Max), here().Aligned = true, padding();
    MCELFStreamer::emitValueToAlignment(A, V, Len, Max);
  }
#if LLVM_VERSION_MAJOR >= 22
  void emitCodeAlignment(Align A, const MCSubtargetInfo &ST, unsigned Max = 0) override {
#else
  void emitCodeAlignment(Align A, const MCSubtargetInfo *ST, unsigned Max = 0) override {
#endif
    Outermost Q(*this);
    if (Q)
      mix(10), mix(A.value()), mix(Max), here().Aligned = true, padding();
    MCELFStreamer::emitCodeAlignment(A, ST, Max);
  }
  void emitValueToOffset(const MCExpr *O, unsigned char V, SMLoc Loc) override {
    Outermost Q(*this);
    if (Q) {
      mix(11), mix(O), mix(V);
      use(O, Loc, Use::Other);
      data({}, 1, true);
    }
    MCELFStreamer::emitValueToOffset(O, V, Loc);
  }
  void emitAssignment(MCSymbol *S, const MCExpr *V) override {
    Outermost Q(*this);
    if (Q) {
      mix(12), mix(S), mix(V);
      use(V, SMLoc(), Use::Other);
    }
    MCELFStreamer::emitAssignment(S, V);
  }
  bool emitSymbolAttribute(MCSymbol *S, MCSymbolAttr A) override {
    Outermost Q(*this);
    if (Q)
      mix(13), mix(S), mix(uint64_t(A));
    return MCELFStreamer::emitSymbolAttribute(S, A);
  }
  void emitELFSize(MCSymbol *S, const MCExpr *V) override {
    Outermost Q(*this);
    if (Q)
      mix(14), mix(S), mix(V);
    MCELFStreamer::emitELFSize(S, V);
  }
  void emitCommonSymbol(MCSymbol *S, uint64_t Size, Align A) override {
    Outermost Q(*this);
    if (Q)
      mix(19), mix(S), mix(Size), mix(A.value());
    MCELFStreamer::emitCommonSymbol(S, Size, A);
  }
  // A relocation at a place of the file's own choice, perhaps inside an instruction.
#if LLVM_VERSION_MAJOR >= 22
  void emitRelocDirective(const MCExpr &O, StringRef Name, const MCExpr *V, SMLoc Loc = {}) override {
    refuseFile("a relocation is placed by hand (.reloc)", Loc);
    MCELFStreamer::emitRelocDirective(O, Name, V, Loc);
  }
#else
  std::optional<std::pair<bool, std::string>> emitRelocDirective(const MCExpr &O, StringRef Name, const MCExpr *V,
                                                                 SMLoc Loc, const MCSubtargetInfo &ST) override {
    refuseFile("a relocation is placed by hand (.reloc)", Loc);
    return MCELFStreamer::emitRelocDirective(O, Name, V, Loc, ST);
  }
#endif
  /// What LLVM adds itself at the end (unwind and line tables) is not the file's.
  void end() { ++Nested, finish(); }

  // ---- where the canonical frame address is ------------------------------
  struct CfaState {
    int64_t Reg = 0;
    bool Raw = false;
    SmallVector<int64_t, 6> Ruled; // registers the file has said where to find
    SmallVector<std::pair<int64_t, int64_t>, 2> Moved; // the caller's value of the first is in the second
  };
  void unrule(int64_t R) {
    llvm::erase(cfa().Ruled, R);
    llvm::erase_if(cfa().Moved, [&](auto &X) { return X.first == R; });
  }
  void rule(int64_t R) { unrule(R), cfa().Ruled.push_back(R); }
  void emitCFIOffset(int64_t R, int64_t O, SMLoc L = {}) override { rule(R), MCELFStreamer::emitCFIOffset(R, O, L); }
  void emitCFIRelOffset(int64_t R, int64_t O, SMLoc L) override { rule(R), MCELFStreamer::emitCFIRelOffset(R, O, L); }
  void emitCFIRegister(int64_t R, int64_t O, SMLoc L = {}) override {
    rule(R), cfa().Moved.push_back({R, O});
    MCELFStreamer::emitCFIRegister(R, O, L);
  }
  void emitCFIUndefined(int64_t R, SMLoc L = {}) override { rule(R), MCELFStreamer::emitCFIUndefined(R, L); }
  void emitCFISameValue(int64_t R, SMLoc L = {}) override { unrule(R), MCELFStreamer::emitCFISameValue(R, L); }
  void emitCFIRestore(int64_t R, SMLoc L = {}) override { unrule(R), MCELFStreamer::emitCFIRestore(R, L); }
  /// The register of the current frame, and whether raw bytes may have changed it. A new
  /// frame starts at the stack pointer.
  CfaState &cfa() {
    if (size_t K = getDwarfFrameInfos().size(); K != Frames) {
      Frames = K;
      Cfa = {spDwarf(), false, {}, {}};
      CfaStack.clear();
    }
    return Cfa;
  }
  void emitCFIDefCfa(int64_t R, int64_t O, SMLoc L = {}) override {
    cfa().Reg = R;
    cfa().Raw = false;
    MCELFStreamer::emitCFIDefCfa(R, O, L);
  }
  void emitCFIDefCfaRegister(int64_t R, SMLoc L = {}) override {
    cfa().Reg = R;
    cfa().Raw = false;
    MCELFStreamer::emitCFIDefCfaRegister(R, L);
  }
  void emitCFIRememberState(SMLoc L) override {
    CfaStack.push_back(cfa());
    MCELFStreamer::emitCFIRememberState(L);
  }
  void emitCFIRestoreState(SMLoc L) override {
    cfa();
    if (!CfaStack.empty())
      Cfa = CfaStack.pop_back_val();
    MCELFStreamer::emitCFIRestoreState(L);
  }
  void emitCFIEscape(StringRef V, SMLoc L = {}) override {
    cfa().Raw = true; // may define the address by an expression we do not read
    MCELFStreamer::emitCFIEscape(V, L);
  }

  /// After the first pass: what in the file depends on the size of its code.
  void finishPlan();

private:
  // ---- first pass --------------------------------------------------------
  enum Before { Nothing, Inst, PrefixInst, Data };
  struct Use {
    enum Kind { Inst, PcRelative, Jump, Table, Data, Other } K;
    const MCExpr *E;
    SMLoc Loc;
    const MCSectionELF *Sec;
  };
  struct Item { bool Code = false; uint64_t Bytes = 0; };
  /// An expression as symbols that are added and taken away, and a number.
  struct Terms {
    SmallVector<std::pair<const MCSymbol *, int>, 4> Syms;
    int64_t K = 0;
    bool Odd = false; // more than sums: a size is divided, compared, shifted
  };

  /// The hooks above are also called by LLVM's own, and by our sequences.
  struct Outermost {
    explicit Outermost(Rewriter &W) : W(W), First(W.Nested++ == 0 && !W.Own) {
      if (const MCSection *S = First ? W.getCurrentSectionOnly() : nullptr)
        W.mix(uint64_t(W.Sections.try_emplace(S, W.Sections.size()).first->second)), W.mix(S->getName());
    }
    ~Outermost() { --W.Nested; }
    explicit operator bool() const { return First; }
    Rewriter &W;
    bool First;
  };
  void mix(uint64_t V) { Hash = (Hash ^ V) * 0x9e3779b97f4a7c15ull, Hash ^= Hash >> 29; }
  void mix(int V) { mix(uint64_t(int64_t(V))); }
  void mix(unsigned V) { mix(uint64_t(V)); }
  void mix(int64_t V) { mix(uint64_t(V)); }
  void mix(StringRef S) {
    mix(uint64_t(S.size()));
    for (unsigned char C : S)
      mix(uint64_t(C));
  }
  /// Names the assembler made are counted differently when our code has labels of its own.
  void mix(const MCSymbol *S) {
    if (S->isTemporary())
      mix(uint64_t(Seen.try_emplace(S, Seen.size()).first->second));
    else
      mix(S->getName());
  }
  void mix(const MCExpr *E) {
    mix(uint64_t(E->getKind()));
    if (auto *X = dyn_cast<MCConstantExpr>(E))
      mix(X->getValue());
    else if (auto *X = dyn_cast<MCSymbolRefExpr>(E)) {
#if LLVM_VERSION_MAJOR >= 21
      mix(uint64_t(X->getSpecifier()));
#else
      mix(uint64_t(X->getKind()));
#endif
      mix(&X->getSymbol());
    } else if (auto *X = dyn_cast<MCBinaryExpr>(E))
      mix(uint64_t(X->getOpcode())), mix(X->getLHS()), mix(X->getRHS());
    else if (auto *X = dyn_cast<MCUnaryExpr>(E))
      mix(uint64_t(X->getOpcode())), mix(X->getSubExpr());
#if LLVM_VERSION_MAJOR >= 21
    else if (auto *X = dyn_cast<MCSpecifierExpr>(E))
      mix(uint64_t(X->getSpecifier())), mix(X->getSubExpr());
#endif
  }
  bool Subsections() {
#if LLVM_VERSION_MAJOR >= 19
    return getCurrentSection().second != 0;
#else
    int64_t X = 0;
    const MCExpr *E = getCurrentSection().second;
    return E && (!E->evaluateAsAbsolute(X) || X != 0);
#endif
  }
  void leb(const Outermost &Q, int Tag, const MCExpr *V) {
    if (!Q)
      return;
    mix(Tag), mix(V);
    use(V, SMLoc(), Use::Data);
    data({}, 1, true);
  }
  void filled(const MCExpr &Num, uint64_t Size, uint64_t V, SMLoc Loc) {
    use(&Num, Loc, Use::Other);
    int64_t X;
    if (isa<MCConstantExpr>(Num) && Num.evaluateAsAbsolute(X))
      fill(X > 0 ? X : 0, Size, V);
    else
      data({}, 1, true);
  }
  /// The end of what a section holds so far. Files switch between sections
  /// between a label and the instruction it names.
  struct Place {
    SmallVector<const MCSymbol *, 8> Pending, Open; // labels before nothing yet, before data only
    bool PrefixIsRep = false;
    bool Aligned = false; // since the last bytes
    Before Pred = Nothing;
    bool Falls = false; // control flow reaches what comes next
    int Run = -1;       // the bytes being collected
  };
  /// Raw bytes in a section of code between two labels or instructions. If the program
  /// runs them, they may hold a jump whose distance was counted by hand.
  struct Run {
    std::string Bytes;
    std::vector<bool> Computed; // written by the assembler, not by hand
    bool Cut = false, Executed = false;
    int Prev = -1;              // the run before, when only a label is between
    SmallVector<const MCSymbol *, 2> Labels;
    SMLoc Loc;
  };
  static constexpr size_t MaxRun = 1 << 16;
  /// What an instruction does to return addresses (Returns.inc).
  struct Step {
    enum Kind : uint8_t { Nothing, Uses, Copy, Push, Pop, Load, Store, Forget, Call, Jump, AnyJump, Ret, Stop } K = Nothing;
    bool Falls = false, Out = false;
    int Reg = NoGPR, Base = NoGPR; // Reg = Base + Off; or loaded from, stored to that address
    int64_t Off = 0;
    unsigned Kills = 0, Read = 0, Adjusted = 0; // registers by their bits
    const MCExpr *E = nullptr;
    const MCSymbol *To = nullptr;
    SMLoc Loc;
    int Id = 0;
  };
  /// One instruction, a piece of raw bytes, or padding.
  struct Entry { std::vector<Step> Steps; int Run = -1; };
  struct Val;
  struct FlowState;
  void padding() {
    if (!C.Write && isExec(getCurrentSectionOnly()))
      Flow[getCurrentSectionOnly()].emplace_back();
  }
  void steps(const MCInst &I, std::vector<Step> &Out);
  int thunk(const MCSymbol *S) const;
  bool fromThere(const MCExpr *E, const std::vector<Entry> &Code, size_t Here, int From);
  void followReturns(const DenseSet<const MCSymbol *> &Taken);
  Place &here() { return Places[getCurrentSectionOnly()]; }

  const MCSectionELF *sectionELF() { return static_cast<const MCSectionELF *>(getCurrentSectionOnly()); }
  static bool isGlobal(const MCSymbol *S) {
    auto *E = static_cast<const MCSymbolELF *>(S);
    return E->isBindingSet() && E->getBinding() != ELF::STB_LOCAL;
  }
  static bool isExec(const MCSection *S) {
    return S && (static_cast<const MCSectionELF *>(S)->getFlags() & ELF::SHF_EXECINSTR);
  }
  void fill(uint64_t Num, uint64_t Size, uint64_t V) {
    std::string B;
    for (uint64_t K = 0; K < Num && Size <= 8 && B.size() < MaxRun; ++K)
      for (uint64_t J = 0; J < Size; ++J)
        B += char(J < 4 || Size > 4 ? V >> (8 * J) : 0);
    data(B, SaturatingMultiply(Num, Size));
  }
  /// Size bytes; the first of them are Known, unless the assembler computes them.
  void data(StringRef Known, uint64_t Size, bool Computed = false) {
    if (Own || Size == 0)
      return;
    Place &H = here();
    H.Aligned = false;
    if (isExec(getCurrentSectionOnly())) {
      if (H.Run < 0 || !H.Pending.empty()) {
        Runs.emplace_back();
        Run &R = Runs.back();
        R.Prev = H.Run;
        R.Executed = H.Run < 0 && H.Falls;
        R.Labels.append(H.Pending.begin(), H.Pending.end());
        R.Loc = getStartTokLoc();
        H.Run = Runs.size() - 1;
        if (!C.Write) {
          Flow[getCurrentSectionOnly()].emplace_back();
          Flow[getCurrentSectionOnly()].back().Run = H.Run;
        }
      }
      Run &R = Runs[H.Run];
      uint64_t Take = std::min<uint64_t>(Size, MaxRun - std::min(MaxRun, R.Bytes.size()));
      R.Cut |= Take != Size || (!Computed && Known.size() < Take);
      R.Bytes += Computed ? std::string(Take, 0) : Known.take_front(Take).str();
      R.Computed.resize(R.Bytes.size(), Computed);
    }
    // Unknown bytes count as a possible prefix.
    unsigned Last = !Computed && Known.size() == Size ? (unsigned char)Known.back() : 0xf3;
    H.Open.append(H.Pending.begin(), H.Pending.end());
    H.Pending.clear();
    for (const MCSymbol *S : H.Open)
      After[S].Bytes += Size;
    // Bytes that could be a prefix of the next instruction.
    bool Prefix = Last == 0x26 || Last == 0x2e || Last == 0x36 || Last == 0x3e || (Last >= 0x64 && Last <= 0x67) ||
                  Last == 0xf0 || Last == 0xf2 || Last == 0xf3 || (Last >= 0x40 && Last <= 0x4f);
    H.Pred = Prefix ? Data : Nothing;
  }
  void use(const MCExpr *E, SMLoc Loc, Use::Kind K) {
    if (!C.Write)
      Uses.push_back({K, E, Loc, sectionELF()});
  }
  void refuseFile(const Twine &Why, SMLoc Loc) {
    if (C.P.FileRefused.empty()) {
      C.P.FileRefused = Why.str();
      C.P.FileRefusedLoc = Loc;
    }
  }
  static bool split(const MCExpr *E, Terms &T, int Sign, unsigned Depth);
  void note(const MCInst &I, const MCInstrDesc &D);
  Site classify(const MCInst &I);
  void need(const MCInst &I, Site &S) const;
  static bool hasMemory(const MCInst &I) {
    for (unsigned K = 0; K + 5 <= I.getNumOperands(); ++K)
      if (I.getOperand(K).isReg() && I.getOperand(K + 1).isImm() && I.getOperand(K + 2).isReg() &&
          (I.getOperand(K + 3).isImm() || I.getOperand(K + 3).isExpr()) && I.getOperand(K + 4).isReg())
        return true;
    return false;
  }
  StringRef mnemonic(const MCInst &I) const {
#if LLVM_VERSION_MAJOR >= 20
    const char *Printed = C.Printer.getMnemonic(I).first;
#else
    const char *Printed = C.Printer.getMnemonic(&I).first;
#endif
    return Printed ? StringRef(Printed).take_while([](char X) { return isAlnum(X); }) : StringRef();
  }
  bool readRun(const Run &R, bool Certain); // true: they end like a prefix
  /// Every feature of "a+b" is there.
  bool has(StringRef Features) const {
    for (StringRef F : llvm::split(Features, '+'))
      if (!C.Target.checkFeatures(("+" + F).str()))
        return false;
    return true;
  }

  // ---- second pass: emitting --------------------------------------------
  using Ops = SmallVector<MCOperand, 6>;
  static MCOperand imm(int64_t V) { return MCOperand::createImm(V); }
  MCOperand r(int G, unsigned Bits) const { return MCOperand::createReg(N.reg(G, Bits)); }
  unsigned ptr() const { return C.Is64 ? 64 : 32; }
  std::string sized(StringRef A, unsigned Bits, StringRef B = "") const { return (A + Twine(Bits) + B).str(); }

  /// Emits one instruction. Operands tied to an earlier one are filled in.
  void put(StringRef Name, ArrayRef<MCOperand> In) {
    unsigned Op = N.op(Name);
    const MCInstrDesc &D = N.MII.get(Op);
    MCInst I;
    I.setOpcode(Op);
    I.setLoc(At);
    unsigned Next = 0;
    for (unsigned K = 0; K < D.getNumOperands(); ++K) {
      int T = D.getOperandConstraint(K, MCOI::TIED_TO);
      if (T >= 0)
        I.addOperand(I.getOperand(T));
      else if (Next < In.size())
        I.addOperand(In[Next++]);
      else
        report_fatal_error("swarog-as: too few operands for " + Twine(Name));
    }
    if (Next != In.size())
      report_fatal_error("swarog-as: too many operands for " + Twine(Name));
    MCELFStreamer::emitInstruction(I, *STI);
  }
  Ops stack(int64_t Disp) const {
    return {r(SP, ptr()), imm(1), MCOperand::createReg(0), imm(Disp), MCOperand::createReg(0)};
  }
  static Ops cat(std::initializer_list<ArrayRef<MCOperand>> L) {
    Ops O;
    for (ArrayRef<MCOperand> A : L)
      O.append(A.begin(), A.end());
    return O;
  }
  /// The stack pointer moved down by Bytes (up, when negative).
  void moved(int64_t Bytes) {
    Depth += Bytes;
    if (hasUnfinishedDwarfFrameInfo() && cfa().Reg == spDwarf())
      MCELFStreamer::emitCFIAdjustCfaOffset(Bytes, At);
  }
  int64_t spDwarf() const { return C.Is64 ? 7 : 4; }

  // One replaced instruction.
  struct Source { bool Mem = false; int Reg = NoGPR; Ops M; };
  bool operands(const MCInst &I, unsigned From, Source &S) const;
  bool expand(const MCInst &I, const Site &S, bool Dry, std::string &Why);
  // The same for xmm registers (Xmm.inc).
  struct XOperand {
    enum { Xmm, Gpr, Byte, Mem, Imm } Kind = Imm;
    int Reg = NoGPR;
    unsigned Value = 0;
    Ops M;
  };
  struct XPlan {
    SmallVector<int, 8> X, G; // registers of its own
    unsigned Data = 0;        // 16-byte places for values
    bool Flags = false;       // changes the flags
    bool frameless() const { return X.empty() && G.empty() && !Data && !Flags; }
  };
  bool xmmOperands(const MCInst &I, SmallVectorImpl<XOperand> &Out) const;
  bool expandXmm(const MCInst &I, const Site &S, bool Dry, std::string &Why);
  void xBegin(const XPlan &P);
  void xEnd();
  MCOperand x(int X) const { return MCOperand::createReg(N.xmmReg(X)); }
  static bool isXmmRule(const Rule &R) { return StringRef(R.Feature).starts_with("s"); } // sse3, ssse3, sse4.x
  bool rewrite(const MCInst &I, const Site &S, bool Dry, std::string &Why) {
    return isXmmRule(*S.R) ? expandXmm(I, S, Dry, Why) : expand(I, S, Dry, Why);
  }
  SmallVector<int64_t, 2> callersValues(MCOperand Reg);
  void describe(MCOperand Reg, int64_t Off);
  void begin(ArrayRef<int> Scratch, ArrayRef<int> Dst, bool ExtraSlot);
  void leave();
  void read(unsigned Bits, int To, const Source &S);
  void captureFlags(int To) {
    put(C.Is64 ? "PUSHF64" : "PUSHF32", {});
    moved(ptr() / 8);
    put(C.Is64 ? "POP64r" : "POP32r", {r(To, ptr())});
    moved(-int64_t(ptr() / 8));
    Captured = true;
  }
  /// Overwrites one word of the frame: a register in it may have held a key.
  void wipe(int64_t Disp) { put(C.Is64 ? "MOV64mi32" : "MOV32mi", cat({stack(Disp), {imm(0)}})); }
  /// The saved flags get the bits of New in the places of Defined.
  void patchFlags(int New, unsigned Defined) {
    put("AND32mi", cat({stack(0), {imm(int32_t(~Defined))}}));
    put("OR32mr", cat({stack(0), {r(New, 32)}}));
  }
  void rr(StringRef A, unsigned W, int D, int S) { put(sized(A, W, "rr"), {r(D, W), r(S, W)}); }
  void mov(unsigned W, int D, int S) {
    if (D != S || W == 32)
      rr("MOV", W, D, S);
  }
  void ri(StringRef A, unsigned W, int D, int64_t V, StringRef Suffix) { put(sized(A, W, Suffix), {r(D, W), imm(V)}); }
  void zero(int D) { put("MOV32ri", {r(D, 32), imm(0)}); } // keeps the flags
  void ones(unsigned W, int D) { put(W == 64 ? "MOV64ri32" : "MOV32ri", {r(D, W), imm(-1)}); }
  void cmov(unsigned W, int D, int S, unsigned Cond) { put(sized("CMOV", W, "rr"), {r(D, W), r(S, W), imm(Cond)}); }
  /// To = 1 when the value is zero, else 0.
  void isZero(unsigned W, int To, int V) {
    zero(To);
    ri("CMP", W, V, 1, "ri8"); // borrow: V < 1
    put("ADC32ri8", {r(To, 32), imm(0)});
  }

  const Config &C;
  const Names &N;
  // first pass
  std::map<const MCSection *, Place> Places;
  DenseMap<const MCSymbol *, Item> After;
  std::vector<Use> Uses;
  std::vector<Run> Runs;
  std::vector<const MCSymbol *> Calls;              // labels called
  std::map<const MCSection *, std::vector<Entry>> Flow;
  DenseMap<const MCSymbol *, std::pair<std::vector<Entry> *, size_t>> LabelAt; // the entry after a label
  std::vector<const MCSymbol *> LabelOrder;
  DenseMap<const MCSymbol *, unsigned> MemorySites; // the label just before a site with an address
  DenseMap<const MCSymbol *, unsigned> Seen;
  DenseMap<const MCSection *, unsigned> Sections;
  uint64_t Hash = 0;
  unsigned Nested = 0;
  SMLoc ComputedLoc;
  bool ComputedJump = false, ComputedCall = false;
  bool Unproven = false;   // a `ret` with an address that could not be followed
  bool ReturnRead = false; // a return address is taken from the stack
  CfaState Cfa;
  size_t Frames = 0;
  SmallVector<CfaState, 4> CfaStack;
  unsigned Count = 0;
  // second pass
  bool Own = false;
  const MCSubtargetInfo *STI = nullptr;
  SMLoc At;
  int64_t Depth = 0;
  int64_t Frame = 0;
  XPlan XP;
  bool Described = false; // the unwinder was told where saved registers are
  bool Captured = false; // captureFlags left a word below the stack pointer
  SmallVector<std::pair<int, int>, 8> Saved;
};

// ---------------------------------------------------------------------------
// First pass
// ---------------------------------------------------------------------------

/// Takes an expression apart. False: it has a shape that is not read.
inline bool Rewriter::split(const MCExpr *E, Terms &T, int Sign, unsigned Depth) {
  if (Depth > 64)
    return false;
  if (auto *X = dyn_cast<MCConstantExpr>(E)) {
    T.K += Sign * X->getValue();
    return true;
  }
  if (auto *X = dyn_cast<MCSymbolRefExpr>(E)) {
    const MCSymbol &S = X->getSymbol();
    if (S.isVariable())
      return split(S.getVariableValue(), T, Sign, Depth + 1);
    for (auto &[Y, N] : T.Syms)
      if (Y == &S) {
        N += Sign;
        return true;
      }
    T.Syms.push_back({&S, Sign});
    return true;
  }
  if (auto *X = dyn_cast<MCBinaryExpr>(E)) {
    if (X->getOpcode() == MCBinaryExpr::Add || X->getOpcode() == MCBinaryExpr::Sub)
      return split(X->getLHS(), T, Sign, Depth + 1) &&
             split(X->getRHS(), T, X->getOpcode() == MCBinaryExpr::Sub ? -Sign : Sign, Depth + 1);
    int64_t V;
    Terms A, B;
    if (!split(X->getLHS(), A, 1, Depth + 1) || !split(X->getRHS(), B, 1, Depth + 1))
      return false;
    if (A.Syms.empty() && B.Syms.empty() && X->evaluateAsAbsolute(V)) {
      T.K += Sign * V;
      return true;
    }
    T.Odd = true;
    T.Syms.append(A.Syms);
    T.Syms.append(B.Syms);
    return true;
  }
  if (auto *X = dyn_cast<MCUnaryExpr>(E)) {
    if (X->getOpcode() == MCUnaryExpr::Minus)
      return split(X->getSubExpr(), T, -Sign, Depth + 1);
    T.Odd |= X->getOpcode() != MCUnaryExpr::Plus;
    return split(X->getSubExpr(), T, Sign, Depth + 1);
  }
#if LLVM_VERSION_MAJOR >= 21
  if (auto *X = dyn_cast<MCSpecifierExpr>(E))
    return split(X->getSubExpr(), T, Sign, Depth + 1);
#endif
  return false;
}

/// An instruction without a rule: is it one the target lacks?
inline void Rewriter::need(const MCInst &I, Site &S) const {
  StringRef M = mnemonic(I);
  if (M.empty())
    return;
  auto [Lo, Hi] = std::equal_range(C.Needs.begin(), C.Needs.end(), Need{M.data(), 0, 0, nullptr},
                                   [&](const Need &A, const Need &B) {
                                     // the searched name is not terminated where it ends
                                     StringRef X = A.Mnemonic == M.data() ? M : StringRef(A.Mnemonic);
                                     StringRef Y = B.Mnemonic == M.data() ? M : StringRef(B.Mnemonic);
                                     return X < Y;
                                   });
  if (Lo == Hi)
    return;
  int Width = 0;
  bool Mask = false;
  const MCRegisterInfo &MRI = *getContext().getRegisterInfo();
  for (const MCOperand &O : I)
    if (O.isReg() && O.getReg()) {
      StringRef R = MRI.getName(O.getReg());
      Width = std::max(Width, R.starts_with("ZMM") ? 512 : R.starts_with("YMM") ? 256 : R.starts_with("XMM") ? 128 : 0);
      Mask |= R.size() == 2 && R[0] == 'K' && isDigit(R[1]);
    }
  StringRef Name = N.MII.getName(I.getOpcode());
  bool Evex = Mask || Name.contains("Z128") || Name.contains("Z256") || Name.contains("Zr") || Name.contains("Zm");
  int Encoding = Evex ? 2 : M.starts_with("v") ? 1 : 0;
  // From a register these two are AVX2; from memory AVX.
  if (Encoding == 1 && (M == "vbroadcastss" || M == "vbroadcastsd"))
    Width = Name.ends_with("rr") ? 256 : 128;
  const char *First = nullptr;
  for (const Need &R : make_range(Lo, Hi)) {
    if (R.Encoding != Encoding || (R.Width && Width && R.Width != Width))
      continue;
    if (!*R.Features || has(R.Features))
      return;
    if (!First)
      First = R.Features;
  }
  if (!First)
    return;
  S.Mnemonic = M.str();
  S.Refused = std::string("it needs ") + First + " and has no replacement in assembly yet";
}

/// Reads raw bytes: a jump in them must stay among them. Certain: the program runs them.
/// Otherwise they are most likely a table, and only bytes that are nothing but whole
/// instructions are taken for code.
inline bool Rewriter::readRun(const Run &R, bool Certain) {
  ArrayRef<uint8_t> B(reinterpret_cast<const uint8_t *>(R.Bytes.data()), R.Bytes.size());
  std::vector<Site> Found;
  bool Leaves = false, Prefix = R.Cut;
  for (size_t At = 0; At < B.size();) {
    MCInst I;
    uint64_t Size = 0;
    if (C.Disassembler.getInstruction(I, Size, B.drop_front(At), 0, nulls()) != MCDisassembler::Success || !Size) {
      // Only prefixes of the instruction that follows are left?
      bool Prefixes = !R.Cut;
      for (uint8_t X : B.drop_front(At))
        Prefixes &= X == 0x66 || X == 0x67 || X == 0xf2 || X == 0xf3 || X == 0xf0 || X == 0x2e || X == 0x36 || X == 0x3e ||
                    X == 0x26 || X == 0x64 || X == 0x65 || (C.Is64 && X >= 0x40 && X <= 0x4f);
      if (!Certain && !Prefixes)
        return true;
      Prefix = true;
      if (!Prefixes)
        refuseFile("raw bytes in the code that cannot be read as instructions", R.Loc);
      break;
    }
    Prefix = R.Cut || N.MII.getName(I.getOpcode()).ends_with("_PREFIX"); // the last one decides
    const MCInstrDesc &D = N.MII.get(I.getOpcode());
    if ((D.isBranch() || D.isCall()) && I.getNumOperands() && I.getOperand(0).isImm() && !R.Computed[At + Size - 1]) {
      int64_t To = int64_t(At + Size) + I.getOperand(0).getImm();
      Leaves |= To < 0 || To > int64_t(B.size());
    }
    // An address relative to the instruction pointer, counted by hand.
    for (unsigned K = 0; K + 3 < I.getNumOperands(); ++K)
      if (I.getOperand(K).isReg() && N.isPC(I.getOperand(K).getReg()) && !R.Computed[At + Size - 1])
        Leaves = true;
    Site S = classify(I);
    if (!S.Mnemonic.empty()) {
      S.Refused = "it is written as raw bytes";
      S.Loc = C.Outer ? C.Outer(R.Loc) : R.Loc;
      Found.push_back(std::move(S));
    }
    At += Size;
  }
  if (Leaves)
    refuseFile("a jump or an address written as raw bytes: its distance was counted by hand", R.Loc);
  if (R.Cut && Certain)
    refuseFile("too many raw bytes in the code", R.Loc);
  C.P.Raw.insert(C.P.Raw.end(), Found.begin(), Found.end());
  return Prefix;
}

inline Site Rewriter::classify(const MCInst &I) {
  Site S;
  S.Loc = I.getLoc();
  StringRef Name = N.MII.getName(I.getOpcode());
  StringRef Base = Name.take_while([](char X) { return X >= 'A' && X <= 'Z'; });
  StringRef Form = Name.drop_front(Base.size());
  std::string Low = Base.lower();
  for (const Rule &R : C.Rules)
    if (!isXmmRule(R) && Low == R.Mnemonic && !Form.empty() && isDigit(Form[0]))
      S.R = &R;
  // The same names in encodings of other extensions.
  const char *Other = Form.contains("_EVEX") || Form.contains("_NF") || Form.contains("_ND") ? "egpr"
                      : Low == "bextri"                                                      ? "tbm"
                                                                                             : nullptr;
  if (Other && (S.R || Low == "bextri" || Low == "crc")) {
    S.R = nullptr;
    if (!C.Target.checkFeatures(std::string("+") + Other)) {
      S.Mnemonic = Low == "crc" ? "crc32" : Low;
      S.Refused = std::string("it needs ") + (Other[0] == 'e' ? "apxf" : Other) + " and has no replacement in assembly yet";
    }
    return S;
  }
  // Opcode names of vector instructions differ between versions of LLVM: by the mnemonic, and
  // not for MMX registers. The register form of pextrw is SSE2, but its second encoding is SSE4.1.
  if (!S.R && !Name.starts_with("MMX_")) {
    StringRef M = mnemonic(I);
    for (const Rule &R : C.Rules)
      if (isXmmRule(R) && M == R.Mnemonic && !(M == "pextrw" && I.getNumOperands() < 5 && !Name.contains("_REV")))
        S.R = &R;
    if (S.R) {
      Low = M.str();
      Form = Name.take_back(Name.size() - Name.find_last_not_of("0123456789") - 1);
    }
  }
  if (S.R) {
    if (!C.All && C.Target.checkFeatures(std::string("+") + S.R->Feature)) {
      S.R = nullptr; // the target has it
      return S;
    }
    S.Mnemonic = Low;
    S.Form = Form.str();
    return S;
  }
  need(I, S);
  return S;
}

/// First pass: what an instruction says about addresses of code.
inline void Rewriter::note(const MCInst &I, const MCInstrDesc &D) {
  const bool Branch = D.isBranch() || D.isCall();
  const bool Indirect = !D.isReturn() && Branch && I.getNumOperands() && !I.getOperand(0).isExpr() && !I.getOperand(0).isImm();
  bool Through = false;
  for (unsigned K = 0; K < I.getNumOperands(); ++K) {
    const MCOperand &O = I.getOperand(K);
    const bool Pc = O.isReg() && N.isPC(O.getReg()) && K + 3 < I.getNumOperands();
    if (Pc && I.getOperand(K + 3).isImm())
      refuseFile("an address is written as a distance from the instruction pointer", At);
    if (!O.isExpr())
      continue;
    const bool FromPc = K >= 3 && I.getOperand(K - 3).isReg() && N.isPC(I.getOperand(K - 3).getReg());
    if (FromPc)
      use(O.getExpr(), At, Use::PcRelative);
    if (Indirect) {
      Through = true; // jmp *table(,%rax,8)
      use(O.getExpr(), At, Use::Table);
    } else {
      use(O.getExpr(), At, Branch ? Use::Jump : Use::Inst);
    }
    if (D.isCall() && !Indirect)
      if (auto *E = dyn_cast<MCSymbolRefExpr>(O.getExpr()))
        Calls.push_back(&E->getSymbol());
  }
  if (Branch && !D.isReturn() && I.getNumOperands() && I.getOperand(0).isImm())
    refuseFile("a jump to an address written as a number", At);
  if (Indirect && !Through) {
    (D.isCall() ? ComputedCall : ComputedJump) = true;
    if (!ComputedLoc.isValid())
      ComputedLoc = At;
  }
}

inline void Rewriter::emitInstruction(const MCInst &I, const MCSubtargetInfo &ST) {
  Outermost Q(*this);
  if (!Q)
    return MCELFStreamer::emitInstruction(I, ST);
  unsigned Nr = Count++;
  STI = &ST;
  At = I.getLoc();
  mix(15), mix(I.getOpcode()), mix(I.getFlags());
  for (const MCOperand &O : I) {
    if (O.isReg())
      mix(16), mix(uint64_t(unsigned(O.getReg())));
    else if (O.isImm())
      mix(17), mix(O.getImm());
    else if (O.isExpr())
      mix(18), mix(O.getExpr());
  }
  if (C.Write) {
    here().Pending.clear();
    auto F = C.P.Sites.find(Nr);
    // Another file than the first pass read: found by the hash at the end, not here.
    if (F == C.P.Sites.end() || !F->second.Refused.empty() || classify(I).Form != F->second.Form ||
        classify(I).Mnemonic != F->second.Mnemonic)
      return MCELFStreamer::emitInstruction(I, ST);
    Own = true;
    std::string Why;
    if (!rewrite(I, F->second, false, Why))
      report_fatal_error("swarog-as: planned but not replaced: " + Twine(Why));
    Own = false;
    return;
  }

  const MCSectionELF *Sec = sectionELF();
  Place &H = here();
  const MCInstrDesc &D = N.MII.get(I.getOpcode());
  StringRef Name = N.MII.getName(I.getOpcode());
  if (H.Run >= 0 && (H.Pending.empty() || !H.Aligned))
    Runs[H.Run].Executed = true; // nothing but labels between them and this instruction
  const int RunBefore = H.Run;
  H.Run = -1;
  for (const MCSymbol *S : H.Pending)
    After[S].Code = true;
  note(I, D);
  if (isExec(Sec)) {
    Flow[Sec].emplace_back();
    steps(I, Flow[Sec].back().Steps);
  }

  Site S = classify(I);
  // `rep bsr` is another spelling of lzcnt: compilers write it for nothing else. `rep bsf` is
  // written on purpose for processors with and without tzcnt.
  if ((Name.starts_with("BSF") || Name.starts_with("BSR")) && S.Mnemonic.empty()) {
    const bool Rep = (H.Pred == PrefixInst && H.PrefixIsRep) || (I.getFlags() & 8 /*IP_HAS_REPEAT*/) || H.Pred == Data;
    const bool Bsr = Name.starts_with("BSR");
    if (Rep && !C.All && !C.Target.checkFeatures(Bsr ? "+lzcnt" : "+bmi")) {
      S.Loc = At;
      S.Mnemonic = Bsr ? "lzcnt" : "rep bsf";
      S.Refused = Bsr ? "it is written as rep bsr" : "without tzcnt the processor runs it as bsf";
    }
  }
  if (!S.Mnemonic.empty()) {
    std::string Why;
    if (S.Refused.empty()) {
      if (!Sec || !isExec(Sec))
        Why = "it is not in a section of code";
      else if (Sec->getFlags() & ELF::SHF_WRITE)
        Why = "the section is writable: the code may change itself";
      else if (!ST.checkFeatures(C.Is64 ? "+64bit-mode" : "+32bit-mode"))
        Why = "the code runs in another processor mode than the file";
      else if (H.Pred == PrefixInst)
        Why = "the bytes before it may be a prefix of it";
      else if (I.getFlags())
        Why = "it has a prefix";
      else if (XP = XPlan(), rewrite(I, S, true, Why);
               Why.empty() && !(isXmmRule(*S.R) && XP.frameless()) && hasUnfinishedDwarfFrameInfo() && cfa().Raw)
        Why = "the unwind information is written as raw bytes (.cfi_escape)";
      S.Refused = Why;
      if (H.Pred == Data)
        S.AfterRun = RunBefore; // decided when it is known whether the bytes are run
      if (hasMemory(I))
        for (const MCSymbol *L : H.Pending)
          MemorySites[L] = Nr;
    }
    if (C.Outer)
      S.Loc = C.Outer(S.Loc);
    C.P.Sites[Nr] = std::move(S);
  }
  H.Pending.clear();
  H.Open.clear();
  H.Aligned = false;
  H.Falls = !(D.isBarrier() || D.isReturn() || D.isTrap());
  H.Pred = Name.ends_with("_PREFIX") ? PrefixInst : Inst;
  H.PrefixIsRep = Name == "REP_PREFIX";
  C.P.Instructions = Count;
  MCELFStreamer::emitInstruction(I, ST);
}

inline void Rewriter::finishPlan() {
  if (C.Write) {
    if (Hash != C.P.Hash || Count != C.P.Instructions)
      C.P.Mismatch = "the file chooses what it contains by the size of its code";
    return;
  }
  C.P.Hash = Hash;
  C.P.Instructions = Count;
  const char *ByHand = "the address of code is computed: the distances in it may be counted by hand";
  // Addresses of code the program can get hold of.
  bool Known = false;
  DenseSet<const MCSymbol *> Jumped, Taken;
  auto exec = [](const MCSymbol *S) { return S->isInSection() && isExec(&S->getSection()); };
  auto code = [&](const MCSymbol *S) {
    auto F = After.find(S);
    return F != After.end() && F->second.Code && F->second.Bytes == 0;
  };
  auto type = [](const MCSymbol *S) { return static_cast<const MCSymbolELF *>(S)->getType(); };
  for (const Use &U : Uses) {
    Terms T;
    if (!split(U.E, T, 1, 0)) {
      refuseFile("an expression that is not understood", U.Loc);
      continue;
    }
    llvm::erase_if(T.Syms, [](auto &X) { return X.second == 0; });
    if (U.K == Use::PcRelative) { // exactly one symbol, or the distance is a number
      if (T.Odd || T.Syms.size() != 1 || T.Syms[0].second != 1)
        refuseFile("an address is written as a distance from the instruction pointer", U.Loc);
      continue; // the same expression is also there as Inst, Jump or Table
    }
    // $_GLOBAL_OFFSET_TABLE_+(.-1b): the labels are a distance, not an address.
    int Net = 0;
    bool Got = false;
    for (auto [S, Sign] : T.Syms)
      Got |= S->getName() == "_GLOBAL_OFFSET_TABLE_" && Sign == 1, Net += exec(S) ? Sign : 0;
    if (Got && Net == 0 && !T.Odd && T.K == 0 && U.K == Use::Inst)
      continue;
    for (auto [S, Sign] : T.Syms) {
      if (U.K == Use::Table && S->isInSection() &&
          (static_cast<const MCSectionELF &>(S->getSection()).getFlags() & ELF::SHF_WRITE)) {
        ComputedJump = true; // a pointer the program may have changed
        ComputedLoc = U.Loc;
      }
      if (!exec(S))
        continue;
      uint64_t Run = After.count(S) ? After[S].Bytes : 0;
      if (T.Odd || (T.K != 0 && (code(S) || T.K < 0 || uint64_t(T.K) > Run)))
        refuseFile("'" + S->getName() + "' plus or minus a number points into code", U.Loc);
      if (!code(S) || Sign < 0)
        continue;
      if (U.K == Use::Jump)
        Jumped.insert(S);
      else
        Taken.insert(S);
      if (U.K == Use::Inst || U.K == Use::Table) {
        Known = true;
        if (type(S) != ELF::STT_FUNC && S->isTemporary())
          refuseFile(ByHand, U.Loc);
      }
      const bool Tables = U.K == Use::Data && U.Sec && (U.Sec->getFlags() & ELF::SHF_ALLOC) &&
                          !U.Sec->getName().starts_with(".eh_frame") && !U.Sec->getName().starts_with(".gcc_except_table");
      if (Tables) {
        Known = true;
        if (auto M = MemorySites.find(S); M != MemorySites.end() && C.P.Sites[M->second].Refused.empty())
          C.P.Sites[M->second].Refused = "its address is in a table: a handler of faults may look for it";
      }
    }
  }
  followReturns(Taken);
  const bool Named = Known; // an address of code has a name in the file
  Known |= ReturnRead || (ComputedJump && any_of(Calls, [](const MCSymbol *S) { return S->isInSection(); }));
  if (((ComputedJump || ComputedCall) && Known) || (Unproven && Named))
    refuseFile(ByHand, ComputedLoc);

  for (size_t K = Runs.size(); K-- > 0;) // they run into the ones that follow
    if (Runs[K].Executed && Runs[K].Prev >= 0)
      Runs[Runs[K].Prev].Executed = true;
  std::vector<bool> Prefixes;
  for (Run &R : Runs) {
    R.Executed |= R.Prev >= 0 && Runs[R.Prev].Executed;
    for (const MCSymbol *S : R.Labels)
      R.Executed |= Jumped.count(S) || type(S) == ELF::STT_FUNC || (type(S) != ELF::STT_OBJECT && isGlobal(S));
    Prefixes.push_back(readRun(R, R.Executed) && R.Executed);
  }
  for (auto &X : C.P.Sites)
    if (X.second.Refused.empty() && X.second.AfterRun >= 0 && Prefixes[X.second.AfterRun])
      X.second.Refused = "the bytes before it may be a prefix of it";
}
} // namespace swarog_asm

#include "Returns.inc"
#include "Sequences.inc"
#include "Xmm.inc"
