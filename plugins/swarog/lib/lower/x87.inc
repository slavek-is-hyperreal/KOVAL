// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWAROG_X87=exact: every computed float on a 32-bit target without SSE is rounded to 24 bits.
// Included by SWARogLower.cpp inside its anonymous namespace, before the passes.
//
// It runs at the end of the optimizer, on what the backend will get. Rounding earlier is not enough: the optimizer
// makes new float operations, for instance (float)((double)a + (double)b) becomes a float addition and the rounding
// of the conversion is gone. What counts is whether the function has SSE now, not what it was compiled for.

// The result of a call that computes a float: the C library and any code outside this module may return more bits
// than a float has in st(0). A function defined here rounds what it returns.
bool x87FloatFromOutside(const Instruction &I) {
  auto *CB = dyn_cast<CallBase>(&I);
  if (!CB || !CB->getType()->isFloatTy() || CB->isMustTailCall())
    return false;
  const Function *Callee = CB->getCalledFunction();
  if (!Callee)
    return true; // a pointer, an alias or inline assembly
  if (!Callee->isIntrinsic())
    return Callee->isDeclaration();
  // Intrinsics that become a call of the C library or one x87 instruction. The names, because not every LLVM has all.
  StringRef N = Callee->getName().drop_front(5); // "llvm."
  N = N.substr(0, N.find('.'));
  static const char *const Computed[] = {"sin",  "cos",  "tan",   "asin",  "acos", "atan", "atan2", "sinh",  "cosh", "tanh",
                                         "pow",  "powi", "exp",   "exp2",  "exp10", "log", "log2",  "log10", "ldexp", "fma"};
  return isa<ConstrainedFPIntrinsic>(CB) || llvm::is_contained(Computed, N);
}

// a * b + c with two roundings, and sums and products over a vector, as single operations. The backend would do this
// itself, too late for the rounding. True when I was replaced.
bool x87WriteOut(IntrinsicInst *II) {
  if (!II->getType()->getScalarType()->isFloatTy() || isa<ScalableVectorType>(II->getType()))
    return false;
  IRBuilder<> B(II);
  Value *R = nullptr;
  Intrinsic::ID ID = II->getIntrinsicID();
  if (isa<FPMathOperator>(II))
    B.setFastMathFlags(II->getFastMathFlags());
  if (ID == Intrinsic::fmuladd && OptDbgX87Mut != 13) {
    R = B.CreateFAdd(B.CreateFMul(II->getArgOperand(0), II->getArgOperand(1)), II->getArgOperand(2));
  } else if (ID == Intrinsic::experimental_constrained_fmuladd) {
    auto *C = cast<ConstrainedFPIntrinsic>(II);
    auto Op = [&](Intrinsic::ID Id, Value *A, Value *Bv) {
      return B.CreateConstrainedFPBinOp(Id, A, Bv, {}, "", nullptr, C->getRoundingMode(), C->getExceptionBehavior());
    };
    R = Op(Intrinsic::experimental_constrained_fadd,
           Op(Intrinsic::experimental_constrained_fmul, II->getArgOperand(0), II->getArgOperand(1)), II->getArgOperand(2));
  } else if ((ID == Intrinsic::vector_reduce_fadd || ID == Intrinsic::vector_reduce_fmul) && OptDbgX87Mut != 14) {
    Value *V = II->getArgOperand(1);
    if (isa<ScalableVectorType>(V->getType()))
      return false;
    auto Step = [&](Value *A, Value *Bv) { return ID == Intrinsic::vector_reduce_fadd ? B.CreateFAdd(A, Bv) : B.CreateFMul(A, Bv); };
    unsigned N = nelts(V);
    R = II->getArgOperand(0);
    if (II->hasAllowReassoc() && isPowerOf2_32(N)) { // by halves, as the backend and _mm512_reduce_add_ps do
      for (; N > 1; N /= 2) {
        SmallVector<int, 16> Low, High;
        for (unsigned E = 0; E < N / 2; ++E)
          Low.push_back(E), High.push_back(N / 2 + E);
        V = Step(shuf(B, V, V, Low), shuf(B, V, V, High));
      }
      R = Step(R, B.CreateExtractElement(V, B.getInt32(0)));
    } else {
      for (unsigned E = 0; E < N; ++E)
        R = Step(R, B.CreateExtractElement(V, B.getInt32(E)));
    }
  }
  if (!R)
    return false;
  II->replaceAllUsesWith(R);
  II->eraseFromParent();
  return true;
}

