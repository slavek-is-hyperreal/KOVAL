// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Lowerings: the integer operations of AVX-512 F, BW, VL, CD and the mask-register
// operations of BW and DQ. Included by SWARogLower.cpp inside its anonymous
// namespace; rules: rules/wide512.automagicon.
//
// Constant time: variable shuffles read every table element, and compress and expand
// move data through fixed shuffles, so no address or branch depends on an index or a
// mask there (checked by test/ct_wide512.c; the other lowerings are not checked). The
// masked memory store of the narrowing moves may branch on the mask where the CPU has
// no masked store.

static cl::opt<int> OptDbgW512Mut(
    "swarog-debug-wide512-mutation", cl::init(0), cl::Hidden,
    cl::desc("MUTATION TEST ONLY (test/groups/wide512-mutation.sh): breaks one lowering, 1 to 11"));

// ---- pieces ------------------------------------------------------------------

// V in consecutive pieces of K elements (the size of V is a multiple of K).
SmallVector<Value *, 8> w5Split(IRBuilder<> &B, Value *V, unsigned K) {
  unsigned N = nelts(V);
  SmallVector<Value *, 8> P;
  for (unsigned I = 0; I < N; I += K) {
    SmallVector<int, 64> M;
    for (unsigned J = 0; J < K; ++J)
      M.push_back(I + J);
    P.push_back(N == K ? V : shuf(B, V, V, M));
  }
  return P;
}

// The first N elements of V; elements past its end are zero.
Value *w5Resize(IRBuilder<> &B, Value *V, unsigned N) {
  unsigned Have = nelts(V);
  if (Have == N)
    return V;
  SmallVector<int, 64> M;
  for (unsigned I = 0; I < N; ++I)
    M.push_back(I < Have ? I : Have);
  return shuf(B, V, Constant::getNullValue(V->getType()), M);
}

// An operation that works per 128-bit lane, done in the widest native pieces the
// target has: ID256 with AVX2, else ID128 where the target has Need. Returns null
// without either.
Value *w5Native(Ctx &X, Value *A, Value *Bv, Intrinsic::ID ID256, Intrinsic::ID ID128, const char *Need) {
  unsigned Bits = 0;
  if (!genericOnly()) {
    if (ID256 != Intrinsic::not_intrinsic && X.T.has("avx2"))
      Bits = 256;
    else if (ID128 != Intrinsic::not_intrinsic && X.T.has(Need))
      Bits = 128;
  }
  if (!Bits)
    return nullptr;
  IRBuilder<> &B = X.B;
  Function *F = swarog_compat::intrinsicDecl(&X.M, Bits == 256 ? ID256 : ID128);
  auto PA = w5Split(B, A, Bits / eltBits(A)), PB = w5Split(B, Bv, Bits / eltBits(Bv));
  SmallVector<Value *, 4> R;
  for (unsigned I = 0; I < PA.size(); ++I)
    R.push_back(B.CreateCall(F, {PA[I], PB[I]}));
  if (OptDbgW512Mut == 4)
    std::reverse(R.begin(), R.end());
  return concat128(B, R);
}

// ---- operations per 128-bit lane ----------------------------------------------

Value *lowerW5Pack(Ctx &X, bool Unsigned) {
  bool ToByte = eltBits(X.arg(0)) == 16;
  Intrinsic::ID I256 = ToByte ? (Unsigned ? Intrinsic::x86_avx2_packuswb : Intrinsic::x86_avx2_packsswb)
                              : (Unsigned ? Intrinsic::x86_avx2_packusdw : Intrinsic::x86_avx2_packssdw);
  Intrinsic::ID I128 = ToByte ? (Unsigned ? Intrinsic::x86_sse2_packuswb_128 : Intrinsic::x86_sse2_packsswb_128)
                              : (Unsigned ? Intrinsic::x86_sse41_packusdw : Intrinsic::x86_sse2_packssdw_128);
  if (Value *R = w5Native(X, X.arg(0), X.arg(1), I256, I128, !ToByte && Unsigned ? "sse4.1" : "sse2"))
    return R;
  return lowerPack(X, Unsigned);
}

