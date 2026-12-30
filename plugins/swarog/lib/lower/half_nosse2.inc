// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Lowerings: binary16 (half) and bfloat16 conversions on targets without SSE2.
// Included by SWARogLower.cpp inside its anonymous namespace, after fp16b.inc.
//
// On a 32-bit target without SSE2 (e.g. pentium3, -m32), LLVM softens half/bfloat to i16
// and reads the return value of __trunc*hf2 / __trunc*bf2 from eax, while the runtime
// library (built with SSE2) returns it in xmm0. Every operation lowered here calls pure
// integer scalar helpers in helpers/src/{half,bf16}.rs (returning i16 -> eax, then bitcast
// to half/bfloat) or uses inline i16 bit operations. There is no MXCSR without SSE2, so
// all helpers round to nearest, ties to even, ignoring the x87 control word (matching the
// integer FMA helpers). Any operation not covered here stays refused.

static cl::opt<int> OptDbgHalfNoSSE2Mut(
    "swarog-debug-half-nosse2-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY (no-SSE2 half): 309 sign ops quiet sNaN, "
             "310 minimum/maximum drop NaN instead of propagating, "
             "311 min/max treat -0.0 and +0.0 as equal, "
             "312 sub flips NaN sign in operand b before checking NaN"),
    cl::init(0));

// Emit a call to a pure-integer bitcode helper; marks strictfp when inside a strictfp function.
static Value *halfNoSSE2Call(IRBuilder<> &B, Function &F, StringRef Helper, ArrayRef<Value *> Args) {
  Function *H = linkBitcodeHelper(*F.getParent(), F.getContext(), Helper);
  CallInst *CI = B.CreateCall(H, Args);
  if (F.hasFnAttribute(Attribute::StrictFP))
    CI->addFnAttr(Attribute::StrictFP);
  return CI;
}

// The instruction that a refusal of a function's result names.
static const Instruction *halfNoSSE2Return(const Function &F) {
  for (const BasicBlock &BB : F)
    if (isa<ReturnInst>(BB.getTerminator()))
      return BB.getTerminator();
  return F.getEntryBlock().getTerminator(); // a function that never returns
}

// Hidden 0x8000 constant so InstCombine (LLVM < 21) does not fold i16 bit ops back into
// fneg/fabs/copysign on half/bfloat (which LLVM lowers through float, quieting sNaN).
static Value *halfNoSSE2SignMask(IRBuilder<> &B, Type *I16Like) {
  Type *I32 = B.getInt32Ty(), *I16 = B.getInt16Ty();
  Value *M = B.CreateCall(InlineAsm::get(FunctionType::get(I32, {I32}, false), "", "=r,0", false),
                          {B.getInt32(0x8000)});
  M = B.CreateTrunc(M, I16);
  if (auto *VT = dyn_cast<FixedVectorType>(I16Like))
    M = B.CreateVectorSplat(VT->getNumElements(), M);
  return M;
}

// Bitwise fneg/fabs/copysign on half or bfloat (scalar or vector). Moves/flips bits only.
static Value *halfNoSSE2SignOp(IRBuilder<> &B, Type *Ty, unsigned Kind, Value *A, Value *Bv = nullptr) {
  // Kind: 0 fneg, 1 fabs, 2 copysign
  Type *IT = Ty->isVectorTy() ? (Type *)vty(B.getInt16Ty(), asVec(Ty)->getNumElements()) : B.getInt16Ty();
  Value *Sign = halfNoSSE2SignMask(B, IT);
  Value *Va = B.CreateBitCast(A, IT);
  Value *R;
  if (Kind == 0)
    R = B.CreateXor(Va, Sign);
  else if (Kind == 1)
    R = B.CreateAnd(Va, B.CreateNot(Sign));
  else
    R = B.CreateOr(B.CreateAnd(Va, B.CreateNot(Sign)), B.CreateAnd(B.CreateBitCast(Bv, IT), Sign));
  if (OptDbgHalfNoSSE2Mut == 309) {
    Value *Mag = B.CreateAnd(R, ConstantInt::get(IT, 0x7FFF));
    Value *IsNaN = B.CreateICmpUGT(Mag, ConstantInt::get(IT, 0x7C00));
    R = B.CreateSelect(IsNaN, B.CreateOr(R, ConstantInt::get(IT, 0x0200)), R);
  }
  return B.CreateBitCast(R, Ty);
}

// Extracts (mantissa: i64, sign_exp: i16) from an x86_fp80 value without FP arithmetic or i80.
// Little-endian x86_fp80 memory layout: bytes 0..7 = 64-bit significand (with J-bit), 8..9 = sign+exp.
static std::pair<Value *, Value *> halfNoSSE2F80Bits(IRBuilder<> &B, Function &F, Value *V) {
  IRBuilder<> EB(&*F.getEntryBlock().getFirstInsertionPt());
  AllocaInst *Slot = EB.CreateAlloca(Type::getX86_FP80Ty(B.getContext()), nullptr, "swarog.fp80");
  B.CreateStore(V, Slot);
  Value *Mant = B.CreateLoad(B.getInt64Ty(), Slot);
  Value *HiPtr = B.CreateConstGEP1_32(B.getInt8Ty(), Slot, 8);
  Value *SignExp = B.CreateLoad(B.getInt16Ty(), HiPtr);
  return {Mant, SignExp};
}

// Scalar float/double/x86_fp80 -> i16 (half or bf16). Returns nullptr if unsupported (e.g. fp128).
static Value *halfNoSSE2NarrowScalar(IRBuilder<> &B, Function &F, Value *V, bool BFloat, std::string &Why) {
  Type *Ty = V->getType();
  if (Ty->isFloatTy())
    return halfNoSSE2Call(B, F, BFloat ? "bf16_from_f32" : "half_from_f32",
                          {B.CreateBitCast(V, B.getInt32Ty())});
  if (Ty->isDoubleTy())
    return halfNoSSE2Call(B, F, BFloat ? "bf16_from_f64" : "half_from_f64",
                          {B.CreateBitCast(V, B.getInt64Ty())});
  if (Ty->isX86_FP80Ty()) {
    auto [Mant, SignExp] = halfNoSSE2F80Bits(B, F, V);
    return halfNoSSE2Call(B, F, BFloat ? "bf16_from_f80" : "half_from_f80", {Mant, SignExp});
  }
  Why = std::string("conversion from ") + (Ty->isFP128Ty() ? "fp128" : "this floating-point type") +
        " to " + (BFloat ? "bfloat" : "half") + " is not supported without SSE2";
  return nullptr;
}

