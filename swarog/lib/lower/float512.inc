// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Lowerings: floating point: FP16 and half fixes, AVX-512 arithmetic, conversions and special functions.
// Included by SWARogLower.cpp inside its anonymous namespace; rules: rules/float512.automagicon.
// Method: docs/stage5b-float512.md.

// ---- integer floating point core -------------------------------------------
// Values are lanes of <N x i64>: (-1)^Sign * Mag * 2^Exp. Bits lost below the lowest
// bit of Mag are jammed into it ("sticky"); that is exact for rounding as long as at
// least two bits lie between the sticky bit and the rounding position, which every
// caller keeps (Mag normalised with its leading bit at 60 or above when bits were lost).
struct F512L {
  IRBuilder<> &B;
  unsigned N;
  Type *I64, *I1;
  F512L(IRBuilder<> &B, unsigned N) : B(B), N(N), I64(vty(B.getInt64Ty(), N)), I1(vty(B.getInt1Ty(), N)) {}
  Constant *C(uint64_t V) { return ConstantInt::get(I64, V); }
  Value *no() { return ConstantInt::getFalse(I1); }
  Value *sel(Value *Cond, Value *A, Value *Bv) { return B.CreateSelect(Cond, A, Bv); }
  Value *eq(Value *A, uint64_t V) { return B.CreateICmpEQ(A, C(V)); }
  Value *ne(Value *A, uint64_t V) { return B.CreateICmpNE(A, C(V)); }
  Value *lz(Value *A) { return B.CreateBinaryIntrinsic(Intrinsic::ctlz, A, B.getFalse()); }
  Value *lowMask(Value *Sh) { return B.CreateSub(B.CreateShl(C(1), Sh), C(1)); } // Sh < 64
};

struct F512Fmt {
  unsigned P, E; // precision with the implicit bit, exponent bits
  unsigned width() const { return P + E; }
  uint64_t bias() const { return (1ull << (E - 1)) - 1; }
  uint64_t expMax() const { return (1ull << E) - 1; }
  uint64_t inf() const { return expMax() << (P - 1); }
  uint64_t sign() const { return 1ull << (width() - 1); }
  uint64_t quiet() const { return 1ull << (P - 2); }
  uint64_t defaultNaN() const { return sign() | inf() | quiet(); }
};
static const F512Fmt F512Half = {11, 5}, F512Single = {24, 8}, F512Double = {53, 11};

// A decoded operand: fields, class flags and the finite value (Sign, Mag, Exp).
struct F512Val {
  Value *Bits, *Sign, *ExpF, *Frac, *Mag, *Exp, *IsNaN, *IsInf, *IsZero, *IsDen, *IsSNaN;
};
// Daz: scalar i1 or null; a denormal then reads as a zero of its sign.
static F512Val f512Decode(F512L &L, Value *Bits, const F512Fmt &F, Value *Daz = nullptr) {
  IRBuilder<> &B = L.B;
  F512Val V;
  V.Sign = L.ne(B.CreateAnd(Bits, L.C(F.sign())), 0);
  V.ExpF = B.CreateAnd(B.CreateLShr(Bits, L.C(F.P - 1)), L.C(F.expMax()));
  V.Frac = B.CreateAnd(Bits, L.C((1ull << (F.P - 1)) - 1));
  V.IsDen = B.CreateAnd(L.eq(V.ExpF, 0), L.ne(V.Frac, 0));
  if (Daz) {
    Value *Z = B.CreateAnd(V.IsDen, B.CreateVectorSplat(L.N, Daz));
    V.Frac = L.sel(Z, L.C(0), V.Frac);
    Bits = L.sel(Z, B.CreateAnd(Bits, L.C(F.sign())), Bits);
    V.IsDen = B.CreateAnd(V.IsDen, B.CreateNot(Z));
  }
  V.Bits = Bits;
  Value *Max = L.eq(V.ExpF, F.expMax()), *ExpZ = L.eq(V.ExpF, 0);
  V.IsNaN = B.CreateAnd(Max, L.ne(V.Frac, 0));
  V.IsInf = B.CreateAnd(Max, L.eq(V.Frac, 0));
  V.IsZero = B.CreateAnd(ExpZ, L.eq(V.Frac, 0));
  V.IsSNaN = B.CreateAnd(V.IsNaN, L.eq(B.CreateAnd(V.Frac, L.C(F.quiet())), 0));
  V.Mag = L.sel(ExpZ, V.Frac, B.CreateOr(V.Frac, L.C(1ull << (F.P - 1))));
  V.Exp = B.CreateSub(L.sel(ExpZ, L.C(1), V.ExpF), L.C(F.bias() + F.P - 1));
  return V;
}

