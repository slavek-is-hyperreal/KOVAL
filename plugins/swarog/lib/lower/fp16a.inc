// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Lowerings: AVX512-FP16, the common base and the arithmetic. Included by SWARogLower.cpp
// inside its anonymous namespace, after float512.inc; rules: rules/fp16a.automagicon.
// The functions the other FP16 packages may use are described at the top of
// docs/stage5c-fp16a.md.

static cl::opt<std::string> OptFp16Mul(
    "swarog-fp16-mul", cl::init(""), cl::Hidden,
    cl::desc("half multiply on targets without F16C: float (default: faster in the trial) or int (16-bit lanes)"));

// ---- lanes ------------------------------------------------------------------
// half or <N x half> (also a 16-bit integer view of them) to <N x i16>, N = 1 for a scalar.
static Value *fp16Lanes(IRBuilder<> &B, Value *V) {
  unsigned N = V->getType()->isVectorTy() ? asVec(V->getType())->getNumElements() : 1;
  return B.CreateBitCast(V, vty(B.getInt16Ty(), N));
}
// <N x i16> back to Ty (half, <N x half> or an integer of the same size).
static Value *fp16Value(IRBuilder<> &B, Value *I, Type *Ty) {
  if (!Ty->isVectorTy())
    I = B.CreateExtractElement(I, B.getInt32(0));
  return B.CreateBitCast(I, Ty);
}
static Constant *fp16C(Value *Like, uint64_t V) { return ConstantInt::get(Like->getType(), V); }
static Value *fp16IsNaN(IRBuilder<> &B, Value *H) {
  return B.CreateICmpUGT(B.CreateAnd(H, fp16C(H, 0x7fff)), fp16C(H, 0x7c00));
}

// ---- MXCSR.RC ----------------------------------------------------------------
// MXCSR.RC at the insert point, as i32 (0 nearest even, 1 down, 2 up, 3 toward zero).
static Value *fp16Rc(IRBuilder<> &B) {
  Function *F = B.GetInsertBlock()->getParent();
  IRBuilder<> EB(&*F->getEntryBlock().getFirstInsertionPt());
  AllocaInst *Slot = EB.CreateAlloca(B.getInt32Ty(), nullptr, "swarog.mxcsr");
  B.CreateCall(swarog_compat::intrinsicDecl(F->getParent(), Intrinsic::x86_sse_stmxcsr), {Slot});
  return f512Rc(B, B.CreateLoad(B.getInt32Ty(), Slot));
}
// The rounding operand of an instruction: -1 for "current direction" (bit 2), else the static
// mode 0..3. A null Arg is the current direction.
static int fp16StaticRc(Ctx &X, Value *Arg) {
  if (!Arg)
    return -1;
  auto *C = dyn_cast<ConstantInt>(Arg);
  if (!C) {
    X.Err = "the rounding operand must be a constant";
    return -1;
  }
  uint64_t V = C->getZExtValue();
  return (V & 4) ? -1 : int(V & 3);
}
static Value *fp16RcValue(IRBuilder<> &B, int Rc) { return Rc < 0 ? fp16Rc(B) : (Value *)B.getInt32(Rc); }

// ---- half to float -------------------------------------------------------------
// <N x i16> half to <N x float> as vcvtph2ps: exact, a signalling NaN quieted, DAZ and FTZ
// without effect.
static Value *fp16ToF32(IRBuilder<> &B, const TargetInfo &T, Value *H) {
  unsigned N = nelts(H);
  if (T.has("f16c"))
    return B.CreateFPExt(B.CreateBitCast(H, vty(B.getHalfTy(), N)), vty(B.getFloatTy(), N));
  return inChunks(B, H, 4, [&](Value *P) { return halfToFloat4(B, P); });
}

