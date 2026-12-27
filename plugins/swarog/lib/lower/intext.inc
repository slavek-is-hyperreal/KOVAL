// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Lowerings: dot products, IFMA, VBMI, GFNI and other integer extensions.
// Included by SWARogLower.cpp inside its anonymous namespace; rules: rules/intext.automagicon.
// Nothing here uses an address or a branch that depends on operand data, and no table in
// memory: the native instructions are constant time and crypto code relies on that.

static cl::opt<int> OptDbgIntMut(
    "swarog-debug-intext-mutation", cl::init(0), cl::Hidden,
    cl::desc("120: vpdpbusd by one pmaddubsw; 121: vpdpwssds without the 0x80000000 case; 122: two saturating adds "
             "for signed x unsigned words, and no sign of the odd signed bytes; 123: arithmetic of IFMA/SHA-512/SM3/SM4 wrong; 124: GF(2^8) polynomial; "
             "125: affine matrix row order; 126: byte permutes ignore the top index bit; 127: multishift does not "
             "take the next byte (vpshufbitqmb: takes it); 128: vp2intersect skips one rotation; 129: GFNI/IFMA read an element chosen by data"));

static cl::opt<int> OptDbgSm4Mut(
    "swarog-debug-sm4-mutation", cl::init(0), cl::Hidden,
    cl::desc("1: vector permute inverse with 1/0 = 0; 2: nibble maps ignore the high nibble; 3: a constant affine "
             "matrix of the second quadword ignored; 4: constant of the output map dropped on the bit planes"));

// ---- chunking ----------------------------------------------------------------
// The widest integer vector the target has (SSE2 width without AVX2).
unsigned intWidth(Ctx &X) { return X.T.has("avx2") && !genericOnly() ? 256 : 128; }

Value *bitsAs(IRBuilder<> &B, Value *V, unsigned EltBits) {
  unsigned Bits = nelts(V) * eltBits(V);
  return B.CreateBitCast(V, vty(B.getIntNTy(EltBits), Bits / EltBits));
}

Value *piece(IRBuilder<> &B, Value *V, unsigned First, unsigned Count) {
  SmallVector<int, 64> M;
  for (unsigned I = 0; I < Count; ++I)
    M.push_back(First + I);
  return B.CreateShuffleVector(V, M);
}

// Apply Fn to every ChunkBits-wide piece of the operands (all of the same total width) and
// join the results.
Value *chunked(IRBuilder<> &B, ArrayRef<Value *> Ops, unsigned ChunkBits,
               function_ref<Value *(ArrayRef<Value *>)> Fn) {
  unsigned Bits = nelts(Ops[0]) * eltBits(Ops[0]);
  if (Bits <= ChunkBits)
    return Fn(Ops);
  unsigned K = Bits / ChunkBits;
  SmallVector<Value *, 4> R;
  for (unsigned P = 0; P < K; ++P) {
    SmallVector<Value *, 4> Part;
    for (Value *V : Ops) {
      unsigned N = nelts(V) / K;
      Part.push_back(piece(B, V, P * N, N));
    }
    R.push_back(Fn(Part));
  }
  return concat128(B, R);
}

Value *callX86(Ctx &X, Intrinsic::ID ID, ArrayRef<Value *> Args) {
  return X.B.CreateCall(swarog_compat::intrinsicDecl(&X.M, ID), Args);
}

Constant *splatOf(Value *Like, uint64_t V) { return ConstantInt::get(Like->getType(), V); }

// ---- dot products (AVX512-VNNI, AVX-VNNI, VNNI-INT8, VNNI-INT16, AVX10.2) ----
// pmaddwd: adjacent signed 16-bit products added into 32 bits (wraps only for four 0x8000).
Value *maddWords(Ctx &X, Value *A, Value *Bv) {
  IRBuilder<> &B = X.B;
  unsigned Bits = nelts(A) * eltBits(A);
  if (X.T.has("avx2") && Bits == 256)
    return callX86(X, Intrinsic::x86_avx2_pmadd_wd, {A, Bv});
  if (X.T.has("sse2") && Bits == 128)
    return callX86(X, Intrinsic::x86_sse2_pmadd_wd, {A, Bv});
  Type *I32 = vty(B.getInt32Ty(), nelts(A));
  Value *P = B.CreateMul(B.CreateSExt(A, I32), B.CreateSExt(Bv, I32));
  auto [Ev, Od] = pairSplit(B, P);
  return B.CreateAdd(Ev, Od);
}

// The exact sum of the four byte products of each 32-bit lane.
Value *byteDot(Ctx &X, Value *A, Value *Bv, bool ASigned, bool BSigned) {
  IRBuilder<> &B = X.B;
  unsigned Bits = nelts(A) * eltBits(A);
  A = bitsAs(B, A, 8);
  Bv = bitsAs(B, Bv, 8);
  // u8 x s8 with SSSE3: pmaddubsw saturates its 16-bit sum, so the unsigned operand is split
  // into its low seven bits and bit 7; both partial sums are exact (at most 32258, -32768).
  if (!ASigned && BSigned && ((Bits == 128 && X.T.has("ssse3")) || (Bits == 256 && X.T.has("avx2")))) {
    Intrinsic::ID Ub = Bits == 128 ? Intrinsic::x86_ssse3_pmadd_ub_sw_128 : Intrinsic::x86_avx2_pmadd_ub_sw;
    Value *Ones = ConstantInt::get(vty(B.getInt16Ty(), Bits / 16), 1);
    if (OptDbgIntMut == 120)
      return maddWords(X, callX86(X, Ub, {A, Bv}), Ones);
    Value *Lo = callX86(X, Ub, {B.CreateAnd(A, splatOf(A, 0x7f)), Bv});
    Value *Hi = callX86(X, Ub, {B.CreateAnd(A, splatOf(A, 0x80)), Bv});
    return B.CreateAdd(maddWords(X, Lo, Ones), maddWords(X, Hi, Ones));
  }
  auto Halves = [&](Value *V, bool Signed) -> std::pair<Value *, Value *> {
    Value *W = bitsAs(B, V, 16);
    if (Signed)
      return {B.CreateAShr(B.CreateShl(W, splatOf(W, 8)), splatOf(W, 8)),
              OptDbgIntMut == 122 ? B.CreateLShr(W, splatOf(W, 8)) : B.CreateAShr(W, splatOf(W, 8))};
    return {B.CreateAnd(W, splatOf(W, 0xff)), B.CreateLShr(W, splatOf(W, 8))};
  };
  auto [AE, AO] = Halves(A, ASigned);
  auto [BE, BO] = Halves(Bv, BSigned);
  return B.CreateAdd(maddWords(X, AE, BE), maddWords(X, AO, BO));
}

