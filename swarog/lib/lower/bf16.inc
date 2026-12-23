// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Lowerings: BF16 (AVX512_BF16) and AVX-NE-CONVERT. Included by SWARogLower.cpp inside its
// anonymous namespace; rules: rules/bf16.automagicon; semantics: docs/stage5b-bf16.md.
// None of these instructions reads or writes MXCSR (no exception flag, no trap, no rounding
// control, no DAZ or FTZ of the caller), and neither does any lowering here.

static cl::opt<int> OptDbgBf16Mut(
    "swarog-debug-bf16-mutation", cl::init(0), cl::Hidden,
    cl::desc("150: dot product adds the even pair first; 151: product rounded and flushed before the add; "
             "152: dot product rounds by the caller's MXCSR; 153: accumulator not read as zero when denormal; "
             "154: NaN of the second source before the first; 155: subnormal results not flushed; 156: float to "
             "bf16 rounds ties away from zero; 157: float to bf16 does not quiet a NaN; 158: even and odd "
             "elements swapped; 159: denormal half read as zero; 160: bfloat values kept (not rewritten to half)"));

// ---- bf16 and half elements, in integers --------------------------------------
// The bits of <N x i32> (N a multiple of 4) as far as the optimizer knows: an empty asm.
// Without it InstCombine sees a float behind them and writes an integer test for NaN or
// denormal as fcmp, which raises invalid on a signalling NaN and reads MXCSR.DAZ.
Value *bf16Opaque(IRBuilder<> &B, Value *V) {
  auto *T = vty(B.getInt32Ty(), 4);
  InlineAsm *Asm = InlineAsm::get(FunctionType::get(T, {T}, false), "", "=x,0,~{dirflag},~{fpsr},~{flags}",
                                  /*hasSideEffects=*/false);
  return inChunks(B, V, 4, [&](Value *P) -> Value * { return B.CreateCall(Asm, {P}); });
}

// <N x i32> float bits -> the bf16 value in the low 16 bits of each lane: round to nearest
// even, denormal input is a zero of its sign, NaN keeps its top bits and is quieted.
Value *bf16FromFloatBits(IRBuilder<> &B, Value *X) {
  auto C = [&](uint32_t V) { return ConstantInt::get(X->getType(), V); };
  Value *Abs = B.CreateAnd(X, C(0x7fffffff)), *Top = B.CreateLShr(X, C(16));
  // the carry of the bias rounds up; it may reach the exponent and give infinity
  Value *Lsb = OptDbgBf16Mut == 156 ? (Value *)C(1) : B.CreateAnd(Top, C(1));
  Value *R = B.CreateLShr(B.CreateAdd(X, B.CreateAdd(Lsb, C(0x7fff))), C(16));
  R = B.CreateSelect(B.CreateICmpULT(Abs, C(0x00800000)), B.CreateAnd(Top, C(0x8000)), R);
  Value *Quiet = B.CreateSelect(B.CreateICmpUGT(Abs, C(0x7f800000)), C(OptDbgBf16Mut == 157 ? 0 : 0x40), C(0));
  return B.CreateSelect(B.CreateICmpUGE(Abs, C(0x7f800000)), B.CreateOr(Top, Quiet), R);
}

// <N x i32> with a half in the low 16 bits -> its float bits. Denormal halves give their
// (normal) value, a signalling NaN is quieted. Unlike halfToFloat4 (vcvtph2ps) it raises no
// invalid flag: the only floating-point operation has normal operands and an exact result.
Value *bf16HalfToFloatBits(IRBuilder<> &B, Value *H) {
  Type *IT = H->getType(), *FT = vty(B.getFloatTy(), nelts(H));
  auto C = [&](uint32_t V) { return ConstantInt::get(IT, V); };
  Value *Em = B.CreateAnd(H, C(0x7fff)), *Sign = B.CreateShl(B.CreateAnd(H, C(0x8000)), C(16));
  Value *Up = B.CreateAdd(B.CreateShl(Em, C(13)), C(112u << 23));
  Value *Special = B.CreateICmpUGE(Em, C(0x7c00));
  Up = B.CreateAdd(Up, B.CreateSelect(Special, C(112u << 23), C(0)));
  Up = B.CreateOr(Up, B.CreateSelect(B.CreateICmpUGT(Em, C(0x7c00)), C(0x00400000), C(0)));
  // exponent field 0: 0.5 + m * 2^-24 minus 0.5 is exact (-0 under RC down: the sign is cleared)
  Value *Dn = B.CreateFSub(B.CreateBitCast(B.CreateOr(Em, C(126u << 23)), FT), ConstantFP::get(FT, 0.5));
  Value *DnI = B.CreateAnd(B.CreateBitCast(Dn, IT), C(0x7fffffff));
  if (OptDbgBf16Mut == 159)
    DnI = C(0);
  return B.CreateOr(B.CreateSelect(B.CreateICmpULT(Em, C(0x400)), DnI, Up), Sign);
}