// ---- float to half -------------------------------------------------------------
// In integers and float operations with exact results, so MXCSR.RC cannot reach it except
// through Mode, and no per-lane variable shift is needed. Like vcvtps2ph, a denormal float
// source reads as zero under MXCSR.DAZ (the subnormal path multiplies it first).
static Value *fp16RoundInt(IRBuilder<> &B, Value *F, Value *Mode) {
  unsigned N = nelts(F);
  Type *I32 = vty(B.getInt32Ty(), N), *FT = vty(B.getFloatTy(), N);
  auto C = [&](uint32_t V) { return ConstantInt::get(I32, V); };
  auto Splat = [&](Value *S) { return B.CreateVectorSplat(N, S); };
  if (OptDbgFp16aMut == 210)
    Mode = B.getInt32(0);
  Value *U = B.CreateBitCast(F, I32);
  Value *Sign = B.CreateAnd(U, C(0x80000000u)), *Abs = B.CreateXor(U, Sign);
  Value *Neg = B.CreateICmpNE(Sign, C(0));
  Value *Near = Splat(B.CreateICmpEQ(Mode, B.getInt32(0)));
  Value *UpMag = B.CreateOr(B.CreateAnd(Splat(B.CreateICmpEQ(Mode, B.getInt32(2))), B.CreateNot(Neg)),
                            B.CreateAnd(Splat(B.CreateICmpEQ(Mode, B.getInt32(1))), Neg));
  // normal results: a carry out of the fraction goes into the exponent by itself
  Value *Lsb = OptDbgFp16aMut == 211 ? (Value *)C(1) : B.CreateAnd(B.CreateLShr(Abs, C(13)), C(1));
  Value *Bias = B.CreateSelect(Near, B.CreateAdd(C(0xfff), Lsb), B.CreateSelect(UpMag, C(0x1fff), C(0)));
  Value *R = B.CreateSub(B.CreateLShr(B.CreateAdd(Abs, Bias), C(13)), C(112u << 10));
  // results below 2^-14: |x| * 2^24 is the significand with its fraction; both are exact
  Value *IsSub = B.CreateICmpULT(Abs, C(0x38800000));
  Value *Y = B.CreateFMul(B.CreateBitCast(B.CreateSelect(IsSub, Abs, C(0)), FT), ConstantFP::get(FT, 0x1p24));
  Value *Q = B.CreateFPToSI(Y, I32);
  Value *Rem = B.CreateFSub(Y, B.CreateSIToFP(Q, FT));
  Value *Half = ConstantFP::get(FT, 0.5), *Zero = ConstantFP::getZero(FT);
  Value *Odd = B.CreateICmpNE(B.CreateAnd(Q, C(1)), C(0));
  Value *UpNear = B.CreateOr(B.CreateFCmpOGT(Rem, Half), B.CreateAnd(B.CreateFCmpOEQ(Rem, Half), Odd));
  Value *UpDir = OptDbgFp16aMut == 212 ? B.CreateFCmpOGT(Rem, Half) : B.CreateFCmpONE(Rem, Zero);
  Value *Up = B.CreateSelect(Near, UpNear, B.CreateAnd(UpMag, UpDir));
  R = B.CreateSelect(IsSub, B.CreateAdd(Q, B.CreateZExt(Up, I32)), R);
  // too large, infinity, NaN
  Value *Over = B.CreateSelect(B.CreateOr(Near, UpMag), C(0x7c00), C(0x7bff));
  R = B.CreateSelect(B.CreateICmpUGE(Abs, C(0x47800000)), Over, R);
  R = B.CreateSelect(B.CreateICmpEQ(Abs, C(0x7f800000)), C(0x7c00), R);
  Value *NaN = B.CreateOr(B.CreateAnd(B.CreateLShr(Abs, C(13)), C(0x3ff)), C(0x7e00));
  R = B.CreateSelect(B.CreateICmpUGT(Abs, C(0x7f800000)), NaN, R);
  R = B.CreateOr(R, B.CreateLShr(Sign, C(16)));
  return B.CreateTrunc(R, vty(B.getInt16Ty(), N));
}

// <N x float> to <N x i16> half as vcvtps2ph does it. Rc: 0..3 static, -1 MXCSR.RC at run
// time. With F16C on the target the instruction itself.
static Value *fp16FromF32(IRBuilder<> &B, const TargetInfo &T, Value *F, int Rc) {
  unsigned N = nelts(F);
  if (!T.has("f16c"))
    return fp16RoundInt(B, F, fp16RcValue(B, Rc));
  Module *M = B.GetInsertBlock()->getModule();
  unsigned K = N >= 8 ? 8 : 4;
  Intrinsic::ID ID = K == 8 ? Intrinsic::x86_vcvtps2ph_256 : Intrinsic::x86_vcvtps2ph_128;
  unsigned Imm = OptDbgFp16aMut == 210 ? 0 : Rc < 0 ? 4 : unsigned(Rc);
  return inChunks(B, F, K, [&](Value *P) -> Value * {
    Value *R = B.CreateCall(swarog_compat::intrinsicDecl(M, ID), {P, B.getInt32(Imm)});
    if (K == 8)
      return R;
    return shuf(B, R, R, {0, 1, 2, 3});
  });
}