enum class W5Madd { UbSw, Wd };
Value *lowerW5Madd(Ctx &X, W5Madd Op) {
  bool Ub = Op == W5Madd::UbSw;
  if (Value *R = w5Native(X, X.arg(0), X.arg(1),
                          Ub ? Intrinsic::x86_avx2_pmadd_ub_sw : Intrinsic::x86_avx2_pmadd_wd,
                          Ub ? Intrinsic::x86_ssse3_pmadd_ub_sw_128 : Intrinsic::x86_sse2_pmadd_wd,
                          Ub ? "ssse3" : "sse2"))
    return R;
  return Ub ? lowerPmaddUbSw(X) : lowerPmaddWd(X);
}

enum class W5Mulh { Hrs, H, Hu };
Value *lowerW5Mulh(Ctx &X, W5Mulh Op) {
  Value *R = nullptr;
  if (Op == W5Mulh::Hrs)
    R = w5Native(X, X.arg(0), X.arg(1), Intrinsic::x86_avx2_pmul_hr_sw, Intrinsic::x86_ssse3_pmul_hr_sw_128, "ssse3");
  else if (Op == W5Mulh::H)
    R = w5Native(X, X.arg(0), X.arg(1), Intrinsic::x86_avx2_pmulh_w, Intrinsic::x86_sse2_pmulh_w, "sse2");
  else
    R = w5Native(X, X.arg(0), X.arg(1), Intrinsic::x86_avx2_pmulhu_w, Intrinsic::x86_sse2_pmulhu_w, "sse2");
  if (R)
    return R;
  return Op == W5Mulh::Hrs ? lowerPmulhrsw(X) : lowerPmulh(X, Op == W5Mulh::Hu);
}

Value *lowerW5Sad(Ctx &X) {
  if (Value *R = w5Native(X, X.arg(0), X.arg(1), Intrinsic::x86_avx2_psad_bw, Intrinsic::x86_sse2_psad_bw, "sse2"))
    return R;
  return lowerPsad(X);
}

Value *lowerW5Pshufb(Ctx &X) {
  if (X.T.has("avx2") && !genericOnly())
    return w5Native(X, X.arg(0), X.arg(1), Intrinsic::x86_avx2_pshuf_b, Intrinsic::not_intrinsic, "");
  IRBuilder<> &B = X.B;
  auto A = w5Split(B, X.arg(0), 16), S = w5Split(B, X.arg(1), 16);
  SmallVector<Value *, 4> R;
  for (unsigned I = 0; I < A.size(); ++I)
    R.push_back(pshufb128(X, A[I], S[I])); // native with SSSE3, else constant time without it
  return concat128(B, R);
}

// dbpsadbw: per 128-bit lane the dwords of b are shuffled by the immediate; then each
// 8-byte block gives four sums of absolute differences of 4 bytes: a[0..3] against the
// shuffled bytes at offsets 0 and 1, a[4..7] against offsets 2 and 3.
Value *lowerW5Dbpsad(Ctx &X) {
  auto *Imm = dyn_cast<ConstantInt>(X.arg(2));
  if (!Imm) {
    X.Err = "dbpsadbw: the immediate operand must be a compile-time constant";
    return nullptr;
  }
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  unsigned N = nelts(A), V = Imm->getZExtValue();
  SmallVector<int, 64> Pre;
  for (unsigned I = 0; I < N; ++I)
    Pre.push_back(I / 16 * 16 + 4 * ((V >> (2 * (I % 16 / 4))) & 3) + I % 4);
  Value *T = shuf(B, Bv, Bv, Pre);
  Type *I16 = vty(B.getInt16Ty(), N / 2);
  Value *Sum = Constant::getNullValue(I16);
  for (unsigned M = 0; M < 4; ++M) {
    SmallVector<int, 32> MA, MB;
    for (unsigned O = 0; O < N / 2; ++O) {
      unsigned Block = O / 4 * 8, K = O % 4;
      unsigned Off = OptDbgW512Mut == 8 ? (K ^ 1) : K;
      MA.push_back(Block + (K / 2) * 4 + M);
      MB.push_back(Block + Off + M);
    }
    Value *EA = B.CreateZExt(shuf(B, A, A, MA), I16);
    Value *EB = B.CreateZExt(shuf(B, T, T, MB), I16);
    Sum = B.CreateAdd(Sum, B.CreateBinaryIntrinsic(Intrinsic::abs, B.CreateSub(EA, EB), B.getFalse()));
  }
  return Sum;
}

// ---- shifts by a vector of counts ---------------------------------------------

