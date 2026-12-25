// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Lowerings: the SSE3, SSSE3 and AVX operations a Pentium M, x86-64 or Core 2 lacks.
// Included by SWARogLower.cpp inside its anonymous namespace; rules: rules/sse3avx.automagicon.

// Mutations (tests only), group sse3avx.
static cl::opt<int> OptDbgAvxMut(
    "swarog-debug-sse3avx-mutation", cl::init(0), cl::Hidden,
    cl::desc("100: hadd takes the NaN of the odd element; 101: addsub parity swapped; 102: maskload reads the "
             "whole vector; 103: maskstore rewrites the whole vector; 104: vpermilpd selects with bit 0; 105: "
             "256-bit testnzc joins the two halves' answers; 106: vtestps looks at all bits; 107: cvttpd2dq "
             "rounds by MXCSR; 108: pshufb mm ignores index bit 7; 109: dpps ymm sums every lane low pair first; "
             "110: blendv takes any non-zero mask element; 111: movmskps/pd counts non-zero elements; 112: lddqu "
             "needs an aligned address; 113: rcp ymm is the exact quotient; 114: rsqrt ymm uses the low half "
             "twice; 115: abs mm saturates; 116: sign mm keeps a for a zero control; 117: pmaddubsw mm takes both "
             "operands as signed; 118: pmulhrsw mm does not round; 119: palignr mm swaps the operands"));

SmallVector<int, 32> seqMask(unsigned From, unsigned N) {
  SmallVector<int, 32> M;
  for (unsigned I = 0; I < N; ++I)
    M.push_back(From + I);
  return M;
}
Value *halfOf(IRBuilder<> &B, Value *V, bool High) {
  unsigned N = nelts(V) / 2;
  return shuf(B, V, V, seqMask(High ? N : 0, N));
}
Value *joinVecs(IRBuilder<> &B, Value *Lo, Value *Hi) { return shuf(B, Lo, Hi, seqMask(0, 2 * nelts(Lo))); }

// The intrinsic applied to the two halves of the vector operands (the others are passed on).
Value *onHalves(Ctx &X, Intrinsic::ID ID, ArrayRef<Value *> Args) {
  IRBuilder<> &B = X.B;
  Function *F = swarog_compat::intrinsicDecl(&X.M, ID);
  Value *R[2];
  for (unsigned H = 0; H < 2; ++H) {
    SmallVector<Value *, 4> A;
    for (Value *V : Args)
      A.push_back(isa<FixedVectorType>(V->getType()) ? halfOf(B, V, H) : V);
    R[H] = B.CreateCall(F, A);
  }
  return joinVecs(B, R[0], R[1]);
}

// Body(A, Bv), in a function without loose floating point attributes (which would let the
// backend drop the NaN tests).
Value *exactPair(Ctx &X, StringRef Name, Value *A, Value *Bv,
                 function_ref<Value *(IRBuilder<> &, Value *, Value *)> Body) {
  IRBuilder<> &B = X.B;
  if (!looseFPFunction(*B.GetInsertBlock()->getParent()))
    return Body(B, A, Bv);
  Type *Ty = A->getType();
  std::string N = ("swarog." + Name + ".v" + Twine(nelts(A)) +
                   (Ty->getScalarType()->isFloatTy() ? "f32" : "f64")).str();
  Function *F = X.M.getFunction(N);
  if (!F) {
    F = Function::Create(FunctionType::get(Ty, {Ty, Ty}, false), GlobalValue::InternalLinkage, N, X.M);
    F->addFnAttr(Attribute::NoUnwind);
    F->addFnAttr(Attribute::NoInline);
    F->setDoesNotAccessMemory();
    IRBuilder<> HB(BasicBlock::Create(X.M.getContext(), "entry", F));
    HB.CreateRet(Body(HB, F->getArg(0), F->getArg(1)));
  }
  return B.CreateCall(F, {A, Bv});
}

// An addition and a multiplication give the NaN of the first operand when both are NaN, and
// the backend may swap the operands. With the second operand replaced by the first where the
// first is a NaN, either order gives the NaN of the first.
Value *nanOfFirst(IRBuilder<> &B, Value *A, Value *Bv) { return B.CreateSelect(B.CreateFCmpUNO(A, A), A, Bv); }
Value *orderedAdd(IRBuilder<> &B, Value *A, Value *Bv) { return B.CreateFAdd(A, nanOfFirst(B, A, Bv)); }
Value *orderedMul(IRBuilder<> &B, Value *A, Value *Bv) { return B.CreateFMul(A, nanOfFirst(B, A, Bv)); }

