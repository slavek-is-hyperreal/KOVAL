// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Lowerings: AVX512-FP16 conversions, compares, classification and complex numbers.
// Included by SWARogLower.cpp inside its anonymous namespace, after fp16a.inc (the shared half
// conversions); rules: rules/fp16b.automagicon.
// Method: docs/stage5c-fp16b.md.
//
// Inside these lowerings a half is a lane of i16 until the very end: a half typed select,
// shuffle or compare created here would not be expanded (expandHalfOps has run) and would
// be a library call on targets without F16C.

static cl::opt<int> OptDbgF16bMut(
    "swarog-debug-fp16b-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY (stage 5C fp16b): 240 half to unsigned saturates negative values to 0, 241 "
             "embedded rounding of half to int is nearest, 242 int to half without the clamp to 2^17, 243 int to "
             "half takes nearest for every rounding mode, 244 double to half goes through float, 245 double to "
             "half ignores MXCSR.DAZ, 246 float to half ignores embedded rounding, 247 compare predicate "
             "reduced to 3 bits, 250 complex conjugate forms swapped, 251 "
             "complex product adds +0, 252 masked complex pairs come from a, 253 strict half arithmetic is left to LLVM, "
             "254 integer casts to half are left to LLVM, 255 vectors of half stay in inline asm, 256 strict rint of half is a library call, "
             "257 sign operations on half are left to LLVM"),
    cl::init(0));

// The first N elements.
static Value *f16bLow(IRBuilder<> &B, Value *V, unsigned N) {
  if (nelts(V) == N)
    return V;
  SmallVector<int, 32> Ix;
  for (unsigned I = 0; I < N; ++I)
    Ix.push_back(I);
  return shuf(B, V, V, Ix);
}

// Static rounding of an operation (fp16StaticRc) from the operand at Idx, -1 for none.
static bool f16bRc(Ctx &X, int Idx, int &Rc) {
  Rc = fp16StaticRc(X, Idx < 0 ? nullptr : X.arg(Idx));
  return X.Err.empty();
}

// ---- half to integer ----------------------------------------------------------
// The values rounded to i32 lanes (Rc: -1 MXCSR.RC, 3 also for the truncating forms);
// NaN and infinity give 0x80000000, which no finite half does.
static Value *f16bToI32(Ctx &X, Value *H, int Rc) {
  IRBuilder<> &B = X.B;
  unsigned N = nelts(H);
  if (Rc < 0 || Rc == 3 || X.T.has("sse4.1")) {
    Value *F = fp16ToF32(B, X.T, H);
    Intrinsic::ID Cvt = Rc < 0 ? Intrinsic::x86_sse2_cvtps2dq : Intrinsic::x86_sse2_cvttps2dq;
    return inChunks(B, F, 4, [&](Value *P) -> Value * {
      if (Rc >= 0 && Rc != 3) // roundps with the static mode, then exact
        P = B.CreateCall(swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_sse41_round_ps),
                         {P, B.getInt32(Rc | 8)});
      return B.CreateCall(swarog_compat::intrinsicDecl(&X.M, Cvt), {P});
    });
  }
  // A static mode without SSE4.1: in integers. value = m * 2^e, m < 2^11, -24 <= e <= 5.
  auto *IT = vty(B.getInt32Ty(), N);
  auto C = [&](int64_t V) { return ConstantInt::getSigned(IT, V); };
  Value *U = B.CreateZExt(H, IT);
  Value *Exp = B.CreateAnd(B.CreateLShr(U, C(10)), C(31));
  Value *Frac = B.CreateAnd(U, C(0x3FF));
  Value *ExpZ = B.CreateICmpEQ(Exp, C(0));
  Value *M = B.CreateSelect(ExpZ, Frac, B.CreateOr(Frac, C(0x400)));
  Value *E = B.CreateSub(B.CreateSelect(ExpZ, C(1), Exp), C(25));
  Value *Left = B.CreateICmpSGE(E, C(0));
  Value *Up = B.CreateShl(M, B.CreateSelect(Left, E, C(0)));
  Value *Sh = B.CreateSelect(Left, C(1), B.CreateSub(C(0), E)); // 1..24
  Value *Q = B.CreateLShr(M, Sh);
  Value *Rem = B.CreateAnd(M, B.CreateSub(B.CreateShl(C(1), Sh), C(1)));
  Value *Half = B.CreateShl(C(1), B.CreateSub(Sh, C(1)));
  Value *Neg = B.CreateICmpNE(B.CreateAnd(U, C(0x8000)), C(0));
  Value *Inexact = B.CreateICmpNE(Rem, C(0));
  Value *Inc;
  if (Rc == 0)
    Inc = B.CreateOr(B.CreateICmpUGT(Rem, Half),
                     B.CreateAnd(B.CreateICmpEQ(Rem, Half), B.CreateICmpNE(B.CreateAnd(Q, C(1)), C(0))));
  else
    Inc = B.CreateAnd(Rc == 1 ? Neg : B.CreateNot(Neg), Inexact);
  Value *Mag = B.CreateSelect(Left, Up, B.CreateAdd(Q, B.CreateZExt(Inc, IT)));
  Value *R = B.CreateSelect(Neg, B.CreateSub(C(0), Mag), Mag);
  return B.CreateSelect(B.CreateICmpEQ(Exp, C(31)), C(INT32_MIN), R);
}