// vpdp{b,w}{ss,su,us,uu}d[s]: src + the products of the lane, wrapping or saturated once
// (signed unless both operands are unsigned). Operand names: A is the first source.
Value *lowerVpdp(Ctx &X, bool Words, bool ASigned, bool BSigned, bool Sat) {
  IRBuilder<> &B = X.B;
  Value *Src = bitsAs(B, X.arg(0), 32), *A = bitsAs(B, X.arg(1), 32), *Bv = bitsAs(B, X.arg(2), 32);
  Intrinsic::ID SatAdd = ASigned || BSigned ? Intrinsic::sadd_sat : Intrinsic::uadd_sat;
  Value *R = chunked(B, {Src, A, Bv}, intWidth(X), [&](ArrayRef<Value *> P) -> Value * {
    Value *S = P[0];
    if (!Words) {
      Value *Sum = byteDot(X, P[1], P[2], ASigned, BSigned);
      return Sat ? B.CreateBinaryIntrinsic(SatAdd, S, Sum) : B.CreateAdd(S, Sum);
    }
    if (ASigned && BSigned) {
      Value *M = maddWords(X, bitsAs(B, P[1], 16), bitsAs(B, P[2], 16));
      if (!Sat)
        return B.CreateAdd(S, M);
      // The exact sum is in [-2147418112, 2^31]; pmaddwd gives INT_MIN only for +2^31.
      Value *Normal = B.CreateBinaryIntrinsic(Intrinsic::sadd_sat, S, M);
      if (OptDbgIntMut == 121)
        return Normal;
      Value *Min = splatOf(S, 0x80000000u);
      Value *Neg = B.CreateICmpSLT(S, Constant::getNullValue(S->getType()));
      Value *Big = B.CreateSelect(Neg, B.CreateXor(S, Min), splatOf(S, 0x7fffffffu));
      return B.CreateSelect(B.CreateICmpEQ(M, Min), Big, Normal);
    }
    auto Halves = [&](Value *V, bool Signed) -> std::pair<Value *, Value *> {
      if (Signed)
        return {B.CreateAShr(B.CreateShl(V, splatOf(V, 16)), splatOf(V, 16)), B.CreateAShr(V, splatOf(V, 16))};
      return {B.CreateAnd(V, splatOf(V, 0xffff)), B.CreateLShr(V, splatOf(V, 16))};
    };
    auto [AE, AO] = Halves(P[1], ASigned);
    auto [BE, BO] = Halves(P[2], BSigned);
    Value *P0 = B.CreateMul(AE, BE), *P1 = B.CreateMul(AO, BO);
    if (!Sat)
      return B.CreateAdd(B.CreateAdd(S, P0), P1);
    if (!ASigned && !BSigned) // every term is non-negative: saturating twice is exact
      return B.CreateBinaryIntrinsic(SatAdd, B.CreateBinaryIntrinsic(SatAdd, S, P0), P1);
    // signed x unsigned: each product fits i32, their sum does not. Products of opposite
    // signs are added first (cannot overflow), else two saturating steps are exact.
    Value *Zero = Constant::getNullValue(S->getType());
    Value *Opp = B.CreateICmpSLT(B.CreateXor(P0, P1), Zero);
    if (OptDbgIntMut == 122)
      Opp = B.CreateICmpSLT(Zero, Zero);
    Value *First = B.CreateSelect(Opp, B.CreateAdd(P0, P1), P0);
    Value *Then = B.CreateSelect(Opp, Zero, P1);
    return B.CreateBinaryIntrinsic(SatAdd, B.CreateBinaryIntrinsic(SatAdd, S, First), Then);
  });
  return B.CreateBitCast(R, X.CI.getType());
}

// Mutation 129 (tests only): a data-chosen element read, which the constant-time check must reject.
Value *leakElement(IRBuilder<> &B, Value *V, Value *By) {
  Value *I = B.CreateAnd(B.CreateExtractElement(By, B.getInt32(0)),
                         ConstantInt::get(elt(By), nelts(V) - 1));
  Value *E = B.CreateExtractElement(V, B.CreateZExtOrTrunc(I, B.getInt32Ty()));
  return B.CreateInsertElement(V, E, B.getInt32(0));
}

// ---- IFMA (AVX512-IFMA, AVX-IFMA) ---------------------------------------------
// acc + the low or high 52 bits of the 104-bit product of the low 52 bits of b and c.
// Up to four 32 x 32 multiplies (pmuludq, three for the low half); no part overflows 64 bits.
Value *lowerIfma(Ctx &X, bool High) {
  IRBuilder<> &B = X.B;
  Value *Acc = bitsAs(B, X.arg(0), 64), *Y = bitsAs(B, X.arg(1), 64), *Z = bitsAs(B, X.arg(2), 64);
  Value *R = chunked(B, {Acc, Y, Z}, intWidth(X), [&](ArrayRef<Value *> P) -> Value * {
    Value *M52 = splatOf(P[0], (1ull << 52) - 1), *M32 = splatOf(P[0], 0xffffffffull);
    Value *C32 = splatOf(P[0], 32);
    Value *Yv = B.CreateAnd(P[1], M52), *Zv = B.CreateAnd(P[2], M52);
    if (OptDbgIntMut == 129)
      Yv = leakElement(B, Yv, Zv);
    Value *YL = B.CreateAnd(Yv, M32), *YH = B.CreateLShr(Yv, C32);
    Value *ZL = B.CreateAnd(Zv, M32), *ZH = B.CreateLShr(Zv, C32);
    Value *LL = B.CreateMul(YL, ZL);
    Value *Mid = B.CreateAdd(B.CreateMul(YH, ZL), B.CreateMul(YL, ZH));
    Value *V;
    if (!High)
      V = B.CreateAnd(B.CreateAdd(LL, B.CreateShl(Mid, C32)), M52);
    else {
      Value *Carried = OptDbgIntMut == 123 ? Mid : B.CreateAdd(Mid, B.CreateLShr(LL, C32));
      V = B.CreateAdd(B.CreateShl(B.CreateMul(YH, ZH), splatOf(P[0], 12)),
                      B.CreateLShr(Carried, splatOf(P[0], 20)));
    }
    return B.CreateAdd(P[0], V);
  });
  return B.CreateBitCast(R, X.CI.getType());
}