// MXCSR.RC encoding: 0 nearest even, 1 down, 2 up, 3 toward zero. Mode is a scalar i32.
static Value *f512RoundUp(F512L &L, Value *Mode, Value *Sign, Value *Q, Value *Rem, Value *Half) {
  IRBuilder<> &B = L.B;
  auto Is = [&](unsigned K) { return B.CreateVectorSplat(L.N, B.CreateICmpEQ(Mode, B.getInt32(K))); };
  Value *Inexact = L.ne(Rem, 0);
  Value *Ne = B.CreateOr(B.CreateICmpUGT(Rem, Half),
                         B.CreateAnd(B.CreateICmpEQ(Rem, Half), L.ne(B.CreateAnd(Q, L.C(1)), 0)));
  return L.sel(Is(0), Ne,
               L.sel(Is(1), B.CreateAnd(Sign, Inexact),
                     L.sel(Is(2), B.CreateAnd(B.CreateNot(Sign), Inexact), L.no())));
}

// Rounds (Sign, Mag, Exp) to the format; returns the bit pattern in i64 lanes. A zero Mag
// gives a zero of the sign Sign. Ftz (scalar i1 or null): a result that is tiny after
// rounding with an unbounded exponent becomes a zero of its sign.
static Value *f512Round(F512L &L, Value *Sign, Value *Mag, Value *Exp, const F512Fmt &F, Value *Mode,
                        Value *Ftz = nullptr) {
  IRBuilder<> &B = L.B;
  Value *Lz = L.lz(B.CreateOr(Mag, L.C(1)));
  Value *M = B.CreateShl(Mag, Lz);
  M = B.CreateOr(B.CreateLShr(M, L.C(1)), B.CreateAnd(M, L.C(1))); // leading bit at 62
  Value *Biased = B.CreateAdd(B.CreateSub(B.CreateAdd(Exp, L.C(63)), Lz), L.C(F.bias()));
  Value *Sub = B.CreateICmpSLT(Biased, L.C(1));
  unsigned Sh0 = 63 - F.P;
  Value *Sh = L.sel(Sub, B.CreateSub(L.C(Sh0 + 1), Biased), L.C(Sh0));
  Value *Over = B.CreateICmpSGT(Sh, L.C(63));
  Value *Shc = L.sel(Over, L.C(63), Sh);
  Value *Q = L.sel(Over, L.C(0), B.CreateLShr(M, Shc));
  Value *Rem = L.sel(Over, L.C(1), B.CreateAnd(M, L.lowMask(Shc)));
  Value *Half = L.sel(Over, L.C(2), B.CreateShl(L.C(1), B.CreateSub(Shc, L.C(1))));
  Value *Up = f512RoundUp(L, Mode, Sign, Q, Rem, Half);
  // (clamped: a huge exponent from scalef must not wrap around the 64-bit lane below)
  Value *BEff = L.sel(Sub, L.C(1), L.sel(B.CreateICmpSGT(Biased, L.C(F.expMax())), L.C(F.expMax()), Biased));
  Value *R = B.CreateAdd(B.CreateAdd(B.CreateShl(B.CreateSub(BEff, L.C(1)), L.C(F.P - 1)), Q),
                         B.CreateZExt(Up, L.I64));
  auto Is = [&](unsigned K) { return B.CreateVectorSplat(L.N, B.CreateICmpEQ(Mode, B.getInt32(K))); };
  Value *ToInf = B.CreateOr(Is(0), B.CreateOr(B.CreateAnd(Is(2), B.CreateNot(Sign)), B.CreateAnd(Is(1), Sign)));
  R = L.sel(B.CreateICmpUGE(R, L.C(F.inf())), L.sel(ToInf, L.C(F.inf()), L.C(F.inf() - 1)), R);
  if (Ftz) {
    Value *Qn = B.CreateLShr(M, L.C(Sh0));
    Value *Upn = f512RoundUp(L, Mode, Sign, Qn, B.CreateAnd(M, L.C((1ull << Sh0) - 1)), L.C(1ull << (Sh0 - 1)));
    Value *Carry = B.CreateAnd(L.eq(Biased, 0), B.CreateAnd(L.eq(Qn, (1ull << F.P) - 1), Upn));
    Value *Tiny = B.CreateAnd(Sub, B.CreateNot(Carry));
    R = L.sel(B.CreateAnd(Tiny, B.CreateVectorSplat(L.N, Ftz)), L.C(0), R);
  }
  R = L.sel(L.eq(Mag, 0), L.C(0), R);
  return B.CreateOr(R, L.sel(Sign, L.C(F.sign()), L.C(0)));
}