// The rounded i32 lanes to the destination: out of range and NaN give the integer
// indefinite value (signed: the smallest integer; unsigned: all ones).
static Value *f16bFromI32(IRBuilder<> &B, Value *R, unsigned W, bool Unsigned) {
  unsigned N = nelts(R);
  auto *IT = vty(B.getInt32Ty(), N);
  auto C = [&](int64_t V) { return ConstantInt::getSigned(IT, V); };
  auto *DT = vty(B.getIntNTy(W), N);
  Value *Neg = B.CreateICmpSLT(R, C(0));
  if (W == 16) {
    Value *Out = Unsigned ? B.CreateICmpUGT(R, C(0xFFFF))
                          : B.CreateOr(B.CreateICmpSLT(R, C(-32768)), B.CreateICmpSGT(R, C(32767)));
    Value *Bad = Unsigned ? C(0xFFFF) : C(0x8000);
    if (Unsigned && OptDbgF16bMut == 240)
      Bad = B.CreateSelect(Neg, C(0), Bad);
    return B.CreateTrunc(B.CreateSelect(Out, Bad, R), DT);
  }
  if (!Unsigned) {
    if (W == 32)
      return R;
    return B.CreateSelect(B.CreateICmpEQ(R, C(INT32_MIN)), ConstantInt::get(DT, 1ull << 63), B.CreateSExt(R, DT));
  }
  Value *Bad = OptDbgF16bMut == 240 ? Constant::getNullValue(DT) : Constant::getAllOnesValue(DT);
  return B.CreateSelect(Neg, Bad, B.CreateZExtOrTrunc(R, DT));
}

// ---- integer to half ----------------------------------------------------------
// An integer beyond +-2^17 overflows half exactly as +-2^17 does, in every mode; up to
// there the conversion to float is exact, so float to half is the only rounding.
static Value *f16bFromInt(Ctx &X, Value *V, bool Unsigned, int Rc) { // <N x iW> -> <N x i16>
  IRBuilder<> &B = X.B;
  unsigned N = nelts(V), W = V->getType()->getScalarSizeInBits();
  auto *IT = vty(B.getInt32Ty(), N);
  if (W == 16)
    V = Unsigned ? B.CreateZExt(V, IT) : B.CreateSExt(V, IT);
  else {
    auto C = [&](int64_t K) { return ConstantInt::getSigned(V->getType(), K); };
    if (OptDbgF16bMut != 242) {
      Value *Max = C(1 << 17), *Min = C(-(1 << 17));
      V = B.CreateSelect(Unsigned ? B.CreateICmpUGT(V, Max) : B.CreateICmpSGT(V, Max), Max, V);
      if (!Unsigned)
        V = B.CreateSelect(B.CreateICmpSLT(V, Min), Min, V);
    }
    if (W == 64)
      V = B.CreateTrunc(V, IT);
  }
  return fp16FromF32(B, X.T, B.CreateSIToFP(V, vty(B.getFloatTy(), N)), OptDbgF16bMut == 243 ? 0 : Rc);
}

// Half lanes merged into the result under the mask, then typed as the call's result.
static Value *f16bMergeHalf(IRBuilder<> &B, Type *ResTy, Value *R, Value *Src, Value *Mask) {
  unsigned N = asVec(ResTy)->getNumElements();
  auto *IT = vty(B.getInt16Ty(), N);
  Value *S = Src ? B.CreateBitCast(Src, IT) : nullptr;
  return B.CreateBitCast(f512Merge(B, IT, R, S, Mask), ResTy);
}
// Scalar forms: element 0 from R (i16 or other scalar) under mask bit 0, else Src's (zero if
// null); the other elements from Upper.
static Value *f16bScalarHalf(IRBuilder<> &B, Type *ResTy, Value *R, Value *Upper, Value *Src, Value *Mask) {
  Value *U = fp16Lanes(B, Upper);
  Value *S = Src ? fp16Lanes(B, Src) : nullptr;
  return B.CreateBitCast(f512Scalar(B, f512Lane0(B, R), U, S, Mask), ResTy);
}

// MUTATION TEST ONLY (241): an embedded rounding of half to integer becomes nearest.
static int f16bDbgRc(int Rc, bool Trunc) { return OptDbgF16bMut == 241 && Rc >= 0 && !Trunc ? 0 : Rc; }