// ---- the BF16 dot product (VDPBF16PS; for TDPBF16PS later) ---------------------
// Value of Acc + a0*b0 + a1*b1 + ... per lane, the terms added in the order given, each step
// one fused multiply-add as these instructions do it: inputs that are denormal count as zero,
// a result that is tiny after rounding becomes zero of its sign, round to nearest even,
// whatever MXCSR says, and no exception flag. NaN: the first operand of the last term that
// has one, else its second, else of the earlier terms, else Acc (quieted); an invalid
// operation gives the default NaN.
//
// Acc and the factors are <N x i32> holding float bits, N a multiple of 4; a bf16 element
// is its 16 bits shifted into the upper half. The result has the type of Acc. Needs SSE2.
//   VDPBF16PS:  bf16MulAddSeq(X, dest, {{a_odd, b_odd}, {a_even, b_even}})
//   TDPBF16PS:  even = bf16MulAddSeq(X, 0, {even pairs...}), odd likewise, then
//               bf16MulAddSeq(X, dest, {{bf16Add(X, even, odd), one}})
struct Bf16Term {
  Value *A, *B;
};

Value *bf16Daz(IRBuilder<> &B, Value *V) {
  auto C = [&](uint32_t K) { return ConstantInt::get(V->getType(), K); };
  Value *Den = B.CreateICmpEQ(B.CreateAnd(V, C(0x7f800000)), C(0));
  return B.CreateSelect(Den, B.CreateAnd(V, C(0x80000000)), V);
}