// Where the first instruction after I goes; an invoke gets a block of its own for it.
Instruction *x87After(Instruction *I) {
  auto *Inv = dyn_cast<InvokeInst>(I);
  if (!Inv)
    return I->getNextNode();
  BasicBlock *To = Inv->getNormalDest(), *New = BasicBlock::Create(I->getContext(), "swarog.x87", I->getFunction(), To);
  Instruction *Br = IRBuilder<>(New).CreateBr(To);
  Inv->setNormalDest(New);
  To->replacePhiUsesWith(I->getParent(), New);
  return Br;
}

bool x87RoundFunction(Function &F) {
  bool Changed = false;
  for (Instruction &I : make_early_inc_range(instructions(F)))
    if (auto *II = dyn_cast<IntrinsicInst>(&I))
      Changed |= x87WriteOut(II);
  SmallVector<Instruction *, 16> Ops;
  for (Instruction &I : instructions(F)) {
    Type *Ty = x87ArithType(I);
    if (!((Ty && Ty->getScalarType()->isFloatTy()) || (OptDbgX87Mut != 15 && x87FloatFromOutside(I))) || x87MutSkipOp(I))
      continue;
    if (isa<CallBrInst>(&I))
      report_fatal_error(Twine("swarog: SWAROG_X87=exact: asm goto with a float result in ") + F.getName(), false);
    Ops.push_back(&I);
  }
  if (Ops.empty())
    return Changed;
  keepFPSemantics(F);
  // A volatile access is one to memory, whatever the function says of itself.
  F.removeFnAttr(Attribute::Memory);
  F.removeFnAttr(Attribute::Speculatable);
  IRBuilder<> EB(&*F.getEntryBlock().getFirstInsertionPt());
  AllocaInst *Slot = EB.CreateAlloca(EB.getFloatTy(), nullptr, "swarog.x87.slot");
  Slot->setAlignment(Align(4));
  const bool Vol = OptDbgX87Mut != 2; // else the backend takes the value from the register again
  for (Instruction *I : Ops) {
    if (isa<FPMathOperator>(I) && !isa<ConstrainedFPIntrinsic>(I)) {
      I->setHasAllowReassoc(false);
      I->setHasAllowContract(false);
      I->setHasApproxFunc(false);
      I->setHasAllowReciprocal(false);
    }
    SmallVector<Use *, 8> Uses;
    for (Use &U : I->uses())
      Uses.push_back(&U);
    if (Uses.empty())
      continue;
    IRBuilder<> B(x87After(I));
    auto Round = [&](Value *V) -> Value * {
      B.CreateAlignedStore(V, Slot, Align(4), Vol);
      return B.CreateAlignedLoad(B.getFloatTy(), Slot, Align(4), Vol, "swarog.x87.r");
    };
    Value *R;
    if (I->getType()->isVectorTy()) {
      R = PoisonValue::get(I->getType());
      for (unsigned K = 0; K < nelts(I); ++K)
        R = B.CreateInsertElement(R, Round(B.CreateExtractElement(I, B.getInt32(K))), B.getInt32(K));
    } else {
      R = Round(I);
    }
    for (Use *U : Uses)
      U->set(R);
  }
  return true;
}

bool swarogX87Round(Module &M) {
  Triple TT(M.getTargetTriple());
  if (TT.getArch() != Triple::x86 || parseX87Mode() != X87Mode::Exact)
    return false;
  StringSet<> Known;
  {
    TargetInfo Any;
    if (!targetFromMC(Any, "generic", "", TT, &Known))
      report_fatal_error("swarog: the X86 target is not available in this LLVM", false);
  }
  std::map<std::string, bool> Sse; // CPU and features -> float arithmetic is not on x87
  bool Changed = false;
  for (Function &F : M) {
    if (F.isDeclaration() || F.hasFnAttribute(Attribute::Naked))
      continue;
    FnFeatures FF = parseFnFeatures(F);
    if (llvm::is_contained(FF.Pos, "soft-float") || llvm::is_contained(FF.Neg, "x87") ||
        F.getFnAttribute("use-soft-float").getValueAsString() == "true")
      continue;
    StringRef Cpu = F.getFnAttribute("target-cpu").getValueAsString();
    std::string Fs;
    for (bool Neg : {false, true})
      for (const std::string &N : Neg ? FF.Neg : FF.Pos)
        if (Known.count(N))
          Fs += (Fs.empty() ? "" : ",") + std::string(Neg ? "-" : "+") + N;
    auto [It, New] = Sse.try_emplace(Cpu.str() + "|" + Fs);
    if (New) {
      TargetInfo Now;
      targetFromMC(Now, x86CpuKnown(Cpu, TT) ? Cpu : "generic", Fs, TT, nullptr);
      It->second = Now.has("sse");
    }
    if (!It->second)
      Changed |= x87RoundFunction(F);
  }
  if (Changed && OptDbgBaMut != 153)
    for (Function &F : M)
      dropNoFPClass(F);
  return Changed;
}