// ---- conversions between half and integers ------------------------------------
static Value *lowerF16bCvtInt(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  CallInst &CI = cast<CallInst>(X.CI);
  StringRef Name = CI.getCalledFunction()->getName();
  Name.consume_front("llvm.x86.");
  Name.consume_front("avx512fp16.");
  Name.consume_front("avx512.");
  bool Masked = Name.consume_front("mask.");
  unsigned Args = CI.arg_size();
  Type *Ty = CI.getType();
  int Rc;
  if (Name.starts_with("sitofp.round.") || Name.starts_with("uitofp.round.")) { // (src, rc)
    if (!f16bRc(X, 1, Rc))
      return nullptr;
    Value *R = f16bFromInt(X, X.arg(0), Name[0] == 'u', Rc);
    return B.CreateBitCast(R, Ty);
  }
  bool Trunc = Name.consume_front("vcvtt");
  if (!Trunc)
    Name.consume_front("vcvt");
  StringRef From = Name.take_until([](char C) { return C == '.'; });
  if (From.starts_with("ph2")) { // (src, passthru, mask[, rc or sae])
    bool Unsigned = From[3] == 'u';
    Rc = 3;
    if (!Trunc && !f16bRc(X, Args == 4 ? 3 : -1, Rc))
      return nullptr;
    Rc = f16bDbgRc(Rc, Trunc);
    unsigned N = asVec(Ty)->getNumElements();
    Value *H = f16bLow(B, fp16Lanes(B, X.arg(0)), N);
    Value *R = f16bFromI32(B, f16bToI32(X, H, Rc), Ty->getScalarSizeInBits(), Unsigned);
    return f512Merge(B, Ty, R, X.arg(1), X.arg(2));
  }
  if (From.starts_with("sh2")) { // (a, rc or sae) -> int
    bool Unsigned = From[3] == 'u';
    Rc = 3;
    if (!Trunc && !f16bRc(X, 1, Rc))
      return nullptr;
    Rc = f16bDbgRc(Rc, Trunc);
    Value *H = f16bLow(B, fp16Lanes(B, X.arg(0)), 1);
    Value *R = f16bFromI32(B, f16bToI32(X, H, Rc), Ty->getScalarSizeInBits(), Unsigned);
    return f512Lane0(B, R);
  }
  if (From.ends_with("2ph") && Masked) { // dq2ph, udq2ph, qq2ph, uqq2ph: (src, passthru, mask)
    if (!f16bRc(X, Args == 4 ? 3 : -1, Rc))
      return nullptr;
    Value *R = f16bFromInt(X, X.arg(0), From[0] == 'u', Rc);
    return f16bMergeHalf(B, Ty, R, X.arg(1), X.arg(2));
  }
  if (From.ends_with("2sh")) { // si2sh, usi2sh, si642sh, usi642sh: (a, int, rc)
    if (!f16bRc(X, 2, Rc))
      return nullptr;
    Value *V = B.CreateInsertElement(PoisonValue::get(vty(X.arg(1)->getType(), 1)), X.arg(1), B.getInt32(0));
    Value *R = f16bFromInt(X, V, From[0] == 'u', Rc);
    return f16bScalarHalf(B, Ty, R, X.arg(0), nullptr, nullptr);
  }
  X.Err = "fp16b: unknown integer conversion";
  return nullptr;
}

// ---- conversions between half and float / double ------------------------------
// Double lanes to half lanes: one rounding, from the double itself. NaN: quieted, the
// payload's top bits. MXCSR.DAZ applies to the source; FTZ does not touch a half result.
static Value *f16bPd2Ph(Ctx &X, Value *D, int Rc) { // <N x double> -> <N x i16>
  IRBuilder<> &B = X.B;
  Value *Csr = readMxcsr(X);
  Value *Mode = Rc < 0 ? f512Rc(B, Csr) : (Value *)B.getInt32(Rc);
  Value *Daz = OptDbgF16bMut == 245 ? (Value *)B.getFalse() : f512Daz(B, Csr);
  if (OptDbgF16bMut == 244) // MUTATION TEST ONLY: rounds twice
    return fp16FromF32(B, X.T, B.CreateFPTrunc(D, vty(B.getFloatTy(), nelts(D))), Rc);
  return inChunks(B, D, 2, [&](Value *P) -> Value * {
    F512L L(B, nelts(P));
    F512Val V = f512Decode(L, B.CreateBitCast(P, L.I64), F512Double, Daz);
    Value *R = f512Round(L, V.Sign, V.Mag, V.Exp, F512Half, Mode);
    Value *Sign = L.sel(V.Sign, L.C(0x8000), L.C(0));
    R = L.sel(V.IsInf, B.CreateOr(Sign, L.C(0x7C00)), R);
    R = L.sel(V.IsNaN, B.CreateOr(B.CreateOr(Sign, L.C(0x7E00)), B.CreateLShr(V.Frac, L.C(42))), R);
    return B.CreateTrunc(R, vty(B.getInt16Ty(), L.N));
  });
}

static Value *lowerF16bCvtFp(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  CallInst &CI = cast<CallInst>(X.CI);
  StringRef Name = CI.getCalledFunction()->getName();
  Name.consume_front("llvm.x86.avx512fp16.mask.vcvt");
  unsigned Args = CI.arg_size();
  Type *Ty = CI.getType();
  int Rc = -1;
  auto Narrow = [&](Value *A, int RcHere) -> Value * { // float or double lanes to half lanes
    if (A->getType()->getScalarType()->isDoubleTy())
      return f16bPd2Ph(X, A, RcHere);
    if (OptDbgF16bMut == 246)
      RcHere = -1;
    // MXCSR.DAZ on the source, written out: the optimizer computes with a denormal it knows (finding 5.1)
    if (!X.T.has("f16c"))
      A = dazPs(B, A, f512Daz(B, readMxcsr(X)));
    return fp16FromF32(B, X.T, A, RcHere);
  };
  if (Name.starts_with("sh2ss.") || Name.starts_with("sh2sd.")) { // (a, b, src, mask, sae)
    Value *H = f16bLow(B, fp16Lanes(B, X.arg(1)), 1);
    Value *R = f512Lane0(B, fp16ToF32(B, X.T, H));
    Type *El = Ty->getScalarType();
    if (El->isDoubleTy())
      R = B.CreateFPExt(R, El);
    return f512Scalar(B, R, X.arg(0), X.arg(2), X.arg(3));
  }
  if (Name.starts_with("ss2sh.") || Name.starts_with("sd2sh.")) { // (a, b, src, mask, rc)
    if (!f16bRc(X, 4, Rc))
      return nullptr;
    Value *R = Narrow(f16bLow(B, X.arg(1), 1), Rc);
    if (!R)
      return nullptr;
    return f16bScalarHalf(B, Ty, R, X.arg(0), X.arg(2), X.arg(3));
  }
  if (Name.starts_with("ph2")) { // ph2psx, ph2pd: (src, passthru, mask[, sae])
    unsigned N = asVec(Ty)->getNumElements();
    Value *R = fp16ToF32(B, X.T, f16bLow(B, fp16Lanes(B, X.arg(0)), N));
    if (Ty->getScalarType()->isDoubleTy())
      R = B.CreateFPExt(R, Ty);
    return f512Merge(B, Ty, R, X.arg(1), X.arg(2));
  }
  // ps2phx, pd2ph: (src, passthru, mask[, rc])
  if (!f16bRc(X, Args == 4 ? 3 : -1, Rc))
    return nullptr;
  Value *R = Narrow(X.arg(0), Rc);
  if (!R)
    return nullptr;
  return f16bMergeHalf(B, Ty, R, X.arg(1), X.arg(2));
}