// The arithmetic is one inline asm between two ldmxcsr: nothing orders a plain fadd against
// ldmxcsr. MXCSR is restored, so the flags stay as they were.
Value *bf16MulAddSeq(Ctx &X, Value *Acc, ArrayRef<Bf16Term> Terms) {
  IRBuilder<> &B = X.B;
  unsigned N = nelts(Acc), Bytes = 4 * N, Ops = 1 + 2 * Terms.size();
  assert(N % 4 == 0 && "bf16MulAddSeq: whole 128-bit pieces only");
  Function *F = X.CI.getFunction();
  IRBuilder<> EB(&*F->getEntryBlock().getFirstInsertionPt());
  // [MXCSR new, MXCSR old, pad to 16][acc][a0][b0][a1][b1]...; the result replaces acc
  Type *Buf = ArrayType::get(B.getInt8Ty(), 16 + Ops * Bytes);
  AllocaInst *S = EB.CreateAlloca(Buf, nullptr, "swarog.bf16");
  S->setAlignment(Align(16));
  auto At = [&](unsigned Off) { return B.CreateConstInBoundsGEP2_32(Buf, S, 0, Off); };
  SmallVector<Value *, 8> In = {OptDbgBf16Mut == 153 ? Acc : bf16Daz(B, Acc)};
  for (const Bf16Term &T : Terms) {
    In.push_back(bf16Daz(B, T.A));
    In.push_back(bf16Daz(B, T.B));
  }
  for (unsigned I = 0; I < Ops; ++I)
    B.CreateAlignedStore(In[I], At(16 + I * Bytes), Align(16));
  Value *Old = readMxcsr(X);
  // FTZ, every exception masked, round to nearest; no DAZ (some SSE2 processors lack it and
  // the inputs are cleared above)
  uint32_t Set = OptDbgBf16Mut == 155 ? 0x1F80 : 0x9F80;
  Value *New = B.getInt32(Set);
  if (OptDbgBf16Mut == 152)
    New = B.CreateOr(B.getInt32(Set), B.CreateAnd(Old, B.getInt32(0x6000)));
  B.CreateStore(New, At(0));
  B.CreateStore(Old, At(4));

  bool Vex = X.T.has("avx"), Fma = X.T.has("fma") && !genericOnly();
  bool Fused = OptDbgBf16Mut != 151;
  std::string V = Vex ? "v" : "", Code = V + "ldmxcsr ($0)\n";
  auto Off = [&](unsigned Op, unsigned Byte) { return std::to_string(16 + Op * Bytes + Byte) + "($0)"; };
  // two-operand SSE form, or the VEX form with the destination repeated
  auto Two = [&](const char *Op, const char *Src, const char *Dst) {
    Code += V + Op + " " + Src + ", " + (Vex ? std::string(Dst) + ", " : std::string()) + Dst + "\n";
  };
  for (unsigned C = 0; C < Bytes; C += 16) {
    if (Fma && Fused) {
      Code += "vmovaps " + Off(0, C) + ", %xmm0\n";
      for (unsigned T = 0; T < Terms.size(); ++T) {
        Code += "vmovaps " + Off(1 + 2 * T, C) + ", %xmm1\n";
        Code += "vfmadd231ps " + Off(2 + 2 * T, C) + ", %xmm1, %xmm0\n";
      }
      Code += "vmovaps %xmm0, " + Off(0, C) + "\n";
      continue;
    }
    // without FMA in double: the product is exact, and the sum of a float and it is either
    // exact or so far from a midpoint of float that rounding twice changes nothing
    for (unsigned H = 0; H < 16; H += 8) {
      Code += V + "cvtps2pd " + Off(0, C + H) + ", %xmm0\n";
      for (unsigned T = 0; T < Terms.size(); ++T) {
        Code += V + "cvtps2pd " + Off(1 + 2 * T, C + H) + ", %xmm1\n";
        Code += V + "cvtps2pd " + Off(2 + 2 * T, C + H) + ", %xmm2\n";
        Two("mulpd", "%xmm2", "%xmm1");
        if (!Fused) {
          Code += V + "cvtpd2ps %xmm1, %xmm1\n";
          Code += V + "cvtps2pd %xmm1, %xmm1\n";
        }
        Two("addpd", "%xmm1", "%xmm0");
        Code += V + "cvtpd2ps %xmm0, %xmm0\n";
        if (T + 1 < Terms.size())
          Code += V + "cvtps2pd %xmm0, %xmm0\n";
      }
      Code += V + "movlps %xmm0, " + Off(0, C + H) + "\n";
    }
  }
  Code += V + "ldmxcsr 4($0)\n";
  InlineAsm *Asm = InlineAsm::get(FunctionType::get(B.getVoidTy(), {S->getType()}, false), Code,
                                  "r,~{xmm0},~{xmm1},~{xmm2},~{memory},~{dirflag},~{fpsr},~{flags}",
                                  /*hasSideEffects=*/true);
  B.CreateCall(Asm, {S});
  Value *R = B.CreateAlignedLoad(Acc->getType(), At(16), Align(16));

  // NaN operands, in integers (the hardware rules of mulpd + addpd differ from the fused ones)
  auto Nan = [&](Value *Val, Value *Else) {
    auto C = [&](uint32_t K) { return ConstantInt::get(Val->getType(), K); };
    Value *Is = B.CreateICmpUGT(B.CreateAnd(Val, C(0x7fffffff)), C(0x7f800000));
    return B.CreateSelect(Is, B.CreateOr(Val, C(0x00400000)), Else);
  };
  R = Nan(Acc, R);
  for (const Bf16Term &T : Terms) {
    bool Swap = OptDbgBf16Mut == 154;
    R = Nan(Swap ? T.A : T.B, R);
    R = Nan(Swap ? T.B : T.A, R);
  }
  return R;
}

// x + y with the same rules (NaN of x before y): the sum of the two halves in TDPBF16PS.
Value *bf16Add(Ctx &X, Value *A, Value *Bv) {
  return bf16MulAddSeq(X, Bv, {{A, ConstantInt::get(A->getType(), 0x3f800000)}});
}