Value *lowerW5Vshift(Ctx &X, ShKind K) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *C = X.arg(1);
  unsigned W = eltBits(A), N = nelts(A);
  if (OptDbgW512Mut == 3)
    C = B.CreateAnd(C, ConstantInt::get(C->getType(), W - 1));
  if (X.T.has("avx2") && !genericOnly() && !(K == ShKind::AShr && W == 64)) {
    Intrinsic::ID ID = K == ShKind::AShr   ? Intrinsic::x86_avx2_psrav_d_256
                       : K == ShKind::LShr ? (W == 64 ? Intrinsic::x86_avx2_psrlv_q_256 : Intrinsic::x86_avx2_psrlv_d_256)
                                           : (W == 64 ? Intrinsic::x86_avx2_psllv_q_256 : Intrinsic::x86_avx2_psllv_d_256);
    Function *F = swarog_compat::intrinsicDecl(&X.M, ID);
    if (W == 16) {
      // AVX2 has no 16-bit form: widen to dwords, where an out-of-range count gives
      // the same low 16 bits (zero, or the sign for the arithmetic shift).
      Type *D8 = vty(B.getInt32Ty(), 8);
      auto PA = w5Split(B, A, 8), PC = w5Split(B, C, 8);
      SmallVector<Value *, 4> R;
      for (unsigned I = 0; I < PA.size(); ++I) {
        Value *WA = K == ShKind::AShr ? B.CreateSExt(PA[I], D8) : B.CreateZExt(PA[I], D8);
        R.push_back(B.CreateTrunc(B.CreateCall(F, {WA, B.CreateZExt(PC[I], D8)}), PA[I]->getType()));
      }
      return concat128(B, R);
    }
    if (W * N >= 256) {
      auto PA = w5Split(B, A, 256 / W), PC = w5Split(B, C, 256 / W);
      SmallVector<Value *, 4> R;
      for (unsigned I = 0; I < PA.size(); ++I)
        R.push_back(B.CreateCall(F, {PA[I], PC[I]}));
      return concat128(B, R);
    }
  }
  return varShift(B, K, A, C);
}

// Shifts by the count in the low 64 bits of an xmm register. SSE2 and AVX2 have them
// with the same out-of-range results, except the arithmetic shift of qwords.
Value *lowerW5Xshift(Ctx &X, ShKind K) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *C = X.arg(1);
  unsigned W = eltBits(A);
  if (genericOnly() || !X.T.has("sse2") || (K == ShKind::AShr && W == 64))
    return lowerPsxx(X, K, true);
  bool Ymm = X.T.has("avx2") && W * nelts(A) >= 256;
  using namespace Intrinsic;
  unsigned S = W == 16 ? 0 : W == 32 ? 1 : 2, Op = K == ShKind::Shl ? 0 : K == ShKind::LShr ? 1 : 2;
  static const ID Sse[3][3] = {{x86_sse2_psll_w, x86_sse2_psll_d, x86_sse2_psll_q},
                               {x86_sse2_psrl_w, x86_sse2_psrl_d, x86_sse2_psrl_q},
                               {x86_sse2_psra_w, x86_sse2_psra_d, not_intrinsic}};
  static const ID Avx[3][3] = {{x86_avx2_psll_w, x86_avx2_psll_d, x86_avx2_psll_q},
                               {x86_avx2_psrl_w, x86_avx2_psrl_d, x86_avx2_psrl_q},
                               {x86_avx2_psra_w, x86_avx2_psra_d, not_intrinsic}};
  Function *F = swarog_compat::intrinsicDecl(&X.M, Ymm ? Avx[Op][S] : Sse[Op][S]);
  SmallVector<Value *, 4> R;
  for (Value *P : w5Split(B, A, (Ymm ? 256 : 128) / W))
    R.push_back(B.CreateCall(F, {P, C}));
  if (OptDbgW512Mut == 4)
    std::reverse(R.begin(), R.end());
  return concat128(B, R);
}

// ---- constant-time table lookup (permvar, vpermi2var, expand) ------------------

