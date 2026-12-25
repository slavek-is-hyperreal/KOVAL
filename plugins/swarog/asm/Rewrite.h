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
  SMLoc Loc;
};

/// What the first pass learnt; the second pass obeys it.
struct Plan {
  DenseMap<unsigned, Site> Sites; // by the number of the instruction in the file
  std::vector<Site> Raw;          // instructions written as raw bytes; never replaced
  std::string FileRefused;        // the whole file stays as it is
  SMLoc FileRefusedLoc;
  std::string Mismatch;           // the second pass met another file than the first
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
  void emitLabel(MCSymbol *S, SMLoc Loc = SMLoc()) override {
    if (!Own) {
      here().Pending.push_back(S);
      here().Pred = Label;
    }
    MCELFStreamer::emitLabel(S, Loc);
  }
  void emitBytes(StringRef D) override {
    data(D, D.size());
    MCELFStreamer::emitBytes(D);
  }
  void emitValueImpl(const MCExpr *V, unsigned Size, SMLoc Loc = SMLoc()) override {
    use(V, Loc, false);
    int64_t X;
    char B[8];
    if (Size <= 8 && V->evaluateAsAbsolute(X)) {
      for (unsigned K = 0; K < Size; ++K)
        B[K] = char(X >> (8 * K));
      data(StringRef(B, Size), Size);
    } else {
      data({}, Size, /*Computed=*/true);
    }
    MCELFStreamer::emitValueImpl(V, Size, Loc);
  }
  void emitFill(const MCExpr &NumBytes, uint64_t V, SMLoc Loc = SMLoc()) override {
    use(&NumBytes, Loc, false);
    int64_t X;
    fill(NumBytes.evaluateAsAbsolute(X) && X > 0 ? X : 0, 1, V);
    MCELFStreamer::emitFill(NumBytes, V, Loc);
  }
  void emitFill(const MCExpr &Num, int64_t Size, int64_t V, SMLoc Loc = SMLoc()) override {
    use(&Num, Loc, false);
    int64_t X;
    fill(Num.evaluateAsAbsolute(X) && X > 0 ? X : 0, Size, V);
    MCELFStreamer::emitFill(Num, Size, V, Loc);
  }
  void emitAssignment(MCSymbol *S, const MCExpr *V) override {
    use(V, SMLoc(), false);
    MCELFStreamer::emitAssignment(S, V);
  }

  // ---- where the canonical frame address is ------------------------------
  /// The register of the current frame, and whether raw bytes may have changed it. A new
  /// frame starts at the stack pointer.
  std::pair<int64_t, bool> &cfa() {
    if (size_t K = getDwarfFrameInfos().size(); K != Frames) {
      Frames = K;
      Cfa = {spDwarf(), false};
      CfaStack.clear();
    }
    return Cfa;
  }
  void emitCFIDefCfa(int64_t R, int64_t O, SMLoc L = {}) override {
    cfa() = {R, false};
    MCELFStreamer::emitCFIDefCfa(R, O, L);
  }
  void emitCFIDefCfaRegister(int64_t R, SMLoc L = {}) override {
    cfa() = {R, false};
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
    cfa().second = true; // may define the address by an expression we do not read
    MCELFStreamer::emitCFIEscape(V, L);
  }