// Exact sum of two finite values (Mag < 2^62) as (Sign, Mag, Exp) with a sticky bit; the
// sign of an exact zero follows the rounding mode as IEEE 754 says.
struct F512Sum {
  Value *Sign, *Mag, *Exp;
};
static F512Sum f512Add(F512L &L, Value *SA, Value *MA, Value *EA, Value *SB, Value *MB, Value *EB, Value *Mode) {
  IRBuilder<> &B = L.B;
  auto Norm = [&](Value *&M, Value *&E) {
    Value *Sh = B.CreateSub(L.lz(B.CreateOr(M, L.C(1))), L.C(2)); // leading bit to 61
    Value *Z = L.eq(M, 0);
    Sh = L.sel(Z, L.C(0), Sh);
    E = L.sel(Z, L.C((uint64_t)-100000), B.CreateSub(E, Sh));
    M = B.CreateShl(M, Sh);
  };
  Norm(MA, EA);
  Norm(MB, EB);
  Value *Swap = B.CreateOr(B.CreateICmpSGT(EB, EA),
                           B.CreateAnd(B.CreateICmpEQ(EB, EA), B.CreateICmpUGT(MB, MA)));
  Value *Sg = L.sel(Swap, SB, SA), *Mg = L.sel(Swap, MB, MA), *Eg = L.sel(Swap, EB, EA);
  Value *Ms = L.sel(Swap, MA, MB), *Es = L.sel(Swap, EA, EB);
  Value *D = B.CreateSub(Eg, Es);
  D = L.sel(B.CreateICmpSGT(D, L.C(63)), L.C(63), D);
  Value *Sticky = B.CreateZExt(L.ne(B.CreateAnd(Ms, L.lowMask(D)), 0), L.I64);
  Ms = B.CreateOr(B.CreateLShr(Ms, D), Sticky);
  Value *Same = B.CreateICmpEQ(SA, SB);
  Value *M = L.sel(Same, B.CreateAdd(Mg, Ms), B.CreateSub(Mg, Ms));
  Value *Down = B.CreateVectorSplat(L.N, B.CreateICmpEQ(Mode, B.getInt32(1)));
  Value *ZeroSign = L.sel(Same, SA, Down);
  return {L.sel(L.eq(M, 0), ZeroSign, Sg), M, Eg};
}