// ---- intrinsics ----------------------------------------------------------------
// vdpbf16ps: (float acc, bf16 a, bf16 b), each dword of a and b a pair.
Value *lowerBf16Dp(Ctx &X) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  IRBuilder<> &B = X.B;
  Value *Acc = bf16Opaque(B, bitsAs(B, X.arg(0), 32));
  Value *A = bf16Opaque(B, bitsAs(B, X.arg(1), 32)), *Bv = bf16Opaque(B, bitsAs(B, X.arg(2), 32));
  auto Odd = [&](Value *V) { return B.CreateAnd(V, splatOf(V, 0xffff0000u)); };
  auto Even = [&](Value *V) { return B.CreateShl(V, splatOf(V, 16)); };
  Bf16Term Hi = {Odd(A), Odd(Bv)}, Lo = {Even(A), Even(Bv)};
  if (OptDbgBf16Mut == 150)
    std::swap(Hi, Lo);
  return B.CreateBitCast(bf16MulAddSeq(X, Acc, {Hi, Lo}), X.CI.getType());
}

// Float to bf16: vcvtneps2bf16 (one source; the upper half of a 128 or 256-bit result is
// zero), its masked 128-bit form (source, passthrough, mask) and vcvtne2ps2bf16 (two
// sources, the second one gives the low elements). Other masks are selects around the call.
Value *lowerBf16Cvt(Ctx &X) {
  IRBuilder<> &B = X.B;
  unsigned Args = cast<CallInst>(X.CI).arg_size();
  auto Conv = [&](Value *V) {
    Value *Bits = bitsAs(B, V, 32);
    // _mm_cvtness_sbh converts <4 x float>: always a multiple of 4 lanes
    Value *R = bf16FromFloatBits(B, bf16Opaque(B, Bits));
    return B.CreateTrunc(R, vty(B.getInt16Ty(), nelts(R)));
  };
  Type *Ty = X.CI.getType();
  unsigned N = asVec(Ty)->getNumElements();
  Type *IT = vty(B.getInt16Ty(), N);
  Value *R;
  if (Args == 2) {
    Value *Lo = Conv(X.arg(1)), *Hi = Conv(X.arg(0));
    SmallVector<int, 32> M;
    for (unsigned I = 0; I < N; ++I)
      M.push_back(I);
    R = B.CreateShuffleVector(Lo, Hi, M);
  } else {
    R = Conv(X.arg(0));
    Value *Src = Args == 3 ? B.CreateBitCast(X.arg(1), IT) : nullptr;
    R = f512Merge(B, IT, R, Src, Args == 3 ? X.arg(2) : nullptr);
  }
  return B.CreateBitCast(R, Ty);
}

// AVX-NE-CONVERT: the even or odd 16-bit elements of a vector in memory, or one element
// broadcast, converted to float. No alignment requirement.
Value *lowerNeCvt(Ctx &X, bool Half, int Pick) {
  IRBuilder<> &B = X.B;
  Type *Ty = X.CI.getType();
  unsigned N = asVec(Ty)->getNumElements();
  Type *I32 = vty(B.getInt32Ty(), N);
  Value *W;
  if (Pick == 2) {
    Value *E = B.CreateAlignedLoad(B.getInt16Ty(), X.arg(0), Align(1));
    W = B.CreateVectorSplat(N, B.CreateZExt(E, B.getInt32Ty()));
  } else
    W = B.CreateAlignedLoad(I32, X.arg(0), Align(1));
  bool Odd = Pick == 1;
  if (OptDbgBf16Mut == 158 && Pick != 2)
    Odd = !Odd;
  Value *R;
  if (Half) {
    Value *H = Odd ? B.CreateLShr(W, splatOf(W, 16)) : B.CreateAnd(W, splatOf(W, 0xffff));
    R = bf16HalfToFloatBits(B, H);
  } else // a bf16 value is the upper half of its float: NaNs stay as they are
    R = Odd ? B.CreateAnd(W, splatOf(W, 0xffff0000u)) : B.CreateShl(W, splatOf(W, 16));
  return B.CreateBitCast(R, Ty);
}