// ---- NaN operands ---------------------------------------------------------------
// R with the NaN rules of the FP16 instructions: the first NaN operand, quieted; a NaN that
// comes from numbers (inf - inf, 0 * inf, 0/0, sqrt of a negative) is the default NaN 0xFE00.
// Ops in the order of priority, <N x i16>.
static Value *fp16NaNs(IRBuilder<> &B, Value *R, ArrayRef<Value *> Ops) {
  R = B.CreateSelect(fp16IsNaN(B, R), fp16C(R, 0xfe00), R);
  for (unsigned I = Ops.size(); I--;) {
    Value *V = Ops[OptDbgFp16aMut == 216 ? Ops.size() - 1 - I : I];
    R = B.CreateSelect(fp16IsNaN(B, V), B.CreateOr(V, fp16C(V, 0x200)), R);
  }
  return R;
}

// ---- multiply in 16-bit lanes ------------------------------------------------------
// The second way of the trial (docs/stage5c-fp16a.md), for targets without F16C: <N x i16> times <N x i16>, rounded once by Mode, without a
// conversion to float and without per-lane variable shifts.
static Value *fp16MulInt(IRBuilder<> &B, Value *A, Value *Bv, Value *Mode) {
  unsigned N = nelts(A);
  Type *Ty = A->getType(), *I32 = vty(B.getInt32Ty(), N);
  auto C = [&](unsigned V) { return ConstantInt::get(Ty, uint16_t(V)); };
  auto Sel = [&](Value *Cond, Value *T, Value *E) { return B.CreateSelect(Cond, T, E); };
  auto Splat = [&](Value *S) { return B.CreateVectorSplat(N, S); };
  // significand with its leading bit at 10 and the exponent that goes with it
  auto Norm = [&](Value *H, Value *&Sig, Value *&E) {
    Value *Ef = B.CreateAnd(B.CreateLShr(H, C(10)), C(31)), *Fr = B.CreateAnd(H, C(0x3ff));
    Value *Den = B.CreateICmpEQ(Ef, C(0));
    Sig = Sel(Den, Fr, B.CreateOr(Fr, C(0x400)));
    E = Sel(Den, C(1), Ef);
    for (unsigned K : {8u, 4u, 2u, 1u}) {
      Value *Low = B.CreateICmpULT(Sig, C(1u << (11 - K)));
      Sig = Sel(Low, B.CreateShl(Sig, C(K)), Sig);
      E = Sel(Low, B.CreateSub(E, C(K)), E);
    }
  };
  Value *Sa, *Ea, *Sb, *Eb;
  Norm(A, Sa, Ea);
  Norm(Bv, Sb, Eb);
  // P = Sa * Sb in [2^20, 2^22): Q = P >> 10 and, left aligned in Rem, the ten bits below
  Value *Xa = B.CreateShl(Sa, C(5)), *Xb = B.CreateShl(Sb, C(1));
  Value *Lo = B.CreateMul(Xa, Xb);
  Value *Wide = B.CreateMul(B.CreateZExt(Xa, I32), B.CreateZExt(Xb, I32));
  Value *Q = B.CreateTrunc(B.CreateLShr(Wide, ConstantInt::get(I32, 16)), Ty); // pmulhuw
  Value *Top = B.CreateICmpUGE(Q, C(2048));
  Value *Rem = Sel(Top, B.CreateOr(B.CreateLShr(Lo, C(1)), B.CreateShl(Q, C(15))), Lo);
  Q = Sel(Top, B.CreateLShr(Q, C(1)), Q);
  Value *E = B.CreateAdd(B.CreateSub(B.CreateAdd(Ea, Eb), C(15)), B.CreateZExt(Top, Ty));
  // a subnormal result: shift right by 1 - E (12 is already far enough), keeping the sticky bit
  Value *Sh = B.CreateBinaryIntrinsic(Intrinsic::smax, B.CreateSub(C(1), E), C(0));
  Sh = B.CreateBinaryIntrinsic(Intrinsic::smin, Sh, C(12));
  for (unsigned K : {8u, 4u, 2u, 1u}) {
    Value *On = B.CreateICmpNE(B.CreateAnd(Sh, C(K)), C(0));
    Value *Lost = B.CreateZExt(B.CreateICmpNE(B.CreateAnd(Rem, C((1u << K) - 1)), C(0)), Ty);
    Value *Nr = B.CreateOr(B.CreateLShr(Rem, C(K)), Lost);
    if (OptDbgFp16aMut != 213)
      Nr = B.CreateOr(Nr, B.CreateShl(Q, C(16 - K))); // the bits that leave Q
    Rem = Sel(On, Nr, Rem);
    Q = Sel(On, B.CreateLShr(Q, C(K)), Q);
  }
  E = B.CreateBinaryIntrinsic(Intrinsic::smax, E, C(1));
  E = B.CreateBinaryIntrinsic(Intrinsic::smin, E, C(31));
  Value *Sign = B.CreateAnd(B.CreateXor(A, Bv), C(0x8000));
  Value *Neg = B.CreateICmpNE(Sign, C(0));
  Value *Near = Splat(B.CreateICmpEQ(Mode, B.getInt32(0)));
  Value *UpMag = B.CreateOr(B.CreateAnd(Splat(B.CreateICmpEQ(Mode, B.getInt32(2))), B.CreateNot(Neg)),
                            B.CreateAnd(Splat(B.CreateICmpEQ(Mode, B.getInt32(1))), Neg));
  Value *Odd = B.CreateAnd(Q, C(1));
  Value *UpNear = B.CreateICmpUGT(B.CreateBinaryIntrinsic(Intrinsic::uadd_sat, Rem, Odd), C(0x8000));
  Value *Up = Sel(Near, UpNear, B.CreateAnd(UpMag, B.CreateICmpNE(Rem, C(0))));
  Value *R = B.CreateAdd(B.CreateAdd(B.CreateShl(B.CreateSub(E, C(1)), C(10)), Q), B.CreateZExt(Up, Ty));
  Value *Over = Sel(B.CreateOr(Near, UpMag), C(0x7c00), C(0x7bff));
  R = Sel(B.CreateICmpUGE(R, C(0x7c00)), Over, R);
  Value *Aa = B.CreateAnd(A, C(0x7fff)), *Ab = B.CreateAnd(Bv, C(0x7fff));
  Value *ZeroA = B.CreateICmpEQ(Aa, C(0)), *ZeroB = B.CreateICmpEQ(Ab, C(0));
  Value *InfA = B.CreateICmpEQ(Aa, C(0x7c00)), *InfB = B.CreateICmpEQ(Ab, C(0x7c00));
  Value *Zero = B.CreateOr(ZeroA, ZeroB), *Inf = B.CreateOr(InfA, InfB);
  R = Sel(Zero, C(0), R);
  R = Sel(Inf, C(0x7c00), R);
  R = B.CreateOr(R, Sign);
  R = Sel(B.CreateAnd(Zero, Inf), C(0xfe00), R);
  return fp16NaNs(B, R, {A, Bv});
}