// Scalar integer (width <= 64) -> i16 half bits. Returns nullptr if wider than 64 bits.
static Value *halfNoSSE2FromIntScalar(IRBuilder<> &B, Function &F, Value *V, bool Unsigned, std::string &Why) {
  unsigned W = V->getType()->getIntegerBitWidth();
  if (W > 64) {
    Why = "integer wider than 64 bits to half is not supported without SSE2";
    return nullptr;
  }
  Value *W64 = W == 64 ? V : (Unsigned ? B.CreateZExt(V, B.getInt64Ty()) : B.CreateSExt(V, B.getInt64Ty()));
  return halfNoSSE2Call(B, F, Unsigned ? "half_from_u64" : "half_from_i64", {W64});
}

// Scalar half (i16) -> float, double, or x86_fp80.
static Value *halfNoSSE2ExtendScalar(IRBuilder<> &B, Function &F, Value *H16, Type *Dst,
                                     Value *ExcArg, std::string &Why) {
  Value *FBits = halfNoSSE2Call(B, F, "half_to_f32", {H16});
  Value *FV = B.CreateBitCast(FBits, B.getFloatTy());
  if (Dst->isFloatTy())
    return FV;
  if (Dst->isDoubleTy() || Dst->isX86_FP80Ty()) {
    if (F.hasFnAttribute(Attribute::StrictFP) && ExcArg) {
      CallInst *C = B.CreateCall(
          swarog_compat::intrinsicDecl(F.getParent(), Intrinsic::experimental_constrained_fpext, {Dst, B.getFloatTy()}),
          {FV, ExcArg});
      C->addFnAttr(Attribute::StrictFP);
      return C;
    }
    return B.CreateFPExt(FV, Dst);
  }
  Why = "extension from half to this floating-point type is not supported without SSE2";
  return nullptr;
}

// Pure-i16 (scalar or vector) IEEE 754 min/max on binary16.
// PropagateNaN: true for minimum/maximum (NaN propagates), false for minnum/maxnum/minimumnum/maximumnum.
static Value *halfNoSSE2MinMaxI16(IRBuilder<> &B, Value *A, Value *Bv, bool Max, bool PropagateNaN) {
  Type *IT = A->getType();
  auto C = [&](uint16_t V) { return ConstantInt::get(IT, V); };
  Value *Zero = C(0), *ExpMask = C(0x7C00), *Quiet = C(0x0200);
  auto IsNaN = [&](Value *X) { return B.CreateICmpUGT(B.CreateAnd(X, C(0x7FFF)), ExpMask); };
  // Total-order key: -inf (0x03FF) < ... < -0.0 (0x7FFF) < +0.0 (0x8000) < ... < +inf (0xFC00).
  auto Key = [&](Value *X) {
    if (OptDbgHalfNoSSE2Mut == 311) {
      Value *IsZ = B.CreateICmpEQ(B.CreateAnd(X, C(0x7FFF)), Zero);
      X = B.CreateSelect(IsZ, Zero, X);
    }
    return B.CreateSelect(B.CreateICmpSLT(X, Zero), B.CreateXor(X, C(0xFFFF)), B.CreateXor(X, C(0x8000)));
  };
  Value *NaNA = IsNaN(A), *NaNB = IsNaN(Bv);
  Value *Cmp = Max ? B.CreateICmpUGT(Key(A), Key(Bv)) : B.CreateICmpULT(Key(A), Key(Bv));
  Value *Val = B.CreateSelect(Cmp, A, Bv);
  Value *QA = B.CreateOr(A, Quiet), *QB = B.CreateOr(Bv, Quiet);
  if (PropagateNaN && OptDbgHalfNoSSE2Mut != 310) {
    Value *R = B.CreateSelect(NaNB, QB, Val);
    return B.CreateSelect(NaNA, QA, R);
  }
  Value *R = B.CreateSelect(NaNB, A, Val);
  R = B.CreateSelect(NaNA, Bv, R);
  return B.CreateSelect(B.CreateAnd(NaNA, NaNB), QA, R);
}

// Pure-i16 (scalar or vector) implementation of llvm.is.fpclass on half.
static Value *halfNoSSE2IsFPClass(IRBuilder<> &B, Value *H, Value *MaskVal) {
  auto *MC = dyn_cast<ConstantInt>(MaskVal);
  if (!MC)
    return nullptr;
  uint64_t Mask = MC->getZExtValue();
  Type *IT = H->getType();
  auto C = [&](uint16_t V) { return ConstantInt::get(IT, V); };
  Value *Neg = B.CreateICmpSLT(H, C(0)), *Pos = B.CreateNot(Neg);
  Value *Abs = B.CreateAnd(H, C(0x7FFF));
  Value *Exp = B.CreateAnd(Abs, C(0x7C00)), *Frac = B.CreateAnd(Abs, C(0x03FF));
  Value *ExpZ = B.CreateICmpEQ(Exp, C(0)), *ExpM = B.CreateICmpEQ(Exp, C(0x7C00));
  Value *FracZ = B.CreateICmpEQ(Frac, C(0)), *FracNZ = B.CreateNot(FracZ);
  Value *IsNaN = B.CreateAnd(ExpM, FracNZ);
  Value *IsQ = B.CreateICmpNE(B.CreateAnd(Frac, C(0x0200)), C(0));
  Value *IsInf = B.CreateAnd(ExpM, FracZ);
  Value *IsZero = B.CreateAnd(ExpZ, FracZ);
  Value *IsSub = B.CreateAnd(ExpZ, FracNZ);
  Value *IsNorm = B.CreateAnd(B.CreateNot(ExpZ), B.CreateNot(ExpM));
  Value *Res = ConstantInt::getFalse(IT->isVectorTy() ? (Type *)vty(B.getInt1Ty(), nelts(H)) : B.getInt1Ty());
  auto Add = [&](unsigned Bit, Value *Cond) {
    if (Mask & (1u << Bit))
      Res = B.CreateOr(Res, Cond);
  };
  Add(0, B.CreateAnd(IsNaN, B.CreateNot(IsQ))); // sNaN
  Add(1, B.CreateAnd(IsNaN, IsQ));              // qNaN
  Add(2, B.CreateAnd(Neg, IsInf));              // -inf
  Add(3, B.CreateAnd(Neg, IsNorm));             // -normal
  Add(4, B.CreateAnd(Neg, IsSub));              // -subnormal
  Add(5, B.CreateAnd(Neg, IsZero));             // -0
  Add(6, B.CreateAnd(Pos, IsZero));             // +0
  Add(7, B.CreateAnd(Pos, IsSub));              // +subnormal
  Add(8, B.CreateAnd(Pos, IsNorm));             // +normal
  Add(9, B.CreateAnd(Pos, IsInf));              // +inf
  return Res;
}