// Element j of the result is element (Idx[j] mod T) of the table Srcs, T elements in
// one or two vectors of the type of Idx (integer elements of 16 to 64 bits). Every
// table element is read for every index: no address and no branch depends on it.
Value *w5Table(Ctx &X, ArrayRef<Value *> Srcs, Value *Idx) {
  IRBuilder<> &B = X.B;
  unsigned N = nelts(Idx), W = eltBits(Idx), E = 128 / W, T = N * Srcs.size();
  if (auto *C = dyn_cast<Constant>(Idx)) {
    SmallVector<int, 64> M;
    for (unsigned I = 0; I < N; ++I) {
      auto *El = dyn_cast_or_null<ConstantInt>(C->getAggregateElement(I));
      if (!El)
        break;
      M.push_back(El->getZExtValue() & (T - 1));
    }
    if (M.size() == N)
      return shuf(B, Srcs[0], Srcs.back(), M);
  }
  unsigned Mask = OptDbgW512Mut == 2 && Srcs.size() == 2 ? N - 1 : T - 1;
  Value *Ix = B.CreateAnd(Idx, ConstantInt::get(Idx->getType(), Mask));
  SmallVector<Value *, 8> Lanes; // the table in 128-bit pieces of E elements
  for (Value *S : Srcs)
    for (Value *P : w5Split(B, S, E))
      Lanes.push_back(P);
  unsigned L = Lanes.size();
  auto Pick = [&](unsigned K) { return Lanes[OptDbgW512Mut == 1 ? (K + 1) % L : K]; };

  if (X.T.has("avx2") && !genericOnly() && W >= 32) {
    // vpermd picks among 8 dwords; qwords become pairs of dword indices.
    if (W == 64) {
      Value *V = B.CreateShl(Ix, ConstantInt::get(Ix->getType(), 1));
      V = B.CreateOr(V, B.CreateShl(V, ConstantInt::get(Ix->getType(), 32)));
      V = B.CreateAdd(V, ConstantInt::get(Ix->getType(), 1ULL << 32));
      Ix = B.CreateBitCast(V, vty(B.getInt32Ty(), 2 * N));
    }
    Type *D8 = vty(B.getInt32Ty(), 8);
    SmallVector<Value *, 8> Tab;
    for (unsigned K = 0; K < L; K += 2) {
      Value *Lo = B.CreateBitCast(Pick(K), vty(B.getInt32Ty(), 4));
      Value *Hi = K + 1 < L ? B.CreateBitCast(Pick(K + 1), Lo->getType()) : Constant::getNullValue(Lo->getType());
      Tab.push_back(concat128(B, {Lo, Hi}));
    }
    unsigned ND = nelts(Ix);
    Function *Permd = swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_avx2_permd);
    SmallVector<Value *, 4> R;
    for (Value *S : w5Split(B, w5Resize(B, Ix, alignTo(ND, 8)), 8)) {
      Value *Sel = B.CreateAnd(B.CreateLShr(S, ConstantInt::get(D8, 3)), ConstantInt::get(D8, Tab.size() - 1));
      Value *Out = B.CreateCall(Permd, {Tab[0], S});
      for (unsigned P = 1; P < Tab.size(); ++P)
        Out = B.CreateSelect(B.CreateICmpEQ(Sel, ConstantInt::get(D8, P)), B.CreateCall(Permd, {Tab[P], S}), Out);
      R.push_back(Out);
    }
    return B.CreateBitCast(w5Resize(B, concat128(B, R), ND), Idx->getType());
  }
  for (Value *&P : Lanes) // the forms below join all lanes with or
    P = frozenTable(B, P);

  if (X.T.has("ssse3") && !genericOnly()) {
    // pshufb on byte indices 0..127: for source lane k the index is xored with 16k
    // and saturate-added with 0x70, so bytes of other lanes get bit 7 and give zero.
    bool Ymm = X.T.has("avx2");
    unsigned CB = Ymm ? 32 : 16, EB = W / 8, NB = N * EB;
    Type *I8 = vty(B.getInt8Ty(), NB);
    Value *Bytes = B.CreateBitCast(B.CreateShl(Ix, ConstantInt::get(Ix->getType(), Log2_32(EB))), I8);
    SmallVector<int, 64> Rep;
    SmallVector<Constant *, 64> Off;
    for (unsigned I = 0; I < NB; ++I) {
      Rep.push_back(I / EB * EB);
      Off.push_back(B.getInt8(I % EB));
    }
    Bytes = B.CreateAdd(shuf(B, Bytes, Bytes, Rep), ConstantVector::get(Off));
    Function *Pshufb = swarog_compat::intrinsicDecl(
        &X.M, Ymm ? Intrinsic::x86_avx2_pshuf_b : Intrinsic::x86_ssse3_pshuf_b_128);
    Type *CT = vty(B.getInt8Ty(), CB);
    SmallVector<Value *, 8> Tab;
    for (unsigned K = 0; K < L; ++K) {
      Value *S = B.CreateBitCast(Pick(K), vty(B.getInt8Ty(), 16));
      Tab.push_back(Ymm ? concat128(B, {S, S}) : S);
    }
    SmallVector<Value *, 8> R;
    for (Value *S : w5Split(B, w5Resize(B, Bytes, alignTo(NB, CB)), CB)) {
      Value *Out = Constant::getNullValue(CT);
      for (unsigned K = 0; K < L; ++K) {
        Value *V = B.CreateXor(S, ConstantInt::get(CT, 16 * K));
        V = B.CreateBinaryIntrinsic(Intrinsic::uadd_sat, V, ConstantInt::get(CT, 0x70));
        Out = B.CreateOr(Out, B.CreateCall(Pshufb, {Tab[K], V}));
      }
      R.push_back(Out);
    }
    return B.CreateBitCast(w5Resize(B, concat128(B, R), NB), Idx->getType());
  }

  // Generic (as pshufb128): permutation J of a lane holds element (pos ^ J) at pos;
  // the element at pos takes permutation J of lane k where Ix == k*E + (pos ^ J).
  Type *LT = vty(B.getIntNTy(W), E);
  SmallVector<Value *, 64> Perms;
  for (unsigned K = 0; K < L; ++K) {
    Value *S = B.CreateBitCast(Pick(K), LT);
    for (unsigned J = 0; J < E; ++J) {
      SmallVector<int, 8> M;
      for (unsigned P = 0; P < E; ++P)
        M.push_back(P ^ J);
      Perms.push_back(J ? shuf(B, S, S, M) : S);
    }
  }
  SmallVector<Value *, 8> R;
  for (Value *S : w5Split(B, Ix, E)) {
    Value *Out = Constant::getNullValue(LT);
    for (unsigned K = 0; K < L; ++K) {
      Value *D = B.CreateXor(S, B.CreateAdd(iotaVec(LT), ConstantInt::get(LT, K * E)));
      Out = B.CreateOr(Out, selectXorPerm(B, ArrayRef<Value *>(Perms).slice(K * E, E), D));
    }
    R.push_back(Out);
  }
  return concat128(B, R);
}