// ---- bfloat values on a target without bf16 hardware -----------------------------
// Without AVX512_BF16 or AVX-NE-CONVERT the backend keeps a bfloat value as a float: every
// call, return and blend of __m128bh & co. goes through __truncsfbf2 element by element,
// which changes NaNs (and is a library call). Half is kept as its 16 bits, and the x86-64
// psABI passes both types in the same registers, so after the lowering every bfloat of the
// module becomes half. Before that the few operations on bfloat are written in integers:
// fpext is the bits moved to the upper half of a float, fneg flips the sign, and fptrunc
// from float in a function compiled for bf16 is vcvtneps2bf16.
struct Bf16Retype {
  Module &M;
  Type *Half;
  std::map<Type *, Type *> Types;
  std::vector<std::string> &Errors;

  Type *map(Type *T) {
    auto It = Types.find(T);
    if (It != Types.end())
      return It->second;
    Type *R = T;
    if (T->isBFloatTy())
      R = Half;
    else if (auto *V = dyn_cast<FixedVectorType>(T))
      R = FixedVectorType::get(map(V->getElementType()), V->getNumElements());
    else if (auto *A = dyn_cast<ArrayType>(T))
      R = ArrayType::get(map(A->getElementType()), A->getNumElements());
    else if (auto *F = dyn_cast<FunctionType>(T)) {
      SmallVector<Type *, 8> P;
      for (Type *E : F->params())
        P.push_back(map(E));
      R = FunctionType::get(map(F->getReturnType()), P, F->isVarArg());
    } else if (auto *S = dyn_cast<StructType>(T); S && !S->isOpaque()) {
      SmallVector<Type *, 8> E;
      bool Changed = false;
      for (Type *X : S->elements()) {
        E.push_back(map(X));
        Changed |= E.back() != X;
      }
      if (Changed)
        R = S->isLiteral() ? StructType::get(M.getContext(), E, S->isPacked())
                           : StructType::create(E, (S->getName() + ".swarog").str(), S->isPacked());
    }
    Types[T] = R;
    return R;
  }

  // A constant of the new type with the same bits; null if it cannot be rebuilt.
  Constant *constant(Constant *C) {
    Type *T = C->getType(), *N = map(T);
    if (T == N)
      return C;
    if (isa<PoisonValue>(C))
      return PoisonValue::get(N);
    if (isa<UndefValue>(C))
      return UndefValue::get(N);
    if (isa<ConstantAggregateZero>(C))
      return Constant::getNullValue(N);
    if (auto *F = dyn_cast<ConstantFP>(C); F && T->isBFloatTy())
      return ConstantFP::get(M.getContext(), APFloat(APFloat::IEEEhalf(), F->getValueAPF().bitcastToAPInt()));
    unsigned Count = 0;
    if (auto *V = dyn_cast<FixedVectorType>(T))
      Count = V->getNumElements();
    else if (auto *A = dyn_cast<ArrayType>(T))
      Count = A->getNumElements();
    else if (auto *S = dyn_cast<StructType>(T))
      Count = S->getNumElements();
    SmallVector<Constant *, 32> E;
    for (unsigned I = 0; I < Count; ++I) {
      Constant *X = C->getAggregateElement(I);
      X = X ? constant(X) : nullptr;
      if (!X)
        return nullptr;
      E.push_back(X);
    }
    if (!Count)
      return nullptr;
    if (isa<VectorType>(N))
      return ConstantVector::get(E);
    if (auto *A = dyn_cast<ArrayType>(N))
      return ConstantArray::get(A, E);
    return ConstantStruct::get(cast<StructType>(N), E);
  }

  bool uses(const Function &F) {
    if (map(F.getFunctionType()) != F.getFunctionType())
      return true;
    for (const BasicBlock &BB : F)
      for (const Instruction &I : BB) {
        if (map(I.getType()) != I.getType())
          return true;
        for (const Use &U : I.operands())
          if (map(U->getType()) != U->getType())
            return true;
        if (auto *A = dyn_cast<AllocaInst>(&I); A && map(A->getAllocatedType()) != A->getAllocatedType())
          return true;
        if (auto *G = dyn_cast<GetElementPtrInst>(&I); G && map(G->getSourceElementType()) != G->getSourceElementType())
          return true;
      }
    return false;
  }