// ---- add, sub, mul, div, sqrt ---------------------------------------------------
enum class Fp16Op { Add, Sub, Mul, Div, Sqrt };

// <N x i16> in and out, one correct rounding (Rc: 0..3 static, -1 MXCSR.RC), NaN, signed
// zero and denormals as the FP16 instructions; DAZ and FTZ have no effect. Sqrt ignores Bv.
//
// The float operation in between may run in any rounding mode, also the one the compiler
// folds constants with: a sum and a product of halves are exact in float (see below); an
// inexact quotient is more than one float ulp away from every half and half midpoint; so is
// an inexact root, except that it can lie just below a midpoint (sqrt(4094/1024) is 2^-24
// below 4095/2048) and round up onto it, which is undone. So only the last step, to half,
// rounds. No float value here is a denormal.
static Value *fp16Arith(IRBuilder<> &B, const TargetInfo &T, Fp16Op Op, Value *A, Value *Bv, int Rc) {
  unsigned N = nelts(A);
  if (Op == Fp16Op::Mul && !T.has("f16c") && OptFp16Mul == "int")
    return fp16MulInt(B, A, Bv, fp16RcValue(B, Rc));
  Type *I32 = vty(B.getInt32Ty(), N), *FT = vty(B.getFloatTy(), N);
  auto C = [&](uint32_t V) { return ConstantInt::get(I32, V); };
  Value *Fa = fp16ToF32(B, T, A), *Fb = Op == Fp16Op::Sqrt ? nullptr : fp16ToF32(B, T, Bv);
  Value *F = nullptr, *Invalid = nullptr;
  switch (Op) {
  case Fp16Op::Add:
  case Fp16Op::Sub: {
    if (Op == Fp16Op::Sub)
      Fb = B.CreateFNeg(Fb);
    // An operand below 2^-12 of the other one's binade only says on which side of the other
    // the sum lies. Any such value rounds alike, so it becomes 2^-13 of that binade, with
    // which the float sum is exact (at most 23 significant bits).
    Value *Ia = B.CreateBitCast(Fa, I32), *Ib = B.CreateBitCast(Fb, I32);
    Value *Aa = B.CreateAnd(Ia, C(0x7fffffff)), *Ab = B.CreateAnd(Ib, C(0x7fffffff));
    auto Tiny = [&](Value *Small, Value *Abs, Value *Big) {
      if (OptDbgFp16aMut == 214)
        return Small;
      Value *Exp = B.CreateAnd(Big, C(0x7f800000));
      Value *Is = B.CreateAnd(B.CreateICmpSLT(Abs, B.CreateSub(Exp, C(12u << 23))), B.CreateICmpNE(Abs, C(0)));
      Value *To = B.CreateOr(B.CreateAnd(Small, C(0x80000000u)), B.CreateSub(Exp, C(13u << 23)));
      return B.CreateSelect(Is, To, Small);
    };
    F = B.CreateFAdd(B.CreateBitCast(Tiny(Ia, Aa, Ab), FT), B.CreateBitCast(Tiny(Ib, Ab, Aa), FT));
    break;
  }
  case Fp16Op::Mul:
    F = B.CreateFMul(Fa, Fb);
    break;
  case Fp16Op::Div: {
    // 0/0 is set in integers and never divided: where LLVM (18 to 23) knows that a lane of both
    // operands is zero it takes the quotient for zero, not for a NaN
    // (TargetLowering::SimplifyDemandedVectorElts), and the lane came out as 0.
    auto Zero = [&](Value *H) { return B.CreateICmpEQ(B.CreateAnd(H, fp16C(H, 0x7fff)), fp16C(H, 0)); };
    if (OptDbgFp16aMut != 224) {
      Invalid = B.CreateAnd(Zero(A), Zero(Bv));
      Fb = B.CreateSelect(Invalid, ConstantFP::get(FT, 1.0), Fb);
    }
    F = B.CreateFDiv(Fa, Fb);
    break;
  }
  case Fp16Op::Sqrt:
    F = B.CreateUnaryIntrinsic(Intrinsic::sqrt, Fa);
    // No root of a half is a midpoint between two halves (the 12 bits of one squared need
    // more than 11), so a float root that is one was rounded up onto it.
    if (OptDbgFp16aMut != 220) {
      Value *I = B.CreateBitCast(F, I32);
      Value *Mid = B.CreateICmpEQ(B.CreateAnd(I, C(0x1fff)), C(0x1000));
      F = B.CreateBitCast(B.CreateSub(I, B.CreateZExt(Mid, I32)), FT);
    }
    break;
  }
  Value *R = fp16FromF32(B, T, F, Rc);
  if (Op == Fp16Op::Add || Op == Fp16Op::Sub) {
    // the sign of an exact zero: the common sign of the two terms, else minus only when
    // rounding down (the float operation may have used another mode)
    Value *Sa = B.CreateAnd(A, fp16C(A, 0x8000)), *Sb = B.CreateAnd(Bv, fp16C(Bv, 0x8000));
    if (Op == Fp16Op::Sub)
      Sb = B.CreateXor(Sb, fp16C(Sb, 0x8000));
    Value *Down = B.CreateVectorSplat(N, B.CreateICmpEQ(fp16RcValue(B, Rc), B.getInt32(1)));
    Value *Mixed = B.CreateSelect(Down, fp16C(A, 0x8000), fp16C(A, 0));
    Value *Zs = B.CreateSelect(B.CreateICmpEQ(Sa, Sb), Sa, Mixed);
    Value *Zero = B.CreateICmpEQ(B.CreateAnd(R, fp16C(R, 0x7fff)), fp16C(R, 0));
    if (OptDbgFp16aMut != 215)
      R = B.CreateSelect(Zero, Zs, R);
  }
  if (Invalid)
    R = B.CreateSelect(Invalid, fp16C(R, 0xfe00), R);
  if (Op == Fp16Op::Sqrt)
    return fp16NaNs(B, R, {A});
  return fp16NaNs(B, R, {A, Bv});
}

