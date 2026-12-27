// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Inline assembly (docs/assembly.md, "Inline assembly"). A block whose whole text is one
// instruction of the list below becomes an intrinsic that a rule lowers, or plain IR. Every
// other block stays, and what the target lacks in it goes into the report. Included by
// SWARogLower.cpp; runs before the intrinsics of the function are collected.
//
// LangRef: correctness must rest on the constraints and flags, not on the text. The text is
// read here all the same, so everything the constraints promise is kept: the inputs and the
// result pass through empty blocks with the same side effect, memory clobber and memory
// effects. When a width, an operand or a constraint is not exactly understood, the block stays.

struct AsmRule {
  const char *Id, *Mnemonic, *Feature, *Function, *Oracle;
};
static const AsmRule AsmRules[] = { // rules of layer asm: which feature an instruction needs
#include "SWARogAsmRules.inc"
};
struct AsmNeed {
  const char *Mnemonic;
  int Encoding, Width;
  const char *Features;
};
static const AsmNeed AsmNeeds[] = { // the same for instructions without a rule
#include "SWARogAsmNeeds.inc"
};

static cl::opt<int> OptDbgInlineMut(
    "swarog-debug-inline-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY (test/groups/inline-mutation.sh): 330 and later"), cl::init(0));

enum class Op { Count, Bits, Shift, Rorx, Dep, Crc, Movbe, Xmm1, Xmm2, XmmImm };
struct InlineOp {
  const char *Name;
  Op Kind;
  unsigned Widths; // operand sizes the instruction has, as a sum
  bool ConstantTime;
};
static const InlineOp InlineOps[] = {
    {"lzcnt", Op::Count, 16 | 32 | 64, true},
    {"tzcnt", Op::Count, 16 | 32 | 64, true},
    {"popcnt", Op::Count, 16 | 32 | 64, true},
    {"blsi", Op::Count, 32 | 64, true},
    {"blsr", Op::Count, 32 | 64, true},
    {"blsmsk", Op::Count, 32 | 64, true},
    {"andn", Op::Bits, 32 | 64, true},
    {"bextr", Op::Shift, 32 | 64, true},
    {"bzhi", Op::Shift, 32 | 64, true},
    {"sarx", Op::Shift, 32 | 64, true},
    {"shlx", Op::Shift, 32 | 64, true},
    {"shrx", Op::Shift, 32 | 64, true},
    {"rorx", Op::Rorx, 32 | 64, true},
    {"pdep", Op::Dep, 32 | 64, false},
    {"pext", Op::Dep, 32 | 64, false},
    {"crc32", Op::Crc, 8 | 16 | 32 | 64, false},
    {"movbe", Op::Movbe, 16 | 32 | 64, true},
    {"pabsb", Op::Xmm1, 128, true},
    {"pabsw", Op::Xmm1, 128, true},
    {"pabsd", Op::Xmm1, 128, true},
    {"phminposuw", Op::Xmm1, 128, true},
    {"pmovsxbw", Op::Xmm1, 128, true},
    {"pmovsxbd", Op::Xmm1, 128, true},
    {"pmovsxbq", Op::Xmm1, 128, true},
    {"pmovsxwd", Op::Xmm1, 128, true},
    {"pmovsxwq", Op::Xmm1, 128, true},
    {"pmovsxdq", Op::Xmm1, 128, true},
    {"pmovzxbw", Op::Xmm1, 128, true},
    {"pmovzxbd", Op::Xmm1, 128, true},
    {"pmovzxbq", Op::Xmm1, 128, true},
    {"pmovzxwd", Op::Xmm1, 128, true},
    {"pmovzxwq", Op::Xmm1, 128, true},
    {"pmovzxdq", Op::Xmm1, 128, true},
    {"pshufb", Op::Xmm2, 128, true},
    {"phaddw", Op::Xmm2, 128, true},
    {"phaddd", Op::Xmm2, 128, true},
    {"phaddsw", Op::Xmm2, 128, true},
    {"phsubw", Op::Xmm2, 128, true},
    {"phsubd", Op::Xmm2, 128, true},
    {"phsubsw", Op::Xmm2, 128, true},
    {"pmaddubsw", Op::Xmm2, 128, true},
    {"pmulhrsw", Op::Xmm2, 128, true},
    {"psignb", Op::Xmm2, 128, true},
    {"psignw", Op::Xmm2, 128, true},
    {"psignd", Op::Xmm2, 128, true},
    {"packusdw", Op::Xmm2, 128, true},
    {"pcmpeqq", Op::Xmm2, 128, true},
    {"pcmpgtq", Op::Xmm2, 128, true},
    {"pmaxsb", Op::Xmm2, 128, true},
    {"pmaxsd", Op::Xmm2, 128, true},
    {"pmaxuw", Op::Xmm2, 128, true},
    {"pmaxud", Op::Xmm2, 128, true},
    {"pminsb", Op::Xmm2, 128, true},
    {"pminsd", Op::Xmm2, 128, true},
    {"pminuw", Op::Xmm2, 128, true},
    {"pminud", Op::Xmm2, 128, true},
    {"pmuldq", Op::Xmm2, 128, true},
    {"pmulld", Op::Xmm2, 128, true},
    {"palignr", Op::XmmImm, 128, true},
    {"pblendw", Op::XmmImm, 128, true},
    {"mpsadbw", Op::XmmImm, 128, true},
};

static const InlineOp *inlineOp(StringRef Name) {
  for (const InlineOp &O : InlineOps)
    if (Name == O.Name)
      return &O;
  return nullptr;
}

/// The mnemonic without AT&T's size letter, when the text has one: "shlxl" is shlx.
static std::pair<StringRef, unsigned> plainName(StringRef M, function_ref<bool(StringRef)> Known) {
  if (Known(M) || M.size() < 3)
    return {M, 0};
  unsigned W = StringSwitch<unsigned>(M.take_back()).Case("b", 8).Case("w", 16).Case("l", 32).Case("q", 64).Default(0);
  if (W && Known(M.drop_back()))
    return {M.drop_back(), W};
  return {M, 0};
}

/// One statement of a block.
struct Statement {
  std::string Name;   // "vpaddd", "rep bsf"; empty when it could not be read
  std::string Unread; // why not
  unsigned Width = 0; // of its widest vector operand; 0: none known
  bool Evex = false;  // something only an EVEX instruction has
  bool Memory = false;
};