  // A generic intrinsic that computes on bfloat values (as half it would read other numbers).
  // fabs, copysign and the vector and memory intrinsics only move or clear bits.
  static bool arithmeticCall(const Instruction &I) {
    auto *C = dyn_cast<IntrinsicInst>(&I);
    if (!C || !C->getType()->getScalarType()->isBFloatTy())
      return false;
    StringRef N = C->getCalledFunction()->getName();
    for (StringRef P : {"llvm.fma.", "llvm.fmuladd.", "llvm.sqrt.", "llvm.minnum.", "llvm.maxnum.", "llvm.minimum.",
                        "llvm.maximum.", "llvm.floor.", "llvm.ceil.", "llvm.trunc.", "llvm.round", "llvm.rint."})
      if (N.starts_with(P))
        return true;
    return false;
  }

  void expandOps(Function &F, bool Compiled) {
    SmallVector<Instruction *, 16> Ops;
    for (BasicBlock &BB : F)
      for (Instruction &I : BB) {
        bool From = I.getNumOperands() && I.getOperand(0)->getType()->getScalarType()->isBFloatTy();
        bool To = I.getType()->getScalarType()->isBFloatTy();
        if ((isa<FPExtInst>(I) && From) || (To && I.getOpcode() == Instruction::FNeg) ||
            (isa<FPTruncInst>(I) && To && Compiled && I.getOperand(0)->getType()->getScalarType()->isFloatTy()))
          Ops.push_back(&I);
        else if (((To || From) && isa<BinaryOperator, CastInst, FCmpInst>(I) && !isa<BitCastInst, FPExtInst>(I) &&
                  !isa<FPTruncInst>(I)) ||
                 arithmeticCall(I))
          Errors.push_back("swarog: cannot lower arithmetic on bfloat in function " + F.getName().str() +
                           " (target without bf16 hardware)");
      }
    for (Instruction *I : Ops) {
      IRBuilder<> B(I);
      Value *V = I->getOperand(0), *R;
      bool Scalar = !I->getType()->isVectorTy();
      unsigned N = Scalar ? 1 : asVec(I->getType())->getNumElements();
      Type *I16 = vty(B.getInt16Ty(), N), *I32 = vty(B.getInt32Ty(), N);
      auto Vec = [&](Value *X) {
        return Scalar ? B.CreateInsertElement(PoisonValue::get(vty(X->getType(), 1)), X, B.getInt32(0)) : X;
      };
      auto Out = [&](Value *X) {
        return Scalar ? B.CreateExtractElement(X, B.getInt32(0)) : X;
      };
      if (isa<FPExtInst>(I)) {
        Value *W = B.CreateShl(B.CreateZExt(B.CreateBitCast(Vec(V), I16), I32), ConstantInt::get(I32, 16));
        R = Out(B.CreateBitCast(W, vty(B.getFloatTy(), N)));
        R = B.CreateFPExt(R, I->getType()); // double: cvtps2pd
      } else if (I->getOpcode() == Instruction::FNeg) {
        Value *W = B.CreateXor(B.CreateBitCast(Vec(V), I16), ConstantInt::get(I16, 0x8000));
        R = Out(B.CreateBitCast(W, vty(B.getBFloatTy(), N)));
      } else {
        Value *W = B.CreateBitCast(Vec(V), I32);
        unsigned Wide = (N + 3) & ~3u;
        SmallVector<int, 32> Up, Down;
        for (unsigned K = 0; K < Wide; ++K)
          Up.push_back(std::min(K, N));
        for (unsigned K = 0; K < N; ++K)
          Down.push_back(K);
        if (Wide != N)
          W = shuf(B, W, Constant::getNullValue(I32), Up);
        W = bf16FromFloatBits(B, bf16Opaque(B, W));
        W = B.CreateTrunc(W, vty(B.getInt16Ty(), Wide));
        if (Wide != N)
          W = shuf(B, W, W, Down);
        R = Out(B.CreateBitCast(W, vty(B.getBFloatTy(), N)));
      }
      I->replaceAllUsesWith(R);
      I->eraseFromParent();
    }
  }