// MXCSR at the call, as i32; the pieces every obeying instruction needs.
static Value *f512Rc(IRBuilder<> &B, Value *Csr) { return B.CreateAnd(B.CreateLShr(Csr, 13), 3); }
static Value *f512Daz(IRBuilder<> &B, Value *Csr) { return B.CreateICmpNE(B.CreateAnd(Csr, 0x40), B.getInt32(0)); }

static bool f512NeedsSSE2(Ctx &X) {
  if (X.T.has("sse2"))
    return true;
  X.Err = "this lowering needs SSE2 (and its MXCSR) on the target";
  return false;
}

// stripFNeg, also through expandHalfOps' rewrite of an element extract: bitcast to half of an
// element of the i16 view of an fneg.
static Value *f512StripFNeg(IRBuilder<> &B, Value *V, bool &Neg) {
  using namespace PatternMatch;
  V = stripFNeg(B, V, Neg);
  Value *Vec, *Idx, *Inner;
  if (match(V, m_BitCast(m_ExtractElt(m_BitCast(m_FNeg(m_Value(Inner))), m_Value(Idx))))) {
    Neg = !Neg;
    Vec = B.CreateBitCast(Inner, vty(B.getInt16Ty(), nelts(Inner)));
    return f512StripFNeg(B, B.CreateBitCast(B.CreateExtractElement(Vec, Idx), V->getType()), Neg);
  }
  return V;
}

// ---- FP16 fused multiply-add (vfmadd*ph/sh), written by clang as llvm.fma on half ----
// The exact a*b+c is formed in integers and rounded once with MXCSR.RC; FP16 ignores DAZ and
// FTZ. NaN operands and the invalid cases as for the float and double forms (fmaHw).
static Value *lowerF512FmaHalf(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  bool NA = false, NB = false, NC = false;
  Value *V[3] = {f512StripFNeg(B, X.arg(0), NA), f512StripFNeg(B, X.arg(1), NB), f512StripFNeg(B, X.arg(2), NC)};
  Type *Ty = X.CI.getType();
  bool Scalar = !Ty->isVectorTy();
  unsigned N = Scalar ? 1 : asVec(Ty)->getNumElements();
  F512L L(B, N);
  const F512Fmt &F = F512Half;
  Value *Mode = OptDbgF512Mut == 132 ? (Value *)B.getInt32(0) : f512Rc(B, readMxcsr(X));
  F512Val D[3];
  for (int I = 0; I < 3; ++I) {
    Value *Bits = B.CreateBitCast(V[I], vty(B.getInt16Ty(), N));
    D[I] = f512Decode(L, B.CreateZExt(Bits, L.I64), F);
  }
  Value *SP = B.CreateXor(D[0].Sign, D[1].Sign);
  if (NA != NB)
    SP = B.CreateNot(SP);
  Value *SC = NC ? B.CreateNot(D[2].Sign) : D[2].Sign;
  F512Sum S = f512Add(L, SP, B.CreateMul(D[0].Mag, D[1].Mag), B.CreateAdd(D[0].Exp, D[1].Exp), SC, D[2].Mag,
                      D[2].Exp, Mode);
  Value *R = f512Round(L, S.Sign, S.Mag, S.Exp, F, Mode);
  Value *InfP = B.CreateOr(D[0].IsInf, D[1].IsInf);
  Value *ZeroInf = B.CreateOr(B.CreateAnd(D[0].IsInf, D[1].IsZero), B.CreateAnd(D[1].IsInf, D[0].IsZero));
  Value *InfInf = B.CreateAnd(InfP, B.CreateAnd(D[2].IsInf, B.CreateICmpNE(SP, SC)));
  auto Inf = [&](Value *Sg) { return L.sel(Sg, L.C(F.sign() | F.inf()), L.C(F.inf())); };
  R = L.sel(D[2].IsInf, Inf(SC), R);
  R = L.sel(InfP, Inf(SP), R);
  R = L.sel(InfInf, L.C(F.defaultNaN()), R);
  for (int I = 2; I >= 0; --I)
    R = L.sel(D[I].IsNaN, B.CreateOr(D[I].Bits, L.C(F.quiet())), R);
  // unlike the float and double forms, 0 * infinity wins over a NaN addend (SDE -spr)
  R = L.sel(ZeroInf, L.C(F.defaultNaN()), R);
  Value *H = B.CreateTrunc(R, vty(B.getInt16Ty(), N));
  if (Scalar)
    H = B.CreateExtractElement(H, B.getInt32(0));
  return B.CreateBitCast(H, Ty);
}