/// Why this instruction does not run on the target; "" when it does, or when nothing is known of its
/// name (the scan of the finished binary looks at the encoding). Name loses its size letter.
static std::string lacks(const TargetInfo &T, Statement &S) {
  auto InRules = [](StringRef N) { return llvm::any_of(AsmRules, [&](const AsmRule &R) { return N == R.Mnemonic; }); };
  auto InNeeds = [](StringRef N) { return llvm::any_of(AsmNeeds, [&](const AsmNeed &R) { return N == R.Mnemonic; }); };
  S.Name = plainName(S.Name, [&](StringRef X) { return InRules(X) || InNeeds(X); }).first.str();
  const StringRef N = S.Name;
  if (N == "pextrw" && !S.Memory) // SSE2
    return "";
  for (const AsmRule &R : AsmRules)
    if (N == R.Mnemonic && !S.Evex)
      return featuresOK(T, R.Feature) ? "" : std::string("it needs ") + R.Feature;
  // The same name in several encodings and widths. The assembler takes an EVEX one only when it must.
  const bool Older = llvm::any_of(AsmNeeds, [&](const AsmNeed &R) { return N == R.Mnemonic && R.Encoding < 2; });
  // These two need AVX from memory and AVX2 from a register: not told apart here.
  const unsigned Width = N == "vbroadcastss" || N == "vbroadcastsd" ? 0 : S.Width;
  std::string Missing;
  bool Runs = false;
  for (const AsmNeed &R : AsmNeeds) {
    if (N != R.Mnemonic || (R.Encoding == 2) != (S.Evex || !Older) || (R.Width && Width && unsigned(R.Width) != Width))
      continue;
    if (featuresOK(T, R.Features) && OptDbgInlineMut != 340)
      Runs = true;
    else if (OptDbgInlineMut == 340 && featuresOK(T, R.Features))
      return "";
    else if (Missing.empty())
      Missing = R.Features;
  }
  if (Missing.empty())
    return "";
  return (Runs ? "some of its forms need " : "it needs ") + Missing;
}

struct InlineSite {
  std::string Function, File, Text, Instruction, Reason; // Reason empty: replaced
  unsigned Line = 0;                                     // 0: not known (no debug information)
  bool ConstantTime = true;
};
struct InlineReport {
  uint64_t Kept = 0; // blocks with nothing the target lacks
  std::vector<InlineSite> Sites;
};

/// The text as the assembler gets it: LLVM's own marks and the alternatives of the two syntaxes
/// ("tzcnt{l %1, %0| %0, %1}" in C is "tzcnt$(l $1, $0$| $0, $1$)") are resolved as its AsmPrinter does.
static std::string resolved(StringRef Text, bool Intel) {
  std::string Out;
  int Variant = -1;
  for (size_t I = 0; I < Text.size(); ++I) {
    StringRef R = Text.drop_front(I);
    std::string Add(1, Text[I]);
    if (R.starts_with("$$"))
      Add = "$$", ++I;
    else if (R.starts_with("$(")) { Variant = 0, ++I; continue; }
    else if (R.starts_with("$|") && Variant >= 0) { ++Variant, ++I; continue; }
    else if (R.starts_with("$)")) { Variant = -1, ++I; continue; }
    else
      for (auto [Mark, Is] : {std::pair<StringRef, const char *>{"${:uid}", "0"}, {"${:private}", ".L"}, {"${:comment}", "#"}})
        if (R.starts_with(Mark))
          Add = Is, I += Mark.size() - 1;
    if (Variant < 0 || Variant == int(Intel))
      Out += Add;
  }
  return Out;
}

/// Text without comments, their place left as one blank.
static std::string withoutComments(StringRef T) {
  std::string Out;
  bool Quoted = false;
  for (size_t I = 0; I < T.size(); ++I) {
    StringRef R = T.drop_front(I);
    if (T[I] == '"' && (I == 0 || T[I - 1] != '\\'))
      Quoted = !Quoted;
    if (!Quoted && R.starts_with("/*")) {
      size_t E = R.find("*/", 2);
      Out += ' ';
      if (E == StringRef::npos)
        break;
      I += E + 1;
    } else if (!Quoted && (T[I] == '#' || R.starts_with("//"))) {
      size_t E = R.find('\n');
      if (E == StringRef::npos)
        break;
      I += E - 1;
    } else
      Out += T[I];
  }
  return Out;
}

/// The statements of a block (already resolved). Bits: the vector size of each operand, 0 for others.
static std::vector<Statement> statements(StringRef Text, ArrayRef<unsigned> Bits) {
  std::vector<Statement> Out;
  bool Rep = false, Evex = false;
  SmallVector<bool, 4> Code{true}; // do we stand in code? one entry for each .pushsection
  const std::string Clean = withoutComments(Text);
  SmallVector<StringRef, 8> Parts;
  SplitString(Clean, Parts, "\n;");
  auto word = [](StringRef P) { return P.take_until([](char C) { return C == ' ' || C == '\t'; }).lower(); };
  auto plain = [](StringRef M) {
    return !M.empty() && llvm::all_of(M, [](char C) { return isAlnum(C) || C == '_' || C == '.'; });
  };
  for (StringRef P : Parts) {
    P = P.trim();
    for (size_t C; (C = P.find(':')) != StringRef::npos && P.take_front(C).find_first_of(" \t\"$%({[") == StringRef::npos;)
      P = P.drop_front(C + 1).trim();
    while (!P.empty()) {
      const std::string M = word(P);
      const StringRef Rest = P.drop_front(M.size()).trim();
      static const char *Prefixes[] = {"lock", "rep", "repe", "repz", "repne", "repnz", "data16", "notrack", "bnd", "addr32"};
      if (llvm::any_of(Prefixes, [&](const char *X) { return M == X; })) {
        Rep = M == "rep" || M == "repe" || M == "repz";
        P = Rest;
        continue;
      }
      if (M.size() > 2 && M[0] == '{' && M.back() == '}' && plain(StringRef(M).drop_front().drop_back())) { // {evex}
        Evex |= M == "{evex}";
        P = Rest;
        continue;
      }
      Statement S;
      static const char *Data[] = {".byte", ".2byte", ".4byte", ".8byte", ".short", ".hword", ".value", ".word", ".int",
                                   ".long", ".quad", ".octa", ".insn", ".ascii", ".asciz", ".string", ".fill", ".uleb128"};
      if (!plain(M))
        S.Unread = "not read: " + M;
      else if (M == ".pushsection" || M == ".section") {
        const bool X = Rest.starts_with(".text") || Rest.contains("\"ax");
        if (M == ".pushsection")
          Code.push_back(X);
        else
          Code.back() = X;
      } else if (M == ".popsection" || M == ".previous" || M == ".text" || M == ".data" || M == ".bss") {
        if (M == ".popsection" && Code.size() > 1)
          Code.pop_back();
        else
          Code.back() = M != ".data" && M != ".bss";
      } else if (M == ".include" || M == ".incbin" || M == ".macro")
        S.Unread = "not read: " + M;
      else if (llvm::any_of(Data, [&](const char *X) { return M == X; })) {
        if (Code.back() && OptDbgInlineMut != 341)
          S.Unread = "not read: raw bytes in the code (" + M + ")";
      } else if (M[0] != '.')
        S.Name = Rep && (StringRef(M).starts_with("bsf") || StringRef(M).starts_with("bsr")) ? "rep " + M.substr(0, 3) : M;
      // its operands
      const std::string Low = Rest.lower();
      const StringRef L = Low;
      auto wide = [&](unsigned W) { S.Width = std::max(S.Width, W); };
      for (auto [Reg, W] : {std::pair<StringRef, unsigned>{"xmm", 128}, {"ymm", 256}, {"zmm", 512}})
        for (size_t I = L.find(Reg); I != StringRef::npos; I = L.find(Reg, I + 3)) {
          unsigned N;
          StringRef D = L.drop_front(I + 3);
          if (!D.consumeInteger(10, N))
            wide(W), S.Evex |= N > 15;
        }
      for (size_t I = L.find('$'); I != StringRef::npos; I = L.find('$', I + 1)) {
        if (L.drop_front(I).starts_with("$$")) {
          ++I;
          continue;
        }
        StringRef D = L.drop_front(I + 1);
        const bool Brace = D.consume_front("{");
        unsigned N;
        if (D.consumeInteger(10, N))
          continue;
        const char Mod = Brace && D.consume_front(":") && !D.empty() ? D[0] : 0;
        wide(Mod == 'x' ? 128 : Mod == 't' ? 256 : Mod == 'g' ? 512 : N < Bits.size() ? Bits[N] : 0);
      }
      S.Memory = L.find_first_of("([") != StringRef::npos;
      // a mask, a broadcast, a rounding mode: "{%k1}", "{z}", "{1to8}", "{rn-sae}"; not "${0:k}"
      for (size_t I = L.find('{'); I != StringRef::npos; I = L.find('{', I + 1))
        S.Evex |= I == 0 || L[I - 1] != '$';
      S.Evex |= Evex || S.Width == 512;
      if (!S.Name.empty() || !S.Unread.empty())
        Out.push_back(std::move(S));
      Rep = Evex = false;
      break;
    }
  }
  return Out;
}