// ---- compares (classification: lowerF512Special of float512.inc) ---------------
// The predicates are those of vcmpps (CmpPred); bit 4 only chooses which NaNs signal.
// Packed compares with a predicate arrive as fcmp on half, not as an intrinsic.
static Value *lowerF16bCmp(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  StringRef Name = cast<CallInst>(X.CI).getCalledFunction()->getName();
  uint64_t Imm;
  if (!constImm(X, 2, "compare", Imm))
    return nullptr;
  CmpInst::Predicate P = CmpPred[Imm & (OptDbgF16bMut == 247 ? 7 : 15)];
  if (Name.contains(".mask.cmp.ph.")) { // Rust: (a, b, predicate, mask[, sae]) -> <N x i1>
    Value *A = fp16ToF32(B, X.T, fp16Lanes(B, X.arg(0))), *Bv = fp16ToF32(B, X.T, fp16Lanes(B, X.arg(1)));
    return B.CreateAnd(B.CreateFCmp(P, A, Bv), f512Mask(B, X.arg(3), nelts(A)));
  }
  auto Lane = [&](unsigned K) {
    return f512Lane0(B, fp16ToF32(B, X.T, f16bLow(B, fp16Lanes(B, X.arg(K)), 1)));
  };
  Value *C = B.CreateFCmp(P, Lane(0), Lane(1));
  if (!Name.ends_with(".vcomi.sh")) // mask.cmp.sh: (a, b, predicate, mask, sae) -> i8
    C = B.CreateAnd(C, f512Lane0(B, f512Mask(B, X.arg(3), 1)));
  return B.CreateZExt(C, X.CI.getType()); // vcomi.sh: (a, b, predicate, sae) -> i32
}

// ---- complex numbers (vf[c]mulcph/csh, vf[c]maddcph/csh) -----------------------
// SDM Vol. 2C VFCMADDCPH/VFMADDCPH: two fused steps, each rounded to half. A pair is
// (real, imaginary); c is the addend (the destination), for the products there is none:
//   t.re = a.re * b.re + c.re           t.im = a.im * b.re + c.im
//   r.re = t.re -/+ a.im * b.im         r.im = t.im +/- a.re * b.im     (vfmul / vfcmul)
// Every step is the fused core of float512.inc (f512FmaHalfCore), so it chooses among NaNs as
// an FMA does: the factor from a, the one from b, the addend. The first step of a product is a
// plain multiplication: its addend is a zero of the product's own sign, which changes nothing,
// also for a zero under any rounding. NegP (<N x i1>) negates the product: the sign of b's
// factor is flipped, except in a NaN, which is never negated.
static Value *f16bFma(IRBuilder<> &B, Value *A, Value *Bv, Value *C, Value *NegP, Value *Mode) {
  auto K = [&](uint16_t V) { return ConstantInt::get(A->getType(), V); };
  if (NegP) {
    Value *Flip = B.CreateAnd(NegP, B.CreateICmpULE(B.CreateAnd(Bv, K(0x7FFF)), K(0x7C00)));
    Bv = B.CreateSelect(Flip, B.CreateXor(Bv, K(0x8000)), Bv);
  }
  if (!C)
    C = OptDbgF16bMut == 251 ? (Value *)K(0) : B.CreateAnd(B.CreateXor(A, Bv), K(0x8000));
  Value *V[3] = {A, Bv, C};
  return f512FmaHalfCore(B, V, false, false, false, nullptr, Mode);
}