// May the lowering emit instructions of Feature here? The target must have it and the calling
// function must be compiled with it (the backend selects pshufb only then).
bool mayUse(Ctx &X, StringRef Feature) {
  if (!X.T.has(Feature) || genericOnly())
    return false;
  SmallVector<StringRef, 32> F;
  X.CI.getFunction()->getFnAttribute("target-features").getValueAsString().split(F, ',');
  return llvm::is_contained(F, ("+" + Feature).str());
}

// ---- GF(2^8) inverses between two affine maps, without tables in memory --------
uint8_t gfMulByte(uint8_t A, uint8_t Bv) {
  uint8_t R = 0;
  for (int I = 0; I < 8; ++I, A = (A << 1) ^ (A & 0x80 ? 0x1b : 0))
    if (Bv >> I & 1)
      R ^= A;
  return R;
}
uint8_t gfPowByte(uint8_t A, unsigned E) {
  uint8_t R = 1;
  for (unsigned I = 0; I < E; ++I)
    R = gfMulByte(R, A);
  return R;
}

// An affine map of bytes over GF(2): the columns of the matrix and the constant.
struct ByteMap {
  uint8_t Col[8];
  uint8_t C;
  uint8_t linear(uint8_t V) const {
    uint8_t R = 0;
    for (int J = 0; J < 8; ++J)
      if (V >> J & 1)
        R ^= Col[J];
    return R;
  }
  uint8_t operator()(uint8_t V) const { return linear(V) ^ C; }
};
ByteMap byteMap(function_ref<uint8_t(uint8_t)> F) {
  ByteMap M;
  M.C = F(0);
  for (int J = 0; J < 8; ++J)
    M.Col[J] = F(1u << J) ^ M.C;
  return M;
}
ByteMap identityMap() {
  return byteMap([](uint8_t V) { return V; });
}
// The matrix of gf2p8affineqb: output bit i = parity(byte 7-i of Q & x).
ByteMap gfniMap(uint64_t Q, uint8_t C) {
  return byteMap([&](uint8_t V) {
    uint8_t R = 0;
    for (int I = 0; I < 8; ++I)
      R |= (llvm::popcount((unsigned)((Q >> (8 * (7 - I))) & V)) & 1) << I;
    return (uint8_t)(R ^ C);
  });
}
// The inverse of the linear part of the AES S-box affine map (its constant is 0x63).
uint8_t aesLinearInverse(uint8_t S) {
  auto Rot = [](uint8_t V, int N) { return (uint8_t)(V << N | V >> (8 - N)); };
  return Rot(S, 1) ^ Rot(S, 3) ^ Rot(S, 6);
}

Constant *bytes16(IRBuilder<> &B, function_ref<uint8_t(unsigned)> F) {
  SmallVector<Constant *, 16> V;
  for (unsigned I = 0; I < 16; ++I)
    V.push_back(B.getInt8(F(I)));
  return ConstantVector::get(V);
}
std::pair<Value *, Value *> nibbles(IRBuilder<> &B, Value *V) {
  Value *Hi = bitsAs(B, B.CreateLShr(bitsAs(B, V, 16), splatOf(bitsAs(B, V, 16), 4)), 8);
  return {B.CreateAnd(V, splatOf(V, 15)), B.CreateAnd(Hi, splatOf(Hi, 15))};
}
// An affine map of 16 bytes as two pshufb lookups, one per nibble (SSSE3).
Value *nibbleMap(Ctx &X, Value *V, const ByteMap &M) {
  IRBuilder<> &B = X.B;
  auto [Lo, Hi] = nibbles(B, V);
  Value *R = pshufb128(X, bytes16(B, [&](unsigned N) { return M(N); }), Lo);
  if (OptDbgSm4Mut == 2)
    return R;
  return B.CreateXor(R, pshufb128(X, bytes16(B, [&](unsigned N) { return M.linear(N << 4); }), Hi));
}

// Out(inverse(In(v))) on 16 bytes with seven pshufb and two more for In (SSSE3), in the
// vector permute style of M. Hamburg, "Accelerating AES with Vector Permute Instructions"
// (CHES 2009). The tables are computed here:
// GF(2^8) is written as x = i*u + k*w over F = GF(2^4) with the norm c*(k^2 + a*i*k + a*i^2),
// z^2 + a*z + a irreducible over F. With j = i + k and N' = k^2 + a*i*k + a*i^2,
//   io = 1/(1/i + a/k) + j = N'/(k + a*i),   jo = 1/(1/j + a/k) + i = N'/(k + a*j),
// and 1/x is linear in 1/io and 1/jo. "1/0" is the byte 0x80: pshufb gives 0 for it.
struct VPermTower {
  uint8_t F[16];    // the elements of GF(2^4) inside the AES field, by their 4-bit index
  uint8_t Split[256]; // x -> i << 4 | k
  uint8_t A;        // index of a
  uint8_t U, W;     // 1/x = U * 1/io + W * 1/jo
};
const VPermTower &vpermTower() {
  static const VPermTower T = [] {
    VPermTower R = {};
    // a basis of GF(2^4) = {z : z^16 = z}
    unsigned Size = 1;
    for (unsigned Z = 1; Size < 16; ++Z) {
      if (gfPowByte(Z, 16) != Z || llvm::is_contained(ArrayRef<uint8_t>(R.F, Size), Z))
        continue;
      for (unsigned I = 0; I < Size; ++I)
        R.F[Size + I] = R.F[I] ^ Z;
      Size *= 2;
    }
    auto Norm = [](uint8_t V) { return gfPowByte(V, 17); };
    for (unsigned Ai = 1; Ai < 16; ++Ai) {
      uint8_t Av = R.F[Ai];
      bool Root = false;
      for (uint8_t Z : R.F)
        Root |= (gfMulByte(Z, Z) ^ gfMulByte(Av, Z) ^ Av) == 0;
      if (Root)
        continue;
      for (unsigned Wv = 1; Wv < 256; ++Wv)
        for (unsigned Uv = 1; Uv < 256; ++Uv) {
          uint8_t C = Norm(Wv);
          if (Norm(Uv) != gfMulByte(C, Av) || Norm(Uv ^ Wv) != C)
            continue;
          R.A = Ai;
          for (unsigned I = 0; I < 16; ++I)
            for (unsigned K = 0; K < 16; ++K)
              R.Split[gfMulByte(R.F[I], Uv) ^ gfMulByte(R.F[K], Wv)] = I << 4 | K;
          auto Inv = [](uint8_t V) { return gfPowByte(V, 254); };
          uint8_t Ub = gfPowByte(Uv, 16), Wb = gfPowByte(Wv, 16), Ic = Inv(C);
          uint8_t Sum = gfMulByte(gfMulByte(Ub, Ic), Inv(Av)); // U + W
          R.W = gfMulByte(gfMulByte(Wb, Ic) ^ Sum, Inv(Av));
          R.U = Sum ^ R.W;
          return R;
        }
    }
    llvm_unreachable("no tower basis of GF(2^8)");
  }();
  return T;
}