// Applies scalar Fn(ElemIndex, B) across scalar or fixed-vector type Ty.
static Value *halfNoSSE2Map(IRBuilder<> &B, Type *Ty, function_ref<Value *(unsigned)> Fn) {
  if (!Ty->isVectorTy())
    return Fn(0);
  unsigned N = asVec(Ty)->getNumElements();
  Value *R = PoisonValue::get(Ty);
  for (unsigned K = 0; K < N; ++K)
    R = B.CreateInsertElement(R, Fn(K), B.getInt32(K));
  return R;
}

static Value *halfNoSSE2Elem(IRBuilder<> &B, Value *V, unsigned K) {
  return V->getType()->isVectorTy() ? B.CreateExtractElement(V, B.getInt32(K)) : V;
}

// Check ABI boundaries that disagree between an SSE2 caller/callee and a non-SSE2 one.
// Plain cdecl scalar half args match (4-byte stack slot, low 16 bits); memory matches (2 bytes).
// Scalar half with inreg, or vectorcall/regcall with half, disagrees (xmm0 vs eax/stack).
static bool halfNoSSE2BadABI(CallingConv::ID CC, const AttributeList &AL, Type *RetTy,
                             ArrayRef<Type *> Params, std::string &Why) {
  auto HasHalf = [](Type *T) { return T && T->getScalarType()->isHalfTy(); };
  // LLVM 18, 19 and 23 end with "Do not know how to split this operator's operand" there, also without this pass.
  auto Short = [&](Type *T) {
    auto *VT = dyn_cast_or_null<FixedVectorType>(T);
    return VT && VT->getElementType()->isHalfTy() && VT->getNumElements() < 8;
  };
  if (Short(RetTy) || any_of(Params, Short)) {
    Why = "LLVM cannot pass a vector of fewer than 8 half values between functions without SSE2; pass a pointer";
    return true;
  }
  bool AnyHalf = HasHalf(RetTy);
  for (unsigned K = 0; K < Params.size(); ++K) {
    if (!HasHalf(Params[K]))
      continue;
    AnyHalf = true;
    if (AL.hasParamAttr(K, Attribute::InReg)) {
      Why = "a half argument with 'inreg' disagrees between SSE2 (xmm) and non-SSE2 (gpr) calling conventions";
      return true;
    }
  }
  if (AnyHalf && (CC == CallingConv::X86_VectorCall || CC == CallingConv::X86_RegCall)) {
    Why = "vectorcall/regcall with half disagrees between SSE2 (xmm) and non-SSE2 calling conventions";
    return true;
  }
  return false;
}