static Value *lowerF16bComplex(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  CallInst &CI = cast<CallInst>(X.CI);
  StringRef Name = CI.getCalledFunction()->getName();
  Name.consume_front("llvm.x86.avx512fp16.");
  bool Zeroing = Name.consume_front("maskz.");
  if (!Zeroing)
    Name.consume_front("mask.");
  bool Conj = Name.starts_with("vfc");
  bool Add = Name.contains("madd");
  bool Scalar = Name.ends_with(".csh");
  unsigned Args = CI.arg_size();
  // (a, b, c or src, mask[, rc])
  int Rc;
  if (!f16bRc(X, Args == 5 ? 4 : -1, Rc))
    return nullptr;
  Value *Mode = Rc < 0 ? f512Rc(B, readMxcsr(X)) : (Value *)B.getInt32(Rc);
  Type *Ty = CI.getType();
  unsigned Pairs = asVec(Ty)->getNumElements();
  auto *Words = vty(B.getInt16Ty(), 2 * Pairs);
  Value *A = B.CreateBitCast(X.arg(0), Words), *Bv = B.CreateBitCast(X.arg(1), Words);
  Value *Cv = B.CreateBitCast(X.arg(2), Words);
  unsigned Lanes = Scalar ? 2 : 2 * Pairs;
  Value *Res = PoisonValue::get(Words);
  SmallVector<Value *, 4> Parts;
  for (unsigned At = 0; At < Lanes; At += 8) {
    unsigned N = std::min(Lanes - At, 8u);
    auto Pick = [&](Value *V, function_ref<unsigned(unsigned)> Ix) {
      SmallVector<int, 8> M;
      for (unsigned I = 0; I < N; ++I)
        M.push_back(At + Ix(I));
      return shuf(B, V, V, M);
    };
    auto Same = [](unsigned I) { return I; };
    auto Re = [](unsigned I) { return I & ~1u; };
    auto Im = [](unsigned I) { return I | 1u; };
    auto Swap = [](unsigned I) { return I ^ 1u; };
    SmallVector<Constant *, 8> Signs;
    for (unsigned I = 0; I < N; ++I)
      Signs.push_back(B.getInt1(((I & 1) != 0) == (Conj != (OptDbgF16bMut == 250))));
    Value *T = f16bFma(B, Pick(A, Same), Pick(Bv, Re), Add ? Pick(Cv, Same) : nullptr, nullptr, Mode);
    Value *R = f16bFma(B, Pick(A, Swap), Pick(Bv, Im), T, ConstantVector::get(Signs), Mode);
    Parts.push_back(R);
  }
  for (unsigned P = 0; P < Parts.size(); ++P)
    for (unsigned I = 0; I < nelts(Parts[P]); ++I)
      Res = B.CreateInsertElement(Res, B.CreateExtractElement(Parts[P], I), 8 * P + I);
  // masked pairs: from c (vfmadd), from src (vfmul), or zero
  Value *Keep = Zeroing ? Constant::getNullValue(Words) : OptDbgF16bMut == 252 ? A : Cv;
  Value *Out = B.CreateBitCast(Res, Ty);
  Value *KeepF = B.CreateBitCast(Keep, Ty);
  Value *M = f512Mask(B, X.arg(3), Pairs);
  if (Scalar) { // the upper 96 bits come from a
    Value *E = B.CreateSelect(f512Lane0(B, M), f512Lane0(B, Out), f512Lane0(B, KeepF));
    return B.CreateInsertElement(B.CreateBitCast(X.arg(0), Ty), E, B.getInt32(0));
  }
  return B.CreateSelect(M, Out, KeepF);
}

// ---- casts, strict arithmetic and inline asm in code compiled for AVX512-FP16 -----------
// C code compiled for AVX512-FP16 has one instruction for each of these; below it LLVM uses
// conversion functions of the run-time library (which know neither MXCSR.DAZ nor, on i386, its
// rounding) or, for unsigned integers, a wrong sequence (LLVM 18 and 19 on Ivy Bridge).

// fptrunc double to half (also the constrained one): vcvtsd2sh, vcvtpd2ph.
static Value *lowerF16bTruncDouble(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  Value *V = X.arg(0);
  if (!V->getType()->isVectorTy())
    V = X.B.CreateInsertElement(PoisonValue::get(vty(V->getType(), 1)), V, X.B.getInt32(0));
  return fp16Value(X.B, f16bPd2Ph(X, V, -1), X.CI.getType());
}

// Integer to half: clamped, then exact in float, so the conversion to half is the only rounding
// and a zero is +0. In default code without F16C the last step stays an fptrunc, which the
// vectorizer knows and expandHalfOps writes in integers.
static Value *f16bIntCast(IRBuilder<> &B, const TargetInfo &T, Value *V, bool Unsigned, Type *Ty, bool Strict) {
  Type *Src = V->getType(), *I32 = B.getInt32Ty();
  unsigned W = Src->getScalarSizeInBits();
  if (auto *VT = dyn_cast<FixedVectorType>(Src))
    I32 = vty(I32, VT->getNumElements());
  if (W <= 18)
    V = Unsigned ? B.CreateZExt(V, I32) : B.CreateSExt(V, I32);
  else {
    auto C = [&](int64_t K) { return ConstantInt::getSigned(Src, K); };
    Value *Max = C(1 << 17), *Min = C(-(1 << 17));
    V = B.CreateSelect(Unsigned ? B.CreateICmpUGT(V, Max) : B.CreateICmpSGT(V, Max), Max, V);
    if (!Unsigned)
      V = B.CreateSelect(B.CreateICmpSLT(V, Min), Min, V);
    V = B.CreateSExtOrTrunc(V, I32); // 19 to 31 bits: the sign; an unsigned value is at most 2^17 here
  }
  Type *FT = Src->isVectorTy() ? (Type *)vty(B.getFloatTy(), nelts(V)) : B.getFloatTy();
  Value *F = B.CreateSIToFP(V, FT);
  // With F16C the last step is the instruction itself: InstCombine joins sitofp and fptrunc to one
  // cast to half again, which is what LLVM gets wrong. (Such a loop is then not vectorized.)
  if (!Strict && !T.has("f16c"))
    return B.CreateFPTrunc(F, Ty);
  if (!Src->isVectorTy())
    F = B.CreateInsertElement(PoisonValue::get(vty(FT, 1)), F, B.getInt32(0));
  return fp16Value(B, fp16FromF32(B, T, F, -1), Ty);
}

// The first instruction of F that computes with half values (not one that only moves them).
static const Instruction *f16bComputes(const Function &F) {
  auto Half = [](Type *T) { return T->getScalarType()->isHalfTy(); };
  for (const Instruction &I : instructions(F)) {
    if (!Half(I.getType()) && !llvm::any_of(I.operands(), [&](const Use &U) { return Half(U->getType()); }))
      continue;
    if (isa<UnaryOperator, BinaryOperator, FCmpInst, FPExtInst, FPTruncInst, SIToFPInst, UIToFPInst, FPToSIInst, FPToUIInst>(I))
      return &I;
    if (auto *II = dyn_cast<IntrinsicInst>(&I))
      if (!II->getCalledFunction()->getName().starts_with("llvm.x86.") && !II->isAssumeLikeIntrinsic())
        return &I;
  }
  return nullptr;
}