/// The vector size of each operand of a block, in the order of its numbers.
static SmallVector<unsigned, 8> vectorBits(const CallBase &CB) {
  SmallVector<unsigned, 8> Out;
  auto bits = [](const Type *T) { return T && T->isVectorTy() ? unsigned(T->getPrimitiveSizeInBits().getKnownMinValue()) : 0; };
  unsigned Arg = 0, Ret = 0;
  auto *St = dyn_cast<StructType>(CB.getType());
  for (const InlineAsm::ConstraintInfo &C : cast<InlineAsm>(CB.getCalledOperand())->ParseConstraints()) {
    if (C.Type == InlineAsm::isClobber)
      continue;
    if (C.Type == InlineAsm::isOutput && !C.isIndirect)
      Out.push_back(bits(St ? Ret < St->getNumElements() ? St->getElementType(Ret) : nullptr : CB.getType())), ++Ret;
    else if (Arg < CB.arg_size())
      Out.push_back(bits(C.isIndirect ? CB.getParamElementType(Arg) : CB.getArgOperand(Arg)->getType())), ++Arg;
  }
  return Out;
}

/// Text for the report: printable, and never cut inside a character.
static std::string shown(StringRef S) {
  std::string O;
  for (char C : S.take_front(200))
    O += C == '\n' || C == '\t' || ((unsigned char)C >= 0x20 && (unsigned char)C < 0x7f) ? C : '?';
  return O;
}

/// One operand as the text names it.
struct TextOperand {
  enum { Ref, Mem, Imm } Kind = Ref;
  unsigned N = 0;    // number of the constraint
  char Mod = 0;      // the letter of ${N:x}
  int64_t Value = 0; // Imm
  unsigned Size = 0; // Mem, Intel: "dword ptr"
};

static bool parseRef(StringRef S, TextOperand &O) {
  if (!S.consume_front("$"))
    return false;
  if (S.consume_front("{")) {
    if (!S.consume_back("}") || S.consumeInteger(10, O.N))
      return false;
    if (S.empty())
      return true;
    if (S.size() != 2 || S[0] != ':')
      return false;
    O.Mod = S[1];
    return true;
  }
  return !S.getAsInteger(10, O.N);
}

/// The operands of a one-instruction block, destination first. False with a reason otherwise.
static bool parseText(StringRef Text, bool Intel, std::string &M, SmallVectorImpl<TextOperand> &Ops, std::string &Why) {
  StringRef S = Text.trim();
  while (S.consume_back(";"))
    S = S.rtrim();
  if (S.find_first_of("\n;") != StringRef::npos) {
    Why = "the block has more than one instruction";
    return false;
  }
  if (S.find_first_of("#\"\\") != StringRef::npos || S.contains("/*") || S.contains("//")) {
    Why = "its text has more than an instruction and operands";
    return false;
  }
  size_t E = S.find_first_of(" \t");
  M = S.take_front(E).lower();
  S = E == StringRef::npos ? "" : S.drop_front(E).trim();
  SmallVector<StringRef, 4> Parts;
  if (!S.empty())
    S.split(Parts, ',');
  for (StringRef P : Parts) {
    P = P.trim();
    TextOperand O;
    StringRef In = P;
    if (Intel) {
      std::string L = In.lower();
      for (auto [Word, Bits] : {std::pair<StringRef, unsigned>{"byte", 8}, {"word", 16}, {"dword", 32}, {"qword", 64}})
        if (StringRef(L).starts_with((Word + " ptr").str())) {
          O.Size = Bits;
          In = In.drop_front(Word.size() + 4).trim();
          break;
        }
    }
    if (In.consume_front(Intel ? "[" : "(")) {
      O.Kind = TextOperand::Mem;
      if (!In.consume_back(Intel ? "]" : ")") || !parseRef(In.trim(), O)) {
        Why = "it computes an address in its text";
        return false;
      }
    } else if (O.Size) {
      Why = "its operand " + P.str() + " is not read here";
      return false;
    } else if (!parseRef(In, O)) {
      if (!Intel && !In.consume_front("$$")) {
        Why = "it names a register or an address itself: " + P.str();
        return false;
      }
      O.Kind = TextOperand::Imm;
      if (In.getAsInteger(0, O.Value)) {
        Why = "it names a register or an address itself: " + P.str();
        return false;
      }
    }
    Ops.push_back(O);
  }
  if (!Intel)
    std::reverse(Ops.begin(), Ops.end());
  return true;
}

class InlineBlock {
public:
  InlineBlock(CallBase &CB, const TargetInfo &T) : CB(CB), IA(*cast<InlineAsm>(CB.getCalledOperand())), T(T), M(*CB.getModule()) {}