// ---- SSE3 and the 256-bit horizontal and alternating operations ------------------------------
Value *lowerHorizFp(Ctx &X, bool Sub) {
  Value *A = X.arg(0), *Bv = X.arg(1);
  // a 256-bit form on a target with SSE3: the two 128-bit instructions
  if (nelts(A) * eltBits(A) == 256 && X.T.has("sse3") && !lowerAll()) {
    bool F32 = elt(A)->isFloatTy();
    return onHalves(X, F32 ? (Sub ? Intrinsic::x86_sse3_hsub_ps : Intrinsic::x86_sse3_hadd_ps)
                           : (Sub ? Intrinsic::x86_sse3_hsub_pd : Intrinsic::x86_sse3_hadd_pd),
                    {A, Bv});
  }
  return exactPair(X, Sub ? "hsub" : "hadd", A, Bv, [&](IRBuilder<> &B, Value *P, Value *Q) -> Value * {
    auto [Ev, Od] = hsplit(B, P, Q);
    if (Sub)
      return B.CreateFSub(Ev, Od);
    if (OptDbgAvxMut == 100)
      std::swap(Ev, Od);
    return orderedAdd(B, Ev, Od);
  });
}

// Even elements a - b, odd elements a + b.
Value *lowerAddSub(Ctx &X) {
  Value *A = X.arg(0), *Bv = X.arg(1);
  if (nelts(A) * eltBits(A) == 256 && X.T.has("sse3") && !lowerAll())
    return onHalves(X, elt(A)->isFloatTy() ? Intrinsic::x86_sse3_addsub_ps : Intrinsic::x86_sse3_addsub_pd,
                    {A, Bv});
  return exactPair(X, "addsub", A, Bv, [&](IRBuilder<> &B, Value *P, Value *Q) -> Value * {
    Value *S = B.CreateFSub(P, Q), *D = orderedAdd(B, P, Q);
    unsigned N = nelts(P), Odd = OptDbgAvxMut == 101 ? 0 : 1;
    SmallVector<int, 8> M;
    for (unsigned I = 0; I < N; ++I)
      M.push_back((I & 1) == Odd ? N + I : I);
    return shuf(B, S, D, M);
  });
}

// lddqu reads like any unaligned load (it may read an aligned superset, never a fault more).
Value *lowerLddqu(Ctx &X) {
  Align A(OptDbgAvxMut == 112 ? X.CI.getType()->getPrimitiveSizeInBits() / 8 : 1);
  return X.B.CreateAlignedLoad(X.CI.getType(), X.arg(0), A);
}

// ---- AVX ------------------------------------------------------------------------------------
// The approximations are those of the 128-bit instruction of the target CPU, lane by lane.
Value *lowerRcpHalves(Ctx &X, bool Sqrt) {
  if (!X.T.has("sse")) {
    X.Err = "the lowering of the 256-bit approximation needs SSE on the target";
    return nullptr;
  }
  Intrinsic::ID ID = Sqrt ? Intrinsic::x86_sse_rsqrt_ps : Intrinsic::x86_sse_rcp_ps;
  Value *A = X.arg(0);
  if (OptDbgAvxMut == 113 && !Sqrt)
    return X.B.CreateFDiv(ConstantFP::get(A->getType(), 1.0), A);
  if (OptDbgAvxMut == 114 && Sqrt)
    A = joinVecs(X.B, halfOf(X.B, A, false), halfOf(X.B, A, false));
  return onHalves(X, ID, {A});
}