// An inline asm with vectors of half: the same with vectors of i16 (no register class takes a
// vector of half without AVX512-FP16). Also as an invoke (a throwing asm in C++) or a callbr (asm goto).
static void f16bAsm(CallBase &CB) {
  auto *Asm = cast<InlineAsm>(CB.getCalledOperand());
  auto Vec = [](Type *T) { return isa<FixedVectorType>(T) && T->getScalarType()->isHalfTy(); };
  auto As = [&](Type *T) { return Vec(T) ? (Type *)vty(Type::getInt16Ty(T->getContext()), asVec(T)->getNumElements()) : T; };
  IRBuilder<> B(&CB);
  Type *Ret = CB.getType(), *NewRet = As(Ret);
  if (auto *St = dyn_cast<StructType>(Ret)) {
    SmallVector<Type *, 4> E;
    for (Type *T : St->elements())
      E.push_back(As(T));
    NewRet = StructType::get(St->getContext(), E, St->isPacked());
  }
  SmallVector<Type *, 8> P;
  for (unsigned I = 0; I < CB.arg_size(); ++I) {
    CB.setArgOperand(I, B.CreateBitCast(CB.getArgOperand(I), As(CB.getArgOperand(I)->getType())));
    P.push_back(CB.getArgOperand(I)->getType());
  }
  auto *FT = FunctionType::get(NewRet, P, false);
  CB.setCalledOperand(InlineAsm::get(FT, std::string(Asm->getAsmString()), std::string(Asm->getConstraintString()),
                                     Asm->hasSideEffects(), Asm->isAlignStack(), Asm->getDialect(), Asm->canThrow()));
  CB.mutateFunctionType(FT); // also the type of the result
  if (Ret == NewRet)
    return;
  SmallVector<Use *, 8> Uses;
  for (Use &U : CB.uses())
    Uses.push_back(&U);
  // the result in its old type, right behind the call; behind a terminator on the edge of each use
  auto Old = [&](Instruction *At) -> Value * {
    IRBuilder<> A(At);
    auto *St = dyn_cast<StructType>(Ret);
    if (!St)
      return A.CreateBitCast(&CB, Ret);
    Value *R = PoisonValue::get(St);
    for (unsigned K = 0; K < St->getNumElements(); ++K)
      R = A.CreateInsertValue(R, A.CreateBitCast(A.CreateExtractValue(&CB, K), St->getElementType(K)), K);
    return R;
  };
  if (!CB.isTerminator()) {
    Value *R = Old(CB.getNextNode());
    for (Use *U : Uses)
      U->set(R);
    return;
  }
  for (Use *U : Uses) {
    auto *I = cast<Instruction>(U->getUser());
    auto *Phi = dyn_cast<PHINode>(I);
    if (Phi && Phi->getIncomingBlock(*U) == CB.getParent()) { // used on the edge itself: a block of its own there
      BasicBlock *From = CB.getParent(), *To = Phi->getParent();
      BasicBlock *Edge = BasicBlock::Create(CB.getContext(), "swarog.asm", From->getParent(), To);
      Instruction *Br = IRBuilder<>(Edge).CreateBr(To);
      for (unsigned K = 0; K < CB.getNumSuccessors(); ++K)
        if (CB.getSuccessor(K) == To)
          CB.setSuccessor(K, Edge);
      for (PHINode &Q : To->phis())
        Q.replaceIncomingBlockWith(From, Edge);
      U->set(Old(Br));
    } else {
      U->set(Old(Phi ? Phi->getIncomingBlock(*U)->getTerminator() : I));
    }
  }
}