  /// Replaces the block. False with a reason: nothing was changed.
  bool replace(const InlineOp &O, unsigned Suffix, ArrayRef<TextOperand> Ops, std::string &Why) {
    Is64 = Triple(M.getTargetTriple()).isArch64Bit();
    this->Why = &Why;
    if (!isa<CallInst>(CB) || cast<CallInst>(CB).isMustTailCall() || CB.hasOperandBundles() || IA.canThrow())
      return no("the block may leave through a jump or an exception");
    if (M.getDataLayout().getPointerSizeInBits(0) != (Is64 ? 64u : 32u))
      return no("pointers are shorter than registers (x32)");
    for (const Use &A : CB.args()) // the text has no segment, a load through such a pointer would
      if (A->getType()->isPointerTy() && A->getType()->getPointerAddressSpace() != 0)
        return no("a pointer into another segment");
    if (CB.getFunction()->hasFnAttribute(Attribute::Naked))
      return no("the function is naked");
    if (!constraints())
      return false;
    switch (O.Kind) {
    case Op::Xmm1: return xmm(O, Ops, 2, false);
    case Op::Xmm2: return xmm(O, Ops, 2, true);
    case Op::XmmImm: return xmm(O, Ops, 3, true);
    case Op::Crc: return crc(Suffix, Ops);
    case Op::Movbe: return movbe(O, Suffix, Ops);
    default: return general(O, Suffix, Ops);
    }
  }

private:
  struct Con {
    bool Out = false, Indirect = false, Reg = false, Xmm = false, MemCode = false, Imm = false, Other = false;
    int Arg = -1;    // argument of the call
    int TiedTo = -1; // input: the output it shares a register with
    int Tied = -1;   // output: that input
    Type *Ty = nullptr;
  };
  /// A value an instruction reads: an argument of the call, or the memory it points to.
  struct Read {
    unsigned Arg;
    bool Load;
    unsigned Bits;
  };

  CallBase &CB;
  const InlineAsm &IA;
  const TargetInfo &T;
  Module &M;
  std::string *Why = nullptr;
  bool Is64 = false, ClobbersMemory = false;
  std::vector<Con> Cons;
  int Result = -1; // the one output

  bool no(const Twine &W) {
    *Why = W.str();
    return false;
  }

  bool constraints() {
    auto Gpr = [](StringRef R) {
      if (R.size() > 1 && R[0] == 'r' && isDigit(R[1])) {
        unsigned N;
        R = R.drop_front();
        return !R.consumeInteger(10, N) && N >= 8 && N < 16 && (R.empty() || R == "d" || R == "w" || R == "b");
      }
      if (R.size() == 3 && (R[0] == 'e' || R[0] == 'r'))
        R = R.drop_front();
      static const char *Names[] = {"ax", "bx", "cx", "dx", "si", "di", "bp", "al", "bl", "cl", "dl"};
      return llvm::any_of(Names, [&](const char *N) { return R == N; });
    };
    unsigned Arg = 0, Outs = 0;
    for (const InlineAsm::ConstraintInfo &C : IA.ParseConstraints()) {
      if (C.Type == InlineAsm::isClobber) {
        ClobbersMemory |= llvm::is_contained(C.Codes, "{memory}");
        continue;
      }
      if (C.Type != InlineAsm::isInput && C.Type != InlineAsm::isOutput)
        return no("the block may leave through a jump");
      if (C.isMultipleAlternative)
        return no("its constraints have alternatives");
      Con K;
      K.Out = C.Type == InlineAsm::isOutput;
      K.Indirect = C.isIndirect;
      for (StringRef Code : C.Codes) {
        StringRef R = Code;
        unsigned N;
        if (!K.Out && !Code.getAsInteger(10, N))
          K.TiedTo = N;
        else if (Code == "r" || Code == "q" || Code == "Q" || Code == "R" || Code == "l")
          K.Reg = true;
        else if (Code == "x" || Code == "v")
          K.Xmm = true;
        else if (Code == "m" || Code == "o")
          K.MemCode = true;
        else if (Code.size() == 1 && StringRef("inIJKLMNOeZ").contains(Code))
          K.Imm = true;
        else if (R.consume_front("{") && R.consume_back("}") && (Gpr(R) || R.starts_with("xmm")))
          (Gpr(R) ? K.Reg : K.Xmm) = true;
        else
          K.Other = true;
      }
      if (K.Other)
        return no(K.Out && C.Codes.size() == 1 && StringRef(C.Codes[0]).starts_with("{@cc") ? "it returns a processor flag"
                                                                                            : "a constraint is not known here");
      if (K.Out)
        Outs++;
      if (K.Out && !K.Indirect) {
        K.Ty = CB.getType();
        if (K.Ty->isStructTy())
          return no("the block has more than one result");
      } else {
        K.Arg = Arg;
        K.Ty = K.Indirect ? CB.getParamElementType(Arg) : CB.getArgOperand(Arg)->getType();
        ++Arg;
        if (!K.Ty)
          return no("the type of an operand is not known");
      }
      if (K.Out)
        Result = Cons.size();
      Cons.push_back(K);
    }
    if (Outs != 1)
      return no(Outs ? "the block has more than one result" : "the block has no result");
    for (unsigned I = 0; I < Cons.size(); ++I)
      if (Cons[I].TiedTo >= 0) {
        if (Cons[I].TiedTo != Result || Cons[I].Indirect || Cons[Result].Indirect)
          return no("an operand is tied to memory");
        Cons[Result].Tied = I;
        Cons[I].Reg = Cons[Result].Reg;
        Cons[I].Xmm = Cons[Result].Xmm;
      }
    return true;
  }

  /// Every operand must be used by the instruction: an unused one means something the text does not say.
  bool allUsed(ArrayRef<TextOperand> Ops) {
    for (unsigned I = 0; I < Cons.size(); ++I) {
      bool Used = Cons[I].TiedTo >= 0;
      for (const TextOperand &O : Ops)
        Used |= O.Kind != TextOperand::Imm && O.N == I;
      if (!Used)
        return no("operand " + Twine(I) + " does not appear in the text");
    }
    return true;
  }

  unsigned bitsOf(Type *Ty) const {
    if (Ty->isPointerTy())
      return Is64 ? 64 : 32;
    auto *I = dyn_cast<IntegerType>(Ty);
    unsigned W = I ? I->getBitWidth() : 0;
    return W == 8 || W == 16 || W == 32 || (W == 64 && Is64) ? W : 0;
  }

  /// The size of the register the text prints for a general operand; 0: refused.
  unsigned printed(const TextOperand &O) {
    unsigned Ty = bitsOf(Cons[O.N].Ty);
    switch (O.Mod) {
    case 0: return Ty;
    case 'b': return 8;
    case 'w': return 16;
    case 'k': return 32;
    case 'q': return Is64 ? 64 : 32;
    default: return 0;
    }
  }

  bool valid(const TextOperand &O) {
    if (O.Kind != TextOperand::Imm && O.N >= Cons.size())
      return no("the text names an operand that does not exist");
    return true;
  }