// Lowers all supported half operations in F to pure-integer bitcode helpers / i16 bit ops on a
// target without SSE2. Returns the first offending instruction (with Why filled) if something
// cannot be lowered safely; otherwise returns nullptr.
static const Instruction *lowerHalfNoSSE2(Function &F, const TargetInfo &, bool &Changed, std::string &Why) {
  auto IsHalf = [](Type *T) { return T->getScalarType()->isHalfTy(); };
  bool AnyHalf = IsHalf(F.getReturnType());
  for (Argument &A : F.args())
    AnyHalf |= IsHalf(A.getType());
  for (Instruction &I : instructions(F)) {
    AnyHalf |= IsHalf(I.getType());
    for (const Use &U : I.operands())
      AnyHalf |= IsHalf(U->getType());
  }
  if (!AnyHalf)
    return nullptr;

  // Reject ABI-incompatible calling conventions on F itself and calls inside F.
  {
    SmallVector<Type *, 8> Params;
    for (Type *T : F.getFunctionType()->params())
      Params.push_back(T);
    if (halfNoSSE2BadABI(F.getCallingConv(), F.getAttributes(), F.getReturnType(), Params, Why))
      return halfNoSSE2Return(F);
  }
  for (Instruction &I : instructions(F)) {
    if (auto *CB = dyn_cast<CallBase>(&I); CB && !isa<IntrinsicInst>(CB) && !isa<InlineAsm>(CB->getCalledOperand())) {
      SmallVector<Type *, 8> Params;
      for (Value *A : CB->args())
        Params.push_back(A->getType());
      if (halfNoSSE2BadABI(CB->getCallingConv(), CB->getAttributes(), CB->getType(), Params, Why))
        return CB;
    }
  }

  // Expand vector reductions on half first (preserves reassoc and odd vector lengths).
  size_t BeforeRed = 0;
  for (Instruction &I : instructions(F))
    if (auto *II = dyn_cast<IntrinsicInst>(&I))
      switch (II->getIntrinsicID()) {
      case Intrinsic::vector_reduce_fadd:
      case Intrinsic::vector_reduce_fmul:
      case Intrinsic::vector_reduce_fmax:
      case Intrinsic::vector_reduce_fmin:
        if (II->getType()->isHalfTy())
          ++BeforeRed;
        break;
      default: break;
      }
  if (BeforeRed) {
    fp16ExpandReductions(F);
    Changed = true;
  }

  auto IsSupportedHalfOp = [&](const Instruction &I) {
    bool HasH = IsHalf(I.getType());
    for (const Use &U : I.operands())
      HasH |= IsHalf(U->getType());
    if (!HasH)
      return false;
    if (isa<ShuffleVectorInst, InsertElementInst, ExtractElementInst, SelectInst,
            BinaryOperator, UnaryOperator, FCmpInst, FPExtInst, FPTruncInst,
            SIToFPInst, UIToFPInst, FPToSIInst, FPToUIInst>(I))
      return true;
    if (auto *A = dyn_cast<AtomicRMWInst>(&I)) {
      auto Op = A->getOperation();
      return Op == AtomicRMWInst::FAdd || Op == AtomicRMWInst::FSub ||
             Op == AtomicRMWInst::FMax || Op == AtomicRMWInst::FMin;
    }
    auto IsIgnoreIntr = [](const IntrinsicInst *II) {
      if (II->isAssumeLikeIntrinsic())
        return true;
      StringRef N = II->getCalledFunction()->getName();
      return N.starts_with("llvm.x86.") || N.starts_with("llvm.dbg.") ||
             N.starts_with("llvm.lifetime.") || N.starts_with("llvm.invariant.");
    };
    if (auto *II = dyn_cast<IntrinsicInst>(&I)) {
      if (IsIgnoreIntr(II))
        return false;
      switch (II->getIntrinsicID()) {
      case Intrinsic::arithmetic_fence:
      case Intrinsic::fabs:
      case Intrinsic::copysign:
      case Intrinsic::sqrt:
      case Intrinsic::fma:
      case Intrinsic::fmuladd:
      case Intrinsic::floor:
      case Intrinsic::ceil:
      case Intrinsic::trunc:
      case Intrinsic::rint:
      case Intrinsic::nearbyint:
      case Intrinsic::round:
      case Intrinsic::roundeven:
      case Intrinsic::minnum:
      case Intrinsic::maxnum:
      case Intrinsic::minimum:
      case Intrinsic::maximum:
#if LLVM_VERSION_MAJOR >= 20
      case Intrinsic::minimumnum:
      case Intrinsic::maximumnum:
#endif
      case Intrinsic::fptosi_sat:
      case Intrinsic::fptoui_sat:
      case Intrinsic::is_fpclass:
      case Intrinsic::experimental_constrained_fadd:
      case Intrinsic::experimental_constrained_fsub:
      case Intrinsic::experimental_constrained_fmul:
      case Intrinsic::experimental_constrained_fdiv:
      case Intrinsic::experimental_constrained_frem:
      case Intrinsic::experimental_constrained_sqrt:
      case Intrinsic::experimental_constrained_fma:
      case Intrinsic::experimental_constrained_fmuladd:
      case Intrinsic::experimental_constrained_fptrunc:
      case Intrinsic::experimental_constrained_fpext:
      case Intrinsic::experimental_constrained_sitofp:
      case Intrinsic::experimental_constrained_uitofp:
      case Intrinsic::experimental_constrained_fptosi:
      case Intrinsic::experimental_constrained_fptoui:
      case Intrinsic::experimental_constrained_fcmp:
      case Intrinsic::experimental_constrained_fcmps:
      case Intrinsic::experimental_constrained_floor:
      case Intrinsic::experimental_constrained_ceil:
      case Intrinsic::experimental_constrained_trunc:
      case Intrinsic::experimental_constrained_rint:
      case Intrinsic::experimental_constrained_nearbyint:
      case Intrinsic::experimental_constrained_round:
      case Intrinsic::experimental_constrained_roundeven:
      case Intrinsic::experimental_constrained_minnum:
      case Intrinsic::experimental_constrained_maxnum:
      case Intrinsic::experimental_constrained_minimum:
      case Intrinsic::experimental_constrained_maximum:
        return true;
      default:
        return false;
      }
    }
    return false;
  };

  SmallVector<Instruction *, 16> Ops;
  for (Instruction &I : instructions(F))
    if (IsSupportedHalfOp(I))
      Ops.push_back(&I);

  for (Instruction *I : Ops) {
    IRBuilder<> B(I);
    Type *Ty = I->getType();
    auto AsI16 = [&](Value *V) {
      Type *T = V->getType(), *I16 = B.getInt16Ty();
      return B.CreateBitCast(V, T->isVectorTy() ? (Type *)vty(I16, asVec(T)->getNumElements()) : I16);
    };
    auto ToHalf = [&](Value *I16Val) { return B.CreateBitCast(I16Val, Ty); };
    auto BinHelper = [&](StringRef Name, Value *A, Value *Bv) -> Value * {
      Value *Ia = AsI16(A), *Ib = AsI16(Bv);
      Type *IT = Ty->isVectorTy() ? (Type *)vty(B.getInt16Ty(), asVec(Ty)->getNumElements()) : B.getInt16Ty();
      return ToHalf(halfNoSSE2Map(B, IT, [&](unsigned K) {
        return halfNoSSE2Call(B, F, Name, {halfNoSSE2Elem(B, Ia, K), halfNoSSE2Elem(B, Ib, K)});
      }));
    };
    auto UnRoundHelper = [&](unsigned Mode, Value *A) -> Value * {
      Value *Ia = AsI16(A);
      Type *IT = Ty->isVectorTy() ? (Type *)vty(B.getInt16Ty(), asVec(Ty)->getNumElements()) : B.getInt16Ty();
      return ToHalf(halfNoSSE2Map(B, IT, [&](unsigned K) {
        return halfNoSSE2Call(B, F, "half_round", {halfNoSSE2Elem(B, Ia, K), B.getInt32(Mode)});
      }));
    };
    auto SqrtHelper = [&](Value *A) -> Value * {
      Value *Ia = AsI16(A);
      Type *IT = Ty->isVectorTy() ? (Type *)vty(B.getInt16Ty(), asVec(Ty)->getNumElements()) : B.getInt16Ty();
      return ToHalf(halfNoSSE2Map(B, IT, [&](unsigned K) {
        return halfNoSSE2Call(B, F, "half_sqrt", {halfNoSSE2Elem(B, Ia, K)});
      }));
    };
    auto FmaHelper = [&](Value *A, Value *Bv, Value *Cv) -> Value * {
      Value *Ia = AsI16(A), *Ib = AsI16(Bv), *Ic = AsI16(Cv);
      Type *IT = Ty->isVectorTy() ? (Type *)vty(B.getInt16Ty(), asVec(Ty)->getNumElements()) : B.getInt16Ty();
      return ToHalf(halfNoSSE2Map(B, IT, [&](unsigned K) {
        return halfNoSSE2Call(B, F, "half_fma",
                              {halfNoSSE2Elem(B, Ia, K), halfNoSSE2Elem(B, Ib, K), halfNoSSE2Elem(B, Ic, K)});
      }));
    };
    auto ExtToFloat = [&](Value *V) -> Value * {
      Value *Iv = AsI16(V);
      Type *FT = V->getType()->isVectorTy() ? (Type *)vty(B.getFloatTy(), asVec(V->getType())->getNumElements())
                                            : B.getFloatTy();
      return halfNoSSE2Map(B, FT, [&](unsigned K) {
        Value *FB = halfNoSSE2Call(B, F, "half_to_f32", {halfNoSSE2Elem(B, Iv, K)});
        return B.CreateBitCast(FB, B.getFloatTy());
      });
    };

    Value *R = nullptr;
    auto *II = dyn_cast<IntrinsicInst>(I);
    Intrinsic::ID ID = II ? II->getIntrinsicID() : Intrinsic::not_intrinsic;

    // 1. Pure lane moves / selects.
    if (isa<ShuffleVectorInst, InsertElementInst, ExtractElementInst, SelectInst>(I)) {
      if (auto *Sv = dyn_cast<ShuffleVectorInst>(I)) {
        if (!IsHalf(Sv->getType()))
          continue;
        R = B.CreateShuffleVector(AsI16(Sv->getOperand(0)), AsI16(Sv->getOperand(1)), Sv->getShuffleMask());
      } else if (auto *Ie = dyn_cast<InsertElementInst>(I)) {
        if (!IsHalf(Ie->getType()))
          continue;
        R = B.CreateInsertElement(AsI16(Ie->getOperand(0)), AsI16(Ie->getOperand(1)), Ie->getOperand(2));
      } else if (auto *Ee = dyn_cast<ExtractElementInst>(I)) {
        if (!IsHalf(Ee->getType()))
          continue;
        R = B.CreateExtractElement(AsI16(Ee->getVectorOperand()), Ee->getIndexOperand());
      } else {
        auto *Sl = cast<SelectInst>(I);
        if (!IsHalf(Sl->getType()))
          continue;
        R = B.CreateSelect(Sl->getCondition(), AsI16(Sl->getTrueValue()), AsI16(Sl->getFalseValue()));
      }
      R = ToHalf(R);
    }
    // 2. Sign bit operations (never quieten sNaN).
    else if (I->getOpcode() == Instruction::FNeg) {
      R = halfNoSSE2SignOp(B, Ty, 0, I->getOperand(0));
    } else if (ID == Intrinsic::fabs) {
      R = halfNoSSE2SignOp(B, Ty, 1, II->getArgOperand(0));
    } else if (ID == Intrinsic::copysign) {
      R = halfNoSSE2SignOp(B, Ty, 2, II->getArgOperand(0), II->getArgOperand(1));
    } else if (ID == Intrinsic::arithmetic_fence) {
      R = II->getArgOperand(0);
    }
    // 3. Binary arithmetic (plain and constrained).
    else if (isa<BinaryOperator>(I) ||
             ID == Intrinsic::experimental_constrained_fadd ||
             ID == Intrinsic::experimental_constrained_fsub ||
             ID == Intrinsic::experimental_constrained_fmul ||
             ID == Intrinsic::experimental_constrained_fdiv ||
             ID == Intrinsic::experimental_constrained_frem) {
      if (!IsHalf(Ty))
        continue;
      if (I->getOpcode() == Instruction::FAdd || ID == Intrinsic::experimental_constrained_fadd)
        R = BinHelper("half_add", I->getOperand(0), I->getOperand(1));
      else if (I->getOpcode() == Instruction::FSub || ID == Intrinsic::experimental_constrained_fsub) {
        if (OptDbgHalfNoSSE2Mut == 312)
          R = BinHelper("half_add", I->getOperand(0), halfNoSSE2SignOp(B, Ty, 0, I->getOperand(1)));
        else
          R = BinHelper("half_sub", I->getOperand(0), I->getOperand(1));
      } else if (I->getOpcode() == Instruction::FMul || ID == Intrinsic::experimental_constrained_fmul)
        R = BinHelper("half_mul", I->getOperand(0), I->getOperand(1));
      else if (I->getOpcode() == Instruction::FDiv || ID == Intrinsic::experimental_constrained_fdiv)
        R = BinHelper("half_div", I->getOperand(0), I->getOperand(1));
      else if (I->getOpcode() == Instruction::FRem || ID == Intrinsic::experimental_constrained_frem)
        R = BinHelper("half_frem", I->getOperand(0), I->getOperand(1));
    }
    // 4. Unary sqrt and rounding functions (plain and constrained).
    else if (ID == Intrinsic::sqrt || ID == Intrinsic::experimental_constrained_sqrt) {
      R = SqrtHelper(II->getArgOperand(0));
    } else if (ID == Intrinsic::floor || ID == Intrinsic::experimental_constrained_floor) {
      R = UnRoundHelper(0, II->getArgOperand(0));
    } else if (ID == Intrinsic::ceil || ID == Intrinsic::experimental_constrained_ceil) {
      R = UnRoundHelper(1, II->getArgOperand(0));
    } else if (ID == Intrinsic::trunc || ID == Intrinsic::experimental_constrained_trunc) {
      R = UnRoundHelper(2, II->getArgOperand(0));
    } else if (ID == Intrinsic::rint || ID == Intrinsic::experimental_constrained_rint ||
               ID == Intrinsic::nearbyint || ID == Intrinsic::experimental_constrained_nearbyint ||
               ID == Intrinsic::roundeven || ID == Intrinsic::experimental_constrained_roundeven) {
      R = UnRoundHelper(3, II->getArgOperand(0));
    } else if (ID == Intrinsic::round || ID == Intrinsic::experimental_constrained_round) {
      R = UnRoundHelper(4, II->getArgOperand(0));
    }
    // 5. FMA / fmuladd (plain and constrained).
    else if (ID == Intrinsic::fma || ID == Intrinsic::fmuladd ||
             ID == Intrinsic::experimental_constrained_fma ||
             ID == Intrinsic::experimental_constrained_fmuladd) {
      R = FmaHelper(II->getArgOperand(0), II->getArgOperand(1), II->getArgOperand(2));
    }
    // 6. Min / Max of every kind (plain and constrained).
    else if (ID == Intrinsic::minnum || ID == Intrinsic::maxnum ||
             ID == Intrinsic::minimum || ID == Intrinsic::maximum ||
#if LLVM_VERSION_MAJOR >= 20
             ID == Intrinsic::minimumnum || ID == Intrinsic::maximumnum ||
#endif
             ID == Intrinsic::experimental_constrained_minnum ||
             ID == Intrinsic::experimental_constrained_maxnum ||
             ID == Intrinsic::experimental_constrained_minimum ||
             ID == Intrinsic::experimental_constrained_maximum) {
      bool Max = ID == Intrinsic::maxnum || ID == Intrinsic::maximum ||
#if LLVM_VERSION_MAJOR >= 20
                 ID == Intrinsic::maximumnum ||
#endif
                 ID == Intrinsic::experimental_constrained_maxnum ||
                 ID == Intrinsic::experimental_constrained_maximum;
      bool PropNaN = ID == Intrinsic::minimum || ID == Intrinsic::maximum ||
                     ID == Intrinsic::experimental_constrained_minimum ||
                     ID == Intrinsic::experimental_constrained_maximum;
      R = ToHalf(halfNoSSE2MinMaxI16(B, AsI16(II->getArgOperand(0)), AsI16(II->getArgOperand(1)), Max, PropNaN));
    }
    // 7. FPTrunc -> half (plain and constrained).
    else if (isa<FPTruncInst>(I) || ID == Intrinsic::experimental_constrained_fptrunc) {
      if (!IsHalf(Ty))
        continue;
      Value *Src = I->getOperand(0);
      Type *IT = Ty->isVectorTy() ? (Type *)vty(B.getInt16Ty(), asVec(Ty)->getNumElements()) : B.getInt16Ty();
      bool Ok = true;
      Value *Bits = halfNoSSE2Map(B, IT, [&](unsigned K) -> Value * {
        Value *V = halfNoSSE2NarrowScalar(B, F, halfNoSSE2Elem(B, Src, K), /*BFloat=*/false, Why);
        if (!V) {
          Ok = false;
          return PoisonValue::get(B.getInt16Ty());
        }
        return V;
      });
      if (!Ok)
        return I;
      R = ToHalf(Bits);
    }
    // 8. SIToFP / UIToFP -> half (plain and constrained).
    else if (isa<SIToFPInst, UIToFPInst>(I) ||
             ID == Intrinsic::experimental_constrained_sitofp ||
             ID == Intrinsic::experimental_constrained_uitofp) {
      if (!IsHalf(Ty))
        continue;
      bool Unsigned = isa<UIToFPInst>(I) || ID == Intrinsic::experimental_constrained_uitofp;
      Value *Src = I->getOperand(0);
      Type *IT = Ty->isVectorTy() ? (Type *)vty(B.getInt16Ty(), asVec(Ty)->getNumElements()) : B.getInt16Ty();
      bool Ok = true;
      Value *Bits = halfNoSSE2Map(B, IT, [&](unsigned K) -> Value * {
        Value *V = halfNoSSE2FromIntScalar(B, F, halfNoSSE2Elem(B, Src, K), Unsigned, Why);
        if (!V) {
          Ok = false;
          return PoisonValue::get(B.getInt16Ty());
        }
        return V;
      });
      if (!Ok)
        return I;
      R = ToHalf(Bits);
    }
    // 9. FPExt from half -> float/double/x86_fp80 (plain and constrained).
    else if (isa<FPExtInst>(I) || ID == Intrinsic::experimental_constrained_fpext) {
      Value *Src = I->getOperand(0);
      if (!IsHalf(Src->getType()))
        continue;
      Value *ExcArg = ID == Intrinsic::experimental_constrained_fpext ? II->getArgOperand(II->arg_size() - 1) : nullptr;
      Type *DstEl = Ty->getScalarType();
      bool Ok = true;
      R = halfNoSSE2Map(B, Ty, [&](unsigned K) -> Value * {
        Value *V = halfNoSSE2ExtendScalar(B, F, halfNoSSE2Elem(B, AsI16(Src), K), DstEl, ExcArg, Why);
        if (!V) {
          Ok = false;
          return PoisonValue::get(DstEl);
        }
        return V;
      });
      if (!Ok)
        return I;
    }
    // 10. FPToSI / FPToUI / fptosi.sat / fptoui.sat from half (plain and constrained).
    else if (isa<FPToSIInst, FPToUIInst>(I) ||
             ID == Intrinsic::fptosi_sat || ID == Intrinsic::fptoui_sat ||
             ID == Intrinsic::experimental_constrained_fptosi ||
             ID == Intrinsic::experimental_constrained_fptoui) {
      Value *Src = I->getOperand(0);
      if (!IsHalf(Src->getType()))
        continue;
      Value *FV = ExtToFloat(Src);
      if (ID == Intrinsic::experimental_constrained_fptosi || ID == Intrinsic::experimental_constrained_fptoui) {
        CallInst *C = B.CreateCall(swarog_compat::intrinsicDecl(F.getParent(), ID, {Ty, FV->getType()}),
                                   {FV, II->getArgOperand(II->arg_size() - 1)});
        C->addFnAttr(Attribute::StrictFP);
        R = C;
      } else if (ID == Intrinsic::fptosi_sat || ID == Intrinsic::fptoui_sat) {
        R = B.CreateCall(swarog_compat::intrinsicDecl(F.getParent(), ID, {Ty, FV->getType()}), {FV});
      } else {
        R = B.CreateCast(cast<CastInst>(I)->getOpcode(), FV, Ty);
      }
    }
    // 11. FCmp on half (plain and constrained).
    else if (isa<FCmpInst>(I) ||
             ID == Intrinsic::experimental_constrained_fcmp ||
             ID == Intrinsic::experimental_constrained_fcmps) {
      if (!IsHalf(I->getOperand(0)->getType()))
        continue;
      Value *FA = ExtToFloat(I->getOperand(0)), *FB = ExtToFloat(I->getOperand(1));
      if (auto *Cm = dyn_cast<FCmpInst>(I)) {
        R = B.CreateFCmp(Cm->getPredicate(), FA, FB);
      } else {
        CallInst *C = B.CreateCall(swarog_compat::intrinsicDecl(F.getParent(), ID, {FA->getType()}),
                                   {FA, FB, II->getArgOperand(2), II->getArgOperand(3)});
        C->addFnAttr(Attribute::StrictFP);
        R = C;
      }
    }
    // 12. is.fpclass on half -> pure i16 bit test.
    else if (ID == Intrinsic::is_fpclass) {
      if (!IsHalf(II->getArgOperand(0)->getType()))
        continue;
      R = halfNoSSE2IsFPClass(B, AsI16(II->getArgOperand(0)), II->getArgOperand(1));
    }
    // 13. atomicrmw fadd/fsub/fmax/fmin -> cmpxchg loop on i16 bits.
    else if (auto *RMW = dyn_cast<AtomicRMWInst>(I)) {
      if (Ty->isVectorTy()) {
        Why = "vector atomicrmw on half is not supported without SSE2";
        return I;
      }
      auto Op = RMW->getOperation();
      BasicBlock *Head = I->getParent(), *Tail = Head->splitBasicBlock(RMW);
      BasicBlock *Loop = BasicBlock::Create(F.getContext(), "swarog.half.rmw", &F, Tail);
      Head->getTerminator()->setSuccessor(0, Loop);
      B.SetInsertPoint(Head->getTerminator());
      Value *Ptr = RMW->getPointerOperand();
      LoadInst *First = B.CreateAlignedLoad(B.getInt16Ty(), Ptr, RMW->getAlign(), RMW->isVolatile());
      First->setAtomic(AtomicOrdering::Monotonic, RMW->getSyncScopeID());
      B.SetInsertPoint(Loop);
      PHINode *Old = B.CreatePHI(B.getInt16Ty(), 2);
      Value *Val16 = B.CreateBitCast(RMW->getValOperand(), B.getInt16Ty());
      Value *New;
      if (Op == AtomicRMWInst::FAdd)
        New = halfNoSSE2Call(B, F, "half_add", {Old, Val16});
      else if (Op == AtomicRMWInst::FSub)
        New = halfNoSSE2Call(B, F, "half_sub", {Old, Val16});
      else
        New = halfNoSSE2MinMaxI16(B, Old, Val16, /*Max=*/Op == AtomicRMWInst::FMax, /*PropagateNaN=*/false);
      AtomicCmpXchgInst *CX = B.CreateAtomicCmpXchg(
          Ptr, Old, New, RMW->getAlign(), RMW->getOrdering(),
          AtomicCmpXchgInst::getStrongestFailureOrdering(RMW->getOrdering()), RMW->getSyncScopeID());
      CX->setVolatile(RMW->isVolatile());
      Value *Seen = B.CreateExtractValue(CX, 0), *Done = B.CreateExtractValue(CX, 1);
      BasicBlock *Latch = B.GetInsertBlock();
      Old->addIncoming(First, Head);
      Old->addIncoming(Seen, Latch);
      B.CreateCondBr(Done, Tail, Loop);
      B.SetInsertPoint(RMW);
      R = B.CreateBitCast(Seen, Ty);
    }

    if (!R)
      continue;
    I->replaceAllUsesWith(R);
    I->eraseFromParent();
    Changed = true;
  }

  // Safety net: any half computation we did not cover stays refused. Never emit __trunc*hf2.
  if (const Instruction *Left = halfResult(F)) {
    Why = "this half (_Float16) operation is not supported without SSE2 (backend would call __trunc*hf2 returning xmm0 while reading eax)";
    return Left;
  }
  for (Instruction &I : instructions(F)) {
    if (auto *II = dyn_cast<IntrinsicInst>(&I)) {
      StringRef N = II->getCalledFunction()->getName();
      if (II->isAssumeLikeIntrinsic() || N.starts_with("llvm.x86.") || N.starts_with("llvm.dbg.") ||
          N.starts_with("llvm.lifetime.") || N.starts_with("llvm.invariant."))
        continue;
      bool HasH = IsHalf(II->getType());
      for (const Use &U : II->args())
        HasH |= IsHalf(U->getType());
      if (HasH) {
        Why = "this half (_Float16) intrinsic is not supported without SSE2";
        return &I;
      }
    }
  }
  if (Changed) {
#if LLVM_VERSION_MAJOR < 21
    F.getParent()->getOrInsertNamedMetadata(F16bSignMark);
#endif
  }
  return nullptr;
}