// The integer vector of the same shape as V (floats are only moved).
Value *w5Int(IRBuilder<> &B, Value *V) {
  return B.CreateBitCast(V, vty(B.getIntNTy(eltBits(V)), nelts(V)));
}

Value *lowerW5Permvar(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *R = w5Table(X, {w5Int(B, X.arg(0))}, X.arg(1));
  return B.CreateBitCast(R, X.CI.getType());
}

// (a, idx, b)
Value *lowerW5Permi2(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *R = w5Table(X, {w5Int(B, X.arg(0)), w5Int(B, X.arg(2))}, X.arg(1));
  return B.CreateBitCast(R, X.CI.getType());
}

// vpermilps/pd, 512 bit: a variable shuffle within each 128-bit lane; the pd form
// takes its selector from bit 1 of each qword.
Value *lowerW5Permil(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Idx = X.arg(1);
  bool Pd = eltBits(A) == 64;
  if (X.T.has("avx") && !genericOnly()) {
    Function *F = swarog_compat::intrinsicDecl(
        &X.M, Pd ? Intrinsic::x86_avx_vpermilvar_pd_256 : Intrinsic::x86_avx_vpermilvar_ps_256);
    auto PA = w5Split(B, A, nelts(A) / 2), PI = w5Split(B, Idx, nelts(A) / 2);
    Value *L = B.CreateCall(F, {PA[0], PI[0]}), *H = B.CreateCall(F, {PA[1], PI[1]});
    return concat128(B, {L, H});
  }
  Value *Ai = w5Int(B, A);
  if (Pd && OptDbgW512Mut != 2)
    Idx = B.CreateLShr(Idx, ConstantInt::get(Idx->getType(), 1));
  unsigned E = 128 / eltBits(A);
  auto PA = w5Split(B, Ai, E), PI = w5Split(B, Idx, E);
  SmallVector<Value *, 4> R;
  for (unsigned I = 0; I < PA.size(); ++I)
    R.push_back(w5Table(X, {PA[I]}, PI[I]));
  return B.CreateBitCast(concat128(B, R), A->getType());
}

// ---- narrowing moves ----------------------------------------------------------