// ---- min, max ----------------------------------------------------------------------
// The second operand, unchanged (also a signalling NaN), when either is a NaN or both are
// zeros; on the bits, so that DAZ, FTZ and the conversions cannot touch a value.
static Value *fp16MinMax(IRBuilder<> &B, Value *A, Value *Bv, bool Max) {
  // half as a signed integer in the same order (both zeros give 0)
  auto Key = [&](Value *H) {
    Value *Mag = B.CreateAnd(H, fp16C(H, 0x7fff));
    return B.CreateSelect(B.CreateICmpSLT(H, fp16C(H, 0)), B.CreateNeg(Mag), Mag);
  };
  Value *Take = Max ? B.CreateICmpSGT(Key(A), Key(Bv)) : B.CreateICmpSLT(Key(A), Key(Bv));
  Value *AnyNaN = B.CreateOr(fp16IsNaN(B, A), fp16IsNaN(B, Bv));
  if (OptDbgFp16aMut == 218)
    return B.CreateSelect(B.CreateOr(Take, AnyNaN), A, Bv);
  return B.CreateSelect(B.CreateAnd(Take, B.CreateNot(AnyNaN)), A, Bv);
}

// ---- add, sub, mul, div, sqrt, min, max as llvm.x86.avx512fp16.* ---------------------
// clang writes the packed forms of the current direction as generic IR (above); the named
// ones are those with embedded rounding, the 512-bit ones, min and max and the scalars:
//   <op>.ph.512 (a, b, rc), sqrt.ph.512 (a, rc), min/max.ph.128/256 (a, b) and .512 (a, b, sae)
//   mask.<op>.sh.round and mask.sqrt.sh (a, b, src, k, rc): element 0, the rest from a
static Value *lowerFp16aArith(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  CallInst &CI = cast<CallInst>(X.CI);
  StringRef Name = CI.getCalledFunction()->getName();
  Name.consume_front("llvm.x86.avx512fp16.");
  bool Scalar = Name.consume_front("mask.");
  StringRef Op = Name.take_until([](char C) { return C == '.'; });
  bool MinMax = Op == "min" || Op == "max", Sqrt = Op == "sqrt";
  Value *A = X.arg(0), *Bv = Scalar || !Sqrt ? X.arg(1) : nullptr;
  int Rc = -1;
  if (!MinMax && (Scalar || Name.contains(".512"))) {
    Rc = fp16StaticRc(X, X.arg(CI.arg_size() - 1));
    if (!X.Err.empty())
      return nullptr;
    if (OptDbgFp16aMut == 219)
      Rc = -1;
  }
  Value *Ia = fp16Lanes(B, A), *Ib = Bv ? fp16Lanes(B, Bv) : nullptr;
  if (Scalar) { // only element 0 is computed
    Ia = shuf(B, Ia, Ia, {0});
    Ib = shuf(B, Ib, Ib, {0});
    if (Sqrt)
      Ia = Ib;
  }
  Value *R;
  if (MinMax)
    R = fp16MinMax(B, Ia, Ib, Op == "max");
  else {
    Fp16Op O = Op == "add"   ? Fp16Op::Add
               : Op == "sub" ? Fp16Op::Sub
               : Op == "mul" ? Fp16Op::Mul
               : Op == "div" ? Fp16Op::Div
                             : Fp16Op::Sqrt;
    R = fp16Arith(B, X.T, O, Ia, Ib, Rc);
  }
  Type *Ty = CI.getType();
  if (!Scalar)
    return fp16Value(B, R, Ty);
  Value *Upper = fp16Lanes(B, A), *Src = fp16Lanes(B, X.arg(2));
  R = f512Scalar(B, B.CreateExtractElement(R, B.getInt32(0)), Upper, Src, X.arg(3));
  return fp16Value(B, R, Ty);
}