// The constrained intrinsic CI on half, written with float operands; null to leave it. With
// F16C the backend does that by itself, without a second rounding that could be seen.
static Value *f16bStrict(ConstrainedFPIntrinsic &CI, const TargetInfo &T) {
  IRBuilder<> B(&CI);
  Type *Ty = CI.getType();
  bool HalfRes = Ty->getScalarType()->isHalfTy();
  Intrinsic::ID ID = CI.getIntrinsicID();
  if (ID == Intrinsic::experimental_constrained_sitofp || ID == Intrinsic::experimental_constrained_uitofp)
    return f16bIntCast(B, T, CI.getArgOperand(0), ID == Intrinsic::experimental_constrained_uitofp, Ty, true);
  // conversions and the fused forms have rules (halfKey)
  if (ID == Intrinsic::experimental_constrained_fptrunc || ID == Intrinsic::experimental_constrained_fpext ||
      ID == Intrinsic::experimental_constrained_fma || ID == Intrinsic::experimental_constrained_fmuladd || T.has("f16c"))
    return nullptr;
  auto Arith = [&](Fp16Op Op) {
    Value *A = fp16Lanes(B, CI.getArgOperand(0));
    Value *Bv = Op == Fp16Op::Sqrt ? nullptr : fp16Lanes(B, CI.getArgOperand(1));
    return fp16Value(B, fp16Arith(B, T, Op, A, Bv, -1), Ty);
  };
  switch (ID) {
  case Intrinsic::experimental_constrained_fadd: return Arith(Fp16Op::Add);
  case Intrinsic::experimental_constrained_fsub: return Arith(Fp16Op::Sub);
  case Intrinsic::experimental_constrained_fmul: return Arith(Fp16Op::Mul);
  case Intrinsic::experimental_constrained_fdiv: return Arith(Fp16Op::Div);
  case Intrinsic::experimental_constrained_sqrt: return Arith(Fp16Op::Sqrt);
  default: break;
  }
  // compares, half to integer, rounding to integral, min and max: on the exact float values
  auto Wide = [&](Type *From) {
    return From->isVectorTy() ? (Type *)vty(B.getFloatTy(), asVec(From)->getNumElements()) : B.getFloatTy();
  };
  SmallVector<Value *, 4> Args;
  SmallVector<Type *, 2> Over;
  if (HalfRes)
    Over.push_back(Wide(Ty));
  else if (ID == Intrinsic::experimental_constrained_fptosi || ID == Intrinsic::experimental_constrained_fptoui)
    Over.push_back(Ty);
  for (Value *A : CI.args()) {
    if (A->getType()->getScalarType()->isHalfTy()) {
      Value *F = fp16ToF32(B, T, fp16Lanes(B, A));
      A = A->getType()->isVectorTy() ? F : f512Lane0(B, F);
      if (!HalfRes && (Over.empty() || Over.back() != A->getType()))
        Over.push_back(A->getType());
    }
    Args.push_back(A);
  }
  // to an integral value: the ordinary intrinsic, which has a rule on targets without SSE4.1. The strict
  // one would be a library call there, and on i386 that reads the x87 rounding mode (finding 5.5).
  Intrinsic::ID Plain = ID == Intrinsic::experimental_constrained_rint        ? Intrinsic::rint
                        : ID == Intrinsic::experimental_constrained_nearbyint ? Intrinsic::nearbyint
                        : ID == Intrinsic::experimental_constrained_floor     ? Intrinsic::floor
                        : ID == Intrinsic::experimental_constrained_ceil      ? Intrinsic::ceil
                        : ID == Intrinsic::experimental_constrained_trunc     ? Intrinsic::trunc
                        : ID == Intrinsic::experimental_constrained_round     ? Intrinsic::round
                        : ID == Intrinsic::experimental_constrained_roundeven ? Intrinsic::roundeven
                                                                              : Intrinsic::not_intrinsic;
  if (Plain != Intrinsic::not_intrinsic && !T.has("sse4.1") && OptDbgF16bMut != 256) {
    Value *F = B.CreateUnaryIntrinsic(Plain, Args[0]);
    if (!Ty->isVectorTy())
      F = B.CreateInsertElement(PoisonValue::get(vty(B.getFloatTy(), 1)), F, B.getInt32(0));
    return fp16Value(B, fp16FromF32(B, T, F, -1), Ty);
  }
  switch (ID) {
  case Intrinsic::experimental_constrained_fcmp:
  case Intrinsic::experimental_constrained_fcmps:
  case Intrinsic::experimental_constrained_fptosi:
  case Intrinsic::experimental_constrained_fptoui:
  case Intrinsic::experimental_constrained_floor:
  case Intrinsic::experimental_constrained_ceil:
  case Intrinsic::experimental_constrained_trunc:
  case Intrinsic::experimental_constrained_round:
  case Intrinsic::experimental_constrained_roundeven:
  case Intrinsic::experimental_constrained_rint:
  case Intrinsic::experimental_constrained_nearbyint:
  case Intrinsic::experimental_constrained_minnum:
  case Intrinsic::experimental_constrained_maxnum:
  case Intrinsic::experimental_constrained_minimum:
  case Intrinsic::experimental_constrained_maximum: break;
  default: return nullptr; // a function of the math library: as without the pass
  }
  CallInst *Op = B.CreateCall(swarog_compat::intrinsicDecl(CI.getModule(), ID, Over), Args);
  Op->addFnAttr(Attribute::StrictFP);
  if (!HalfRes)
    return Op;
  Value *F = Op;
  if (!Ty->isVectorTy())
    F = B.CreateInsertElement(PoisonValue::get(vty(B.getFloatTy(), 1)), F, B.getInt32(0));
  return fp16Value(B, fp16FromF32(B, T, F, -1), Ty);
}

// The sign operations of a half (fneg, fabs, copysign; scalar, or a vector that fills no register) only change or move a bit, and AVX512-FP16 does so.
// Without it LLVM 16 to 20 computes them through float, which quiets a signalling NaN (finding 6.2). Written in
// integers at the end of the optimizer: InstCombine makes such a sign operation also from the program's own
// integers, and turns ours back, so the mask is hidden from a second optimizer (link-time optimization).
// Modules with a function compiled for AVX512-FP16 carry the mark; other code stays as LLVM does it.
#if LLVM_VERSION_MAJOR < 21
constexpr const char *F16bSignMark = "swarog.half.sign";
static bool f16bSignBits(Module &M) {
  if (!M.getNamedMetadata(F16bSignMark) || OptDbgF16bMut == 257)
    return false;
  SmallVector<Instruction *, 16> Ops;
  for (Function &F : M)
    for (Instruction &I : instructions(F)) {
      auto *II = dyn_cast<IntrinsicInst>(&I);
      Intrinsic::ID ID = II ? II->getIntrinsicID() : Intrinsic::not_intrinsic;
      auto *VT = dyn_cast<FixedVectorType>(I.getType());
      if (I.getType()->getScalarType()->isHalfTy() && !(VT && VT->getNumElements() % 8 == 0) && (I.getOpcode() == Instruction::FNeg || ID == Intrinsic::fabs || ID == Intrinsic::copysign))
        Ops.push_back(&I);
    }
  for (Instruction *I : Ops) {
    IRBuilder<> B(I);
    Type *I16 = B.getInt16Ty(), *I32 = B.getInt32Ty();
    Value *Sign = B.CreateCall(InlineAsm::get(FunctionType::get(I32, {I32}, false), "", "=r,0", false), {B.getInt32(0x8000)});
    Sign = B.CreateTrunc(Sign, I16);
    if (auto *VT = dyn_cast<FixedVectorType>(I->getType())) {
      Sign = B.CreateVectorSplat(VT->getNumElements(), Sign);
      I16 = Sign->getType();
    }
    Value *V = B.CreateBitCast(I->getOperand(0), I16), *R;
    if (I->getOpcode() == Instruction::FNeg)
      R = B.CreateXor(V, Sign);
    else {
      R = B.CreateAnd(V, B.CreateNot(Sign));
      if (cast<IntrinsicInst>(I)->getIntrinsicID() == Intrinsic::copysign)
        R = B.CreateOr(R, B.CreateAnd(B.CreateBitCast(I->getOperand(1), I16), Sign));
    }
    I->replaceAllUsesWith(B.CreateBitCast(R, I->getType()));
    I->eraseFromParent();
  }
  return !Ops.empty();
}
#endif