Value *vpermInverse(Ctx &X, Value *V, const ByteMap &In, const ByteMap &Out) {
  IRBuilder<> &B = X.B;
  const VPermTower &T = vpermTower();
  auto Index = [&](uint8_t E) {
    for (unsigned I = 0; I < 16; ++I)
      if (T.F[I] == E)
        return I;
    llvm_unreachable("not in GF(2^4)");
  };
  // n -> index of s/F[n], or 0x80 for n = 0
  auto Over = [&](uint8_t S) {
    return bytes16(B, [&](unsigned N) -> uint8_t {
      if (!N)
        return OptDbgSm4Mut == 1 ? 0 : 0x80;
      return Index(gfMulByte(S, gfPowByte(T.F[N], 254)));
    });
  };
  Constant *InvT = Over(1), *AOverT = Over(T.F[T.A]);
  auto Look = [&](Value *Table, Value *Ix) { return pshufb128(X, Table, Ix); };
  ByteMap Split = byteMap([&](uint8_t N) { return T.Split[In(N)]; });
  auto [K, I] = nibbles(B, nibbleMap(X, V, Split));
  Value *J = B.CreateXor(I, K);
  Value *Ak = Look(AOverT, K);
  Value *Iak = B.CreateXor(Look(InvT, I), Ak), *Jak = B.CreateXor(Look(InvT, J), Ak);
  Value *Io = B.CreateXor(Look(InvT, Iak), J), *Jo = B.CreateXor(Look(InvT, Jak), I);
  auto OutT = [&](uint8_t S) {
    return bytes16(B, [&](unsigned N) { return Out.linear(gfMulByte(S, gfPowByte(T.F[N], 254))); });
  };
  Value *R = B.CreateXor(Look(OutT(T.U), Io), Look(OutT(T.W), Jo));
  // the constant stays outside the tables: an infinite index makes pshufb return 0
  return B.CreateXor(R, splatOf(R, Out.C));
}

// Out(inverse(In(v))) on 16 bytes (<16 x i8>), inverse in the AES field with 0 -> 0.
//  * SSSE3: vpermInverse. An aesenclast form is not used: measured on Ivy Bridge it gave at
//    most 7% more throughput and 9 to 15% more latency.
//  * else: the Boyar-Peralta circuit of the AES lowering, both maps on its bit planes.
Value *gfInvMap(Ctx &X, Value *V, const ByteMap &In, const ByteMap &Out) {
  IRBuilder<> &B = X.B;
  if (mayUse(X, "ssse3"))
    return vpermInverse(X, V, In, Out);
  // the circuit gives Aff(inverse(v)) with Aff(y) = L(y) + 0x63: undo Aff, then apply Out
  ByteMap Post = byteMap([&](uint8_t S) { return Out(aesLinearInverse(S ^ 0x63)); });
  if (OptDbgSm4Mut == 4)
    Post.C = 0;
  return bitsAs(B, sboxBP(B, bitsAs(B, V, 64), 0, In.Col, In.C, Post.Col, Post.C), 8);
}

// ---- GFNI ----------------------------------------------------------------------
// GF(2^8) product of bytes modulo x^8+x^4+x^3+x+1: Horner over the bits of b.
Value *gfMul(IRBuilder<> &B, Value *A, Value *Bv) {
  Value *Zero = Constant::getNullValue(A->getType());
  Value *Poly = splatOf(A, OptDbgIntMut == 124 ? 0x1d : 0x1b);
  Value *R = Zero;
  for (int I = 7; I >= 0; --I) {
    Value *Carry = B.CreateSExt(B.CreateICmpSLT(R, Zero), A->getType());
    R = B.CreateXor(B.CreateAdd(R, R), B.CreateAnd(Carry, Poly));
    Value *Bit = splatOf(A, 1u << I);
    Value *Set = B.CreateSExt(B.CreateICmpEQ(B.CreateAnd(Bv, Bit), Bit), A->getType());
    R = B.CreateXor(R, B.CreateAnd(Set, A));
  }
  return R;
}

// The affine transform of 16 bytes by two pshufb lookups per quadword, whose tables are
// computed from the transposed matrix (byte j of a quadword of Columns = column j). For a
// constant matrix the tables fold to constants, and equal matrices in both quadwords leave
// two pshufb; with a variable matrix this would be longer than the column loop.
Value *affineByTables(Ctx &X, Value *XV, Value *Columns, unsigned Imm) {
  IRBuilder<> &B = X.B;
  auto [Lo, Hi] = nibbles(B, XV);
  Value *Half[2];
  for (unsigned Q = 0; Q < 2; ++Q) {
    Value *T[2] = {splatOf(XV, Imm), Constant::getNullValue(XV->getType())};
    for (unsigned J = 0; J < 8; ++J) {
      unsigned At = 8 * (OptDbgSm4Mut == 3 ? 0 : Q) + J;
      Value *Col = B.CreateShuffleVector(Columns, SmallVector<int, 16>(16, At));
      Value *Has = bytes16(B, [&](unsigned N) { return (N >> (J & 3) & 1) ? 0xff : 0; });
      T[J / 4] = B.CreateXor(T[J / 4], B.CreateAnd(Col, Has));
    }
    Half[Q] = B.CreateXor(pshufb128(X, T[0], Lo), pshufb128(X, T[1], Hi));
  }
  return B.CreateShuffleVector(Half[0], Half[1], {0, 1, 2, 3, 4, 5, 6, 7, 24, 25, 26, 27, 28, 29, 30, 31});
}