// dpps ymm: per 128-bit lane, products a*b of the elements in imm[7:4] (else +0.0), pair sums
// p1+p0 and p3+p2, and in element 0,1: low sum + high sum, in element 2,3: high + low; the
// result in the elements of imm[3:0], else +0.0. The operand order decides which NaN is
// returned; it is the one observed on Intel CPUs.
Value *lowerDp256(Ctx &X) {
  uint64_t Imm;
  if (!constImm(X, 2, "dpps", Imm))
    return nullptr;
  Value *A = X.arg(0), *Bv = X.arg(1);
  if (X.T.has("sse4.1") && !lowerAll()) {
    // the backend may swap the operands of dpps, which decides the NaN of a product
    Value *Second = exactPair(X, "nanfirst", A, Bv, [](IRBuilder<> &B, Value *P, Value *Q) {
      return nanOfFirst(B, P, Q);
    });
    return onHalves(X, Intrinsic::x86_sse41_dpps, {A, Second, X.arg(2)});
  }
  return exactPair(X, "dpps." + utostr(Imm & 0xff), A, Bv, [&](IRBuilder<> &B, Value *P, Value *Q) -> Value * {
    Value *Zero = Constant::getNullValue(P->getType());
    auto Keep = [&](Value *V, unsigned Bits) {
      SmallVector<int, 8> M;
      for (unsigned I = 0; I < 8; ++I)
        M.push_back((Bits >> (I & 3)) & 1 ? I : 8 + I);
      return shuf(B, V, Zero, M);
    };
    Value *Pr = Keep(orderedMul(B, P, Q), Imm >> 4);
    Value *S = orderedAdd(B, shuf(B, Pr, Pr, {1, 1, 3, 3, 5, 5, 7, 7}), shuf(B, Pr, Pr, {0, 0, 2, 2, 4, 4, 6, 6}));
    SmallVector<int, 8> Swap = {2, 2, 0, 0, 6, 6, 4, 4};
    if (OptDbgAvxMut == 109)
      return Keep(orderedAdd(B, shuf(B, S, S, {0, 0, 0, 0, 4, 4, 4, 4}), shuf(B, S, S, {2, 2, 2, 2, 6, 6, 6, 6})),
                  Imm);
    return Keep(orderedAdd(B, S, shuf(B, S, S, Swap)), Imm);
  });
}

enum class Cvt256 { PdPs, PdDq, TPdDq, TPsDq };
Value *lowerCvt256(Ctx &X, Cvt256 Op) {
  IRBuilder<> &B = X.B;
  if (!X.T.has("sse2")) {
    X.Err = "the lowering of this conversion needs SSE2 on the target";
    return nullptr;
  }
  Value *A = X.arg(0);
  if (Op == Cvt256::TPsDq)
    return onHalves(X, Intrinsic::x86_sse2_cvttps2dq, {A});
  Intrinsic::ID ID = Op == Cvt256::PdPs   ? Intrinsic::x86_sse2_cvtpd2ps
                     : Op == Cvt256::PdDq ? Intrinsic::x86_sse2_cvtpd2dq
                                          : Intrinsic::x86_sse2_cvttpd2dq;
  if (Op == Cvt256::TPdDq && OptDbgAvxMut == 107)
    ID = Intrinsic::x86_sse2_cvtpd2dq;
  Function *F = swarog_compat::intrinsicDecl(&X.M, ID);
  // each gives two results in the low half of a 128-bit register
  Value *Lo = B.CreateCall(F, {halfOf(B, A, false)}), *Hi = B.CreateCall(F, {halfOf(B, A, true)});
  return shuf(B, Lo, Hi, {0, 1, 4, 5});
}

Value *asInts(IRBuilder<> &B, Value *V) {
  return B.CreateBitCast(V, vty(B.getIntNTy(eltBits(V)), nelts(V)));
}
// The sign bits of an integer vector, one bit per element.
Value *signBits(IRBuilder<> &B, Value *V) {
  return B.CreateBitCast(B.CreateICmpSLT(V, Constant::getNullValue(V->getType())), B.getIntNTy(nelts(V)));
}

Value *lowerMovmskFp(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *V = asInts(B, X.arg(0));
  if (OptDbgAvxMut == 111)
    V = B.CreateSExt(B.CreateICmpNE(V, Constant::getNullValue(V->getType())), V->getType());
  return B.CreateZExt(signBits(B, V), B.getInt32Ty());
}

// vblendvps/pd ymm: the sign bit of each mask element picks b, else a.
Value *lowerAvxBlendv(Ctx &X) {
  if (OptDbgAvxMut != 110)
    return lowerBlendvFp(X);
  IRBuilder<> &B = X.B;
  Value *M = asInts(B, X.arg(2));
  return B.CreateSelect(B.CreateICmpNE(M, Constant::getNullValue(M->getType())), X.arg(1), X.arg(0));
}