  /// The register the instruction writes: Bits of it, and a 32-bit write clears the upper half.
  bool destination(const TextOperand &O, unsigned Bits) {
    if (!valid(O))
      return false;
    if (O.Kind != TextOperand::Ref || int(O.N) != Result || Cons[O.N].Indirect || !Cons[O.N].Reg || Cons[O.N].Xmm)
      return no("the instruction does not write the result of the block");
    if (Cons[O.N].MemCode || Cons[O.N].Imm)
      return no("the result may be in memory");
    unsigned Ty = Cons[O.N].Ty->isIntegerTy() ? bitsOf(Cons[O.N].Ty) : 0;
    if (!Ty)
      return no("the type of the result is not an integer register");
    if (Ty > Bits && !(Bits == 32 && Ty == 64) && OptDbgInlineMut != 330)
      return no("the instruction leaves a part of the result unwritten");
    return true;
  }

  /// A general operand the instruction reads Bits of.
  bool source(const TextOperand &O, unsigned Bits, Read &R, bool MayBeMemory) {
    if (!valid(O))
      return false;
    if (O.Kind == TextOperand::Imm)
      return no("an immediate where the instruction has none");
    unsigned N = O.N;
    if (O.Kind == TextOperand::Mem) { // (%0): a register that holds the address
      const Con &C = Cons[N];
      if (!MayBeMemory || C.Out || C.Indirect || !C.Reg || C.MemCode || C.Imm || C.Xmm)
        return no("an address in the text that is not read here");
      if (bitsOf(C.Ty) != (Is64 ? 64u : 32u) || printed(O) != (Is64 ? 64u : 32u))
        return no("an address of another size than a pointer");
      if (O.Size && O.Size != Bits)
        return no("the size of the memory operand is another one than the instruction's");
      R = {unsigned(C.Arg), true, Bits};
      return true;
    }
    if (Cons[N].Out) { // reads its own result register: what was put there is the tied input
      if (Cons[N].Tied < 0)
        return no("the instruction reads a register that nothing was put into");
      N = Cons[N].Tied;
    }
    const Con &C = Cons[N];
    if (C.Xmm)
      return no("a general register was expected");
    if (C.Indirect) {
      if (!MayBeMemory || !C.MemCode || C.Reg || C.Imm)
        return no("a memory operand that is not read here");
      if (O.Mod || !C.Ty->isSized() || M.getDataLayout().getTypeStoreSizeInBits(C.Ty) != Bits)
        return no("the memory operand has another size than the instruction");
      R = {unsigned(C.Arg), true, Bits};
      return true;
    }
    if (!C.Reg && !(C.MemCode && MayBeMemory))
      return no("an operand that is not a register");
    unsigned Ty = bitsOf(C.Ty);
    if (!Ty)
      return no("the type of an operand is not an integer register");
    // Rust prints {0} of a u32 as the 64-bit register: its upper half is not defined.
    if (printed(O) != Bits)
      return no("the text names a register of " + Twine(printed(O)) + " bits, the instruction reads " + Twine(Bits));
    if (Ty < Bits && OptDbgInlineMut != 331)
      return no("the instruction reads more bits than the operand has");
    if (C.MemCode && Ty != Bits)
      return no("the operand may be in memory and has another size than the instruction");
    R = {unsigned(C.Arg), false, Bits};
    return true;
  }

  bool immediate(const TextOperand &O, uint64_t &V) {
    if (!valid(O))
      return false;
    if (O.Kind == TextOperand::Imm)
      V = O.Value;
    else {
      const Con &C = Cons[O.N];
      auto *I = C.Arg >= 0 && O.Kind == TextOperand::Ref ? dyn_cast<ConstantInt>(CB.getArgOperand(C.Arg)) : nullptr;
      if (!I || I->getBitWidth() > 64 || !C.Imm || C.Reg || C.MemCode || C.Indirect || O.Mod)
        return no("the immediate operand is not a known constant");
      V = I->getSExtValue();
    }
    if (int64_t(V) < -128 || int64_t(V) > 255)
      return no("the immediate operand does not fit into a byte");
    V &= 255;
    return true;
  }

  // ---- from here on the block is replaced ----

  /// An empty block with the original's side effect, memory clobber and memory effects: what goes
  /// through it is as unknown to the optimizer as it was, and stays in its place.
  SmallVector<Value *, 4> hide(IRBuilder<> &B, ArrayRef<Value *> In) {
    SmallVector<Type *, 4> Ty;
    std::string C;
    for (Value *V : In) {
      Ty.push_back(V->getType());
      C += V->getType()->isVectorTy() ? "=x," : V->getType()->isIntegerTy(8) ? "=q," : "=r,";
    }
    for (unsigned I = 0; I < In.size(); ++I)
      C += std::to_string(I) + ",";
    C += ClobbersMemory && OptDbgInlineMut != 332 ? "~{memory},~{dirflag},~{fpsr},~{flags}" : "~{dirflag},~{fpsr},~{flags}";
    Type *Ret = Ty.empty() ? B.getVoidTy() : Ty.size() == 1 ? Ty[0] : StructType::get(B.getContext(), Ty);
    CallInst *H = B.CreateCall(InlineAsm::get(FunctionType::get(Ret, Ty, false), "", C,
                                              IA.hasSideEffects() && OptDbgInlineMut != 333),
                               In);
    H->setMemoryEffects(CB.getMemoryEffects());
    H->setDoesNotThrow();
    if (Ty.size() < 2)
      return Ty.empty() ? SmallVector<Value *, 4>() : SmallVector<Value *, 4>{H};
    SmallVector<Value *, 4> Out;
    for (unsigned I = 0; I < Ty.size(); ++I)
      Out.push_back(B.CreateExtractValue(H, I));
    return Out;
  }

  /// The values read, each argument hidden once, cut to the bits the instruction reads.
  SmallVector<Value *, 4> read(IRBuilder<> &B, ArrayRef<Read> Rs) {
    SmallVector<unsigned, 4> Args;
    SmallVector<Value *, 4> In, Out;
    for (const Read &R : Rs)
      if (!llvm::is_contained(Args, R.Arg)) {
        Args.push_back(R.Arg);
        In.push_back(CB.getArgOperand(R.Arg));
      }
    SmallVector<Value *, 4> Hidden = hide(B, In);
    for (const Read &R : Rs) {
      Value *V = Hidden[llvm::find(Args, R.Arg) - Args.begin()];
      Type *Ty = B.getIntNTy(R.Bits);
      if (R.Load) {
        if (!V->getType()->isPointerTy())
          V = B.CreateIntToPtr(V, B.getPtrTy());
        V = B.CreateAlignedLoad(Ty, V, Align(1), IA.hasSideEffects());
      } else {
        if (V->getType()->isPointerTy())
          V = B.CreatePtrToInt(V, B.getIntNTy(Is64 ? 64 : 32));
        V = B.CreateZExtOrTrunc(V, Ty);
      }
      Out.push_back(V);
    }
    return Out;
  }