// V, an fneg, fabs or copysign (also one of another) of widened half values, as the same operation on the halves; null
// when it is something else. Test only when B is null.
static Value *f16bNarrowSign(IRBuilder<> *B, Value *V, Type *Half) {
  if (auto *E = dyn_cast<FPExtInst>(V))
    return E->getOperand(0)->getType() == Half ? E->getOperand(0) : nullptr;
  auto *I = dyn_cast<Instruction>(V);
  auto *II = dyn_cast<IntrinsicInst>(V);
  Intrinsic::ID ID = II ? II->getIntrinsicID() : Intrinsic::not_intrinsic;
  if (!I || (I->getOpcode() != Instruction::FNeg && ID != Intrinsic::fabs && ID != Intrinsic::copysign))
    return nullptr;
  Value *X = f16bNarrowSign(B, I->getOperand(0), Half);
  Value *Y = X && ID == Intrinsic::copysign ? f16bNarrowSign(B, I->getOperand(1), Half) : X;
  if (!X || !Y || !B)
    return X && Y ? V : nullptr;
  return ID == Intrinsic::fabs ? (Value *)B->CreateUnaryIntrinsic(ID, X)
         : ID == Intrinsic::copysign ? (Value *)B->CreateBinaryIntrinsic(ID, X, Y) : B->CreateFNeg(X);
}

// clang writes -fabs(x) on half as an fneg between two conversions. The optimizer of a native build joins the three;
// here the conversions are lowered before it runs, and they quiet a signalling NaN. (Strict code: they stay, as in
// the native build.)
static bool f16bJoinSigns(Function &F) {
  SmallVector<FPTruncInst *, 8> Ops;
  for (Instruction &I : instructions(F))
    if (auto *C = dyn_cast<FPTruncInst>(&I); C && C->getType()->getScalarType()->isHalfTy() &&
                                             !isa<FPExtInst>(C->getOperand(0)) && f16bNarrowSign(nullptr, C->getOperand(0), C->getType()))
      Ops.push_back(C);
  for (FPTruncInst *C : Ops) {
    IRBuilder<> B(C);
    C->replaceAllUsesWith(f16bNarrowSign(&B, C->getOperand(0), C->getType()));
    C->eraseFromParent();
  }
  return !Ops.empty();
}

// Runs before expandHalfOps on a function compiled for AVX512-FP16 whose target lacks it.
// True when it changed something.
static bool f16bFixFunction(Function &F, const TargetInfo &T) {
  bool Changed = f16bJoinSigns(F);
  SmallVector<Instruction *, 16> Ops;
  auto HalfVec = [](Type *Ty) {
    auto Is = [](Type *E) { return E->isVectorTy() && E->getScalarType()->isHalfTy(); };
    if (auto *St = dyn_cast<StructType>(Ty))
      return llvm::any_of(St->elements(), Is);
    return Is(Ty);
  };
  auto Half = [](Type *Ty) { return Ty->getScalarType()->isHalfTy(); };
  for (Instruction &I : instructions(F)) {
    bool On = Half(I.getType()) || llvm::any_of(I.operands(), [&](const Use &U) { return Half(U->getType()); });
    if (isa<SIToFPInst, UIToFPInst>(I) ? Half(I.getType()) && OptDbgF16bMut != 254
        : isa<ConstrainedFPIntrinsic>(I) ? On && OptDbgF16bMut != 253
                                         : false)
      Ops.push_back(&I);
    else if (auto *CI = dyn_cast<CallBase>(&I); CI && isa<InlineAsm>(CI->getCalledOperand()) && OptDbgF16bMut != 255 &&
             (HalfVec(CI->getType()) || llvm::any_of(CI->args(), [&](const Use &U) { return HalfVec(U->getType()); })))
      Ops.push_back(&I);
  }
  for (Instruction *I : Ops) {
    if (auto *CI = dyn_cast<CallBase>(I); CI && isa<InlineAsm>(CI->getCalledOperand())) {
      f16bAsm(*CI);
      Changed = true;
      continue;
    }
    IRBuilder<> B(I);
    Value *R = isa<CastInst>(I) ? f16bIntCast(B, T, I->getOperand(0), isa<UIToFPInst>(I), I->getType(), false)
                                : f16bStrict(*cast<ConstrainedFPIntrinsic>(I), T);
    if (!R)
      continue;
    I->replaceAllUsesWith(R);
    I->eraseFromParent();
    Changed = true;
  }
  return Changed;
}