// ---- integer to floating point written as generic IR -------------------------
// The expansions LLVM uses without AVX-512 give -0 for 0 when MXCSR.RC rounds down; the
// instructions (vcvtudq2ps, ...) give +0. The result of an unsigned conversion is never
// negative, so its sign bit is cleared. A half result goes through float (exact below 2^24,
// infinite above 65519 either way).
// On a 32-bit target LLVM converts 64-bit integers with the x87 unit, which does not follow
// MXCSR.RC: there they are converted in integers, rounded by MXCSR.RC.
static void f512FixIntToFP(Function &F, bool Is32) {
  SmallVector<CastInst *, 8> Ops;
  for (Instruction &I : instructions(F))
    if (isa<UIToFPInst, SIToFPInst>(I)) {
      unsigned S = I.getOperand(0)->getType()->getScalarSizeInBits();
      Type *D = I.getType()->getScalarType();
      if (D->isFloatingPointTy() && D->getPrimitiveSizeInBits() <= 64 &&
          ((Is32 && S == 64) || (isa<UIToFPInst>(I) && S > 16 && OptDbgF512Mut != 131)))
        Ops.push_back(cast<CastInst>(&I));
    }
  for (CastInst *U : Ops) {
    IRBuilder<> EB(&*F.getEntryBlock().getFirstInsertionPt());
    IRBuilder<> B(U);
    Type *Ty = U->getType(), *CT = Ty;
    bool Unsigned = isa<UIToFPInst>(U);
    if (Is32 && U->getOperand(0)->getType()->getScalarSizeInBits() == 64) {
      unsigned N = Ty->isVectorTy() ? asVec(Ty)->getNumElements() : 1;
      F512L L(B, N);
      AllocaInst *S = EB.CreateAlloca(B.getInt32Ty(), nullptr, "swarog.mxcsr");
      B.CreateCall(swarog_compat::intrinsicDecl(F.getParent(), Intrinsic::x86_sse_stmxcsr), {S});
      Value *Mode = f512Rc(B, B.CreateLoad(B.getInt32Ty(), S));
      Value *V = U->getOperand(0);
      if (!Ty->isVectorTy())
        V = B.CreateInsertElement(PoisonValue::get(L.I64), V, B.getInt32(0));
      Value *Sign = Unsigned ? L.no() : B.CreateICmpSLT(V, L.C(0));
      Value *Mag = L.sel(Sign, B.CreateSub(L.C(0), V), V);
      // a half result goes through float (exact below 2^24, infinite above)
      Type *Elt = Ty->getScalarType()->isDoubleTy() ? B.getDoubleTy() : B.getFloatTy();
      Value *R = f512Round(L, Sign, Mag, L.C(0), Elt->isFloatTy() ? F512Single : F512Double, Mode);
      R = B.CreateBitCast(B.CreateTrunc(R, vty(B.getIntNTy(Elt->getPrimitiveSizeInBits()), N)), vty(Elt, N));
      if (!Ty->isVectorTy())
        R = B.CreateExtractElement(R, B.getInt32(0));
      if (Ty->getScalarType()->isHalfTy())
        R = B.CreateFPTrunc(R, Ty);
      U->replaceAllUsesWith(R);
      U->eraseFromParent();
      continue;
    }
    if (Ty->getScalarType()->isHalfTy())
      CT = Ty->isVectorTy() ? (Type *)vty(B.getFloatTy(), asVec(Ty)->getNumElements()) : B.getFloatTy();
    Value *R = B.CreateUIToFP(U->getOperand(0), CT);
    // through memory and an empty asm: InstCombine knows that uitofp is not negative and
    // would drop the fabs, also through llvm.arithmetic.fence
    AllocaInst *S = EB.CreateAlloca(CT, nullptr, "swarog.uitofp");
    B.CreateStore(R, S);
    B.CreateCall(InlineAsm::get(FunctionType::get(B.getVoidTy(), {S->getType()}, false), "",
                                "r,~{memory}", /*hasSideEffects=*/true),
                 {S});
    R = B.CreateUnaryIntrinsic(Intrinsic::fabs, B.CreateLoad(CT, S));
    if (CT != Ty)
      R = B.CreateFPTrunc(R, Ty);
    U->replaceAllUsesWith(R);
    U->eraseFromParent();
  }
}