// The K low bits of an integer mask as <K x i1>; bits past the mask are zero.
Value *w5Bits(IRBuilder<> &B, Value *Mask, unsigned K) {
  unsigned W = Mask->getType()->getIntegerBitWidth();
  return w5Resize(B, B.CreateBitCast(Mask, vty(B.getInt1Ty(), W)), K);
}

enum class W5Sat { Trunc, Signed, Unsigned };

// Each element of V truncated or saturated to DB bits (the unsigned forms read the
// source as unsigned).
Value *w5Narrow(Ctx &X, Value *V, unsigned DB, W5Sat S) {
  IRBuilder<> &B = X.B;
  unsigned SB = eltBits(V), N = nelts(V);
  Type *ST = V->getType();
  if (S == W5Sat::Unsigned && OptDbgW512Mut == 5)
    V = B.CreateBinaryIntrinsic(Intrinsic::smax, V, Constant::getNullValue(ST));
  if (S == W5Sat::Signed) {
    APInt Max = APInt::getSignedMaxValue(DB).sext(SB), Min = APInt::getSignedMinValue(DB).sext(SB);
    V = B.CreateBinaryIntrinsic(Intrinsic::smin, V, ConstantInt::get(ST, Max));
    V = B.CreateBinaryIntrinsic(Intrinsic::smax, V, ConstantInt::get(ST, Min));
  } else if (S == W5Sat::Unsigned) {
    V = B.CreateBinaryIntrinsic(Intrinsic::umin, V, ConstantInt::get(ST, APInt::getMaxValue(DB).zext(SB)));
  }
  return B.CreateTrunc(V, vty(B.getIntNTy(DB), N));
}

// Destination element bits of a narrowing name: "...pmov.qb..." gives 8.
unsigned w5DstBits(Ctx &X) {
  StringRef N = cast<CallInst>(X.CI).getCalledFunction()->getName();
  N = N.drop_front(N.find(".pmov") + 1); // "pmovus.qb.mem.512"
  N = N.drop_front(N.find('.') + 1);     // "qb.mem.512"
  return N[1] == 'b' ? 8 : N[1] == 'w' ? 16 : 32;
}

// (source, passthru, mask): elements not in the mask come from the passthru; elements
// past the source count are zero.
Value *lowerW5Pmov(Ctx &X, W5Sat S) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Pass = X.arg(1), *Mask = X.arg(2);
  unsigned N = nelts(A), DN = nelts(Pass);
  Value *R = w5Resize(B, w5Narrow(X, A, w5DstBits(X), S), DN);
  Value *Res = B.CreateSelect(w5Bits(B, Mask, DN), R, Pass);
  if (N >= DN)
    return Res;
  SmallVector<int, 64> M;
  for (unsigned I = 0; I < DN; ++I)
    M.push_back(I < N ? I : DN + I); // from R: zero there
  return shuf(B, Res, R, M);
}

// (pointer, source, mask): only the selected elements are written.
Value *lowerW5PmovMem(Ctx &X, W5Sat S) {
  IRBuilder<> &B = X.B;
  Value *Ptr = X.arg(0), *A = X.arg(1), *Mask = X.arg(2);
  Value *R = w5Narrow(X, A, w5DstBits(X), S);
  Value *M = w5Bits(B, Mask, nelts(A));
  if (OptDbgW512Mut == 6)
    M = Constant::getAllOnesValue(M->getType());
  return B.CreateMaskedStore(R, Ptr, Align(1), M);
}

// ---- compress and expand ------------------------------------------------------

// Element I of the result is element I - S of V (zero below S).
Value *w5Up(IRBuilder<> &B, Value *V, unsigned S) {
  unsigned N = nelts(V);
  SmallVector<int, 64> M;
  for (unsigned I = 0; I < N; ++I)
    M.push_back(I >= S ? I - S : N);
  return shuf(B, V, Constant::getNullValue(V->getType()), M);
}
// Element I of the result is element I + S of V (zero past the end).
Value *w5Down(IRBuilder<> &B, Value *V, unsigned S) {
  unsigned N = nelts(V);
  SmallVector<int, 64> M;
  for (unsigned I = 0; I < N; ++I)
    M.push_back(I + S < N ? I + S : N);
  return shuf(B, V, Constant::getNullValue(V->getType()), M);
}
// Element i: the sum of V[0..i-1].
Value *w5PrefixBelow(IRBuilder<> &B, Value *V) {
  unsigned N = nelts(V);
  V = w5Up(B, V, 1);
  for (unsigned S = 1; S < (OptDbgW512Mut == 11 ? N / 2 : N); S *= 2)
    V = B.CreateAdd(V, w5Up(B, V, S));
  return V;
}