  void retype(Instruction &I) {
    for (Use &U : I.operands())
      if (auto *C = dyn_cast<Constant>(U.get()); C && !isa<GlobalValue>(C) && map(C->getType()) != C->getType()) {
        if (Constant *N = constant(C))
          U.set(N);
        else
          Errors.push_back("swarog: a bfloat constant that cannot be rewritten in function " +
                           I.getFunction()->getName().str());
      }
    I.mutateType(map(I.getType()));
    if (auto *A = dyn_cast<AllocaInst>(&I))
      A->setAllocatedType(map(A->getAllocatedType()));
    if (auto *G = dyn_cast<GetElementPtrInst>(&I)) {
      G->setSourceElementType(map(G->getSourceElementType()));
      G->setResultElementType(map(G->getResultElementType()));
    }
    if (auto *CB = dyn_cast<CallBase>(&I)) {
      auto *FT = cast<FunctionType>(map(CB->getFunctionType()));
      CB->mutateFunctionType(FT);
      AttributeList AL = CB->getAttributes();
      for (unsigned K = 0; K < CB->arg_size(); ++K)
        for (Attribute::AttrKind Kind : {Attribute::ByVal, Attribute::StructRet, Attribute::ByRef, Attribute::ElementType})
          if (Type *T = CB->getParamAttr(K, Kind).isValid() ? CB->getParamAttr(K, Kind).getValueAsType() : nullptr;
              T && map(T) != T)
            AL = AL.replaceAttributeTypeAtIndex(M.getContext(), AttributeList::FirstArgIndex + K, Kind, map(T));
      CB->setAttributes(AL);
    }
  }

  // Replaces F by a function of the new type (same body, name and attributes).
  Function *signature(Function *F) {
    auto *FT = cast<FunctionType>(map(F->getFunctionType()));
    if (FT == F->getFunctionType())
      return F;
    Function *N = Function::Create(FT, F->getLinkage(), F->getAddressSpace());
    M.getFunctionList().insert(F->getIterator(), N);
    N->copyAttributesFrom(F);
    N->setComdat(F->getComdat());
    N->copyMetadata(F, 0);
    N->takeName(F);
    AttributeList AL = N->getAttributes();
    for (unsigned K = 0; K < N->arg_size(); ++K)
      for (Attribute::AttrKind Kind : {Attribute::ByVal, Attribute::StructRet, Attribute::ByRef})
        if (N->hasParamAttribute(K, Kind))
          AL = AL.replaceAttributeTypeAtIndex(M.getContext(), AttributeList::FirstArgIndex + K, Kind,
                                              map(N->getParamAttribute(K, Kind).getValueAsType()));
    N->setAttributes(AL);
    N->splice(N->begin(), F);
    for (auto [Old, New] : llvm::zip(F->args(), N->args())) {
      New.takeName(&Old);
      Old.mutateType(New.getType());
      Old.replaceAllUsesWith(&New);
    }
    F->replaceAllUsesWith(N);
    F->eraseFromParent();
    return N;
  }
};

// True when the module was changed. CompiledBf16(F): was F compiled for bf16 instructions?
bool bf16AsHalf(Module &M, const TargetInfo &T, function_ref<bool(const Function &)> CompiledBf16,
                std::vector<std::string> &Errors) {
  if (!T.has("sse2") || T.has("avx512bf16") || T.has("avxneconvert") || OptDbgBf16Mut == 160)
    return false;
  Bf16Retype R{M, Type::getHalfTy(M.getContext()), {}, Errors};
  SmallVector<Function *, 16> Work;
  for (Function &F : M)
    if (!F.getName().starts_with("llvm.x86.") && R.uses(F))
      Work.push_back(&F);
  if (Work.empty())
    return false;
  for (Function *F : Work)
    R.expandOps(*F, CompiledBf16(*F));
  for (Function *&F : Work) {
    bool Intr = F->isIntrinsic();
    F = R.signature(F);
    if (Intr) // an overloaded name such as llvm.vector.insert.v32bf16
      if (auto New = Intrinsic::remangleIntrinsicFunction(F)) {
        F->replaceAllUsesWith(*New);
        F->eraseFromParent();
        F = *New;
      }
  }
  for (Function *F : Work)
    for (BasicBlock &BB : *F)
      for (Instruction &I : BB)
        R.retype(I);
  return true;
}