// vtestps/pd (sign bits only) and ptest ymm: z = (a & b) == 0, c = (~a & b) == 0,
// nzc = !z && !c.
Value *lowerTest(Ctx &X, int Kind, bool Signs) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  A = Signs ? asInts(B, A) : A;
  Bv = Signs ? asInts(B, Bv) : Bv;
  if (OptDbgAvxMut == 106)
    Signs = false;
  auto Answer = [&](Value *P, Value *Q) {
    auto IsZero = [&](Value *V) {
      V = Signs ? signBits(B, V) : B.CreateBitCast(V, B.getIntNTy(nelts(V) * eltBits(V)));
      return B.CreateICmpEQ(V, Constant::getNullValue(V->getType()));
    };
    Value *Z = IsZero(B.CreateAnd(P, Q)), *C = IsZero(B.CreateAnd(B.CreateNot(P), Q));
    return Kind == 0 ? Z : Kind == 1 ? C : B.CreateAnd(B.CreateNot(Z), B.CreateNot(C));
  };
  Value *R = Kind == 2 && OptDbgAvxMut == 105 && A->getType()->getPrimitiveSizeInBits() == 256
                 ? B.CreateOr(Answer(halfOf(B, A, false), halfOf(B, Bv, false)),
                              Answer(halfOf(B, A, true), halfOf(B, Bv, true)))
                 : Answer(A, Bv);
  return B.CreateZExt(R, B.getInt32Ty());
}

// vpermilps/pd with a variable control: within each 128-bit lane, element I takes element
// ctl[1:0] (ps) or ctl[1] (pd) of its lane. Masks and and/or only: no address and no branch
// depends on the control, like the instruction.
Value *lowerPermilVar(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = asInts(B, X.arg(0)), *C = X.arg(1);
  C = B.CreateBitCast(C, A->getType());
  Type *VT = A->getType();
  unsigned N = nelts(A), PerLane = 128 / eltBits(A);
  auto Splat = [&](unsigned K) {
    SmallVector<int, 8> M;
    for (unsigned I = 0; I < N; ++I)
      M.push_back((I / PerLane) * PerLane + K);
    return shuf(B, A, A, M);
  };
  auto Bit = [&](unsigned Bn) {
    Value *T = B.CreateAnd(C, ConstantInt::get(VT, uint64_t(1) << Bn));
    return B.CreateSExt(B.CreateICmpNE(T, Constant::getNullValue(VT)), VT);
  };
  auto Sel = [&](Value *M, Value *T, Value *F) {
    return B.CreateOr(B.CreateAnd(M, T), B.CreateAnd(B.CreateNot(M), F));
  };
  Value *R;
  if (PerLane == 4) {
    Value *B0 = Bit(0);
    R = Sel(Bit(1), Sel(B0, Splat(3), Splat(2)), Sel(B0, Splat(1), Splat(0)));
  } else {
    R = Sel(Bit(OptDbgAvxMut == 104 ? 0 : 1), Splat(1), Splat(0));
  }
  return B.CreateBitCast(R, X.CI.getType());
}

Value *lowerAvxMaskLoad(Ctx &X) {
  IRBuilder<> &B = X.B;
  if (OptDbgAvxMut == 102) {
    Type *RT = X.CI.getType();
    Value *V = B.CreateAlignedLoad(RT, X.arg(0), Align(1));
    return B.CreateSelect(intMaskToI1(B, X.arg(1)), V, Constant::getNullValue(RT));
  }
  return lowerMaskLoad(X);
}

Value *lowerAvxMaskStore(Ctx &X) {
  IRBuilder<> &B = X.B;
  if (OptDbgAvxMut == 103) {
    Value *Old = B.CreateAlignedLoad(X.arg(2)->getType(), X.arg(0), Align(1));
    B.CreateAlignedStore(B.CreateSelect(intMaskToI1(B, X.arg(1)), X.arg(2), Old), X.arg(0), Align(1));
    return nullptr;
  }
  return lowerMaskStore(X);
}