// Elements selected by the mask, moved to the bottom in order; the rest from the
// passthru. Each element moves down by the number of clear mask bits below it, in
// steps of 1, 2, 4, ... (no two ever meet).
Value *lowerW5Compress(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Pass = X.arg(1), *F = X.arg(2);
  unsigned N = nelts(A);
  Value *V = w5Int(B, A);
  Type *VT = V->getType();
  Value *Z = Constant::getNullValue(VT);
  Value *D = B.CreateSelect(F, w5PrefixBelow(B, B.CreateZExt(B.CreateNot(F), VT)), Z);
  for (unsigned S = 1; S < N; S *= 2) {
    Value *DS = w5Down(B, D, S), *FS = w5Down(B, F, S);
    Constant *Bit = ConstantInt::get(VT, S);
    Value *Take = B.CreateAnd(FS, B.CreateICmpNE(B.CreateAnd(DS, Bit), Z));
    Value *Stay = B.CreateAnd(F, B.CreateICmpEQ(B.CreateAnd(D, Bit), Z));
    V = B.CreateSelect(Take, w5Down(B, V, S), V);
    D = B.CreateSelect(Take, DS, D);
    F = B.CreateOr(Take, OptDbgW512Mut == 7 ? F : Stay);
  }
  return B.CreateBitCast(B.CreateSelect(F, V, w5Int(B, Pass)), A->getType());
}

Value *permuteBytes(Ctx &X, ArrayRef<Value *> Sources, Value *Idx); // intext.inc

// Element i of the result, where the mask is set, is source element number
// (set mask bits below i); elsewhere the passthru.
Value *lowerW5Expand(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Pass = X.arg(1), *F = X.arg(2);
  Value *V = w5Int(B, A);
  Value *Below = w5PrefixBelow(B, B.CreateZExt(F, V->getType()));
  Value *R = eltBits(V) == 8 ? permuteBytes(X, {V}, Below) : w5Table(X, {V}, Below);
  return B.CreateBitCast(B.CreateSelect(F, R, w5Int(B, Pass)), A->getType());
}

// ---- mask registers ------------------------------------------------------------

Value *lowerW5Kadd(Ctx &X) {
  IRBuilder<> &B = X.B;
  Type *I = B.getIntNTy(nelts(X.arg(0)));
  Value *A = B.CreateBitCast(X.arg(0), I), *Bv = B.CreateBitCast(X.arg(1), I);
  Value *S = OptDbgW512Mut == 9 ? B.CreateXor(A, Bv) : B.CreateAdd(A, Bv);
  return B.CreateBitCast(S, X.CI.getType());
}

// ktest: ZF = ((a AND b) == 0), CF = (((NOT a) AND b) == 0).
Value *lowerW5Ktest(Ctx &X, bool Carry) {
  IRBuilder<> &B = X.B;
  Type *I = B.getIntNTy(nelts(X.arg(0)));
  Value *A = B.CreateBitCast(X.arg(0), I), *Bv = B.CreateBitCast(X.arg(1), I);
  if (Carry) {
    if (OptDbgW512Mut == 9)
      std::swap(A, Bv);
    A = B.CreateNot(A);
  }
  Value *Zero = B.CreateICmpEQ(B.CreateAnd(A, Bv), Constant::getNullValue(I));
  return B.CreateZExt(Zero, B.getInt32Ty());
}

// ---- conflict detection ---------------------------------------------------------

// Element i: bit j set for every j < i with a[j] == a[i].
Value *lowerW5Conflict(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0);
  unsigned N = nelts(A);
  Type *VT = A->getType();
  Value *R = Constant::getNullValue(VT);
  for (unsigned K = 1; K < (OptDbgW512Mut == 10 ? N - 1 : N); ++K) {
    SmallVector<Constant *, 16> Bit;
    for (unsigned I = 0; I < N; ++I)
      Bit.push_back(ConstantInt::get(elt(A), I >= K ? 1ULL << (I - K) : 0));
    Value *Eq = B.CreateICmpEQ(A, w5Up(B, A, K));
    R = B.CreateOr(R, B.CreateAnd(B.CreateSExt(Eq, VT), ConstantVector::get(Bit)));
  }
  return R;
}
