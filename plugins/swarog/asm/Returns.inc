// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Return addresses (docs/assembly.md, "What is refused"). Every call puts an address of code on
// the stack. A file may jump through it, change it, or count a distance from it by hand, and a
// replaced instruction in between would make that wrong. So after the first pass every path
// through the file is followed with two questions:
//
//   ret     is the address on top of the stack the one the caller put there, unchanged?
//   others  does an instruction use a return address, and if so, with a distance from exactly
//           that place that the assembler computes?
//
// The state at a label is what all ways to it have in common. What is not known is never taken
// for proven: such a `ret` counts as a jump to a computed address.
namespace swarog_asm {

/// A register: a place on the stack (Base >= 0), or a return address (From), or neither.
struct Rewriter::Val {
  enum { None = -1, Entry = -2, Mixed = -3 }; // From: a call (0 and up), the caller's, more than one
  int Base = -1; // 0: the stack pointer at the entry of the function; else a place of its own
  int64_t Off = 0;
  int From = None;
  bool operator==(const Val &O) const { return Base == O.Base && Off == O.Off && From == O.From; }
  bool stack() const { return Base >= 0; }
};

struct Rewriter::FlowState {
  bool Reached = false, Overwritten = false; // the caller's return address was
  bool Written = false; // a value was put on top of a stack nothing is known about
  bool Dead = false; // no way to it was found: its stack says nothing about a place that has one
  Val R[16];
  const MCSymbol *Function = nullptr; // null: more than one
  struct Slot { int Base; int64_t Off; int From; };
  SmallVector<Slot, 2> Slots; // return addresses of calls to the next instruction
};

/// What an instruction does to the registers and the stack, in steps.
inline void Rewriter::steps(const MCInst &I, std::vector<Step> &Out) {
  const MCInstrDesc &D = N.MII.get(I.getOpcode());
  const MCRegisterInfo &MRI = *getContext().getRegisterInfo();
  const StringRef Name = N.MII.getName(I.getOpcode());
  const unsigned W = ptr() / 8, Num = C.Is64 ? 16 : 8;
  auto gpr = [&](unsigned K) { return K < I.getNumOperands() && I.getOperand(K).isReg() ? N.gpr(I.getOperand(K).getReg()) : int(NoGPR); };
  auto full = [&](unsigned K) { return gpr(K) != NoGPR && I.getOperand(K).getReg() == N.reg(gpr(K), ptr()); };
  auto add = [&](Step::Kind K) -> Step & {
    Out.emplace_back();
    Out.back().K = K;
    Out.back().Loc = At;
    return Out.back();
  };
  // ---- the address, if there is one ----
  int M = -1;
  for (unsigned K = 0; M < 0 && K + 5 <= I.getNumOperands(); ++K)
    if (I.getOperand(K).isReg() && I.getOperand(K + 1).isImm() && I.getOperand(K + 2).isReg() &&
        (I.getOperand(K + 3).isImm() || I.getOperand(K + 3).isExpr()) && I.getOperand(K + 4).isReg())
      M = K;
  const bool Simple = M >= 0 && gpr(M) != NoGPR && !I.getOperand(M + 2).getReg() && I.getOperand(M + 3).isImm() &&
                      !I.getOperand(M + 4).getReg();
  const bool Lea = Name.starts_with("LEA") && M >= 0 && !Name.starts_with("LEAVE");
  // ---- uses of registers: in an address with a distance, or in any other way ----
  const MCExpr *E = nullptr;
  for (const MCOperand &O : I)
    if (O.isExpr())
      E = O.getExpr();
  Step Use;
  Use.K = Step::Uses, Use.Loc = At, Use.E = E;
  auto reads = [&](unsigned Reg, bool Symbolic) {
    if (int G = N.gpr(Reg); G != NoGPR)
      (Symbolic ? Use.Adjusted : Use.Read) |= 1u << G;
    else if (N.isByte(Reg))
      Use.Read |= 1u << N.byteOf(Reg);
  };
  const bool Branch = D.isBranch() || D.isCall();
  const bool AddImm = (Name.starts_with("ADD") || Name.starts_with("SUB")) && I.getNumOperands() >= 3 && full(0) &&
                      gpr(1) == gpr(0) && (I.getOperand(2).isExpr() || I.getOperand(2).isImm());
  for (unsigned K = D.getNumDefs(); K < I.getNumOperands(); ++K)
    if (I.getOperand(K).isReg() && I.getOperand(K).getReg())
      reads(I.getOperand(K).getReg(), !Branch && E && ((M >= 0 && int(K) >= M && int(K) < M + 5) || (AddImm && K == 1)));
  for (MCPhysReg X : D.implicit_uses())
    if (N.gpr(X) != SP)
      reads(X, false);
  const bool Zeroes = (Name.starts_with("XOR") || Name.starts_with("SUB")) && I.getNumOperands() == 3 && gpr(1) != NoGPR && gpr(1) == gpr(2);
  // ---- what LLVM calls by many names ----
  auto width = [&] { return Name.contains("16") ? 2 : int(W); };
  auto memory = [&](Step::Kind K, int Reg) {
    if (!Simple)
      return;
    Step &S = add(K);
    S.Base = gpr(M), S.Off = I.getOperand(M + 3).getImm(), S.Reg = Reg;
  };
  if (D.isReturn()) {
    add(Step::Ret).Off = !Name.starts_with("RET"); // far, or from an interrupt
    return;
  }
  if (Branch) {
    if (Use.Read)
      Out.push_back(Use);
    if (Simple)
      memory(Step::Load, NoGPR);
    const MCSymbol *To = nullptr;
    if (I.getNumOperands() && I.getOperand(0).isExpr())
      if (auto *X = dyn_cast<MCSymbolRefExpr>(I.getOperand(0).getExpr()))
        To = &X->getSymbol();
    const bool Direct = I.getNumOperands() && (I.getOperand(0).isExpr() || I.getOperand(0).isImm()) && M < 0;
    Step &S = add(D.isCall() ? Step::Call : Direct ? Step::Jump : Step::AnyJump);
    S.To = To;
    S.E = Direct ? nullptr : E;
    S.Falls = !D.isBarrier();
    return;
  }
  if ((Name.starts_with("PUSH") || Name.starts_with("POP")) && !Name.starts_with("POPCNT")) {
    const bool Push = Name[1] == 'U';
    const StringRef Rest = Name.drop_front(Push ? 4 : 3);
    if (Rest.starts_with("A") || Rest.starts_with("2") || Rest.starts_with("P")) { // all registers; APX
      add(Step::Forget).Kills = 0xffff;
      return;
    }
    const int G = M < 0 && !Rest.starts_with("F") && full(0) ? gpr(0) : int(NoGPR);
    if (M >= 0) { // through memory: the stack pointer in the address is the one after a pop
      if (Push)
        memory(Step::Load, NoGPR);
    }
    if (G == NoGPR && (Use.Read || Use.Adjusted))
      Out.push_back(Use);
    Step &S = add(Push ? Step::Push : Step::Pop);
    S.Reg = G, S.Off = width();
    if (!Push && M >= 0)
      memory(Step::Store, NoGPR);
    return;
  }
  if (Name.starts_with("LEAVE")) {
    Step &S = add(Step::Copy);
    S.Reg = SP, S.Base = BP;
    Step &T = add(Step::Pop);
    T.Reg = BP, T.Off = W;
    return;
  }
  const std::string Size = std::to_string(ptr());
  if (I.getNumOperands() == 2 && full(0) && full(1) && Name.starts_with("MOV" + Size + "rr")) {
    Step &S = add(Step::Copy);
    S.Reg = gpr(0), S.Base = gpr(1);
    return;
  }
  if (Lea && Simple && full(0) && I.getOperand(M).getReg() == N.reg(gpr(M), ptr())) {
    Step &S = add(Step::Copy);
    S.Reg = gpr(0), S.Base = gpr(M), S.Off = I.getOperand(M + 3).getImm();
    return;
  }
  if (AddImm && I.getOperand(2).isImm()) {
    Step &S = add(Step::Copy);
    S.Reg = S.Base = gpr(0), S.Off = Name.starts_with("ADD") ? I.getOperand(2).getImm() : -I.getOperand(2).getImm();
    return;
  }
  if (!Zeroes && (Use.Read || Use.Adjusted))
    Out.push_back(Use);
  if (M >= 0 && !Lea) {
    const bool PlainLoad = full(0) && Name.starts_with("MOV" + Size + "rm");
    const bool PlainStore = Name.starts_with("MOV" + Size + "mr") && full(M + 5);
    if (PlainLoad) {
      memory(Step::Load, gpr(0));
      if (Simple)
        return;
    } else {
      if (D.mayLoad())
        memory(Step::Load, NoGPR);
      if (D.mayStore() || !D.mayLoad())
        memory(Step::Store, PlainStore ? gpr(M + 5) : int(NoGPR));
    }
  }
  unsigned Kills = 0;
  for (unsigned G = 0; G < Num; ++G)
    if (D.hasDefOfPhysReg(I, N.reg(G, ptr()), MRI))
      Kills |= 1u << G;
  for (unsigned K = 0; K < D.getNumDefs() && K < I.getNumOperands(); ++K) // written in part
    if (I.getOperand(K).isReg() && N.isByte(I.getOperand(K).getReg()))
      Kills |= 1u << N.byteOf(I.getOperand(K).getReg());
  if (Kills)
    add(Step::Forget).Kills = Kills;
  if (D.isBarrier() || D.isTrap())
    add(Step::Stop);
}

/// The registers a get_pc thunk of a compiler returns the address in, when the file only calls it.
inline int Rewriter::thunk(const MCSymbol *S) const {
  StringRef X = S->getName();
  if (S->isInSection() || !(X.consume_front("__x86.get_pc_thunk.") || X.consume_front("__i686.get_pc_thunk.")))
    return NoGPR;
  return StringSwitch<int>(X).Case("ax", AX).Case("bx", BX).Case("cx", CX).Case("dx", DX).Case("si", SI).Case("di", DI).Case("bp", BP).Default(AX);
}

/// Is the expression a distance from the place where the call at From returns to?
inline bool Rewriter::fromThere(const MCExpr *E, const std::vector<Entry> &Code, size_t Here, int From) {
  Terms T;
  if (From < 0 || !E || !split(E, T, 1, 0) || T.Odd)
    return false;
  const size_t Back = size_t(From) + 1; // the entry after the call
  bool Got = false, FromBack = false, AtUse = false;
  for (auto [S, Sign] : T.Syms) {
    if (Sign == 0)
      continue;
    auto L = LabelAt.find(S);
    const bool Local = L != LabelAt.end() && L->second.first == &Code;
    Got |= S->getName() == "_GLOBAL_OFFSET_TABLE_";
    FromBack |= Local && L->second.second == Back && Sign == -1;
    AtUse |= Local && L->second.second == Here && Sign == 1;
  }
  if (!Got)
    return FromBack;
  // The linker counts from this instruction: it is the one after the call, or the one after that
  // when only a pop is between, or the file says the distance.
  const bool Next = Here == Back || (Here == Back + 1 && !Code[Back].Steps.empty() && Code[Back].Steps[0].K == Step::Pop);
  return FromBack ? AtUse : Next;
}

/// Follows every path. Sets ComputedJump and Unproven, and refuses the file where a return address
/// is used with a distance the assembler does not know.
inline void Rewriter::followReturns(const DenseSet<const MCSymbol *> &Taken) {
  const char *Why = "the address of code is computed: the distances in it may be counted by hand";
  const unsigned W = ptr() / 8;
  bool Tables = false;
  DenseSet<const MCSymbol *> Called;
  // Raw bytes were collected in Runs; now they are complete.
  for (auto &[Sec, Code] : Flow)
    for (size_t K = 0; K < Code.size(); ++K) {
      Entry &X = Code[K];
      if (X.Run >= 0) {
        ArrayRef<uint8_t> B(reinterpret_cast<const uint8_t *>(Runs[X.Run].Bytes.data()), Runs[X.Run].Bytes.size());
        At = Runs[X.Run].Loc;
        for (size_t P = 0; P < B.size();) {
          MCInst I;
          uint64_t Size = 0;
          if (C.Disassembler.getInstruction(I, Size, B.drop_front(P), 0, nulls()) != MCDisassembler::Success || !Size) {
            X.Steps.emplace_back(); // a prefix of what follows, or data
            break;
          }
          steps(I, X.Steps);
          P += Size;
        }
      }
      for (Step &S : X.Steps) {
        if (Terms T; S.K == Step::AnyJump && S.E && split(S.E, T, 1, 0))
          S.Out = llvm::any_of(T.Syms, [](auto &Y) { return Y.first->isUndefined(); });
        Tables |= S.K == Step::AnyJump && !S.Out && X.Run < 0;
        if (S.K == Step::Call && S.To)
          if (auto L = LabelAt.find(S.To); L == LabelAt.end() || L->second != std::make_pair(&Code, K + 1))
            Called.insert(S.To);
      }
    }
  auto isEntry = [&](const MCSymbol *S) {
    const unsigned Type = static_cast<const MCSymbolELF *>(S)->getType();
    return Type == ELF::STT_FUNC || Called.count(S) || (Type != ELF::STT_OBJECT && isGlobal(S)) || (Taken.count(S) && !Tables);
  };

  DenseMap<const MCSymbol *, FlowState> In;
  DenseMap<const MCSymbol *, int> Ids; // for places of their own
  DenseMap<const MCSymbol *, unsigned> Returned; // registers a function returns the caller's address in
  unsigned ReturnedByAny = 0;
  bool Changed = true, Report = false, Look = false;
  int NextId = 1;

  auto merge = [&](const MCSymbol *L, const FlowState &S) {
    FlowState &T = In[L];
    if (!T.Reached || (T.Dead && !S.Dead)) {
      Val Old[16];
      std::copy(T.R, T.R + 16, Old);
      T = S;
      T.Reached = Changed = true;
      for (int G = 0; G < 16; ++G) // but a return address stays one
        if (Old[G].From != Val::None && Old[G].From != T.R[G].From)
          T.R[G].From = T.R[G].From == Val::None ? Old[G].From : int(Val::Mixed);
      return;
    }
    auto set = [&](auto &A, const auto &B) {
      if (!(A == B))
        A = B, Changed = true;
    };
    const int Id = Ids.try_emplace(L, 0).first->second;
    const bool Weak = S.Dead && !T.Dead;
    if (!Weak && !(T.R[SP].Base == S.R[SP].Base && T.R[SP].Off == S.R[SP].Off) && !(Id && T.R[SP].Base == Id)) {
      Ids[L] = NextId;
      T.R[SP] = Val();
      T.R[SP].Base = NextId++;
      T.Slots.clear();
      Changed = true;
    }
    for (int G = 0; G < 16; ++G) {
      if (G == SP)
        continue;
      Val V = T.R[G];
      if (!Weak && (V.Base != S.R[G].Base || V.Off != S.R[G].Off))
        V.Base = -1, V.Off = 0;
      if (V.From != S.R[G].From && S.R[G].From != Val::None)
        V.From = V.From == Val::None ? S.R[G].From : int(Val::Mixed);
      set(T.R[G], V);
    }
    if (Weak)
      return;
    set(T.Overwritten, T.Overwritten || S.Overwritten);
    set(T.Written, T.Written || S.Written);
    if (T.Function != S.Function)
      set(T.Function, static_cast<const MCSymbol *>(nullptr));
    if (T.R[SP].Base == S.R[SP].Base)
      for (const auto &X : S.Slots)
        if (llvm::none_of(T.Slots, [&](auto &Y) { return X.Base == Y.Base && X.Off == Y.Off && X.From == Y.From; }))
          T.Slots.push_back(X), Changed = true;
  };

  // A step at entry Here of Code; State.Reached is false after a jump away.
  auto run = [&](std::vector<Entry> &Code, size_t Here, const Step &X, FlowState &S) {
    auto wrong = [&] {
      if (Report)
        refuseFile(Why, X.Loc);
    };
    auto any = [&](unsigned Mask) {
      for (int G = 0; G < 16; ++G)
        if (Mask >> G & 1 && S.R[G].From != Val::None)
          return true;
      return false;
    };
    auto newPlace = [&](int G) {
      S.R[G] = Val();
      if (G == SP) {
        // one number for each step, so that the passes agree
        int &Id = const_cast<Step &>(X).Id;
        if (!Id)
          Id = NextId++;
        S.R[SP].Base = Id;
        S.Written = false;
      }
    };
    auto slot = [&](const Val &A) -> int { // the return address stored there
      if (!A.stack())
        return Val::None;
      if (A.Base == 0 && A.Off > -int64_t(W) && A.Off < int64_t(W))
        return S.Overwritten ? int(Val::None) : int(Val::Entry);
      for (const auto &Y : S.Slots)
        if (Y.Base == A.Base && std::abs(Y.Off - A.Off) < int64_t(W))
          return Y.From;
      return Val::None;
    };
    auto store = [&](const Val &A, int From) {
      if (A.stack() && A.Base == 0 && A.Off > -int64_t(W) && A.Off < int64_t(W)) {
        S.Overwritten = From != Val::Entry; // put back where it was
        return true;
      }
      S.Written |= A.Base > 0 && std::abs(A.Off) < int64_t(W);
      if (A.stack())
        llvm::erase_if(S.Slots, [&](auto &Y) { return Y.Base == A.Base && std::abs(Y.Off - A.Off) < int64_t(W); });
      return false;
    };
    auto leaves = [&](bool Return) { // control goes where it is not followed
      const Val &P = S.R[SP];
      // A jump to another function leaves the stack as it was found, also where that is not known.
      const bool Own = P.Off == 0 && (P.Base == 0 ? !S.Overwritten : !Return && !S.Written);
      if (Report && !Own) {
        (P.Base == 0 ? ComputedJump : Unproven) = true;
        if (!ComputedLoc.isValid())
          ComputedLoc = X.Loc;
      }
      for (int G = 0; G < 16; ++G) {
        if (S.R[G].From == Val::None)
          continue;
        if (!Return || S.R[G].From != Val::Entry)
          wrong();
        else if (unsigned &Mask = S.Function ? Returned[S.Function] : ReturnedByAny; !(Mask >> G & 1))
          Mask |= 1u << G, Changed = true;
      }
      S.Reached = false;
    };
    switch (X.K) {
    case Step::Nothing:
      break;
    case Step::Uses:
      if (any(X.Read))
        wrong();
      for (int G = 0; G < 16; ++G)
        if (X.Adjusted >> G & 1 && S.R[G].From != Val::None && !fromThere(X.E, Code, Here, S.R[G].From))
          wrong();
      break;
    case Step::Copy: {
      Val V = S.R[X.Base];
      if (V.From != Val::None && X.Off) {
        wrong();
        V = Val();
      }
      V.Off += V.stack() ? X.Off : 0;
      if (X.Reg == SP && !V.stack())
        newPlace(SP);
      else
        S.R[X.Reg] = V;
      break;
    }
    case Step::Push: {
      S.R[SP].Off -= X.Off;
      const int From = X.Reg == NoGPR ? int(Val::None) : S.R[X.Reg].From;
      if (!store(S.R[SP], From) && From != Val::None)
        wrong(); // it goes where it is not followed
      break;
    }
    case Step::Pop: {
      const int From = slot(S.R[SP]);
      ReturnRead |= From != Val::None;
      if (From >= 0)
        store(S.R[SP], Val::None);
      S.R[SP].Off += X.Off;
      if (X.Reg == SP)
        newPlace(SP);
      else if (X.Reg != NoGPR)
        S.R[X.Reg] = Val(), S.R[X.Reg].From = From;
      else if (From != Val::None)
        wrong();
      break;
    }
    case Step::Load: {
      Val A = S.R[X.Base];
      A.Off += X.Off;
      const int From = slot(A);
      ReturnRead |= From != Val::None;
      if (S.R[X.Base].From != Val::None)
        wrong(); // reads code or data at a distance from the return address
      if (X.Reg == SP)
        newPlace(SP);
      else if (X.Reg != NoGPR)
        S.R[X.Reg] = Val(), S.R[X.Reg].From = From;
      else if (From != Val::None)
        wrong();
      break;
    }
    case Step::Store: {
      Val A = S.R[X.Base];
      A.Off += X.Off;
      const int From = X.Reg == NoGPR ? int(Val::None) : S.R[X.Reg].From;
      if (S.R[X.Base].From != Val::None || (!store(A, From) && From != Val::None))
        wrong();
      break;
    }
    case Step::Forget:
      for (int G = 0; G < 16; ++G)
        if (X.Kills >> G & 1)
          newPlace(G);
      break;
    case Step::Call: {
      const MCSymbol *To = X.To;
      auto L = To ? LabelAt.find(To) : LabelAt.end();
      if (L != LabelAt.end() && L->second == std::make_pair(&Code, Here + 1)) { // call 1f; 1:
        S.R[SP].Off -= W;
        store(S.R[SP], Val::None);
        S.Slots.push_back({S.R[SP].Base, S.R[SP].Off, int(Here)});
        break;
      }
      const unsigned Kept = C.Is64 ? 1u << BX | 1u << BP | 0xf000 | 1u << SP : 1u << BX | 1u << BP | 1u << SI | 1u << DI | 1u << SP;
      for (int G = 0; G < 16; ++G) {
        if (S.R[G].From != Val::None)
          wrong(); // the callee may use it
        if (!(Kept >> G & 1))
          S.R[G] = Val();
      }
      unsigned Raw = To && L != LabelAt.end() ? Returned.lookup(To) | ReturnedByAny : 0;
      if (int G = To ? thunk(To) : int(NoGPR); G != NoGPR)
        Raw |= 1u << G;
      ReturnRead |= Raw != 0;
      for (int G = 0; G < 16; ++G)
        if (Raw >> G & 1)
          S.R[G] = Val(), S.R[G].From = int(Here);
      break;
    }
    case Step::Jump:
      if (X.To && LabelAt.count(X.To)) {
        merge(X.To, S);
        if (!X.Falls)
          S.Reached = false;
      } else {
        FlowState Next = S;
        leaves(false);
        if (X.Falls)
          S = Next;
      }
      break;
    case Step::AnyJump:
      if (X.Out) { // through the address of a function of another file
        leaves(false);
        break;
      }
      for (const MCSymbol *T : Taken)
        if (!isEntry(T) && LabelAt.count(T))
          merge(T, S);
      S.Reached = false;
      break;
    case Step::Ret:
      if (X.Off)
        S.Overwritten = true;
      leaves(true);
      break;
    case Step::Stop:
      S.Reached = false;
      break;
    }
  };

  std::map<const std::vector<Entry> *, std::vector<SmallVector<const MCSymbol *, 1>>> Labels;
  for (const MCSymbol *S : LabelOrder) {
    auto [Code, K] = LabelAt[S];
    auto &V = Labels[Code];
    V.resize(Code->size() + 1);
    V[K].push_back(S);
  }
  // Code no way was found to is followed all the same, from a stack nothing is known about. A
  // section that begins without a label begins like a function.
  std::map<std::pair<const std::vector<Entry> *, size_t>, int> Starts;
  for (auto &[Sec, Code] : Flow)
    Starts[{&Code, 0}] = 0;
  auto pass = [&] {
    for (auto &[Sec, Code] : Flow) {
      FlowState S;
      auto &Named = Labels[&Code];
      Named.resize(Code.size() + 1);
      for (size_t K = 0; K < Code.size(); ++K) {
        for (const MCSymbol *L : Named[K]) {
          if (S.Reached)
            merge(L, S);
          if (isEntry(L)) {
            FlowState New;
            New.R[SP].Base = 0;
            New.Function = L;
            merge(L, New);
          }
          S = In[L];
        }
        if (!S.Reached)
          if (auto F = Starts.find({&Code, K}); F != Starts.end() && (F->second || Named[K].empty())) {
            S = FlowState();
            S.Reached = true;
            S.Dead = F->second != 0;
            S.R[SP].Base = F->second;
            for (const MCSymbol *L : Named[K])
              merge(L, S);
          }
        if (!S.Reached && Look && !Code[K].Steps.empty() && Code[K].Run < 0) {
          S.R[SP].Base = Starts[{&Code, K}] = NextId++;
          Changed = S.Reached = S.Dead = true; // one for the code up to the next jump away
        }
        for (const Step &X : Code[K].Steps) {
          if (S.Reached)
            run(Code, K, X, S);
          for (const auto &V : S.R)
            if (std::abs(V.Off) > (1ll << 40) || S.Slots.size() > 8)
              return refuseFile(Why, X.Loc);
        }
      }
    }
  };
  for (unsigned Turn = 0; Changed; ++Turn) {
    if (Turn == 100)
      return refuseFile("the paths through its code are too many to follow", SMLoc());
    Changed = false;
    pass();
    if (!Changed)
      Look = true, pass(), Look = false;
    if (!C.P.FileRefused.empty())
      return;
  }
  Report = true;
  pass();
}
} // namespace swarog_asm