// ---- fused multiply-add by name ----------------------------------------------------
//   vfmadd.ph.512 (a, b, c, rc), vfmadd.f16 (a, b, c, rc), vfmaddsub.ph.128/256 (a, b, c)
//   and .512 (a, b, c, rc): even lanes a*b-c, odd lanes a*b+c. Everything else of the family
//   (masks, the other negations) clang writes as fneg and select around these and llvm.fma.
static Value *lowerFp16aFma(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  CallInst &CI = cast<CallInst>(X.CI);
  int Rc = fp16StaticRc(X, CI.arg_size() > 3 ? X.arg(3) : nullptr);
  if (!X.Err.empty())
    return nullptr;
  if (OptDbgFp16aMut == 219)
    Rc = -1;
  bool Neg[3] = {false, false, false};
  Value *V[3];
  for (int I = 0; I < 3; ++I)
    V[I] = fp16Lanes(B, f512StripFNeg(B, X.arg(I), Neg[I]));
  Value *Alt = nullptr;
  if (CI.getCalledFunction()->getName().contains("vfmaddsub")) {
    SmallVector<Constant *, 32> Lane;
    for (unsigned I = 0, N = nelts(V[0]); I < N; ++I)
      Lane.push_back(B.getInt1((I & 1) == (OptDbgFp16aMut == 221)));
    Alt = ConstantVector::get(Lane);
  }
  Value *R = f512FmaHalfCore(B, V, Neg[0], Neg[1], Neg[2], Alt, fp16RcValue(B, Rc));
  return fp16Value(B, R, CI.getType());
}