// femms (3DNow!) empties the x87/MMX state like emms; only the undefined register contents
// differ.
static Value *lowerF512Femms(Ctx &X) {
  X.B.CreateCall(swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_mmx_emms));
  return nullptr;
}

// ---- intrinsics that exist only in 64-bit mode ------------------------------
// Those the headers of clang 18, 19 and 23 do not offer under -m32 (matrix/x86: state "n/a"
// on the 32-bit rung for every C name that becomes them), and rdrand.64 (under -m32 the C
// function of that name uses rdrand.32 twice).
static bool f512Only64(StringRef Name) {
  if (!Name.consume_front("llvm.x86."))
    return false;
  for (StringRef P : {"tile", "tdp", "tcvt", "tcmm", "cast.tile.", "cast.vector.to.tile", "ldtilecfg",
                      "sttilecfg", "movrs", "avx10.vmovrs"})
    if (Name.starts_with(P))
      return true;
  static const char *const Exact[] = {
      "aadd64", "aand64", "aor64", "axor64", "addcarry.64", "subborrow.64", "bmi.bextr.64", "bmi.bzhi.64",
      "bmi.pdep.64", "bmi.pext.64", "tbm.bextri.u64", "sse42.crc32.64.64", "sse.cvtss2si64", "sse.cvttss2si64",
      "sse2.cvtsd2si64", "sse2.cvttsd2si64", "sse.cvtsi642ss", "avx512.cvtsi2sd64", "avx512.cvtsi2ss64",
      "avx512.cvtusi642sd", "avx512.cvtusi642ss", "avx512.cvttsd2si64", "avx512.cvttsd2usi64",
      "avx512.cvttss2si64", "avx512.cvttss2usi64", "avx512.vcvtsd2si64", "avx512.vcvtsd2usi64",
      "avx512.vcvtss2si64", "avx512.vcvtss2usi64", "avx10.vcvttsd2sis64", "avx10.vcvttsd2usis64",
      "avx10.vcvttss2sis64", "avx10.vcvttss2usis64", "avx512fp16.vcvtsh2si64", "avx512fp16.vcvtsh2usi64",
      "avx512fp16.vcvtsi642sh", "avx512fp16.vcvttsh2si64", "avx512fp16.vcvttsh2usi64",
      "avx512fp16.vcvtusi642sh", "clui", "stui", "testui", "senduipi", "cmpccxadd32", "cmpccxadd64",
      "directstore64", "fxrstor64", "fxsave64", "xrstor64", "xrstors64", "xsave64", "xsavec64", "xsaveopt64",
      "xsaves64", "lwpins64", "lwpval64", "ptwrite64", "rdfsbase.32", "rdfsbase.64", "rdgsbase.32",
      "rdgsbase.64", "wrfsbase.32", "wrfsbase.64", "wrgsbase.32", "wrgsbase.64", "rdrand.64", "rdseed.64",
      "urdmsr", "uwrmsr", "wrssq", "wrussq"};
  return llvm::is_contained(Exact, Name);
}