// Affine transform over GF(2) with the 8 x 8 matrix of each 64-bit lane: bit i of an output
// byte is parity(matrix byte 7-i & x) ^ imm bit i. It is evaluated by columns: the matrix is
// transposed once (constant matrices fold away) and column j is added where bit j of x is set.
// Whether the matrix is constant is only known after inlining: both forms are emitted, selected
// by llvm.is.constant, and the optimizer keeps one.
Value *gfAffine(Ctx &X, Value *XV, Value *Matrix, unsigned Imm) {
  IRBuilder<> &B = X.B;
  unsigned N = nelts(XV);
  Type *BT = XV->getType();
  Value *M = bitsAs(B, Matrix, 8);
  SmallVector<int, 32> Rev;
  for (unsigned I = 0; I < N; ++I)
    Rev.push_back(OptDbgIntMut == 125 ? (int)I : (int)((I & ~7u) | (7 - (I & 7))));
  Value *T = bitsAs(B, B.CreateShuffleVector(M, Rev), 64);
  auto Swap = [&](unsigned S, uint64_t Mask) {
    Value *D = B.CreateAnd(B.CreateXor(T, B.CreateLShr(T, splatOf(T, S))), splatOf(T, Mask));
    T = B.CreateXor(T, B.CreateXor(D, B.CreateShl(D, splatOf(T, S))));
  };
  Swap(7, 0x00AA00AA00AA00AAull);
  Swap(14, 0x0000CCCC0000CCCCull);
  Swap(28, 0x00000000F0F0F0F0ull);
  Value *Tb = bitsAs(B, T, 8);
  Value *Known = nullptr, *Fast = nullptr;
  if (mayUse(X, "ssse3") && !X.CI.getFunction()->hasOptNone()) {
    Value *Q = bitsAs(B, Matrix, 64);
    Known = B.CreateIntrinsic(Intrinsic::is_constant, {Q->getType()}, {Q});
    Fast = chunked(B, {XV, Tb}, 128, [&](ArrayRef<Value *> P) { return affineByTables(X, P[0], P[1], Imm); });
  }
  Value *R = splatOf(XV, Imm);
  for (unsigned J = 0; J < 8; ++J) {
    SmallVector<int, 32> Bc;
    for (unsigned I = 0; I < N; ++I)
      Bc.push_back((I & ~7u) | J);
    Value *Col = B.CreateShuffleVector(Tb, Bc);
    Value *Bit = splatOf(XV, 1u << J);
    Value *Set = B.CreateSExt(B.CreateICmpEQ(B.CreateAnd(XV, Bit), Bit), BT);
    R = B.CreateXor(R, B.CreateAnd(Set, Col));
  }
  return Known ? B.CreateSelect(Known, Fast, R) : R;
}

enum class GfOp { Mul, Affine, AffineInv };

Value *lowerGfni(Ctx &X, GfOp Op) {
  IRBuilder<> &B = X.B;
  uint64_t Imm = 0;
  if (Op != GfOp::Mul && !constImm(X, 2, "immediate", Imm))
    return nullptr;
  Value *A = bitsAs(B, X.arg(0), 8), *Bv = bitsAs(B, X.arg(1), 8);
  // The inverse works on 16 bytes at a time (pshufb tables and the S-box circuit).
  unsigned Width = Op == GfOp::AffineInv ? 128 : intWidth(X);
  Value *R = chunked(B, {A, Bv}, Width, [&](ArrayRef<Value *> P) -> Value * {
    Value *In = P[0];
    if (OptDbgIntMut == 129)
      In = leakElement(B, In, P[1]);
    if (Op == GfOp::Mul)
      return gfMul(B, In, P[1]);
    if (Op == GfOp::AffineInv)
      In = gfInvMap(X, In, identityMap(), identityMap());
    return gfAffine(X, In, P[1], Imm & 0xff);
  });
  return B.CreateBitCast(R, X.CI.getType());
}

// ---- AVX512-VBMI, BITALG, VP2INTERSECT ------------------------------------------
// vpermb (one source) and vpermi2b / vpermt2b (two): element J is byte idx[J] of the table
// made of the sources. 16-byte piece K of the table is selected by pshufb with the index
// (idx ^ K*16) +sat 0x70, which has bit 7 set unless the index points into that piece.
Value *permuteBytes(Ctx &X, ArrayRef<Value *> Sources, Value *Idx) {
  IRBuilder<> &B = X.B;
  unsigned N = nelts(Idx), Total = N * Sources.size();
  unsigned Top = Total - 1;
  if (OptDbgIntMut == 126)
    Top >>= 1;
  // constant indices: a plain shuffle
  if (auto *C = dyn_cast<Constant>(Idx)) {
    Value *All = Sources.size() == 1 ? Sources[0] : concat128(B, Sources);
    SmallVector<int, 128> M;
    for (unsigned I = 0; I < N; ++I)
      if (auto *E = dyn_cast_or_null<ConstantInt>(C->getAggregateElement(I)))
        M.push_back(E->getZExtValue() & Top);
    if (M.size() == N)
      return B.CreateShuffleVector(All, M);
  }
  SmallVector<Value *, 8> Table;
  for (Value *S : Sources) {
    S = frozenTable(B, S);
    for (unsigned K = 0; K < N / 16; ++K)
      Table.push_back(piece(B, S, 16 * K, 16));
  }
  unsigned Width = intWidth(X);
  return chunked(B, {Idx}, Width, [&](ArrayRef<Value *> P) -> Value * {
    Value *I = B.CreateAnd(P[0], splatOf(P[0], Top));
    unsigned Len = nelts(I);
    Value *R = nullptr;
    for (unsigned K = 0; K < Table.size(); ++K) {
      Value *Sel = B.CreateBinaryIntrinsic(Intrinsic::uadd_sat, B.CreateXor(I, splatOf(I, 16 * K)), splatOf(I, 0x70));
      Value *Part;
      if (Len == 32) {
        SmallVector<int, 32> Twice;
        for (unsigned J = 0; J < 32; ++J)
          Twice.push_back(J & 15);
        Part = callX86(X, Intrinsic::x86_avx2_pshuf_b, {B.CreateShuffleVector(Table[K], Twice), Sel});
      } else
        Part = pshufb128(X, Table[K], Sel);
      R = R ? B.CreateOr(R, Part) : Part;
    }
    return R;
  });
}

Value *lowerPermb(Ctx &X) { return permuteBytes(X, {X.arg(0)}, X.arg(1)); }
// llvm.x86.avx512.vpermi2var.qi(a, idx, b)
Value *lowerPermb2(Ctx &X) { return permuteBytes(X, {X.arg(0), X.arg(2)}, X.arg(1)); }