  bool finish(IRBuilder<> &B, Value *V) {
    if (!CB.getType()->isVoidTy()) {
      V = CB.getType()->isVectorTy() ? B.CreateBitCast(V, CB.getType()) : B.CreateZExtOrTrunc(V, CB.getType());
      CB.replaceAllUsesWith(hide(B, {V})[0]);
    } else if (ClobbersMemory)
      hide(B, {});
    CB.eraseFromParent();
    return true;
  }

  Value *x86(IRBuilder<> &B, StringRef Name, Type *Ret, ArrayRef<Value *> A) {
    SmallVector<Type *, 4> P;
    for (Value *V : A)
      P.push_back(V->getType());
    return B.CreateCall(M.getOrInsertFunction(("llvm." + Name).str(), FunctionType::get(Ret, P, false)), A);
  }

  /// The size of the instruction: AT&T's letter, else the registers the text names.
  bool size(const InlineOp &O, unsigned Suffix, const TextOperand &Register, unsigned &W) {
    if (!valid(Register))
      return false;
    if (Register.Kind != TextOperand::Ref)
      return no("the size of the instruction is not known");
    W = printed(Register);
    if (Suffix && Suffix != W)
      return no("the size in the name is another one than the register's");
    if (!(O.Widths & W) || !W)
      return no("the instruction has no form of this size");
    return true;
  }

  bool general(const InlineOp &O, unsigned Suffix, ArrayRef<TextOperand> Ops) {
    const bool Two = O.Kind == Op::Count;
    if (Ops.size() != (Two ? 2 : 3))
      return no("the instruction has another number of operands");
    unsigned W;
    if (!size(O, Suffix, Ops[0], W) || !destination(Ops[0], W))
      return false;
    const StringRef N = O.Name;
    SmallVector<Read, 3> Rs;
    uint64_t Imm = 0;
    Read R;
    // which operand may be memory: the last one, but the middle one where the last is the count
    bool MiddleMemory = O.Kind == Op::Shift || O.Kind == Op::Rorx;
    if (!source(Ops[1], W, R, Two || MiddleMemory))
      return false;
    Rs.push_back(R);
    if (O.Kind == Op::Rorx) {
      if (!immediate(Ops[2], Imm))
        return false;
    } else if (!Two) {
      if (!source(Ops[2], W, R, !MiddleMemory))
        return false;
      Rs.push_back(R);
    }
    if (!allUsed(Ops))
      return false;

    IRBuilder<> B(&CB);
    SmallVector<Value *, 4> V = read(B, Rs);
    Type *Ty = B.getIntNTy(W);
    Value *A = V[0], *C = V.size() > 1 ? V[1] : nullptr, *Res;
    Value *One = ConstantInt::get(Ty, 1);
    if (N == "lzcnt" || N == "tzcnt") {
      // The zero case by hand: without LZCNT and BMI1 LLVM would jump around the bit scan.
      Value *Zero = B.CreateZExt(B.CreateICmpEQ(A, ConstantInt::get(Ty, 0)), Ty);
      Value *Cnt = B.CreateBinaryIntrinsic(N == "lzcnt" ? Intrinsic::ctlz : Intrinsic::cttz, B.CreateOr(A, Zero), B.getTrue());
      // 0 counts like 1 with one more leading zero, and as 1 it has no trailing one
      Value *More = N == "lzcnt" ? Zero : B.CreateMul(Zero, ConstantInt::get(Ty, W));
      Res = OptDbgInlineMut == 334 ? Cnt : B.CreateAdd(Cnt, More);
    } else if (N == "popcnt")
      Res = B.CreateUnaryIntrinsic(Intrinsic::ctpop, A);
    else if (N == "blsi")
      Res = B.CreateAnd(A, B.CreateNeg(A));
    else if (N == "blsr")
      Res = B.CreateAnd(A, B.CreateSub(A, One));
    else if (N == "blsmsk")
      Res = B.CreateXor(A, B.CreateSub(A, One));
    else if (N == "andn")
      Res = OptDbgInlineMut == 335 ? B.CreateAnd(A, B.CreateNot(C)) : B.CreateAnd(B.CreateNot(A), C);
    else if (O.Kind == Op::Rorx) {
      Value *S = ConstantInt::get(Ty, Imm & (W - 1));
      Res = B.CreateIntrinsic(Intrinsic::fshr, {Ty}, {A, A, S});
    } else if (N == "shlx" || N == "shrx" || N == "sarx") {
      Value *S = OptDbgInlineMut == 336 ? C : B.CreateAnd(C, ConstantInt::get(Ty, W - 1));
      Res = N == "shlx" ? B.CreateShl(A, S) : N == "shrx" ? B.CreateLShr(A, S) : B.CreateAShr(A, S);
    } else if (N == "bextr" || N == "bzhi")
      Res = x86(B, ("x86.bmi." + N + "." + Twine(W)).str(), Ty, {A, C});
    else // pdep, pext
#if LLVM_VERSION_MAJOR >= 23
      Res = x86(B, (N + ".i" + Twine(W)).str(), Ty, {A, C});
#else
      Res = x86(B, ("x86.bmi." + N + "." + Twine(W)).str(), Ty, {A, C});
#endif
    return finish(B, Res);
  }

  /// crc32 dst, src: the checksum is in the lower half of the destination, the upper half is cleared.
  bool crc(unsigned Suffix, ArrayRef<TextOperand> Ops) {
    if (Ops.size() != 2)
      return no("the instruction has another number of operands");
    if (!valid(Ops[0]) || !valid(Ops[1]))
      return false;
    unsigned Dst = Ops[0].Kind == TextOperand::Ref ? printed(Ops[0]) : 0;
    bool Reg = Ops[1].Kind == TextOperand::Ref && Cons[Ops[1].N].Reg && !Cons[Ops[1].N].MemCode;
    unsigned W = Reg ? printed(Ops[1]) : Ops[1].Size ? Ops[1].Size : Suffix;
    if (!W || (Suffix && Suffix != W))
      return no("the size of the instruction is not known");
    if (Dst != (W == 64 ? 64u : 32u))
      return no("the instruction has no form of this size");
    if (!destination(Ops[0], Dst))
      return false;
    int Tied = Cons[Result].Tied;
    if (Tied < 0 || bitsOf(Cons[Tied].Ty) < 32)
      return no("the instruction reads a register that nothing was put into");
    Read Old{unsigned(Cons[Tied].Arg), false, 32}, R;
    if (!source(Ops[1], W, R, true) || !allUsed(Ops))
      return false;
    IRBuilder<> B(&CB);
    SmallVector<Value *, 4> V = read(B, {Old, R});
    Value *Res;
    if (W == 64)
      Res = x86(B, "x86.sse42.crc32.64.64", B.getInt64Ty(), {B.CreateZExt(V[0], B.getInt64Ty()), V[1]});
    else
      Res = x86(B, ("x86.sse42.crc32.32." + Twine(W)).str(), B.getInt32Ty(), {V[0], V[1]});
    return finish(B, Res);
  }