// ---- rcp, rsqrt ----------------------------------------------------------------------
// Intel gives only an error bound for vrcpph and vrsqrtph. Intel SDE returns, for every one of
// the 65536 inputs, rcp14/rsqrt14 of the value as a float, rounded to half with ties away from
// zero (measured 2026-12-23); that is what is done here, with the integer rcp14 of the AVX-512
// float forms. MXCSR has no effect. packed (a, src, mask); scalar (a, b, src, mask).
static Value *lowerFp16aApprox(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  StringRef Name = cast<CallInst>(X.CI).getCalledFunction()->getName();
  bool Sqrt = Name.contains(".rsqrt."), Scalar = Name.ends_with(".sh");
  Value *H = fp16Lanes(B, X.arg(Scalar ? 1 : 0));
  if (Scalar)
    H = shuf(B, H, H, {0});
  unsigned N = nelts(H);
  F512L L(B, N);
  Type *I32 = vty(B.getInt32Ty(), N);
  auto C = [&](uint32_t V) { return ConstantInt::get(I32, V); };
  Value *F = B.CreateBitCast(fp16ToF32(B, X.T, H), I32);
  Value *R = f512Approx(L, B.CreateZExt(F, L.I64), F512Single, Sqrt, B.getFalse(), B.getFalse());
  R = B.CreateTrunc(R, I32);
  Value *Sign = B.CreateAnd(B.CreateLShr(R, C(16)), C(0x8000)), *Abs = B.CreateAnd(R, C(0x7fffffff));
  // normal results; a carry out of the fraction goes into the exponent
  Value *Half = C(OptDbgFp16aMut == 222 ? 0xfff : 0x1000);
  Value *Q = B.CreateSub(B.CreateLShr(B.CreateAdd(Abs, Half), C(13)), C(112u << 10));
  // subnormal results: |x| * 2^24 + 1/2, truncated (both steps exact where they decide)
  Value *IsSub = B.CreateICmpULT(Abs, C(0x38800000));
  Type *FT = vty(B.getFloatTy(), N);
  Value *Y = B.CreateFMul(B.CreateBitCast(B.CreateSelect(IsSub, Abs, C(0)), FT), ConstantFP::get(FT, 0x1p24));
  Value *T = B.CreateFPToSI(Y, I32);
  Value *Up = B.CreateFCmpOGE(B.CreateFSub(Y, B.CreateSIToFP(T, FT)), ConstantFP::get(FT, 0.5));
  Q = B.CreateSelect(IsSub, B.CreateAdd(T, B.CreateZExt(Up, I32)), Q);
  Q = B.CreateSelect(B.CreateICmpUGE(Abs, C(0x477ff000)), C(0x7c00), Q);
  Value *NaN = B.CreateOr(B.CreateAnd(B.CreateLShr(Abs, C(13)), C(0x3ff)), C(0x7e00));
  Q = B.CreateSelect(B.CreateICmpUGT(Abs, C(0x7f800000)), NaN, Q);
  Value *V = B.CreateTrunc(B.CreateOr(Q, Sign), vty(B.getInt16Ty(), N));
  Type *Ty = X.CI.getType();
  if (Scalar)
    V = f512Scalar(B, B.CreateExtractElement(V, B.getInt32(0)), fp16Lanes(B, X.arg(0)), fp16Lanes(B, X.arg(2)),
                   X.arg(3));
  else
    V = f512Merge(B, fp16Lanes(B, X.arg(1))->getType(), V, fp16Lanes(B, X.arg(1)), X.arg(2));
  return fp16Value(B, V, Ty);
}