// Bytes (index & 7) of the own 64-bit lane: pshufb index for 16 bytes.
Value *laneByteIndex(IRBuilder<> &B, Value *Index) {
  SmallVector<Constant *, 16> Base;
  for (unsigned I = 0; I < 16; ++I)
    Base.push_back(B.getInt8(I & 8));
  return B.CreateOr(B.CreateAnd(Index, splatOf(Index, 7)), ConstantVector::get(Base));
}

// vpmultishiftqb(ctrl, data): byte J is the 8 bits of its quadword of data that start at bit
// ctrl[J] & 63, wrapping around.
Value *lowerMultishift(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *C = bitsAs(B, X.arg(0), 8), *D = frozenTable(B, bitsAs(B, X.arg(1), 8));
  Value *R = chunked(B, {C, D}, 128, [&](ArrayRef<Value *> P) -> Value * {
    Value *Ctl = B.CreateAnd(P[0], splatOf(P[0], 63));
    if (X.T.has("ssse3") && !genericOnly()) {
      Type *W = vty(B.getInt16Ty(), 8), *Half = vty(B.getInt8Ty(), 8);
      // byte s = ctrl >> 3 and the next one of the lane make a 16-bit window
      Value *Sh = bitsAs(B, B.CreateLShr(bitsAs(B, Ctl, 16), ConstantInt::get(W, 3)), 8);
      Value *Lo = pshufb128(X, P[1], laneByteIndex(B, Sh));
      Value *Next = OptDbgIntMut == 127 ? Sh : B.CreateAdd(Sh, splatOf(Sh, 1));
      Value *Hi = pshufb128(X, P[1], laneByteIndex(B, Next));
      // (window * 2^(7 - (ctrl & 7))) >> 7: a per-lane shift right by multiplication
      SmallVector<Constant *, 16> Pow;
      for (unsigned I = 0; I < 16; ++I)
        Pow.push_back(B.getInt8(I < 8 ? 0x80 >> I : 0));
      Value *Mul = pshufb128(X, ConstantVector::get(Pow), B.CreateAnd(Ctl, splatOf(Ctl, 7)));
      Value *Zero = Constant::getNullValue(Mul->getType());
      SmallVector<Value *, 2> Out;
      for (unsigned H = 0; H < 2; ++H) {
        SmallVector<int, 16> Il;
        for (unsigned I = 0; I < 8; ++I) {
          Il.push_back(8 * H + I);
          Il.push_back(16 + 8 * H + I);
        }
        Value *Win = B.CreateBitCast(B.CreateShuffleVector(Lo, Hi, Il), W);
        Value *M = B.CreateBitCast(B.CreateShuffleVector(Mul, Zero, Il), W);
        Value *V = B.CreateLShr(B.CreateMul(Win, M), ConstantInt::get(W, 7));
        Out.push_back(B.CreateTrunc(V, Half));
      }
      return concat128(B, Out);
    }
    // without pshufb: one variable rotate of both quadwords per byte position
    Value *Cq = bitsAs(B, Ctl, 64), *Dq = bitsAs(B, P[1], 64);
    Value *R = Constant::getNullValue(Dq->getType());
    for (unsigned J = 0; J < 8; ++J) {
      Value *Amt = B.CreateAnd(B.CreateLShr(Cq, splatOf(Cq, 8 * J)), splatOf(Cq, 63));
      Value *Rot = B.CreateIntrinsic(Intrinsic::fshr, {Dq->getType()}, {Dq, Dq, Amt});
      if (OptDbgIntMut == 127)
        Rot = B.CreateLShr(Dq, Amt);
      R = B.CreateOr(R, B.CreateShl(B.CreateAnd(Rot, splatOf(Cq, 0xff)), splatOf(Cq, 8 * J)));
    }
    return bitsAs(B, R, 8);
  });
  return B.CreateBitCast(R, X.CI.getType());
}

// vpshufbitqmb(data, ctrl): mask bit J is bit ctrl[J] & 63 of the quadword of data of byte J.
Value *lowerShufBitQMB(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *D = frozenTable(B, bitsAs(B, X.arg(0), 8)), *C = bitsAs(B, X.arg(1), 8);
  Value *R = chunked(B, {D, C}, 128, [&](ArrayRef<Value *> P) -> Value * {
    Value *Ctl = B.CreateAnd(P[1], splatOf(P[1], 63));
    Value *Bytes;
    if (X.T.has("ssse3") && !genericOnly()) {
      Value *Sh = bitsAs(B, B.CreateLShr(bitsAs(B, Ctl, 16), splatOf(bitsAs(B, Ctl, 16), 3)), 8);
      if (OptDbgIntMut == 127)
        Sh = B.CreateAdd(Sh, splatOf(Sh, 1));
      Value *Byte = pshufb128(X, P[0], laneByteIndex(B, Sh));
      SmallVector<Constant *, 16> Pow;
      for (unsigned I = 0; I < 16; ++I)
        Pow.push_back(B.getInt8(I < 8 ? 1u << I : 0));
      Value *Bit = pshufb128(X, ConstantVector::get(Pow), B.CreateAnd(Ctl, splatOf(Ctl, 7)));
      Bytes = B.CreateAnd(Byte, Bit);
    } else {
      Value *Cq = bitsAs(B, Ctl, 64), *Dq = bitsAs(B, P[0], 64);
      Value *Acc = Constant::getNullValue(Dq->getType());
      for (unsigned J = 0; J < 8; ++J) {
        Value *Amt = B.CreateAnd(B.CreateLShr(Cq, splatOf(Cq, 8 * J)), splatOf(Cq, 63));
        Value *Bit = B.CreateAnd(B.CreateLShr(Dq, Amt), splatOf(Cq, 1));
        Acc = B.CreateOr(Acc, B.CreateShl(Bit, splatOf(Cq, 8 * J)));
      }
      Bytes = bitsAs(B, Acc, 8);
    }
    return B.CreateICmpNE(Bytes, Constant::getNullValue(Bytes->getType()));
  });
  return R;
}