  bool movbe(const InlineOp &O, unsigned Suffix, ArrayRef<TextOperand> Ops) {
    if (Ops.size() != 2)
      return no("the instruction has another number of operands");
    if (!valid(Ops[0]) || !valid(Ops[1]))
      return false;
    auto Swap = [](IRBuilder<> &B, Value *V) -> Value * {
      return OptDbgInlineMut == 337 && V->getType()->isIntegerTy(16) ? V : B.CreateUnaryIntrinsic(Intrinsic::bswap, V);
    };
    unsigned W;
    Read R;
    if (!Cons[Result].Indirect) { // load
      if (!size(O, Suffix, Ops[0], W) || !destination(Ops[0], W) || !source(Ops[1], W, R, true) || !allUsed(Ops))
        return false;
      if (!R.Load)
        return no("the instruction needs a memory operand");
      IRBuilder<> B(&CB);
      return finish(B, Swap(B, read(B, {R})[0]));
    }
    const Con &To = Cons[Result];
    if (Ops[0].Kind != TextOperand::Ref || int(Ops[0].N) != Result || Ops[0].Mod || !To.MemCode || To.Reg)
      return no("the instruction does not write the result of the block");
    if (!size(O, Suffix, Ops[1], W) || !source(Ops[1], W, R, false) || !allUsed(Ops))
      return false;
    if (!To.Ty->isSized() || M.getDataLayout().getTypeStoreSizeInBits(To.Ty) != W)
      return no("the memory operand has another size than the instruction");
    IRBuilder<> B(&CB);
    // the address is hidden together with the value
    SmallVector<Value *, 4> V = hide(B, {CB.getArgOperand(R.Arg), CB.getArgOperand(To.Arg)});
    Value *X = V[0]->getType()->isPointerTy() ? B.CreatePtrToInt(V[0], B.getIntNTy(Is64 ? 64 : 32)) : V[0];
    B.CreateAlignedStore(Swap(B, B.CreateZExtOrTrunc(X, B.getIntNTy(W))), V[1], Align(1), IA.hasSideEffects());
    return finish(B, nullptr);
  }

  bool xmmOperand(const TextOperand &O) {
    if (!valid(O))
      return false;
    if (O.Kind != TextOperand::Ref || Cons[O.N].Indirect || !Cons[O.N].Xmm || Cons[O.N].Reg || Cons[O.N].Imm)
      return no("an xmm operand that is not a register");
    if (O.Mod && O.Mod != 'x')
      return no("the text names a register of another size");
    auto *VT = dyn_cast<FixedVectorType>(Cons[O.N].Ty);
    if (!VT || VT->getPrimitiveSizeInBits().getFixedValue() != 128 || VT->getElementType()->isPointerTy() ||
        VT->getElementType()->isBFloatTy() || VT->getScalarSizeInBits() < 8)
      return no("the type of an operand is not a vector of 128 bits");
    return true;
  }

  bool xmm(const InlineOp &O, ArrayRef<TextOperand> Ops, unsigned Count, bool ReadsDst) {
    if (!T.has("sse2"))
      return no("the target has no SSE2");
    if (Ops.size() != Count)
      return no("the instruction has another number of operands");
    if (!xmmOperand(Ops[0]) || !xmmOperand(Ops[1]))
      return false;
    if (int(Ops[0].N) != Result)
      return no("the instruction does not write the result of the block");
    int Src = Ops[1].N;
    if (Src == Result)
      Src = Cons[Result].Tied;
    if (Src < 0 || (ReadsDst && Cons[Result].Tied < 0))
      return no("the instruction reads a register that nothing was put into");
    uint64_t Imm = 0;
    if (Count == 3 && !immediate(Ops[2], Imm))
      return false;
    if (!allUsed(Ops))
      return false;
    IRBuilder<> B(&CB);
    SmallVector<Value *, 2> In{CB.getArgOperand(Cons[Src].Arg)};
    if (ReadsDst && Cons[Result].Tied != Src)
      In.push_back(CB.getArgOperand(Cons[Cons[Result].Tied].Arg));
    SmallVector<Value *, 4> V = hide(B, In);
    return finish(B, compute(B, O.Name, V.back(), V[0], Imm));
  }

  /// A is the old destination, S the source (the only operand where the destination is not read).
  Value *compute(IRBuilder<> &B, StringRef N, Value *A, Value *S, uint64_t Imm) {
    auto V = [&](unsigned Bits) { return vty(B.getIntNTy(Bits), 128 / Bits); };
    auto As = [&](Value *X, unsigned Bits) { return B.CreateBitCast(X, V(Bits)); };
    auto Call = [&](const char *Name, unsigned From, unsigned To) { return x86(B, Name, V(To), {As(A, From), As(S, From)}); };
    auto Pick = [&](CmpInst::Predicate P, unsigned Bits) {
      Value *X = As(A, Bits), *Y = As(S, Bits);
      return B.CreateSelect(B.CreateICmp(P, X, Y), X, Y);
    };
    unsigned Last = N.back() == 'b' ? 8 : N.back() == 'w' ? 16 : N.back() == 'd' ? 32 : 64;
    if (N.starts_with("pabs")) {
      Value *X = As(S, Last);
      return B.CreateSelect(B.CreateICmpSLT(X, Constant::getNullValue(X->getType())), B.CreateNeg(X), X);
    }
    if (N.starts_with("pmovsx") || N.starts_with("pmovzx")) {
      unsigned From = N[6] == 'b' ? 8 : N[6] == 'w' ? 16 : 32;
      SmallVector<int, 8> Mask;
      for (unsigned I = 0; I < 128 / Last; ++I)
        Mask.push_back(I);
      Value *X = As(S, From);
      X = shuf(B, X, X, Mask);
      return (N[4] == 's') != (OptDbgInlineMut == 338) ? B.CreateSExt(X, V(Last)) : B.CreateZExt(X, V(Last));
    }
    if (N == "phminposuw") return x86(B, "x86.sse41.phminposuw", V(16), {As(S, 16)});
    if (N == "pshufb") return Call("x86.ssse3.pshuf.b.128", 8, 8);
    if (N == "phaddw") return Call("x86.ssse3.phadd.w.128", 16, 16);
    if (N == "phaddd") return Call("x86.ssse3.phadd.d.128", 32, 32);
    if (N == "phaddsw") return Call("x86.ssse3.phadd.sw.128", 16, 16);
    if (N == "phsubw") return Call("x86.ssse3.phsub.w.128", 16, 16);
    if (N == "phsubd") return Call("x86.ssse3.phsub.d.128", 32, 32);
    if (N == "phsubsw") return Call("x86.ssse3.phsub.sw.128", 16, 16);
    if (N == "pmaddubsw") return Call("x86.ssse3.pmadd.ub.sw.128", 8, 16);
    if (N == "pmulhrsw") return Call("x86.ssse3.pmul.hr.sw.128", 16, 16);
    if (N == "psignb") return Call("x86.ssse3.psign.b.128", 8, 8);
    if (N == "psignw") return Call("x86.ssse3.psign.w.128", 16, 16);
    if (N == "psignd") return Call("x86.ssse3.psign.d.128", 32, 32);
    if (N == "packusdw") return Call("x86.sse41.packusdw", 32, 16);
    if (N == "pcmpeqq") return B.CreateSExt(B.CreateICmpEQ(As(A, 64), As(S, 64)), V(64));
    if (N == "pcmpgtq") return B.CreateSExt(B.CreateICmpSGT(As(A, 64), As(S, 64)), V(64));
    if (N.starts_with("pmaxs")) return Pick(CmpInst::ICMP_SGT, Last);
    if (N.starts_with("pmaxu")) return Pick(OptDbgInlineMut == 339 ? CmpInst::ICMP_SGT : CmpInst::ICMP_UGT, Last);
    if (N.starts_with("pmins")) return Pick(CmpInst::ICMP_SLT, Last);
    if (N.starts_with("pminu")) return Pick(CmpInst::ICMP_ULT, Last);
    if (N == "pmulld") return B.CreateMul(As(A, 32), As(S, 32));
    if (N == "pmuldq") {
      Constant *Half = ConstantInt::get(V(64), 32);
      auto Low = [&](Value *X) { return B.CreateAShr(B.CreateShl(As(X, 64), Half), Half); };
      return B.CreateMul(Low(A), Low(S));
    }
    if (N == "palignr") { // bytes Imm.. of destination:source, zeros after them
      SmallVector<int, 16> Mask;
      if (Imm >= 32)
        return Constant::getNullValue(V(8));
      Value *Lo = As(S, 8), *Hi = As(A, 8);
      if (Imm >= 16)
        Lo = Hi, Hi = Constant::getNullValue(V(8)), Imm -= 16;
      for (unsigned I = 0; I < 16; ++I)
        Mask.push_back(Imm + I);
      return shuf(B, Lo, Hi, Mask);
    }
    if (N == "pblendw") {
      SmallVector<int, 8> Mask;
      for (unsigned I = 0; I < 8; ++I)
        Mask.push_back(Imm >> I & 1 ? 8 + I : I);
      return shuf(B, As(A, 16), As(S, 16), Mask);
    }
    // mpsadbw
    return x86(B, "x86.sse41.mpsadbw", V(16), {As(A, 8), As(S, 8), B.getInt8(Imm)});
  }
};