// ---- generic half operations without F16C -----------------------------------------
// Called by expandHalfOps (target without F16C, function compiled for it): the arithmetic,
// square root and reductions of half values. Without this the backend calls a conversion
// function of the run-time library for every element. Returns null to leave I to the caller.
static Value *fp16Generic(Instruction &I, const TargetInfo &T) {
  IRBuilder<> B(&I);
  if (auto *Bo = dyn_cast<BinaryOperator>(&I)) {
    Fp16Op Op;
    switch (Bo->getOpcode()) {
    case Instruction::FAdd: Op = Fp16Op::Add; break;
    case Instruction::FSub: Op = Fp16Op::Sub; break;
    case Instruction::FMul: Op = Fp16Op::Mul; break;
    case Instruction::FDiv: Op = Fp16Op::Div; break;
    default: return nullptr;
    }
    Value *R = fp16Arith(B, T, Op, fp16Lanes(B, Bo->getOperand(0)), fp16Lanes(B, Bo->getOperand(1)), -1);
    return fp16Value(B, R, I.getType());
  }
  auto *II = dyn_cast<IntrinsicInst>(&I);
  if (II && II->getIntrinsicID() == Intrinsic::sqrt) {
    Value *V = fp16Lanes(B, II->getArgOperand(0));
    return fp16Value(B, fp16Arith(B, T, Fp16Op::Sqrt, V, nullptr, -1), I.getType());
  }
  return nullptr;
}

// The reductions of half vectors become shuffles and element operations (which fp16Generic
// and expandHalfOps then handle): the halves of the vector are combined until one element is
// left, the tree the backend uses for a reassociable reduction. Without "reassoc" a sum or
// product is taken in element order.
static void fp16ExpandReductions(Function &F) {
  SmallVector<IntrinsicInst *, 4> Ops;
  for (Instruction &I : instructions(F))
    if (auto *II = dyn_cast<IntrinsicInst>(&I))
      switch (II->getIntrinsicID()) {
      case Intrinsic::vector_reduce_fadd:
      case Intrinsic::vector_reduce_fmul:
      case Intrinsic::vector_reduce_fmax:
      case Intrinsic::vector_reduce_fmin:
        if (II->getType()->isHalfTy())
          Ops.push_back(II);
        break;
      default: break;
      }
  for (IntrinsicInst *II : Ops) {
    IRBuilder<> B(II);
    Intrinsic::ID ID = II->getIntrinsicID();
    bool Sum = ID == Intrinsic::vector_reduce_fadd, Prod = ID == Intrinsic::vector_reduce_fmul;
    Value *V = II->getArgOperand(Sum || Prod ? 1 : 0);
    auto Step = [&](Value *A, Value *Bv) -> Value * {
      if (Sum)
        return B.CreateFAdd(A, Bv);
      if (Prod)
        return B.CreateFMul(A, Bv);
      // minnum/maxnum: the other operand when one is a NaN
      Value *Take = B.CreateOr(ID == Intrinsic::vector_reduce_fmax ? B.CreateFCmpOGT(A, Bv) : B.CreateFCmpOLT(A, Bv),
                               B.CreateFCmpUNO(Bv, Bv));
      return B.CreateSelect(Take, A, Bv);
    };
    Value *R;
    if ((Sum || Prod) && (!II->hasAllowReassoc() || OptDbgFp16aMut == 217)) {
      R = II->getArgOperand(0);
      for (unsigned E = 0; E < nelts(V); ++E)
        R = Step(R, B.CreateExtractElement(V, B.getInt32(E)));
    } else {
      Value *Rest = nullptr; // the last element of every odd length (finding 5.2)
      for (unsigned N = nelts(V); N > 1; N /= 2) {
        if (N % 2 && OptDbgFp16aMut != 225) {
          Value *Last = B.CreateExtractElement(V, B.getInt32(N - 1));
          Rest = Rest ? Step(Rest, Last) : Last;
          --N;
        }
        SmallVector<int, 16> Low, High;
        for (unsigned E = 0; E < N / 2; ++E) {
          Low.push_back(E);
          High.push_back(N / 2 + E);
        }
        V = Step(shuf(B, V, V, Low), shuf(B, V, V, High));
      }
      R = B.CreateExtractElement(V, B.getInt32(0));
      if (Rest)
        R = Step(R, Rest);
      if (Sum || Prod)
        R = Step(II->getArgOperand(0), R);
    }
    II->replaceAllUsesWith(R);
    II->eraseFromParent();
  }
}
