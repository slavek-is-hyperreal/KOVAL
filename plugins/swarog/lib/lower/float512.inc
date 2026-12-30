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
// LLVM 18 and older: V, but the optimizer cannot see that it is a constant. With constant lanes these
// sequences fold to a mix of selects and shifts on which that backend never finishes (without SSE4.1).
static Value *f512Hide(F512L &L, Value *V) {
#if LLVM_VERSION_MAJOR < 19
  if (OptDbgBaMut == 154)
    return V;
  IRBuilder<> &B = L.B;
  Type *I32 = B.getInt32Ty();
  Value *Zero = B.CreateCall(InlineAsm::get(FunctionType::get(I32, {I32}, false), "", "=r,0", false), {B.getInt32(0)});
  return B.CreateXor(V, B.CreateZExt(B.CreateVectorSplat(L.N, Zero), L.I64));
#else
  return V;
#endif
}
// Daz: scalar i1 or null; a denormal then reads as a zero of its sign.
static F512Val f512Decode(F512L &L, Value *Bits, const F512Fmt &F, Value *Daz = nullptr) {
  IRBuilder<> &B = L.B;
  Bits = f512Hide(L, Bits);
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
// Core: V are the operands as <N x i16> (stripped of their negations NA, NB, NC); Alt (<N x i1> or
// null) negates the addend in those lanes too (fmaddsub, fmsubadd). A NaN is never negated.
static Value *f512FmaHalfCore(IRBuilder<> &B, Value *const *V, bool NA, bool NB, bool NC, Value *Alt, Value *Mode) {
  unsigned N = nelts(V[0]);
  F512L L(B, N);
  const F512Fmt &F = F512Half;
  F512Val D[3];
  for (int I = 0; I < 3; ++I)
    D[I] = f512Decode(L, B.CreateZExt(V[I], L.I64), F);
  Value *SP = B.CreateXor(D[0].Sign, D[1].Sign);
  if (NA != NB)
    SP = B.CreateNot(SP);
  Value *SC = NC ? B.CreateNot(D[2].Sign) : D[2].Sign;
  if (Alt)
    SC = B.CreateXor(SC, Alt);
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
  // A NaN addend wins over 0 * infinity, as in the float and double forms: so do the processors
  // (Xeon 6973P-C, 6975P-C). Intel SDE 10.17 returns the default NaN there when it emulates.
  R = L.sel(ZeroInf, L.C(F.defaultNaN()), R);
  for (int I = 2; I >= 0; --I)
    R = L.sel(D[I].IsNaN, B.CreateOr(D[I].Bits, L.C(F.quiet())), R);
  return B.CreateTrunc(R, vty(B.getInt16Ty(), N));
}

static Value *lowerF512FmaHalf(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  bool NA = false, NB = false, NC = false;
  Value *V[3] = {f512StripFNeg(B, X.arg(0), NA), f512StripFNeg(B, X.arg(1), NB), f512StripFNeg(B, X.arg(2), NC)};
  Type *Ty = X.CI.getType();
  unsigned N = Ty->isVectorTy() ? asVec(Ty)->getNumElements() : 1;
  Value *Mode = OptDbgF512Mut == 132 ? (Value *)B.getInt32(0) : f512Rc(B, readMxcsr(X));
  for (Value *&Op : V)
    Op = B.CreateBitCast(Op, vty(B.getInt16Ty(), N));
  Value *H = f512FmaHalfCore(B, V, NA, NB, NC, nullptr, Mode);
  if (!Ty->isVectorTy())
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
// Scalar casts only in a wrapper of an intrinsic (Wrapper); vector casts everywhere.
static void f512FixIntToFP(Function &F, bool Is32, bool Wrapper) {
  SmallVector<CastInst *, 8> Ops;
  for (Instruction &I : instructions(F))
    if (isa<UIToFPInst, SIToFPInst>(I)) {
      unsigned S = I.getOperand(0)->getType()->getScalarSizeInBits();
      Type *D = I.getType()->getScalarType();
      if ((Wrapper || I.getType()->isVectorTy()) && D->isFloatingPointTy() && D->getPrimitiveSizeInBits() <= 64 &&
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

// The forms with embedded rounding of int64 sources need AVX512DQ, those of int32 AVX512F.
static const char *f512IntSource(const CallInst *CI) {
  return CI && CI->getArgOperand(0)->getType()->getScalarSizeInBits() == 32 ? "" : "avx512dq";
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

// ---- AVX-512: the pieces the lowerings share --------------------------------
// Embedded rounding operand: 4 = MXCSR ("current direction"), else suppress all
// exceptions, with the rounding in bits 1:0.
static bool f512Imm(Ctx &X, unsigned Idx, uint64_t &V) { return constImm(X, Idx, "AVX-512 floating point", V); }

// Mode (i32, MXCSR.RC encoding) of an operation: from the operand at RcIdx, or from the
// MXCSR value Csr when there is none or it says "current direction".
static Value *f512Mode(Ctx &X, int RcIdx, Value *Csr) {
  if (RcIdx >= 0) {
    uint64_t Rc;
    if (!f512Imm(X, RcIdx, Rc))
      return nullptr;
    if (Rc != 4)
      return X.B.getInt32(Rc & 3);
  }
  return f512Rc(X.B, Csr);
}

// Mask operand (an iK or <K x i1>) as <N x i1>: the low N bits.
static Value *f512Mask(IRBuilder<> &B, Value *M, unsigned N) {
  unsigned K = M->getType()->isVectorTy() ? asVec(M->getType())->getNumElements()
                                          : M->getType()->getIntegerBitWidth();
  if (!M->getType()->isVectorTy())
    M = B.CreateBitCast(M, vty(B.getInt1Ty(), K));
  if (K == N)
    return M;
  SmallVector<int, 16> Ix;
  for (unsigned I = 0; I < N; ++I)
    Ix.push_back(I);
  return shuf(B, M, M, Ix);
}

// Lanes of an FP or integer vector (or one element of it) as <N x i64>, zero extended.
static Value *f512Bits(F512L &L, Value *V) {
  IRBuilder<> &B = L.B;
  unsigned W = V->getType()->getScalarSizeInBits();
  if (!V->getType()->isVectorTy())
    V = B.CreateInsertElement(PoisonValue::get(vty(V->getType(), 1)), V, B.getInt32(0));
  V = B.CreateBitCast(V, vty(B.getIntNTy(W), L.N));
  return B.CreateZExt(V, L.I64);
}
static Value *f512Lane0(IRBuilder<> &B, Value *V) { return B.CreateExtractElement(V, B.getInt32(0)); }
// <N x i64> lanes back to a vector of element type Elt.
static Value *f512Pack(F512L &L, Value *R, Type *Elt) {
  unsigned W = Elt->getScalarSizeInBits();
  Value *T = L.B.CreateTrunc(R, vty(L.B.getIntNTy(W), L.N));
  return L.B.CreateBitCast(T, vty(Elt, L.N));
}
// R (of Res's first Active elements) under the mask, the rest of those from Src (zero if
// null), elements above Active are zero.
static Value *f512Merge(IRBuilder<> &B, Type *ResTy, Value *R, Value *Src, Value *Mask) {
  unsigned Active = nelts(R), N = asVec(ResTy)->getNumElements();
  Value *Zero = Constant::getNullValue(ResTy);
  if (Active < N) { // narrowing forms: widen R with zeros
    SmallVector<int, 16> Ix;
    for (unsigned I = 0; I < N; ++I)
      Ix.push_back(I < Active ? I : Active);
    R = shuf(B, R, Constant::getNullValue(R->getType()), Ix);
  }
  if (!Mask)
    return R;
  Value *M = f512Mask(B, Mask, Active);
  if (Active < N) {
    SmallVector<int, 16> Ix;
    for (unsigned I = 0; I < N; ++I)
      Ix.push_back(I < Active ? I : Active);
    M = shuf(B, M, Constant::getNullValue(M->getType()), Ix);
    Value *Low = shuf(B, ConstantInt::getTrue(vty(B.getInt1Ty(), Active)),
                      ConstantInt::getFalse(vty(B.getInt1Ty(), Active)), Ix);
    Value *Keep = Src ? Src : Zero;
    return B.CreateSelect(Low, B.CreateSelect(M, R, Keep), Zero);
  }
  return B.CreateSelect(M, R, Src ? Src : Zero);
}
// Scalar result: element 0 is R or Src under mask bit 0, the others come from Upper.
static Value *f512Scalar(IRBuilder<> &B, Value *R, Value *Upper, Value *Src, Value *Mask) {
  if (Mask)
    R = B.CreateSelect(f512Lane0(B, f512Mask(B, Mask, 1)), R,
                       Src ? f512Lane0(B, Src) : Constant::getNullValue(R->getType()));
  return B.CreateInsertElement(Upper, R, B.getInt32(0));
}

// ---- SSE instructions under a chosen MXCSR ----------------------------------
// Embedded rounding cannot be a plain "set MXCSR, fadd, restore": nothing orders an fadd
// against ldmxcsr. So the loads, the instructions and both ldmxcsr are one inline asm.
struct F512Asm {
  const char *Op;    // the SSE mnemonic (legacy form)
  unsigned Chunks;   // 128-bit pieces
  unsigned InStep;   // bytes per chunk of the operands
  unsigned OutStep;  // bytes per chunk of the result
  const char *Load;  // how one chunk of an operand is loaded
  const char *Store; // and of the result stored
  bool Unary;        // one operand (the second, B)
};
// A and Bv are the operands (A may be null for a unary one); RcImm as the operand says.
static Value *f512RunAsm(Ctx &X, const F512Asm &Op, Value *A, Value *Bv, Type *ResTy, uint64_t RcImm) {
  IRBuilder<> &B = X.B;
  Function *F = X.CI.getFunction();
  IRBuilder<> EB(&*F->getEntryBlock().getFirstInsertionPt());
  Type *Buf = ArrayType::get(B.getInt8Ty(), 64 * 3 + 8);
  AllocaInst *S = EB.CreateAlloca(Buf, nullptr, "swarog.f512");
  S->setAlignment(Align(16));
  auto At = [&](unsigned Off) { return B.CreateConstInBoundsGEP2_32(Buf, S, 0, Off); };
  if (A)
    B.CreateAlignedStore(A, At(0), Align(16));
  B.CreateAlignedStore(Bv, At(64), Align(16));
  bool Switch = RcImm != 4 && OptDbgF512Mut != 133;
  if (Switch) {
    Value *Old = readMxcsr(X);
    Value *New = B.CreateOr(B.CreateAnd(Old, B.getInt32(~0x6000u)), B.getInt32(((RcImm & 3) << 13) | 0x1F80));
    B.CreateStore(New, At(192));
    B.CreateStore(OptDbgF512Mut == 134 ? New : Old, At(196));
  }
  bool Vex = X.T.has("avx");
  std::string V = Vex ? "v" : "";
  std::string Code;
  if (Switch)
    Code += V + "ldmxcsr 192($0)\n";
  for (unsigned K = 0; K < Op.Chunks; ++K) {
    std::string IA = std::to_string(K * Op.InStep), IB = std::to_string(64 + K * Op.InStep),
                IR = std::to_string(128 + K * Op.OutStep);
    if (A)
      Code += V + Op.Load + " " + IA + "($0), %xmm0\n";
    Code += V + Op.Load + " " + IB + "($0), %xmm1\n";
    // VEX has a third operand (the source of the upper elements) for the binary and the scalar forms
    bool Three = Vex && (!Op.Unary || StringRef(Op.Op).starts_with("sqrts") || StringRef(Op.Op).starts_with("cvts"));
    Code += V + Op.Op + (Three ? " %xmm1, %xmm0, %xmm0\n" : " %xmm1, %xmm0\n");
    Code += V + Op.Store + " %xmm0, " + IR + "($0)\n";
  }
  if (Switch)
    Code += V + "ldmxcsr 196($0)\n";
  InlineAsm *Asm = InlineAsm::get(FunctionType::get(B.getVoidTy(), {S->getType()}, false), Code,
                                  "r,~{xmm0},~{xmm1},~{memory},~{dirflag},~{fpsr},~{flags}",
                                  /*hasSideEffects=*/true);
  B.CreateCall(Asm, {S});
  return B.CreateAlignedLoad(ResTy, At(128), Align(16));
}

// ---- add, sub, mul, div, sqrt, min, max with embedded rounding / SAE --------
static Value *lowerF512Arith(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  StringRef Name = cast<CallInst>(X.CI).getCalledFunction()->getName();
  Name.consume_front("llvm.x86.avx512.");
  bool Scalar = Name.consume_front("mask.");
  StringRef OpName = Name.take_until([](char C) { return C == '.'; });
  bool F64 = Name.contains(".sd") || Name.contains(".pd");
  bool Sqrt = OpName == "sqrt";
  std::string Mn = OpName.str() + (Scalar ? "s" : "p") + (F64 ? "d" : "s");
  Type *Ty = X.CI.getType();
  unsigned Elt = F64 ? 8 : 4, Bytes = Ty->getPrimitiveSizeInBits() / 8;
  unsigned N = cast<CallInst>(X.CI).arg_size();
  uint64_t Rc;
  if (!f512Imm(X, N - 1, Rc))
    return nullptr;
  const char *Move = !Scalar ? "movups" : F64 ? "movsd" : "movss";
  F512Asm Op{Mn.c_str(), Scalar ? 1 : Bytes / 16, Scalar ? Elt : 16u, Scalar ? Elt : 16u, Move, Move, Sqrt};
  if (!Scalar) { // (a, rc) or (a, b, rc), unmasked
    Value *A = Sqrt ? nullptr : X.arg(0), *Bv = X.arg(Sqrt ? 0 : 1);
    return f512RunAsm(X, Op, A, Bv, Ty, Rc);
  }
  // (a, b, src, mask, rc): only element 0 is computed
  Value *R = f512RunAsm(X, Op, Sqrt ? nullptr : X.arg(0), X.arg(1), Ty, Rc);
  return f512Scalar(B, f512Lane0(B, R), X.arg(0), X.arg(2), X.arg(3));
}

// ---- compares with a predicate (masked and comi) ----------------------------
// Predicates as cmpps (CmpPred); DAZ is the compare instruction's. Exceptions (SAE) are
// not modelled, as elsewhere.
static Value *lowerF512Cmp(Ctx &X) {
  IRBuilder<> &B = X.B;
  StringRef Name = cast<CallInst>(X.CI).getCalledFunction()->getName();
  uint64_t Imm;
  if (!f512Imm(X, 2, Imm))
    return nullptr;
  CmpInst::Predicate P = CmpPred[Imm & (OptDbgF512Mut == 135 ? 7 : 15)];
  Value *A = X.arg(0), *Bv = X.arg(1);
  if (Name.contains("vcomi")) // (a, b, predicate, sae) -> i32
    return B.CreateZExt(B.CreateFCmp(P, f512Lane0(B, A), f512Lane0(B, Bv)), X.CI.getType());
  if (Name.contains(".ss") || Name.contains(".sd")) { // (a, b, predicate, mask, sae) -> i8
    Value *C = B.CreateAnd(B.CreateFCmp(P, f512Lane0(B, A), f512Lane0(B, Bv)),
                           f512Lane0(B, f512Mask(B, X.arg(3), 1)));
    return B.CreateZExt(C, X.CI.getType());
  }
  return B.CreateAnd(B.CreateFCmp(P, A, Bv), X.arg(3)); // (a, b, predicate, <n x i1> mask[, sae])
}

// ---- conversions -------------------------------------------------------------
// Float to integer of W bits: out of range, NaN and infinity give the "integer
// indefinite" value (0x80..0 signed, all ones unsigned). Returns <N x i64>.
static Value *f512ToInt(F512L &L, const F512Val &V, unsigned W, bool Unsigned, Value *Mode) {
  IRBuilder<> &B = L.B;
  // Exp >= 0: an integer already
  Value *Len = B.CreateSub(L.C(64), L.lz(V.Mag));
  Value *Big = B.CreateICmpSGT(B.CreateAdd(Len, V.Exp), L.C(64));
  Value *Up = B.CreateShl(V.Mag, B.CreateAnd(V.Exp, L.C(63)));
  Value *Neg = B.CreateSub(L.C(0), V.Exp);
  Value *Over = B.CreateICmpSGT(Neg, L.C(63));
  Value *Sh = L.sel(Over, L.C(63), Neg);
  Value *Q = L.sel(Over, L.C(0), B.CreateLShr(V.Mag, Sh));
  Value *Rem = L.sel(Over, L.sel(L.eq(V.Mag, 0), L.C(0), L.C(1)), B.CreateAnd(V.Mag, L.lowMask(Sh)));
  Value *Half = L.sel(Over, L.C(2), B.CreateShl(L.C(1), B.CreateSub(Sh, L.C(1))));
  Value *Frac = B.CreateAdd(Q, B.CreateZExt(f512RoundUp(L, Mode, V.Sign, Q, Rem, Half), L.I64));
  Value *Int = B.CreateICmpSGE(V.Exp, L.C(0));
  Value *Mag = L.sel(Int, Up, Frac);
  Value *Bad = B.CreateOr(B.CreateOr(V.IsNaN, V.IsInf), B.CreateAnd(Int, Big));
  uint64_t Max = Unsigned ? (W == 64 ? ~0ull : (1ull << W) - 1) : (1ull << (W - 1)) - 1;
  if (OptDbgF512Mut == 135)
    Max >>= 1;
  Value *Limit = L.C(Max);
  if (Unsigned) // a negative value that rounds to zero is zero
    Bad = B.CreateOr(Bad, B.CreateOr(B.CreateICmpUGT(Mag, Limit), B.CreateAnd(V.Sign, L.ne(Mag, 0))));
  else
    Bad = B.CreateOr(Bad, B.CreateICmpUGT(Mag, L.sel(V.Sign, B.CreateAdd(Limit, L.C(1)), Limit)));
  Value *R = L.sel(V.Sign, B.CreateSub(L.C(0), Mag), Mag);
  return L.sel(Bad, L.C(Unsigned ? ~0ull : 1ull << (W - 1)), R);
}

// Integer lanes (<N x i64>, sign or zero extended) to F, rounded by Mode.
static Value *f512FromInt(F512L &L, Value *V, bool Unsigned, const F512Fmt &F, Value *Mode) {
  IRBuilder<> &B = L.B;
  V = f512Hide(L, V);
  Value *Sign = Unsigned ? L.no() : B.CreateICmpSLT(V, L.C(0));
  Value *Mag = L.sel(Sign, B.CreateSub(L.C(0), V), V);
  return f512Round(L, Sign, Mag, L.C(0), F, OptDbgF512Mut == 131 ? (Value *)B.getInt32(0) : Mode);
}

static Value *lowerF512Cvt(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  CallInst &CI = cast<CallInst>(X.CI);
  StringRef Name = CI.getCalledFunction()->getName();
  Name.consume_front("llvm.x86.avx512.");
  Type *ResTy = CI.getType();
  unsigned NA = CI.arg_size();
  bool Masked = Name.consume_front("mask.");

  // double <-> float: the SSE instruction itself (DAZ, FTZ, NaN and rounding are its own)
  bool Narrow = Name.starts_with("cvtpd2ps") || Name.starts_with("cvtsd2ss");
  if (Narrow || Name.starts_with("cvtps2pd") || Name.starts_with("cvtss2sd")) {
    if (Name.starts_with("cvtsd2ss") || Name.starts_with("cvtss2sd")) { // (a, b, src, mask, rc)
      uint64_t Rc;
      if (!f512Imm(X, 4, Rc))
        return nullptr;
      F512Asm Op{Narrow ? "cvtsd2ss" : "cvtss2sd", 1, Narrow ? 8u : 4u, Narrow ? 4u : 8u,
                 Narrow ? "movsd" : "movss", Narrow ? "movss" : "movsd", true};
      Value *R = f512RunAsm(X, Op, nullptr, X.arg(1), ResTy, Rc);
      return f512Scalar(B, f512Lane0(B, R), X.arg(0), X.arg(2), X.arg(3));
    }
    uint64_t Rc = 4; // (a, src, mask[, rc])
    if (NA == 4 && !f512Imm(X, 3, Rc))
      return nullptr;
    Value *A = X.arg(0);
    unsigned N = nelts(A); // 2, 8 doubles or 8 floats
    F512Asm Op{Narrow ? "cvtpd2ps" : "cvtps2pd", N / 2, Narrow ? 16u : 8u, Narrow ? 8u : 16u,
               Narrow ? "movupd" : "movsd", Narrow ? "movsd" : "movupd", true};
    Type *RT = vty(Narrow ? B.getFloatTy() : B.getDoubleTy(), N);
    Value *R = f512RunAsm(X, Op, nullptr, A, RT, Rc);
    return f512Merge(B, ResTy, R, X.arg(1), X.arg(2));
  }

  // signed 32-bit: the SSE2 conversions have the instruction's rounding, DAZ and integer
  // indefinite value
  bool ToI32 = Name.contains("ps2dq") || Name.contains("pd2dq") || Name.starts_with("vcvtss2si32") ||
               Name.starts_with("vcvtsd2si32") || Name.starts_with("cvttss2si") || Name.starts_with("cvttsd2si");
  ToI32 &= !Name.contains("usi") && !Name.ends_with("64");
  if (ToI32) {
    bool Trunc = Name.starts_with("cvtt"), Scalar = !Masked;
    Value *Src = X.arg(0);
    bool F64 = Src->getType()->getScalarType()->isDoubleTy();
    uint64_t Rc = 4; // scalar: (a, rc); masked: (a, src, mask[, rc])
    if ((Scalar || NA == 4) && !f512Imm(X, Scalar ? 1 : 3, Rc))
      return nullptr;
    unsigned N = Scalar ? 1 : std::min(nelts(Src), asVec(ResTy)->getNumElements());
    unsigned Width = Scalar ? (F64 ? 2 : 4) : std::max(N, F64 ? 2u : 4u); // lanes converted
    if (Scalar)
      Src = B.CreateInsertElement(Constant::getNullValue(Src->getType()), f512Lane0(B, Src), B.getInt32(0));
    std::string Mn = std::string(Trunc ? "cvtt" : "cvt") + (F64 ? "pd" : "ps") + "2dq";
    unsigned Chunks = F64 ? Width / 2 : Width / 4;
    bool Full = !F64 || Chunks == 1; // else each chunk of two doubles gives 8 bytes
    F512Asm Op{Mn.c_str(), Chunks, 16, Full ? 16u : 8u, F64 ? "movupd" : "movups", Full ? "movdqu" : "movq", true};
    Value *R = f512RunAsm(X, Op, nullptr, Src, vty(B.getInt32Ty(), F64 && Chunks == 1 ? 4 : Width), Rc);
    if (Scalar)
      return f512Lane0(B, R);
    if (nelts(R) != N) {
      SmallVector<int, 16> Ix;
      for (unsigned I = 0; I < N; ++I)
        Ix.push_back(I);
      R = shuf(B, R, R, Ix);
    }
    return f512Merge(B, ResTy, R, X.arg(1), X.arg(2));
  }
  if (Name.starts_with("sitofp.round") && ResTy->getScalarType()->isFloatTy() &&
      X.arg(0)->getType()->getScalarSizeInBits() == 32) { // (a, rc)
    uint64_t Rc;
    if (!f512Imm(X, 1, Rc))
      return nullptr;
    F512Asm Op{"cvtdq2ps", nelts(X.arg(0)) / 4, 16, 16, "movdqu", "movups", true};
    return f512RunAsm(X, Op, nullptr, X.arg(0), ResTy, Rc);
  }

  // integer -> float
  bool SInt = Name.starts_with("sitofp.round") || Name.starts_with("cvtsi2") || Name.starts_with("cvtqq2ps");
  bool UInt = Name.starts_with("uitofp.round") || Name.starts_with("cvtusi") || Name.starts_with("cvtuqq2ps");
  if (SInt || UInt) {
    bool Scalar = Name.starts_with("cvtsi2") || Name.starts_with("cvtusi");
    Value *Src = X.arg(Scalar ? 1 : 0);
    unsigned N = Scalar ? 1 : nelts(Src);
    Type *Elt = ResTy->getScalarType();
    const F512Fmt &F = Elt->isFloatTy() ? F512Single : F512Double;
    int RcIdx = Name.starts_with("cvtqq") || Name.starts_with("cvtuqq") ? -1 : int(NA) - 1;
    Value *Csr = readMxcsr(X);
    Value *Mode = f512Mode(X, RcIdx, Csr);
    if (!Mode)
      return nullptr;
    F512L L(B, N);
    if (Scalar)
      Src = B.CreateInsertElement(PoisonValue::get(vty(Src->getType(), 1)), Src, B.getInt32(0));
    Value *V = UInt ? B.CreateZExt(Src, L.I64) : B.CreateSExt(Src, L.I64);
    Value *R = f512Pack(L, f512FromInt(L, V, UInt, F, Mode), Elt);
    if (Scalar)
      return B.CreateInsertElement(X.arg(0), f512Lane0(B, R), B.getInt32(0));
    if (RcIdx < 0) // (a, src, mask)
      return f512Merge(B, ResTy, R, X.arg(1), X.arg(2));
    return R;
  }

  // float -> integer
  bool Trunc = Name.starts_with("cvtt");
  bool Scalar = !Masked;
  bool Unsigned = Name.contains("2usi") || Name.contains("2udq") || Name.contains("2uqq");
  Value *Src = X.arg(0);
  unsigned SrcElt = Src->getType()->getScalarSizeInBits();
  const F512Fmt &F = SrcElt == 32 ? F512Single : F512Double;
  unsigned W = ResTy->getScalarSizeInBits();
  unsigned N = Scalar ? 1 : std::min(nelts(Src), asVec(ResTy)->getNumElements());
  // scalar: (a, rc); masked: (a, src, mask[, rc])
  int RcIdx = Scalar ? 1 : NA == 4 ? 3 : -1;
  Value *Csr = readMxcsr(X);
  Value *Mode = B.getInt32(3);
  if (!Trunc && !(Mode = f512Mode(X, RcIdx, Csr)))
    return nullptr;
  if (Scalar)
    Src = B.CreateInsertElement(PoisonValue::get(vty(Src->getType()->getScalarType(), 1)), f512Lane0(B, Src),
                                B.getInt32(0));
  else if (nelts(Src) != N) {
    SmallVector<int, 16> Ix;
    for (unsigned I = 0; I < N; ++I)
      Ix.push_back(I);
    Src = shuf(B, Src, Src, Ix);
  }
  F512L L(B, N);
  F512Val V = f512Decode(L, f512Bits(L, Src), F, f512Daz(B, Csr));
  Value *R = B.CreateTrunc(f512ToInt(L, V, W, Unsigned, Mode), vty(B.getIntNTy(W), N));
  if (Scalar)
    return f512Lane0(B, R);
  return f512Merge(B, ResTy, R, X.arg(1), X.arg(2));
}

// ---- rndscale, reduce, range, getexp, getmant, scalef, fixupimm, fpclass ----
// round(x * 2^M) * 2^-M for finite x (other x unchanged): returns the bit pattern and
// the result's (Sign, Mag, Exp).
struct F512Rounded {
  Value *Bits, *Mag, *Exp;
};
static F512Rounded f512Scaled(F512L &L, const F512Val &V, const F512Fmt &F, unsigned M, Value *Mode) {
  IRBuilder<> &B = L.B;
  Value *Neg = B.CreateSub(L.C(0), B.CreateAdd(V.Exp, L.C(M)));
  Value *Exact = B.CreateOr(B.CreateICmpSLE(Neg, L.C(0)), B.CreateOr(V.IsNaN, V.IsInf));
  Value *Over = B.CreateICmpSGT(Neg, L.C(63));
  Value *Sh = L.sel(Over, L.C(63), B.CreateAnd(Neg, L.C(63)));
  Value *Q = L.sel(Over, L.C(0), B.CreateLShr(V.Mag, Sh));
  Value *Rem = L.sel(Over, L.sel(L.eq(V.Mag, 0), L.C(0), L.C(1)), B.CreateAnd(V.Mag, L.lowMask(Sh)));
  Value *Half = L.sel(Over, L.C(2), B.CreateShl(L.C(1), B.CreateSub(Sh, L.C(1))));
  Value *K = B.CreateAdd(Q, B.CreateZExt(f512RoundUp(L, Mode, V.Sign, Q, Rem, Half), L.I64));
  Value *KExp = L.C((uint64_t)-(int64_t)M);
  Value *R = f512Round(L, V.Sign, K, KExp, F, Mode); // exact
  return {L.sel(Exact, V.Bits, R), L.sel(Exact, V.Mag, K), L.sel(Exact, V.Exp, KExp)};
}

static Value *lowerF512Special(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  CallInst &CI = cast<CallInst>(X.CI);
  StringRef Name = CI.getCalledFunction()->getName();
  if (!Name.consume_front("llvm.x86.avx512."))
    Name.consume_front("llvm.x86.avx512fp16."); // the .ph and .sh forms (rules/fp16a.automagicon)
  bool Maskz = Name.consume_front("maskz.");
  Name.consume_front("mask.");
  StringRef Op = Name.take_until([](char C) { return C == '.'; });
  bool Scalar = Name.ends_with(".ss") || Name.ends_with(".sd") || Name.ends_with(".sh");
  // half operands and results travel as i16: the backend would widen half selects and moves
  // to float, with a library call each way on targets without F16C
  Type *ResTy = CI.getType();
  bool Half = X.arg(0)->getType()->getScalarType()->isHalfTy();
  auto Arg = [&](unsigned I) -> Value * {
    Value *V = X.arg(I);
    return Half && V->getType()->getScalarType()->isHalfTy()
               ? B.CreateBitCast(V, vty(B.getInt16Ty(), nelts(V)))
               : V;
  };
  Value *A0 = Arg(0);
  Type *Elt = Half ? B.getInt16Ty() : A0->getType()->getScalarType();
  const F512Fmt &F = Half ? F512Half : Elt->isFloatTy() ? F512Single : F512Double;
  unsigned N = Scalar ? 1 : nelts(A0);
  F512L L(B, N);
  Value *Csr = readMxcsr(X);
  // FP16 has no DAZ and no FTZ
  Value *Daz = Half && OptDbgFp16aMut != 223 ? nullptr : f512Daz(B, Csr);
  Value *Ftz = Half ? nullptr : B.CreateICmpNE(B.CreateAnd(Csr, 0x8000), B.getInt32(0));
  auto Lanes = [&](Value *V) { return f512Bits(L, Scalar ? f512Lane0(B, V) : V); };
  auto Quiet = [&](const F512Val &V) { return B.CreateOr(V.Bits, L.C(F.quiet())); };
  auto SignBit = [&](Value *S) { return L.sel(S, L.C(F.sign()), L.C(0)); };
  auto Finish = [&](Value *R, Value *Upper, Value *Src, Value *Mask) -> Value * {
    Value *V = f512Pack(L, R, Elt);
    Type *Ty = Half ? (Type *)vty(Elt, nelts(cast<Value>(&CI))) : ResTy;
    V = Scalar ? f512Scalar(B, f512Lane0(B, V), Upper, Src, Mask) : f512Merge(B, Ty, V, Src, Mask);
    return Half ? B.CreateBitCast(V, ResTy) : V;
  };
  uint64_t Imm = 0;

  if (Op == "fpclass") { // (a, imm[, mask])
    if (!f512Imm(X, 1, Imm))
      return nullptr;
    // Half bits the optimizer cannot trace back to a half value: it turns these integer tests into
    // fcmp half again, which without F16C is a library call per element (at any LLVM version).
    if (Half && !X.T.has("f16c")) {
      Type *I16 = B.getInt16Ty();
      Value *Zero = B.CreateCall(InlineAsm::get(FunctionType::get(I16, {I16}, false), "", "=r,0", false), {B.getInt16(0)});
      A0 = B.CreateXor(A0, B.CreateVectorSplat(nelts(A0), Zero));
    }
    F512Val V = f512Decode(L, Lanes(A0), F, Daz);
    Value *QNaN = B.CreateAnd(V.IsNaN, B.CreateNot(V.IsSNaN));
    Value *Parts[8] = {QNaN, B.CreateAnd(V.IsZero, B.CreateNot(V.Sign)), B.CreateAnd(V.IsZero, V.Sign),
                       B.CreateAnd(V.IsInf, B.CreateNot(V.Sign)), B.CreateAnd(V.IsInf, V.Sign),
                       OptDbgF512Mut == 138 ? L.no() : V.IsDen,
                       B.CreateAnd(V.Sign, B.CreateNot(B.CreateOr(V.IsZero, B.CreateOr(V.IsInf, V.IsNaN)))),
                       V.IsSNaN};
    Value *R = L.no();
    for (unsigned I = 0; I < 8; ++I)
      if (Imm >> I & 1)
        R = B.CreateOr(R, Parts[I]);
    if (!Scalar)
      return R;
    R = B.CreateAnd(R, f512Mask(B, Arg(2), 1));
    return B.CreateZExt(f512Lane0(B, R), CI.getType());
  }

  if (Op == "rndscale" || Op == "reduce") {
    // packed (a, imm, src, mask[, sae]); scalar (a, b, src, mask, imm, sae)
    if (!f512Imm(X, Scalar ? 4 : 1, Imm))
      return nullptr;
    F512Val V = f512Decode(L, Lanes(Arg(Scalar ? 1 : 0)), F, Daz);
    Value *Mode = Imm & 4 ? f512Rc(B, Csr) : (Value *)B.getInt32(Imm & 3);
    unsigned M = OptDbgF512Mut == 136 ? 0 : (Imm >> 4) & 15;
    F512Rounded Rd = f512Scaled(L, V, F, M, Mode);
    Value *R = Rd.Bits;
    if (Op == "reduce") { // x - rndscale(x)
      // the subtraction rounds with the immediate's mode too (it decides the sign of a zero)
      F512Sum S = f512Add(L, V.Sign, V.Mag, V.Exp, B.CreateNot(V.Sign), Rd.Mag, Rd.Exp, Mode);
      R = f512Round(L, S.Sign, S.Mag, S.Exp, F, Mode, Ftz);
      R = L.sel(V.IsInf, L.C(0), R);
    }
    R = L.sel(V.IsNaN, Quiet(V), R);
    return Finish(R, A0, Arg(2), Arg(3));
  }

  if (Op == "getexp") { // packed (a, src, mask[, sae]); scalar (a, b, src, mask, sae)
    F512Val V = f512Decode(L, Lanes(Arg(Scalar ? 1 : 0)), F, Daz);
    Value *E = B.CreateAdd(V.Exp, B.CreateSub(L.C(63), L.lz(V.Mag)));
    Value *R = f512FromInt(L, E, false, F, B.getInt32(0));
    R = L.sel(V.IsZero, L.C(OptDbgF512Mut == 139 ? F.inf() : F.sign() | F.inf()), R);
    R = L.sel(V.IsInf, L.C(F.inf()), R);
    R = L.sel(V.IsNaN, Quiet(V), R);
    return Finish(R, A0, Arg(Scalar ? 2 : 1), Arg(Scalar ? 3 : 2));
  }

  if (Op == "getmant") { // packed (a, imm, src, mask[, sae]); scalar (a, b, imm, src, mask, sae)
    if (!f512Imm(X, Scalar ? 2 : 1, Imm))
      return nullptr;
    F512Val V = f512Decode(L, Lanes(Arg(Scalar ? 1 : 0)), F, Daz);
    // normalise: leading bit at P-1; E = unbiased exponent
    Value *Sh = B.CreateSub(L.lz(B.CreateOr(V.Mag, L.C(1))), L.C(64 - F.P));
    Value *M = B.CreateShl(V.Mag, Sh);
    Value *Frac = B.CreateAnd(M, L.C((1ull << (F.P - 1)) - 1));
    Value *E = B.CreateSub(B.CreateAdd(V.Exp, L.C(F.P - 1)), Sh);
    Value *Down; // the result is in [1/2, 1), else [1, 2)
    switch (Imm & 3) {
    case 0: Down = L.no(); break;
    case 1: Down = L.ne(B.CreateAnd(E, L.C(1)), OptDbgF512Mut == 139 ? 1 : 0); break;
    case 2: Down = ConstantInt::getTrue(L.I1); break;
    default: Down = L.ne(B.CreateAnd(Frac, L.C(1ull << (F.P - 2))), 0); break;
    }
    Value *Exp = L.sel(Down, L.C(F.bias() - 1), L.C(F.bias()));
    Value *Sign = Imm & 4 ? L.no() : V.Sign;
    Value *One = B.CreateOr(SignBit(Sign), L.C(F.bias() << (F.P - 1)));
    Value *R = B.CreateOr(SignBit(Sign), B.CreateOr(B.CreateShl(Exp, L.C(F.P - 1)), Frac));
    R = L.sel(V.IsInf, One, R);
    if (Imm & 8)
      R = L.sel(V.Sign, L.C(F.defaultNaN()), R);
    R = L.sel(V.IsZero, One, R);
    R = L.sel(V.IsNaN, Quiet(V), R);
    return Finish(R, A0, Arg(Scalar ? 3 : 2), Arg(Scalar ? 4 : 3));
  }

  if (Op == "scalef") { // (a, b, src, mask[, rc])
    F512Val V = f512Decode(L, Lanes(A0), F, Daz), Y = f512Decode(L, Lanes(Arg(1)), F, Daz);
    Value *Mode = f512Mode(X, CI.arg_size() == 5 ? 4 : -1, Csr);
    if (!Mode)
      return nullptr;
    // n = floor(y), clamped far beyond any exponent range
    Value *Fl = f512ToInt(L, Y, 32, false, B.getInt32(1));
    Value *Sh = B.CreateSExt(B.CreateTrunc(Fl, vty(B.getInt32Ty(), N)), L.I64);
    Value *Huge = B.CreateICmpSGT(B.CreateAdd(Y.Exp, B.CreateSub(L.C(64), L.lz(Y.Mag))), L.C(20));
    Sh = L.sel(Huge, L.sel(Y.Sign, L.C((uint64_t)-100000), L.C(100000)), Sh);
    Value *R = f512Round(L, V.Sign, V.Mag, B.CreateAdd(V.Exp, Sh), F, Mode, OptDbgF512Mut == 137 ? nullptr : Ftz);
    Value *PInf = B.CreateAnd(Y.IsInf, B.CreateNot(Y.Sign)), *NInf = B.CreateAnd(Y.IsInf, Y.Sign);
    Value *Inf = B.CreateOr(SignBit(V.Sign), L.C(F.inf()));
    R = L.sel(B.CreateOr(V.IsInf, V.IsZero), V.Bits, R);
    R = L.sel(PInf, L.sel(V.IsZero, L.C(F.defaultNaN()), Inf), R);
    R = L.sel(NInf, L.sel(V.IsInf, L.C(F.defaultNaN()), SignBit(V.Sign)), R);
    R = L.sel(Y.IsNaN, Quiet(Y), R);
    Value *QofA = L.sel(PInf, L.C(F.inf()), L.sel(NInf, L.C(0), V.Bits));
    R = L.sel(V.IsNaN, L.sel(V.IsSNaN, Quiet(V), QofA), R);
    return Finish(R, A0, Arg(2), Arg(3));
  }

  if (Op == "range") { // packed (a, b, imm, src, mask[, sae]); scalar (a, b, src, mask, imm, sae)
    if (!f512Imm(X, Scalar ? 4 : 2, Imm))
      return nullptr;
    F512Val V = f512Decode(L, Lanes(A0), F, Daz), W = f512Decode(L, Lanes(Arg(1)), F, Daz);
    Value *MagA = B.CreateAnd(V.Bits, L.C(F.sign() - 1)), *MagB = B.CreateAnd(W.Bits, L.C(F.sign() - 1));
    auto Order = [&](const F512Val &U, Value *Mag) { // signed order with -0 below +0
      Value *Neg = B.CreateSub(B.CreateSub(L.C(0), Mag), L.C(OptDbgF512Mut == 138 ? 0 : 1));
      return L.sel(U.Sign, Neg, Mag);
    };
    bool Max = Imm & 1, Abs = Imm & 2;
    Value *TakeB;
    if (!Abs) {
      Value *Ka = Order(V, MagA), *Kb = Order(W, MagB);
      TakeB = Max ? B.CreateICmpSGT(Kb, Ka) : B.CreateICmpSLT(Kb, Ka);
    } else {
      // equal magnitudes: the minimum is the negative one, the maximum the positive one
      Value *Tie = B.CreateAnd(B.CreateICmpEQ(MagA, MagB), Max ? V.Sign : B.CreateNot(V.Sign));
      TakeB = B.CreateOr(Max ? B.CreateICmpUGT(MagB, MagA) : B.CreateICmpULT(MagB, MagA), Tie);
    }
    Value *R = L.sel(TakeB, W.Bits, V.Bits);
    auto Signed = [&](Value *Res) -> Value * {
      Value *Mag = B.CreateAnd(Res, L.C(F.sign() - 1));
      switch ((Imm >> 2) & 3) {
      case 0: return B.CreateOr(Mag, B.CreateAnd(V.Bits, L.C(F.sign())));
      case 1: return Res;
      case 2: return Mag;
      default: return B.CreateOr(Mag, L.C(F.sign()));
      }
    };
    // one quiet NaN: the other operand; two quiet ones: the first, with the sign control (SDE);
    // signalling NaNs are returned quiet
    R = L.sel(V.IsNaN, W.Bits, L.sel(W.IsNaN, V.Bits, R));
    R = Signed(R);
    Value *Both = B.CreateAnd(V.IsNaN, W.IsNaN);
    R = L.sel(Both, Signed(V.Bits), R);
    R = L.sel(W.IsSNaN, Quiet(W), R);
    R = L.sel(V.IsSNaN, Quiet(V), R);
    return Finish(R, A0, Arg(Scalar ? 2 : 3), Arg(Scalar ? 3 : 4));
  }

  // fixupimm: (a, b, table, imm, mask[, sae]); a is what response 0 and a merge mask keep, b is classified
  F512Val V = f512Decode(L, Lanes(Arg(1)), F, Daz);
  Value *AB = Lanes(A0);
  Value *Table = B.CreateBitCast(Arg(2), vty(B.getIntNTy(Elt->getScalarSizeInBits()), nelts(A0)));
  if (Scalar)
    Table = B.CreateInsertElement(PoisonValue::get(vty(Table->getType()->getScalarType(), 1)), f512Lane0(B, Table),
                                  B.getInt32(0));
  Table = B.CreateZExt(Table, L.I64);
  uint64_t One = F.bias() << (F.P - 1);
  Value *Tok = L.sel(V.Sign, L.C(6), L.C(7));
  if (OptDbgF512Mut != 138)
    Tok = L.sel(B.CreateICmpEQ(V.Bits, L.C(One)), L.C(3), Tok);
  Tok = L.sel(V.IsInf, L.sel(V.Sign, L.C(4), L.C(5)), Tok);
  Tok = L.sel(V.IsZero, L.C(2), Tok);
  Tok = L.sel(V.IsNaN, L.sel(V.IsSNaN, L.C(1), L.C(0)), Tok);
  Value *Resp = B.CreateAnd(B.CreateLShr(Table, B.CreateShl(Tok, L.C(2))), L.C(15));
  uint64_t Sg = F.sign(), Inf = F.inf(), MaxF = F.inf() - 1;
  uint64_t Deg90 = Elt->isFloatTy() ? 0x42B40000ull : 0x4056800000000000ull;
  uint64_t Pio2 = Elt->isFloatTy() ? 0x3FC90FDBull : 0x3FF921FB54442D18ull;
  Value *Vals[16] = {AB, V.Bits, B.CreateOr(V.Bits, L.C(Inf | F.quiet())), L.C(F.defaultNaN()), L.C(Sg | Inf),
                     L.C(Inf), B.CreateOr(SignBit(V.Sign), L.C(Inf)), L.C(Sg), L.C(0), L.C(Sg | One), L.C(One),
                     L.C((F.bias() - 1) << (F.P - 1)), L.C(Deg90), L.C(Pio2), L.C(MaxF), L.C(Sg | MaxF)};
  Value *R = Vals[0];
  for (unsigned I = 1; I < 16; ++I)
    R = L.sel(L.eq(Resp, I), Vals[I], R);
  // the scalar forms take the upper elements from the second operand
  return Finish(R, Arg(1), Maskz ? nullptr : A0, Arg(4));
}

// ---- rcp14 and rsqrt14 -------------------------------------------------------
// The algorithm and the two coefficient tables are those of Intel's reference implementation
// recip14.c (BSD-3-Clause, Copyright (c) 2015, Intel Corporation; notice in
// THIRD_PARTY_NOTICES), written here in integers. A piecewise linear approximation on [1,2)
// (and [2,4) for the square root), truncated to 17 significant bits; MXCSR.RC is not used,
// DAZ and FTZ are.
static const uint32_t F512Rcp14Tab[128] = {
    1009, 260119, 977, 256148, 949, 252296, 921, 248558,
    893, 244929, 869, 241405, 843, 237981, 821, 234652,
    797, 231416, 777, 228266, 755, 225202, 735, 222220,
    717, 219314, 699, 216485, 681, 213727, 663, 211038,
    647, 208417, 631, 205859, 617, 203364, 601, 200929,
    587, 198551, 573, 196229, 561, 193960, 547, 191743,
    535, 189576, 523, 187458, 513, 185387, 501, 183360,
    491, 181377, 479, 179439, 469, 177540, 459, 175681,
    451, 173860, 441, 172077, 433, 170330, 423, 168618,
    415, 166940, 407, 165295, 399, 163682, 391, 162101,
    385, 160550, 377, 159027, 369, 157535, 363, 156069,
    357, 154631, 349, 153219, 343, 151832, 337, 150470,
    331, 149133, 325, 147819, 319, 146528, 315, 145260,
    309, 144012, 303, 142787, 299, 141582, 293, 140397,
    289, 139232, 285, 138085, 279, 136959, 275, 135853,
    271, 134763, 267, 133689, 263, 132631, 259, 131589};
static const uint32_t F512Rsqrt14Tab[128] = {
    1001, 520261, 707, 367881, 955, 512437, 675, 362349,
    915, 504953, 647, 357056, 877, 497790, 619, 351992,
    841, 490922, 595, 347136, 807, 484331, 571, 342475,
    775, 478001, 549, 337997, 747, 471909, 527, 333693,
    719, 466046, 509, 329545, 693, 460397, 491, 325551,
    669, 454947, 473, 321697, 647, 449688, 457, 317977,
    625, 444606, 441, 314385, 603, 439694, 427, 310910,
    585, 434939, 413, 307549, 567, 430335, 401, 304295,
    549, 425875, 389, 301139, 533, 421551, 377, 298079,
    517, 417355, 365, 295115, 501, 413284, 355, 292237,
    487, 409329, 345, 289439, 473, 405487, 335, 286722,
    461, 401748, 325, 284080, 449, 398111, 317, 281508,
    437, 394571, 309, 279006, 425, 391127, 301, 276569,
    415, 387770, 293, 274195, 403, 384498, 285, 271882,
    393, 381307, 279, 269625, 385, 378194, 271, 267425,
    375, 375155, 265, 265276, 367, 372190, 259, 263178};

static Value *f512Table(F512L &L, ArrayRef<uint32_t> Data, const char *Name, Value *Index) {
  IRBuilder<> &B = L.B;
  Module &M = *B.GetInsertBlock()->getModule();
  GlobalVariable *G = M.getGlobalVariable(Name, true);
  if (!G) {
    Constant *Init = ConstantDataArray::get(M.getContext(), Data);
    G = new GlobalVariable(M, Init->getType(), true, GlobalValue::PrivateLinkage, Init, Name);
  }
  Value *R = PoisonValue::get(L.I64);
  for (unsigned I = 0; I < L.N; ++I) {
    Value *Ix = B.CreateExtractElement(Index, B.getInt32(I));
    Value *P = B.CreateInBoundsGEP(G->getValueType(), G, {B.getInt32(0), B.CreateTrunc(Ix, B.getInt32Ty())});
    R = B.CreateInsertElement(R, B.CreateZExt(B.CreateLoad(B.getInt32Ty(), P), B.getInt64Ty()), B.getInt32(I));
  }
  return R;
}

// The approximation at x = 1.f (or 2 * 1.f for High, square root only): bits in format F.
static Value *f512ApproxCore(F512L &L, Value *Frac, const F512Fmt &F, bool Sqrt, bool High) {
  IRBuilder<> &B = L.B;
  unsigned M = F.P - 1, TBits = Sqrt ? 5 : 6, XBits = Sqrt ? 15 : 16;
  Value *I = B.CreateLShr(Frac, L.C(M - TBits));
  Value *K = B.CreateSub(B.CreateSub(B.CreateLShr(Frac, L.C(M - XBits)), L.C(512)), B.CreateShl(I, L.C(10)));
  Value *Idx = Sqrt ? B.CreateAdd(B.CreateShl(I, L.C(2)), L.C(High ? 2 : 0)) : B.CreateShl(I, L.C(1));
  if (OptDbgF512Mut == 139) // MUTATION TEST ONLY: the neighbouring slope
    Idx = B.CreateXor(Idx, L.C(Sqrt ? 4 : 2));
  ArrayRef<uint32_t> Tab = Sqrt ? ArrayRef<uint32_t>(F512Rsqrt14Tab) : ArrayRef<uint32_t>(F512Rcp14Tab);
  const char *Name = Sqrt ? "swarog.rsqrt14.table" : "swarog.rcp14.table";
  Value *D = f512Table(L, Tab, Name, Idx), *C = f512Table(L, Tab, Name, B.CreateAdd(Idx, L.C(1)));
  unsigned Unit = High ? 14 : XBits, DShift = High ? 7 : 8;
  // V = c - d * (x - y) in units of 2^-Unit (exact, positive)
  Value *V = B.CreateSub(B.CreateShl(C, L.C(Unit)), B.CreateMul(B.CreateShl(D, L.C(DShift)), K));
  Value *Msb = B.CreateSub(L.C(63), L.lz(V));
  Value *Sig = B.CreateAnd(B.CreateLShr(V, B.CreateSub(Msb, L.C(16))), L.C(0xFFFF));
  unsigned Down = Unit + (Sqrt ? 19 : 18);
  Value *Exp = B.CreateAdd(B.CreateSub(Msb, L.C(Down)), L.C(F.bias()));
  return B.CreateOr(B.CreateShl(Exp, L.C(M)), B.CreateShl(Sig, L.C(M - 16)));
}

static Value *f512Approx(F512L &L, Value *Bits, const F512Fmt &F, bool Sqrt, Value *Daz, Value *Ftz) {
  IRBuilder<> &B = L.B;
  unsigned M = F.P - 1;
  uint64_t Bias = F.bias();
  Constant *FM = L.C((1ull << M) - 1), *One = L.C(Bias << M);
  Value *DazV = B.CreateVectorSplat(L.N, Daz), *FtzV = B.CreateVectorSplat(L.N, Ftz);
  Value *Sgn = B.CreateAnd(Bits, L.C(F.sign())), *Mag = B.CreateAnd(Bits, L.C(F.sign() - 1));
  Value *E = B.CreateLShr(Mag, L.C(M)), *Frac = B.CreateAnd(Bits, FM);
  Value *Den = B.CreateAnd(L.eq(E, 0), L.ne(Frac, 0));
  Value *IsNaN = B.CreateICmpUGT(Mag, L.C(F.inf())), *IsInf = B.CreateICmpEQ(Mag, L.C(F.inf()));
  // a denormal's significand, shifted up to the hidden bit
  Value *Sh = B.CreateSub(L.lz(B.CreateOr(Frac, L.C(1))), L.C(64 - F.P));
  Value *DFrac = B.CreateAnd(B.CreateShl(Frac, Sh), FM);
  Value *NFrac = L.sel(Den, DFrac, Frac);
  Value *Exact1 = L.eq(NFrac, 0);
  if (!Sqrt) {
    Value *R1 = L.sel(Exact1, One, f512ApproxCore(L, NFrac, F, false, false)); // 1 / 1.f
    Value *Signif = B.CreateOr(B.CreateAnd(R1, FM), L.C(1ull << M));
    // normal x: 1/x = R1 * 2^(bias - E)
    Value *R = B.CreateOr(B.CreateAnd(R1, FM), B.CreateShl(B.CreateSub(L.C(2 * Bias - 1), E), L.C(M)));
    Value *Low = L.sel(L.eq(E, 2 * Bias), B.CreateLShr(Signif, L.C(2)), B.CreateLShr(Signif, L.C(1)));
    Value *IsLow = B.CreateICmpUGE(E, L.C(2 * Bias - 1));
    R = L.sel(IsLow, L.sel(FtzV, L.C(0), Low), R);
    R = L.sel(L.eq(E, Bias), R1, R);
    // powers of two
    Value *Pow = L.sel(L.eq(E, 2 * Bias), L.sel(FtzV, L.C(0), L.C(F.quiet())),
                       B.CreateShl(B.CreateSub(L.C(2 * Bias), E), L.C(M)));
    R = L.sel(L.eq(Frac, 0), Pow, R);
    // large denormals (above a quarter of the smallest normal)
    Value *DExp = B.CreateAdd(L.C(2 * Bias - 2), Sh);
    DExp = B.CreateAdd(DExp, B.CreateZExt(B.CreateICmpEQ(R1, One), L.I64));
    R = L.sel(Den, B.CreateOr(B.CreateShl(DExp, L.C(M)), B.CreateAnd(R1, FM)), R);
    R = B.CreateOr(R, Sgn);
    Value *Huge = B.CreateOr(L.eq(Mag, 0), B.CreateAnd(Den, B.CreateOr(DazV, B.CreateICmpULE(Mag, L.C(1ull << (M - 2))))));
    R = L.sel(Huge, B.CreateOr(Sgn, L.C(F.inf())), R);
    R = L.sel(IsInf, Sgn, R);
    return L.sel(IsNaN, B.CreateOr(Bits, L.C(F.quiet())), R);
  }
  Value *Expon = B.CreateSub(L.sel(Den, B.CreateSub(L.C(1), Sh), E), L.C(Bias));
  Value *Odd = L.ne(B.CreateAnd(Expon, L.C(1)), 0);
  Value *N = B.CreateAShr(Expon, L.C(1));
  Value *RLo = L.sel(Exact1, One, f512ApproxCore(L, NFrac, F, true, false));
  Value *R = L.sel(Odd, f512ApproxCore(L, NFrac, F, true, true), RLo);
  R = B.CreateSub(R, B.CreateShl(N, L.C(M)));
  Value *Zero = B.CreateOr(L.eq(Mag, 0), B.CreateAnd(Den, DazV));
  R = L.sel(IsInf, L.C(0), R);
  R = L.sel(L.ne(Sgn, 0), L.C(F.defaultNaN()), R);
  R = L.sel(Zero, B.CreateOr(Sgn, L.C(F.inf())), R);
  return L.sel(IsNaN, B.CreateOr(Bits, L.C(F.quiet())), R);
}

// packed (a, src, mask); scalar (a, b, src, mask): element 0 from b
static Value *lowerF512Approx(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  StringRef Name = cast<CallInst>(X.CI).getCalledFunction()->getName();
  bool Sqrt = Name.contains("rsqrt14"), Scalar = Name.ends_with(".ss") || Name.ends_with(".sd");
  Value *A = X.arg(Scalar ? 1 : 0);
  Type *Elt = A->getType()->getScalarType();
  const F512Fmt &F = Elt->isFloatTy() ? F512Single : F512Double;
  unsigned N = Scalar ? 1 : nelts(A);
  F512L L(B, N);
  Value *Csr = readMxcsr(X);
  Value *Ftz = B.CreateICmpNE(B.CreateAnd(Csr, 0x8000), B.getInt32(0));
  Value *R = f512Approx(L, f512Bits(L, Scalar ? f512Lane0(B, A) : A), F, Sqrt, f512Daz(B, Csr), Ftz);
  Value *V = f512Pack(L, R, Elt);
  if (Scalar)
    return f512Scalar(B, f512Lane0(B, V), X.arg(0), X.arg(2), X.arg(3));
  return f512Merge(B, X.CI.getType(), V, X.arg(1), X.arg(2));
}