// vp2intersect{d,q}(a, b): bit i of k1 = a[i] occurs in b; bit j of k2 = b[j] occurs in a.
Value *lowerVp2Intersect(Ctx &X) {
  IRBuilder<> &B = X.B;
  auto *RT = cast<StructType>(X.CI.getType());
  unsigned N = cast<FixedVectorType>(RT->getElementType(0))->getNumElements();
  unsigned EB = nelts(X.arg(0)) * eltBits(X.arg(0)) / N;
  Value *A = bitsAs(B, X.arg(0), EB), *Bv = bitsAs(B, X.arg(1), EB);
  Value *Res = PoisonValue::get(RT);
  for (unsigned Side = 0; Side < 2; ++Side) {
    Value *K = Constant::getNullValue(RT->getElementType(0));
    for (unsigned Rot = 0; Rot < N - (OptDbgIntMut == 128); ++Rot) {
      SmallVector<int, 16> M;
      for (unsigned I = 0; I < N; ++I)
        M.push_back((I + Rot) % N);
      Value *Other = Side ? A : Bv;
      K = B.CreateOr(K, B.CreateICmpEQ(Side ? Bv : A, B.CreateShuffleVector(Other, M)));
    }
    Res = B.CreateInsertValue(Res, K, Side);
  }
  return Res;
}

// ---- SHA-512, SM3, SM4 --------------------------------------------------------
// Constant time: adds, xors, rotates by constants; the SM4 S-box is computed, not looked up.
Value *rotlV(IRBuilder<> &B, Value *V, unsigned N) {
  return B.CreateIntrinsic(Intrinsic::fshl, {V->getType()}, {V, V, splatOf(V, N)});
}
Value *rotrV(IRBuilder<> &B, Value *V, unsigned N) {
  return B.CreateIntrinsic(Intrinsic::fshr, {V->getType()}, {V, V, splatOf(V, N)});
}
// rotr(x, a) ^ rotr(x, b) ^ (rotr(x, c) or x >> c)
Value *sigma64(IRBuilder<> &B, Value *X, unsigned A, unsigned Bv, unsigned C, bool Shift) {
  if (OptDbgIntMut == 123)
    A = A + 1;
  Value *Third = Shift ? B.CreateLShr(X, splatOf(X, C)) : rotrV(B, X, C);
  return B.CreateXor(B.CreateXor(rotrV(B, X, A), rotrV(B, X, Bv)), Third);
}

// dst[i] = w[i] + sigma0(w[i + 1]), i = 0..3; w[4] is the low quadword of the second operand.
Value *lowerSha512Msg1(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *W = bitsAs(B, X.arg(0), 64), *V = bitsAs(B, X.arg(1), 64);
  Value *Ext = B.CreateShuffleVector(V, {0, 1, 0, 1});
  Value *Next = B.CreateShuffleVector(W, Ext, {1, 2, 3, 4});
  return B.CreateBitCast(B.CreateAdd(W, sigma64(B, Next, 1, 8, 7, true)), X.CI.getType());
}

// W16..W19 = a[0..3] + sigma1(W14, W15, W16, W17); W14, W15 are the high half of b.
Value *lowerSha512Msg2(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = bitsAs(B, X.arg(0), 64), *Bv = bitsAs(B, X.arg(1), 64);
  Value *Lo = B.CreateAdd(B.CreateShuffleVector(A, {0, 1}), sigma64(B, B.CreateShuffleVector(Bv, {2, 3}), 19, 61, 6, true));
  Value *Hi = B.CreateAdd(B.CreateShuffleVector(A, {2, 3}), sigma64(B, Lo, 19, 61, 6, true));
  return B.CreateBitCast(B.CreateShuffleVector(Lo, Hi, {0, 1, 2, 3}), X.CI.getType());
}

// Two rounds. a = {H, G, D, C} (low to high), b = {F, E, B, A}, k = two words W + K.
Value *lowerSha512Rnds2(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *Av = bitsAs(B, X.arg(0), 64), *Bv = bitsAs(B, X.arg(1), 64), *K = bitsAs(B, X.arg(2), 64);
  Value *A = lane(B, Bv, 3), *Bb = lane(B, Bv, 2), *C = lane(B, Av, 3), *D = lane(B, Av, 2);
  Value *E = lane(B, Bv, 1), *F = lane(B, Bv, 0), *G = lane(B, Av, 1), *H = lane(B, Av, 0);
  for (unsigned I = 0; I < 2; ++I) {
    Value *Ch = B.CreateXor(B.CreateAnd(E, F), B.CreateAnd(B.CreateNot(E), G));
    Value *Maj = B.CreateXor(B.CreateAnd(A, B.CreateXor(Bb, C)), B.CreateAnd(Bb, C));
    Value *T1 = B.CreateAdd(B.CreateAdd(Ch, sigma64(B, E, 14, 18, 41, false)), B.CreateAdd(lane(B, K, I), H));
    Value *T2 = B.CreateAdd(Maj, sigma64(B, A, 28, 34, 39, false));
    H = G;
    G = F;
    F = E;
    E = B.CreateAdd(D, T1);
    D = C;
    C = Bb;
    Bb = A;
    A = B.CreateAdd(T1, T2);
  }
  Value *R = PoisonValue::get(Av->getType());
  Value *Out[4] = {F, E, Bb, A};
  for (unsigned I = 0; I < 4; ++I)
    R = B.CreateInsertElement(R, Out[I], B.getInt32(I));
  return B.CreateBitCast(R, X.CI.getType());
}

// P1(x) = x ^ rol(x, 15) ^ rol(x, 23); P0(x) = x ^ rol(x, 9) ^ rol(x, 17) (GB/T 32905).
Value *sm3P(IRBuilder<> &B, Value *V, unsigned A, unsigned Bv) {
  return B.CreateXor(V, B.CreateXor(rotlV(B, V, A), rotlV(B, V, Bv)));
}

// (w7..w10, w13..w15, w0..w3): P1(w[j+7] ^ w[j] ^ rol(w[j+13], 15)) for j = 0..2; the last
// lane has no w16 yet and lacks that term.
Value *lowerSm3Msg1(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = bitsAs(B, X.arg(0), 32), *Bv = bitsAs(B, X.arg(1), 32), *C = bitsAs(B, X.arg(2), 32);
  Value *Hi = B.CreateShuffleVector(Bv, Constant::getNullValue(Bv->getType()), {0, 1, 2, 4});
  Value *T = B.CreateXor(B.CreateXor(A, C), rotlV(B, Hi, 15));
  return B.CreateBitCast(sm3P(B, T, OptDbgIntMut == 123 ? 14 : 15, 23), X.CI.getType());
}