/// All blocks of one function. True: something was replaced.
static bool inlineAssembly(Function &F, const TargetInfo &T, bool LowerAllNow, InlineReport &Rep, bool ReportOn) {
  SmallVector<CallBase *, 8> Blocks;
  for (Instruction &I : instructions(F))
    if (auto *CB = dyn_cast<CallBase>(&I); CB && isa<InlineAsm>(CB->getCalledOperand()))
      Blocks.push_back(CB);
  bool Changed = false;
  for (CallBase *CB : Blocks) {
    auto *IA = cast<InlineAsm>(CB->getCalledOperand());
    const bool Intel = IA->getDialect() == InlineAsm::AD_Intel;
    const std::string Text = resolved(std::string(IA->getAsmString()), Intel);
    if (StringRef(Text).trim().empty())
      continue;
    std::vector<std::pair<std::string, std::string>> Missing; // instruction, reason
    std::string Name, Why;
    SmallVector<TextOperand, 4> Ops;
    const bool Plain = parseText(Text, Intel, Name, Ops, Why);
    auto [Base, Suffix] = plainName(Name, [](StringRef N) { return inlineOp(N) != nullptr; });
    if (Intel && Suffix) // Intel's names carry no size
      Base = Name, Suffix = 0;
    const InlineOp *O = Plain || !Why.empty() ? inlineOp(Base) : nullptr;
    for (Statement &S : statements(Text, vectorBits(*CB))) {
      if (!S.Unread.empty())
        Missing.push_back({"", S.Unread});
      else if (S.Name == "rep bsr" && !T.has("lzcnt"))
        Missing.push_back({S.Name, "it is lzcnt on newer processors and bsr on this one"});
      else if (S.Name == "rep bsf" && !T.has("bmi"))
        Missing.push_back({S.Name, "it gives another result for 0 than tzcnt; compilers write it for both"});
      else if (std::string L = lacks(T, S); !L.empty())
        Missing.push_back({S.Name, L});
    }
    if (Missing.empty() && !(LowerAllNow && Plain && O)) {
      ++Rep.Kept;
      continue;
    }
    InlineSite S;
    S.Text = shown(Text);
    S.File = F.getParent()->getSourceFileName();
    if (const DebugLoc &L = CB->getDebugLoc()) {
      S.Line = L.getLine();
      S.File = L->getFilename().str();
    }
    std::vector<Site> Users;
    if (ReportOn)
      collectSites(&F, nullptr, Users, 0);
    auto Add = [&] {
      for (const Site &U : Users) {
        S.Function = siteName(U);
        Rep.Sites.push_back(S);
      }
    };
    std::string Refused;
    if (Plain && O && InlineBlock(*CB, T).replace(*O, Suffix, Ops, Refused)) {
      S.Instruction = O->Name;
      S.ConstantTime = O->ConstantTime;
      Add();
      Changed = true;
      continue;
    }
    for (auto &[I, R] : Missing) {
      S.Instruction = shown(I);
      S.Reason = shown(I.empty() ? R : O ? (Plain ? Refused : Why) + "; " + R
                                       : R + (Plain ? "; it has no replacement in inline assembly" : "; " + Why));
      Add();
    }
  }
  return Changed;
}

/// global_asm! and asm() outside functions: only reported.
static void moduleAssembly(const Module &M, const TargetInfo &T, InlineReport &Rep) {
#if LLVM_VERSION_MAJOR >= 23
  std::string Text;
  for (const auto &A : M.getModuleInlineAsm())
    Text += A.Asm;
#else
  std::string Text = M.getModuleInlineAsm();
#endif
  std::map<std::string, std::string> Seen;
  for (Statement &S : statements(resolved(Text, false), {})) {
    std::string L = !S.Unread.empty()                             ? S.Unread
                    : S.Name == "rep bsr" && !T.has("lzcnt") ? "it needs lzcnt"
                    : S.Name == "rep bsf" && !T.has("bmi")   ? "it needs bmi"
                                                             : lacks(T, S);
    if (!L.empty())
      Seen[S.Name] = L;
  }
  for (auto &[I, L] : Seen) {
    InlineSite S;
    S.File = M.getSourceFileName();
    S.Instruction = shown(I);
    S.Reason = shown(I.empty() ? L : L + "; assembly outside functions is not changed");
    Rep.Sites.push_back(S);
  }
}