// Repairs the same xmm0-vs-eax trap for bfloat16 truncations on targets without SSE2:
// LLVM would call __truncsfbf2 / __truncdfbf2 / __truncxfbf2 / __trunctfbf2 returning in xmm0
// while non-SSE2 code reads eax. Leaves llvm.x86.* intrinsics to f512NeedsSSE2.
static const Instruction *lowerBf16NoSSE2(Function &F, const TargetInfo &, bool &Changed, std::string &Why) {
  auto IsBf = [](Type *T) { return T->getScalarType()->isBFloatTy(); };
  // LLVM 20 to 23 return a bfloat in st(0) there, and the caller then calls __truncsfbf2 and reads eax, while the
  // library gives xmm0: a wrong value without a message. LLVM 18 and 19 stop with an internal error.
  const char *Returned = "LLVM cannot return a bfloat from a function without SSE2; return its bits as an integer";
  if (IsBf(F.getReturnType())) {
    Why = Returned;
    return halfNoSSE2Return(F);
  }
  for (Instruction &I : instructions(F))
    if (auto *CB = dyn_cast<CallBase>(&I); CB && !isa<IntrinsicInst>(CB) && !isa<InlineAsm>(CB->getCalledOperand()) && IsBf(CB->getType())) {
      Why = Returned;
      return CB;
    }
  SmallVector<Instruction *, 8> Ops;
  for (Instruction &I : instructions(F)) {
    if (auto *II = dyn_cast<IntrinsicInst>(&I)) {
      Intrinsic::ID ID = II->getIntrinsicID();
      StringRef N = II->getCalledFunction()->getName();
      if (II->isAssumeLikeIntrinsic() || N.starts_with("llvm.x86.") || N.starts_with("llvm.dbg.") ||
          N.starts_with("llvm.lifetime.") || N.starts_with("llvm.invariant."))
        continue;
      if ((ID == Intrinsic::experimental_constrained_fptrunc && IsBf(I.getType())) ||
          (ID == Intrinsic::experimental_constrained_fpext && IsBf(I.getOperand(0)->getType())) ||
          ((ID == Intrinsic::fabs || ID == Intrinsic::copysign) && IsBf(I.getType())))
        Ops.push_back(&I);
      continue;
    }
    if ((isa<FPTruncInst>(I) && IsBf(I.getType())) ||
        (isa<FPExtInst>(I) && IsBf(I.getOperand(0)->getType())) ||
        (I.getOpcode() == Instruction::FNeg && IsBf(I.getType())))
      Ops.push_back(&I);
  }
  for (Instruction *I : Ops) {
    IRBuilder<> B(I);
    Type *Ty = I->getType();
    auto *II = dyn_cast<IntrinsicInst>(I);
    Intrinsic::ID ID = II ? II->getIntrinsicID() : Intrinsic::not_intrinsic;
    Value *R = nullptr;
    if (I->getOpcode() == Instruction::FNeg) {
      R = halfNoSSE2SignOp(B, Ty, 0, I->getOperand(0));
    } else if (ID == Intrinsic::fabs) {
      R = halfNoSSE2SignOp(B, Ty, 1, II->getArgOperand(0));
    } else if (ID == Intrinsic::copysign) {
      R = halfNoSSE2SignOp(B, Ty, 2, II->getArgOperand(0), II->getArgOperand(1));
    } else if (isa<FPTruncInst>(I) || ID == Intrinsic::experimental_constrained_fptrunc) {
      Value *Src = I->getOperand(0);
      Type *IT = Ty->isVectorTy() ? (Type *)vty(B.getInt16Ty(), asVec(Ty)->getNumElements()) : B.getInt16Ty();
      bool Ok = true;
      Value *Bits = halfNoSSE2Map(B, IT, [&](unsigned K) -> Value * {
        Value *V = halfNoSSE2NarrowScalar(B, F, halfNoSSE2Elem(B, Src, K), /*BFloat=*/true, Why);
        if (!V) {
          Ok = false;
          return PoisonValue::get(B.getInt16Ty());
        }
        return V;
      });
      if (!Ok)
        return I;
      R = B.CreateBitCast(Bits, Ty);
    } else if (isa<FPExtInst>(I) || ID == Intrinsic::experimental_constrained_fpext) {
      Value *Src = I->getOperand(0);
      Type *I16T = Src->getType()->isVectorTy() ? (Type *)vty(B.getInt16Ty(), asVec(Src->getType())->getNumElements())
                                                : B.getInt16Ty();
      Type *I32T = Src->getType()->isVectorTy() ? (Type *)vty(B.getInt32Ty(), asVec(Src->getType())->getNumElements())
                                                : B.getInt32Ty();
      Type *FT = Src->getType()->isVectorTy() ? (Type *)vty(B.getFloatTy(), asVec(Src->getType())->getNumElements())
                                              : B.getFloatTy();
      Value *W = B.CreateShl(B.CreateZExt(B.CreateBitCast(Src, I16T), I32T), ConstantInt::get(I32T, 16));
      Value *FV = B.CreateBitCast(W, FT);
      if (Ty == FT) {
        R = FV;
      } else if (F.hasFnAttribute(Attribute::StrictFP) && ID == Intrinsic::experimental_constrained_fpext) {
        CallInst *C = B.CreateCall(
            swarog_compat::intrinsicDecl(F.getParent(), Intrinsic::experimental_constrained_fpext, {Ty, FT}),
            {FV, II->getArgOperand(II->arg_size() - 1)});
        C->addFnAttr(Attribute::StrictFP);
        R = C;
      } else {
        R = B.CreateFPExt(FV, Ty);
      }
    }
    if (!R)
      continue;
    I->replaceAllUsesWith(R);
    I->eraseFromParent();
    Changed = true;
  }
  // Safety net: refuse any remaining non-x86 computed bfloat result (would call __trunc*bf2).
  for (Instruction &I : instructions(F)) {
    if (!IsBf(I.getType()))
      continue;
    if (isa<BinaryOperator, UnaryOperator, FPTruncInst, SIToFPInst, UIToFPInst>(I) ||
        (isa<AtomicRMWInst>(I) && cast<AtomicRMWInst>(I).getOperation() != AtomicRMWInst::Xchg) ||
        (isa<IntrinsicInst>(I) && [&] {
          auto *II = cast<IntrinsicInst>(&I);
          StringRef N = II->getCalledFunction()->getName();
          return !II->isAssumeLikeIntrinsic() && !N.starts_with("llvm.x86.") && !N.starts_with("llvm.dbg.") &&
                 !N.starts_with("llvm.lifetime.") && !N.starts_with("llvm.invariant.");
        }())) {
      Why = "this bfloat (__bf16) operation is not supported without SSE2 (backend would call __trunc*bf2 returning xmm0 while reading eax)";
      return &I;
    }
  }
  return nullptr;
}