// ---- SSSE3 on the MMX registers ---------------------------------------------------------------
// The operands are x86_mmx (LLVM up to 19) or <1 x i64> (from 20); both are 64 bits, so they
// are bitcast to the element type, computed on with SSE2, and bitcast back. No EMMS is added
// or removed: it stays the program's business, as with the instructions.
enum class Mmx { Abs, Add, Sub, AddSat, SubSat, MaddUbSw, MulHrSw, Sign, Shuf, Alignr };
Value *lowerMmx(Ctx &X, Mmx Op) {
  IRBuilder<> &B = X.B;
  StringRef Name = cast<CallInst>(X.CI).getCalledFunction()->getName();
  // element width: the suffix of the intrinsic name (pmadd.ub.sw: bytes in, words out)
  unsigned W = Name.ends_with(".b") ? 8 : Name.ends_with(".d") ? 32 : 16;
  if (Op == Mmx::MaddUbSw || Op == Mmx::Shuf || Op == Mmx::Alignr)
    W = 8;
  if (Op == Mmx::MulHrSw)
    W = 16;
  Type *VT = vty(B.getIntNTy(W), 64 / W);
  unsigned N = 64 / W;
  auto Arg = [&](unsigned I) { return B.CreateBitCast(X.arg(I), VT); };
  auto Done = [&](Value *V) { return B.CreateBitCast(V, X.CI.getType()); };
  Value *A = Arg(0);
  if (Op == Mmx::Abs) {
    Value *R = B.CreateBinaryIntrinsic(Intrinsic::abs, A, B.getFalse());
    if (OptDbgAvxMut == 115) // the most negative value has no positive: the instruction wraps
      R = B.CreateBinaryIntrinsic(Intrinsic::umin, R, ConstantInt::get(VT, APInt::getSignedMaxValue(W)));
    return Done(R);
  }
  Value *Bv = Arg(1), *Z = Constant::getNullValue(VT);
  switch (Op) {
  case Mmx::Add:
  case Mmx::Sub:
  case Mmx::AddSat:
  case Mmx::SubSat: {
    SmallVector<int, 4> Ev, Od;
    for (unsigned I = 0; I < N; ++I) {
      Ev.push_back(2 * I);
      Od.push_back(2 * I + 1);
    }
    Value *E = shuf(B, A, Bv, Ev), *O = shuf(B, A, Bv, Od);
    if (Op == Mmx::Add)
      return Done(B.CreateAdd(E, O));
    if (Op == Mmx::Sub)
      return Done(B.CreateSub(E, O));
    return Done(B.CreateBinaryIntrinsic(Op == Mmx::AddSat ? Intrinsic::sadd_sat : Intrinsic::ssub_sat, E, O));
  }
  case Mmx::MaddUbSw: {
    Type *I16 = vty(B.getInt16Ty(), 8);
    Value *Ea = OptDbgAvxMut == 117 ? B.CreateSExt(A, I16) : B.CreateZExt(A, I16);
    Value *P = B.CreateMul(Ea, B.CreateSExt(Bv, I16));
    auto [Ev, Od] = pairSplit(B, P);
    return Done(B.CreateBinaryIntrinsic(Intrinsic::sadd_sat, Ev, Od));
  }
  case Mmx::MulHrSw: {
    Type *I32 = vty(B.getInt32Ty(), 4);
    Value *P = B.CreateMul(B.CreateSExt(A, I32), B.CreateSExt(Bv, I32));
    P = B.CreateAdd(B.CreateAShr(P, ConstantInt::get(I32, 14)), ConstantInt::get(I32, OptDbgAvxMut == 118 ? 0 : 1));
    return Done(B.CreateTrunc(B.CreateAShr(P, ConstantInt::get(I32, 1)), VT));
  }
  case Mmx::Sign: {
    Value *R = B.CreateSelect(B.CreateICmpSLT(Bv, Z), B.CreateSub(Z, A), A);
    return Done(B.CreateSelect(B.CreateICmpEQ(Bv, Z), OptDbgAvxMut == 116 ? A : Z, R));
  }
  case Mmx::Shuf: {
    // the 128-bit shuffle of (a, a): index bits 2:0 select, bit 7 zeroes, the rest is ignored
    Value *S = B.CreateAnd(Bv, ConstantInt::get(VT, OptDbgAvxMut == 108 ? 0x07 : 0x87));
    Value *A16 = shuf(B, A, A, {0, 1, 2, 3, 4, 5, 6, 7, 0, 1, 2, 3, 4, 5, 6, 7});
    Value *S16 = shuf(B, S, Z, seqMask(0, 16));
    Value *R = pshufb128(X, A16, S16);
    return Done(shuf(B, R, R, seqMask(0, 8)));
  }
  case Mmx::Alignr: {
    uint64_t Imm;
    if (!constImm(X, 2, "palignr", Imm))
      return nullptr;
    // the low 8 bytes of (a:b) shifted right by imm bytes; zeros come in from above
    Value *Cat = OptDbgAvxMut == 119 ? shuf(B, A, Bv, seqMask(0, 16)) : shuf(B, Bv, A, seqMask(0, 16));
    SmallVector<int, 8> M;
    for (unsigned I = 0; I < 8; ++I)
      M.push_back(std::min<uint64_t>(I + (Imm & 0xff), 16));
    return Done(shuf(B, Cat, Constant::getNullValue(Cat->getType()), M));
  }
  case Mmx::Abs:
    break;
  }
  llvm_unreachable("bad Mmx");
}