  /// After the first pass: what in the file depends on the size of its code.
  void finishPlan();

private:
  // ---- first pass --------------------------------------------------------
  enum Before { Nothing, Label, Inst, PrefixInst, Data };
  struct Use { const MCExpr *E; SMLoc Loc; bool InInst; bool Jump; };
  struct Item { bool Code = false; uint64_t Bytes = 0; };
  /// The end of what a section holds so far. Files switch between sections
  /// between a label and the instruction it names.
  struct Place {
    SmallVector<const MCSymbol *, 8> Pending, Open; // labels before nothing yet, before data only
    const MCSymbol *LastCall = nullptr;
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
  Place &here() { return Places[getCurrentSectionOnly()]; }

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
    if (isExec(getCurrentSectionOnly())) {
      if (H.Run < 0 || !H.Pending.empty()) {
        Runs.emplace_back();
        Run &R = Runs.back();
        R.Prev = H.Run;
        R.Executed = H.Run < 0 && H.Falls;
        R.Labels.append(H.Pending.begin(), H.Pending.end());
        R.Loc = getStartTokLoc();
        H.Run = Runs.size() - 1;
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
    H.LastCall = nullptr;
  }
  void use(const MCExpr *E, SMLoc Loc, bool InInst, bool Jump = false) {
    if (!Own && !C.Write)
      Uses.push_back({E, Loc, InInst, Jump});
  }
  void refuseFile(const Twine &Why, SMLoc Loc) {
    if (C.P.FileRefused.empty()) {
      C.P.FileRefused = Why.str();
      C.P.FileRefusedLoc = Loc;
    }
  }
  bool split(const MCExpr *E, SmallVectorImpl<const MCSymbol *> &Syms, int64_t &K, unsigned Depth);
  Site classify(const MCInst &I);
  void need(const MCInst &I, Site &S) const;
  StringRef mnemonic(const MCInst &I) const {
#if LLVM_VERSION_MAJOR >= 20
    const char *Printed = C.Printer.getMnemonic(I).first;
#else
    const char *Printed = C.Printer.getMnemonic(&I).first;
#endif
    return Printed ? StringRef(Printed).take_while([](char X) { return isAlnum(X); }) : StringRef();
  }
  void readRun(const Run &R);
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
    if (hasUnfinishedDwarfFrameInfo() && cfa().first == spDwarf())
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
  void begin(ArrayRef<int> Scratch, ArrayRef<int> Dst, bool ExtraSlot);
  void end();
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
  DenseSet<const MCSymbol *> NextAfterCall;
  SMLoc IndirectJump, IndirectCall;
  bool HasIndirectJump = false, HasIndirectCall = false, ReadsPC = false;
  std::pair<int64_t, bool> Cfa{0, false};
  size_t Frames = 0;
  SmallVector<std::pair<int64_t, bool>, 4> CfaStack;
  unsigned Count = 0;
  // second pass
  bool Own = false;
  const MCSubtargetInfo *STI = nullptr;
  SMLoc At;
  int64_t Depth = 0;
  int64_t Frame = 0;
  XPlan XP;
  bool Captured = false; // captureFlags left a word below the stack pointer
  SmallVector<std::pair<int, int>, 8> Saved;
};

// ---------------------------------------------------------------------------
// First pass
// ---------------------------------------------------------------------------

/// Takes an expression apart into symbols and a constant. False: it has a shape
/// that is not read.
inline bool Rewriter::split(const MCExpr *E, SmallVectorImpl<const MCSymbol *> &Syms, int64_t &K, unsigned Depth) {
  if (Depth > 64)
    return false;
  if (auto *X = dyn_cast<MCConstantExpr>(E)) {
    K += X->getValue();
    return true;
  }
  if (auto *X = dyn_cast<MCSymbolRefExpr>(E)) {
    const MCSymbol &S = X->getSymbol();
    if (S.isVariable())
      return split(S.getVariableValue(), Syms, K, Depth + 1);
    Syms.push_back(&S);
    return true;
  }
  if (auto *X = dyn_cast<MCBinaryExpr>(E)) {
    int64_t A = 0, B = 0;
    if (!split(X->getLHS(), Syms, A, Depth + 1) || !split(X->getRHS(), Syms, B, Depth + 1))
      return false;
    if (X->getOpcode() == MCBinaryExpr::Add)
      K += A + B;
    else if (X->getOpcode() == MCBinaryExpr::Sub)
      K += A - B;
    else
      K += A | B; // shifts, comparisons: only "is there a constant" matters
    return true;
  }
  if (auto *X = dyn_cast<MCUnaryExpr>(E))
    return split(X->getSubExpr(), Syms, K, Depth + 1);
#if LLVM_VERSION_MAJOR >= 21
  if (auto *X = dyn_cast<MCSpecifierExpr>(E))
    return split(X->getSubExpr(), Syms, K, Depth + 1);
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

/// Reads raw bytes the program runs: a jump in them must stay among them.
inline void Rewriter::readRun(const Run &R) {
  ArrayRef<uint8_t> B(reinterpret_cast<const uint8_t *>(R.Bytes.data()), R.Bytes.size());
  for (size_t At = 0; At < B.size();) {
    MCInst I;
    uint64_t Size = 0;
    if (C.Disassembler.getInstruction(I, Size, B.drop_front(At), 0, nulls()) != MCDisassembler::Success || !Size) {
      // Only prefixes of the instruction that follows are left?
      bool Prefixes = !R.Cut;
      for (uint8_t X : B.drop_front(At))
        Prefixes &= X == 0x66 || X == 0x67 || X == 0xf2 || X == 0xf3 || X == 0xf0 || X == 0x2e || X == 0x36 || X == 0x3e ||
                    X == 0x26 || X == 0x64 || X == 0x65 || (C.Is64 && X >= 0x40 && X <= 0x4f);
      if (!Prefixes)
        refuseFile("raw bytes in the code that cannot be read as instructions", R.Loc);
      return;
    }
    const MCInstrDesc &D = N.MII.get(I.getOpcode());
    if ((D.isBranch() || D.isCall()) && I.getNumOperands() && I.getOperand(0).isImm() && !R.Computed[At + Size - 1]) {
      int64_t To = int64_t(At + Size) + I.getOperand(0).getImm();
      if (To < 0 || To > int64_t(B.size()))
        refuseFile("a jump written as raw bytes: its distance was counted by hand", R.Loc);
    }
    Site S = classify(I);
    if (!S.Mnemonic.empty()) {
      S.Refused = "it is written as raw bytes";
      S.Loc = C.Outer ? C.Outer(R.Loc) : R.Loc;
      C.P.Raw.push_back(std::move(S));
    }
    At += Size;
  }
  if (R.Cut)
    refuseFile("too many raw bytes in the code", R.Loc);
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
  // Opcode names of vector instructions differ between versions of LLVM: by the mnemonic, and
  // not for MMX registers. The register form of pextrw is SSE2.
  if (!S.R && !Name.starts_with("MMX_")) {
    StringRef M = mnemonic(I);
    for (const Rule &R : C.Rules)
      if (isXmmRule(R) && M == R.Mnemonic && !(M == "pextrw" && I.getNumOperands() < 5))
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

inline void Rewriter::emitInstruction(const MCInst &I, const MCSubtargetInfo &ST) {
  if (Own)
    return MCELFStreamer::emitInstruction(I, ST);
  unsigned Nr = Count++;
  STI = &ST;
  At = I.getLoc();
  if (C.Write) {
    auto F = C.P.Sites.find(Nr);
    Site Now = classify(I);
    bool Was = F != C.P.Sites.end();
    if (Was != !Now.Mnemonic.empty() || (Was && (F->second.Mnemonic != Now.Mnemonic || F->second.Form != Now.Form)))
      C.P.Mismatch = "the file chooses its instructions by the size of its code";
    if (!Was || !F->second.Refused.empty())
      return MCELFStreamer::emitInstruction(I, ST);
    Own = true;
    std::string Why;
    if (!rewrite(I, F->second, false, Why))
      report_fatal_error("swarog-as: planned but not replaced: " + Twine(Why));
    Own = false;
    return;
  }

  const MCSection *Sec = getCurrentSectionOnly();
  Place &H = here();
  const MCInstrDesc &D = N.MII.get(I.getOpcode());
  StringRef Name = N.MII.getName(I.getOpcode());
  if (H.Run >= 0 && H.Pending.empty())
    Runs[H.Run].Executed = true; // they run into this instruction
  H.Run = -1;
  for (const MCSymbol *S : H.Pending) {
    After[S].Code = true;
    if (S == H.LastCall)
      NextAfterCall.insert(S);
  }
  H.Pending.clear();
  H.Open.clear();
  H.LastCall = nullptr;

  // Every expression, and addresses relative to the end of the instruction.
  bool Branch = D.isBranch() || D.isCall();
  for (unsigned K = 0; K < I.getNumOperands(); ++K) {
    const MCOperand &O = I.getOperand(K);
    if (O.isExpr()) {
      use(O.getExpr(), At, true, Branch);
      if (D.isCall())
        if (auto *E = dyn_cast<MCSymbolRefExpr>(O.getExpr()))
          H.LastCall = &E->getSymbol();
    }
    if (O.isReg() && N.isPC(O.getReg()) && K + 3 < I.getNumOperands() && I.getOperand(K + 3).isImm()) {
      if (I.getOperand(K + 3).getImm() != 0)
        refuseFile("an address is written as a distance from the instruction pointer", At);
      ReadsPC = true;
    }
  }
  if (Branch && !D.isReturn() && I.getNumOperands() && I.getOperand(0).isImm() && !D.isIndirectBranch())
    refuseFile("a jump to an address written as a number", At);
  if (D.isIndirectBranch() && !HasIndirectJump) {
    HasIndirectJump = true;
    IndirectJump = At;
  }
  if (D.isCall() && !HasIndirectCall && I.getNumOperands() && !I.getOperand(0).isExpr()) {
    HasIndirectCall = true;
    IndirectCall = At;
  }

  Site S = classify(I);
  if (!S.Mnemonic.empty()) {
    std::string Why;
    if (S.Refused.empty()) {
      const auto *E = static_cast<const MCSectionELF *>(Sec);
      if (!E || !(E->getFlags() & ELF::SHF_EXECINSTR))
        Why = "it is not in a section of code";
      else if (E->getFlags() & ELF::SHF_WRITE)
        Why = "the section is writable: the code may change itself";
      else if (!ST.checkFeatures(C.Is64 ? "+64bit-mode" : "+32bit-mode"))
        Why = "the code runs in another processor mode than the file";
      else if (H.Pred == PrefixInst || H.Pred == Data)
        Why = "the bytes before it may be a prefix of it";
      else if (I.getFlags())
        Why = "it has a prefix";
      else if (XP = XPlan(), rewrite(I, S, true, Why);
               Why.empty() && !(isXmmRule(*S.R) && XP.frameless()) && hasUnfinishedDwarfFrameInfo() && cfa().second)
        Why = "the unwind information is written as raw bytes (.cfi_escape)";
      S.Refused = Why;
    }
    if (C.Outer)
      S.Loc = C.Outer(S.Loc);
    C.P.Sites[Nr] = std::move(S);
  }
  H.Falls = !(D.isBarrier() || D.isReturn() || D.isTrap());
  H.Pred = Name.ends_with("_PREFIX") ? PrefixInst : Inst;
  C.P.Instructions = Count;
  MCELFStreamer::emitInstruction(I, ST);
}

inline void Rewriter::finishPlan() {
  DenseSet<const MCSymbol *> Jumped;
  for (const Use &U : Uses)
    if (U.Jump) {
      SmallVector<const MCSymbol *, 4> Syms;
      int64_t K = 0;
      split(U.E, Syms, K, 0);
      Jumped.insert(Syms.begin(), Syms.end());
    }
  for (Run &R : Runs) {
    R.Executed |= R.Prev >= 0 && Runs[R.Prev].Executed;
    for (const MCSymbol *S : R.Labels)
      R.Executed |= Jumped.count(S) || static_cast<const MCSymbolELF *>(S)->getType() == ELF::STT_FUNC;
    if (R.Executed)
      readRun(R);
  }
  bool CodeAddress = ReadsPC, FunctionAddress = false;
  SMLoc CodeAddressLoc;
  for (const Use &U : Uses) {
    SmallVector<const MCSymbol *, 4> Syms;
    int64_t K = 0;
    if (!split(U.E, Syms, K, 0)) {
      refuseFile("an expression that is not understood", U.Loc);
      continue;
    }
    for (const MCSymbol *S : Syms) {
      // Fragments and offsets are known only for symbols of this file.
      if (!S->isInSection() || !isExec(&S->getSection()))
        continue;
      auto F = After.find(S);
      bool Code = F != After.end() && F->second.Code && F->second.Bytes == 0;
      uint64_t Run = F == After.end() ? 0 : F->second.Bytes;
      if (K != 0 && (Code || K < 0 || uint64_t(K) > Run))
        refuseFile("'" + S->getName() + "' plus or minus a number points into code", U.Loc);
      if (U.InInst && !U.Jump && Code) {
        const auto *E = static_cast<const MCSymbolELF *>(S);
        if (E->getType() == ELF::STT_FUNC)
          FunctionAddress = true;
        else
          CodeAddress = true;
        CodeAddressLoc = U.Loc;
      }
    }
  }
  if (!NextAfterCall.empty())
    CodeAddress = true; // call 1f; 1: pop: the address of code in a register
  if (HasIndirectJump && (CodeAddress || FunctionAddress))
    refuseFile("a jump to a computed address: the distances in the code may be counted by hand", IndirectJump);
  if (HasIndirectCall && CodeAddress)
    refuseFile("a call of a computed address: the distances in the code may be counted by hand", IndirectCall);
}
} // namespace swarog_asm

#include "Sequences.inc"
#include "Xmm.inc"