// (the result of msg1, w3..w6, w10..w13) -> w16..w19
Value *lowerSm3Msg2(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = bitsAs(B, X.arg(0), 32), *Bv = bitsAs(B, X.arg(1), 32), *C = bitsAs(B, X.arg(2), 32);
  Value *R = B.CreateXor(B.CreateXor(rotlV(B, Bv, OptDbgIntMut == 123 ? 8 : 7), C), A);
  // w19 also takes P1(rol(w16, 15)) = rol(w16, 6) ^ rol(w16, 15) ^ rol(w16, 30)
  Value *Zero = Constant::getNullValue(R->getType());
  Value *W16 = B.CreateShuffleVector(Zero, R, {0, 1, 2, 4});
  Value *Extra = B.CreateXor(rotlV(B, W16, 6), B.CreateXor(rotlV(B, W16, 15), rotlV(B, W16, 30)));
  return B.CreateBitCast(B.CreateXor(R, Extra), X.CI.getType());
}

// Two SM3 rounds, the first one imm[5:0] & ~1. a = {H, G, D, C} (rotated, low to high),
// b = {F, E, B, A}, c = {w0, w1, w4, w5}.
Value *lowerSm3Rnds2(Ctx &X) {
  IRBuilder<> &B = X.B;
  uint64_t Imm;
  if (!constImm(X, 3, "round", Imm))
    return nullptr;
  Value *Av = bitsAs(B, X.arg(0), 32), *Bv = bitsAs(B, X.arg(1), 32), *W = bitsAs(B, X.arg(2), 32);
  unsigned Round = Imm & 0x3e;
  auto Rol = [&](Value *V, unsigned N) { return N ? rotl32(B, V, N) : V; };
  Value *A = lane(B, Bv, 3), *Bb = lane(B, Bv, 2), *E = lane(B, Bv, 1), *F = lane(B, Bv, 0);
  Value *C = Rol(lane(B, Av, 3), 9), *D = Rol(lane(B, Av, 2), 9);
  Value *G = Rol(lane(B, Av, 1), 19), *H = Rol(lane(B, Av, 0), 19);
  uint32_t Base = Round < 16 ? 0x79cc4519u : 0x7a879d8au;
  auto R32 = [](uint32_t V, unsigned N) { N &= 31; return N ? (V << N) | (V >> (32 - N)) : V; };
  for (unsigned I = 0; I < 2; ++I) {
    Value *T = B.getInt32(R32(Base, Round % 32 + I));
    Value *A12 = Rol(A, 12);
    Value *S1 = Rol(B.CreateAdd(B.CreateAdd(A12, E), T), OptDbgIntMut == 123 ? 8 : 7);
    Value *S2 = B.CreateXor(S1, A12);
    Value *FF, *GG;
    if (Round < 16) {
      FF = B.CreateXor(A, B.CreateXor(Bb, C));
      GG = B.CreateXor(E, B.CreateXor(F, G));
    } else {
      FF = B.CreateOr(B.CreateAnd(A, B.CreateOr(Bb, C)), B.CreateAnd(Bb, C));
      GG = B.CreateOr(B.CreateAnd(E, F), B.CreateAnd(B.CreateNot(E), G));
    }
    Value *T1 = B.CreateAdd(B.CreateAdd(FF, D), B.CreateAdd(S2, B.CreateXor(lane(B, W, I), lane(B, W, I + 2))));
    Value *T2 = B.CreateAdd(B.CreateAdd(GG, H), B.CreateAdd(S1, lane(B, W, I)));
    D = C;
    C = Rol(Bb, 9);
    Bb = A;
    A = T1;
    H = G;
    G = Rol(F, 19);
    F = E;
    E = B.CreateXor(T2, B.CreateXor(Rol(T2, 9), Rol(T2, 17)));
  }
  return B.CreateBitCast(mk4(B, A, Bb, E, F), X.CI.getType());
}

// The SM4 S-box on 16 bytes: affine, inverse in the AES field (which is isomorphic to SM4's),
// affine. The two matrices and constants follow from the S-box of GB/T 32907 and an
// isomorphism of the two fields; the tests compare all 256 inputs.
Value *sm4Sbox(Ctx &X, Value *V) {
  return gfInvMap(X, V, gfniMap(0x4C287DB91A22505Dull, 0x3e), gfniMap(0xF3AB34A974A6B589ull, 0xd3));
}

// Four rounds of the key schedule (Key) or of the cipher in every 128-bit lane:
// x[i + 4] = x[i] ^ L(S(x[i+1] ^ x[i+2] ^ x[i+3] ^ k[i])). The lanes (1, 2 or 4 blocks) run
// side by side: element l of a vector W[i] is word i of lane l mod Lanes, so one S-box
// evaluation serves all of them.
Value *lowerSm4(Ctx &X, bool Key) {
  IRBuilder<> &B = X.B;
  Value *A = bitsAs(B, X.arg(0), 32), *K = bitsAs(B, X.arg(1), 32);
  unsigned Lanes = nelts(A) / 4;
  auto Word = [&](Value *V, unsigned I) {
    SmallVector<int, 4> M;
    for (unsigned L = 0; L < 4; ++L)
      M.push_back(4 * (L % Lanes) + I);
    return B.CreateShuffleVector(V, M);
  };
  Value *W[8];
  for (unsigned I = 0; I < 4; ++I)
    W[I] = Word(A, I);
  if (OptDbgIntMut == 129)
    W[1] = leakElement(B, W[1], Word(K, 0));
  for (unsigned I = 0; I < 4; ++I) {
    Value *T = B.CreateXor(B.CreateXor(W[I + 1], W[I + 2]), B.CreateXor(W[I + 3], Word(K, I)));
    T = bitsAs(B, sm4Sbox(X, bitsAs(B, T, 8)), 32);
    Value *L;
    if (Key)
      L = B.CreateXor(T, B.CreateXor(rotlV(B, T, OptDbgIntMut == 123 ? 14 : 13), rotlV(B, T, 23)));
    else {
      // T ^ rol2 ^ rol10 ^ rol18 ^ rol24: byte rotates are shuffles, one rotate by 2 bits
      Value *Y = B.CreateXor(T, B.CreateXor(rotlV(B, T, 8), rotlV(B, T, 16)));
      L = B.CreateXor(B.CreateXor(T, rotlV(B, T, 24)), rotlV(B, Y, OptDbgIntMut == 123 ? 3 : 2));
    }
    W[I + 4] = B.CreateXor(W[I], L);
  }
  Value *All = concat128(B, {W[4], W[5], W[6], W[7]});
  SmallVector<int, 16> Back;
  for (unsigned L = 0; L < Lanes; ++L)
    for (unsigned I = 0; I < 4; ++I)
      Back.push_back(4 * I + L);
  return B.CreateBitCast(B.CreateShuffleVector(All, Back), X.CI.getType());
}
