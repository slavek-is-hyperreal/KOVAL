// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Lowerings: BF16 (AVX512_BF16) and AVX-NE-CONVERT. Included by SWARogLower.cpp inside its
// anonymous namespace; rules: rules/bf16.automagicon; semantics: docs/stage5b-bf16.md.
// None of these instructions reads or writes MXCSR (no exception flag, no trap, no rounding
// control, no DAZ or FTZ of the caller). No result here depends on the caller's MXCSR either:
// the dot product sets its own and restores it.

static cl::opt<int> OptDbgBf16Mut(
    "swarog-debug-bf16-mutation", cl::init(0), cl::Hidden,
    cl::desc("190: dot product adds the even pair first; 191: product rounded and flushed before the add; "
             "192: dot product rounds by the caller's MXCSR; 193: accumulator not read as zero when denormal; "
             "194: NaN of the second source before the first; 195: subnormal results not flushed; 196: float to "
             "bf16 rounds ties away from zero; 197: float to bf16 does not quiet a NaN; 198: even and odd "
             "elements swapped; 199: denormal half read as zero; 200: bfloat values kept (not rewritten to half); 201: fptrunc to bfloat not expanded; "
             "202: fast-math flags and nofpclass kept on what becomes half; "
             "203: values cross the calling convention without the empty asm; 204: bfloat kept with "
             "AVX-NE-CONVERT; 205: intrinsics keep their bfloat form; 206: asm operands as vectors of half; 207: local "
             "functions keep half in their signature; 208: MemorySanitizer checks the empty asm; 209: x86 "
             "instructions on bfloat taken for unknown operations; 210: asm outputs in a struct as half; "
             "390: an ordinary cast to bfloat gives zero for a denormal, as the instruction does"));

// ---- bf16 and half elements, in integers --------------------------------------
// The bits of <N x i32> (N a multiple of 4) as far as the optimizer knows: an empty asm.
// Without it InstCombine sees a float behind them and writes an integer test for NaN or
// denormal as fcmp, which raises invalid on a signalling NaN and reads MXCSR.DAZ.
Value *bf16Opaque(IRBuilder<> &B, Value *V) {
  auto *T = vty(B.getInt32Ty(), 4);
  InlineAsm *Asm = InlineAsm::get(FunctionType::get(T, {T}, false), "", "=x,0,~{dirflag},~{fpsr},~{flags}",
                                  /*hasSideEffects=*/false);
  bool Msan = B.GetInsertBlock()->getParent()->hasFnAttribute(Attribute::SanitizeMemory);
  return inChunks(B, V, 4, [&](Value *P) -> Value * {
    CallInst *C = B.CreateCall(Asm, {P});
    // it reads and writes nothing: the optimizer may merge, hoist and drop it
    C->setDoesNotAccessMemory();
    C->setDoesNotThrow();
    C->addFnAttr(Attribute::WillReturn);
    // MemorySanitizer takes an asm operand for a use. The value is only passed on here (a
    // struct with an unset member, say), so it is not to be checked
    if (Msan && OptDbgBf16Mut != 208)
      C->setMetadata(LLVMContext::MD_nosanitize, MDNode::get(B.getContext(), {}));
    return C;
  });
}

// <N x i32> float bits -> the bf16 value in the low 16 bits of each lane: round to nearest
// even, NaN keeps its top bits and is quieted. Instruction: a denormal input is a zero of its sign, as
// vcvtneps2bf16 has it. Else (an fptrunc of the program) it is rounded like any other number: the carry
// is right there, too. clang's own code for AVX512_BF16 loses it (llvm-project#221052).
Value *bf16FromFloatBits(IRBuilder<> &B, Value *X, bool Instruction) {
  auto C = [&](uint32_t V) { return ConstantInt::get(X->getType(), V); };
  Value *Abs = B.CreateAnd(X, C(0x7fffffff)), *Top = B.CreateLShr(X, C(16));
  // the carry of the bias rounds up; it may reach the exponent and give infinity
  Value *Lsb = OptDbgBf16Mut == 196 ? (Value *)C(1) : B.CreateAnd(Top, C(1));
  Value *R = B.CreateLShr(B.CreateAdd(X, B.CreateAdd(Lsb, C(0x7fff))), C(16));
  if (Instruction || OptDbgBf16Mut == 390)
    R = B.CreateSelect(B.CreateICmpULT(Abs, C(0x00800000)), B.CreateAnd(Top, C(0x8000)), R);
  Value *Quiet = B.CreateSelect(B.CreateICmpUGT(Abs, C(0x7f800000)), C(OptDbgBf16Mut == 197 ? 0 : 0x40), C(0));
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
  if (OptDbgBf16Mut == 199)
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
// is its 16 bits shifted into the upper half. The result has the type of Acc. Needs SSE2 (the
// caller checks). The operands may be any values: they are made opaque here. No intrinsic
// calls it with more than two terms, and nothing calls bf16Add yet: both are untested.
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
  Acc = bf16Opaque(B, Acc);
  SmallVector<Bf16Term, 4> Ts;
  for (const Bf16Term &T : Terms)
    Ts.push_back({bf16Opaque(B, T.A), bf16Opaque(B, T.B)});
  Terms = Ts;
  IRBuilder<> EB(&*F->getEntryBlock().getFirstInsertionPt());
  // [MXCSR new, MXCSR old, pad to 16][acc][a0][b0][a1][b1]...; the result replaces acc
  Type *Buf = ArrayType::get(B.getInt8Ty(), 16 + Ops * Bytes);
  AllocaInst *S = EB.CreateAlloca(Buf, nullptr, "swarog.bf16");
  S->setAlignment(Align(16));
  auto At = [&](unsigned Off) { return B.CreateConstInBoundsGEP2_32(Buf, S, 0, Off); };
  SmallVector<Value *, 8> In = {OptDbgBf16Mut == 193 ? Acc : bf16Daz(B, Acc)};
  for (const Bf16Term &T : Terms) {
    In.push_back(bf16Daz(B, T.A));
    In.push_back(bf16Daz(B, T.B));
  }
  for (unsigned I = 0; I < Ops; ++I)
    B.CreateAlignedStore(In[I], At(16 + I * Bytes), Align(16));
  Value *Old = readMxcsr(X);
  // FTZ, every exception masked, round to nearest; no DAZ (some SSE2 processors lack it and
  // the inputs are cleared above)
  uint32_t Set = OptDbgBf16Mut == 195 ? 0x1F80 : 0x9F80;
  Value *New = B.getInt32(Set);
  if (OptDbgBf16Mut == 192)
    New = B.CreateOr(B.getInt32(Set), B.CreateAnd(Old, B.getInt32(0x6000)));
  B.CreateStore(New, At(0));
  B.CreateStore(Old, At(4));

  bool Vex = X.T.has("avx"), Fma = X.T.has("fma") && !genericOnly();
  bool Fused = OptDbgBf16Mut != 191;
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
    bool Swap = OptDbgBf16Mut == 194;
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
  Value *Acc = bitsAs(B, X.arg(0), 32), *A = bitsAs(B, X.arg(1), 32), *Bv = bitsAs(B, X.arg(2), 32);
  auto Odd = [&](Value *V) { return B.CreateAnd(V, splatOf(V, 0xffff0000u)); };
  auto Even = [&](Value *V) { return B.CreateShl(V, splatOf(V, 16)); };
  Bf16Term Hi = {Odd(A), Odd(Bv)}, Lo = {Even(A), Even(Bv)};
  if (OptDbgBf16Mut == 190)
    std::swap(Hi, Lo);
  return B.CreateBitCast(bf16MulAddSeq(X, Acc, {Hi, Lo}), X.CI.getType());
}

// Float to bf16: vcvtneps2bf16 (one source; the upper half of a 128 or 256-bit result is
// zero), its masked 128-bit form (source, passthrough, mask) and vcvtne2ps2bf16 (two
// sources, the second one gives the low elements). Other masks are selects around the call.
Value *lowerBf16Cvt(Ctx &X) {
  if (!f512NeedsSSE2(X)) // the opaque pieces live in XMM registers
    return nullptr;
  IRBuilder<> &B = X.B;
  unsigned Args = cast<CallInst>(X.CI).arg_size();
  auto Conv = [&](Value *V) {
    Value *Bits = bitsAs(B, V, 32);
    // _mm_cvtness_sbh converts <4 x float>: always a multiple of 4 lanes
    Value *R = bf16FromFloatBits(B, bf16Opaque(B, Bits), /*Instruction=*/true);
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
  if (!f512NeedsSSE2(X)) // through x87 a signalling bf16 NaN would not keep its bits
    return nullptr;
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
  if (OptDbgBf16Mut == 198 && Pick != 2)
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
// Without AVX512_BF16 the backend keeps a bfloat value as a float (no AVX-NE-CONVERT:
// every call, return and blend of __m128bh & co. goes through __truncsfbf2, which changes
// NaNs and is a library call) or has holes in instruction selection (with AVX-NE-CONVERT).
// So after the lowering a bfloat is carried as its 16 bits:
//  * inside functions and in memory it is an i16, a vector of bf16 a vector of i16;
//  * only where the calling convention needs a floating-point type (arguments, returns,
//    calls, varargs; not of the functions whose calls are all in this module: those pass
//    i16, so that inlined helpers leave no asm behind and loops vectorize) it is a half, which the x86 psABI passes like bfloat. Every such
//    value crosses an empty asm (bf16Opaque), so no optimization ever derives an integer
//    from a half: InstCombine would write a mask of its sign as fabs, which the backend
//    computes through float, and a test of its bits as a class test of half.
// Before that every operation that computes with a bfloat (rather than moving it) is
// written out on float, see expandOps.
struct Bf16Retype {
  Module &M;
  Type *Half, *I16, *BF;
  std::map<std::pair<Type *, Type *>, Type *> Types;
  std::vector<std::string> &Errors;
  // Functions of this module whose calls are all here: they take and return i16
  SmallPtrSet<Value *, 16> Local;

  // T with every bfloat replaced by Leaf (i16, half or bfloat).
  Type *map(Type *T, Type *Leaf) {
    auto It = Types.find({T, Leaf});
    if (It != Types.end())
      return It->second;
    Type *R = T;
    if (T->isBFloatTy())
      R = Leaf;
    else if (auto *V = dyn_cast<FixedVectorType>(T))
      R = FixedVectorType::get(map(V->getElementType(), Leaf), V->getNumElements());
    else if (auto *A = dyn_cast<ArrayType>(T))
      R = ArrayType::get(map(A->getElementType(), Leaf), A->getNumElements());
    else if (auto *F = dyn_cast<FunctionType>(T)) {
      SmallVector<Type *, 8> P;
      for (Type *E : F->params())
        P.push_back(map(E, Leaf));
      R = FunctionType::get(map(F->getReturnType(), Leaf), P, F->isVarArg());
    } else if (auto *S = dyn_cast<StructType>(T); S && !S->isOpaque()) {
      SmallVector<Type *, 8> E;
      bool Changed = false;
      for (Type *X : S->elements()) {
        E.push_back(map(X, Leaf));
        Changed |= E.back() != X;
      }
      if (Changed)
        R = S->isLiteral() ? StructType::get(M.getContext(), E, S->isPacked())
                           : StructType::create(E, (S->getName() + ".swarog").str(), S->isPacked());
    }
    Types[{T, Leaf}] = R;
    return R;
  }
  bool has(Type *T) { return map(T, I16) != T; }

  // The constant C as type N, with the same bits; null if it cannot be rebuilt.
  Constant *constant(Constant *C, Type *N) {
    if (C->getType() == N)
      return C;
    if (isa<PoisonValue>(C))
      return PoisonValue::get(N);
    if (isa<UndefValue>(C))
      return UndefValue::get(N);
    if (isa<ConstantAggregateZero>(C))
      return Constant::getNullValue(N);
    if (!N->isVectorTy() && !N->isAggregateType()) {
      APInt Bits;
      if (auto *F = dyn_cast<ConstantFP>(C))
        Bits = F->getValueAPF().bitcastToAPInt();
      else if (auto *K = dyn_cast<ConstantInt>(C))
        Bits = K->getValue();
      else
        return ConstantExpr::getBitCast(C, N);
      if (N->isIntegerTy())
        return ConstantInt::get(N, Bits);
      return ConstantFP::get(M.getContext(), APFloat(N->getFltSemantics(), Bits));
    }
    unsigned Count = 0;
    if (auto *V = dyn_cast<FixedVectorType>(N))
      Count = V->getNumElements();
    else if (auto *A = dyn_cast<ArrayType>(N))
      Count = A->getNumElements();
    else
      Count = cast<StructType>(N)->getNumElements();
    SmallVector<Constant *, 32> E;
    for (unsigned I = 0; I < Count; ++I) {
      Type *Elt = isa<FixedVectorType>(N)    ? cast<FixedVectorType>(N)->getElementType()
                  : isa<ArrayType>(N)        ? cast<ArrayType>(N)->getElementType()
                                             : cast<StructType>(N)->getElementType(I);
      Constant *X = C->getAggregateElement(I);
      X = X ? constant(X, Elt) : nullptr;
      if (!X)
        return nullptr;
      E.push_back(X);
    }
    if (isa<VectorType>(N))
      return ConstantVector::get(E);
    if (auto *A = dyn_cast<ArrayType>(N))
      return ConstantArray::get(A, E);
    return ConstantStruct::get(cast<StructType>(N), E);
  }

  // i16 or <N x i16>, as far as the optimizer knows a new value.
  Value *opaque16(IRBuilder<> &B, Value *V) {
    bool Scalar = !V->getType()->isVectorTy();
    if (Scalar)
      V = B.CreateInsertElement(Constant::getNullValue(vty(I16, 8)), V, B.getInt32(0));
    unsigned N = asVec(V->getType())->getNumElements(), W = (N + 7) & ~7u;
    SmallVector<int, 64> Up, Down;
    for (unsigned K = 0; K < W; ++K)
      Up.push_back(std::min(K, N));
    for (unsigned K = 0; K < N; ++K)
      Down.push_back(K);
    if (W != N)
      V = shuf(B, V, Constant::getNullValue(V->getType()), Up);
    V = bf16Opaque(B, B.CreateBitCast(V, vty(B.getInt32Ty(), W / 2)));
    V = B.CreateBitCast(V, vty(I16, W));
    if (Scalar)
      return B.CreateExtractElement(V, B.getInt32(0));
    return W != N ? shuf(B, V, V, Down) : V;
  }

  // V, of type Orig with the bfloats replaced by something of 16 bits, as map(Orig, Leaf).
  Value *convert(IRBuilder<> &B, Value *V, Type *Orig, Type *Leaf) {
    if (!has(Orig))
      return V;
    Type *N = map(Orig, Leaf);
    if (auto *C = dyn_cast<Constant>(V))
      if (Constant *K = constant(C, N))
        return K;
    if (Orig->isStructTy() || Orig->isArrayTy()) {
      Value *R = PoisonValue::get(N);
      unsigned Count = Orig->isStructTy() ? Orig->getStructNumElements() : (unsigned)Orig->getArrayNumElements();
      for (unsigned I = 0; I < Count; ++I) {
        Type *E = Orig->isStructTy() ? Orig->getStructElementType(I) : Orig->getArrayElementType();
        R = B.CreateInsertValue(R, convert(B, B.CreateExtractValue(V, I), E, Leaf), I);
      }
      return R;
    }
    V = B.CreateBitCast(V, map(Orig, I16));
    if (OptDbgBf16Mut != 203)
      V = opaque16(B, V);
    return B.CreateBitCast(V, N);
  }

  bool uses(const Function &F) {
    if (has(F.getFunctionType()))
      return true;
    for (const BasicBlock &BB : F)
      for (const Instruction &I : BB) {
        if (has(I.getType()))
          return true;
        for (const Use &U : I.operands())
          if (has(U->getType()))
            return true;
        if (auto *A = dyn_cast<AllocaInst>(&I); A && has(A->getAllocatedType()))
          return true;
        if (auto *G = dyn_cast<GetElementPtrInst>(&I); G && has(G->getSourceElementType()))
          return true;
        if (auto *C = dyn_cast<CallBase>(&I); C && has(C->getFunctionType()))
          return true;
      }
    return false;
  }

  // Instructions and intrinsics that only move the bits of a bfloat value.
  static bool moves(const Instruction &I) {
    if (auto *C = dyn_cast<IntrinsicInst>(&I)) {
      StringRef N = C->getCalledFunction()->getName();
      for (StringRef P : {"llvm.masked.", "llvm.is.constant.", "llvm.ssa.copy.", "llvm.vector.insert",
                          "llvm.vector.extract", "llvm.vector.reverse",
                          "llvm.vector.splice", "llvm.vector.interleave", "llvm.vector.deinterleave",
                          "llvm.experimental.vector.", "llvm.lifetime.", "llvm.dbg.", "llvm.invariant."})
        if (N.starts_with(P))
          return true;
      // the x86 instructions that stay take and give bfloat (call() converts around them)
      return N.starts_with("llvm.x86.") && OptDbgBf16Mut != 209;
    }
    if (auto *A = dyn_cast<AtomicRMWInst>(&I))
      return A->getOperation() == AtomicRMWInst::Xchg;
    return isa<LoadInst, StoreInst, PHINode, SelectInst, ShuffleVectorInst, ExtractElementInst, InsertElementInst,
               BitCastInst, FreezeInst, ReturnInst, CallBase, ExtractValueInst, InsertValueInst, AllocaInst,
               GetElementPtrInst>(I);
  }

  // Writes every other operation on bfloat the way the backend does it on a target without
  // bf16 instructions: the operands become float (their bits moved up), the operation is done
  // in float, the result is converted back. That conversion is __truncsfbf2 (__truncdfbf2
  // from double) as in the native build, or vcvtneps2bf16 in a function compiled for bf16.
  // fneg, fabs and copysign are bit operations. What this writes is still typed bfloat; the
  // rewrite below turns it into i16.
  void expandOps(Function &F, bool Compiled) {
    SmallVector<Instruction *, 16> Ops;
    for (BasicBlock &BB : F)
      for (Instruction &I : BB) {
        bool Bf = I.getType()->getScalarType()->isBFloatTy();
        for (const Use &U : I.operands())
          Bf |= U->getType()->getScalarType()->isBFloatTy();
        auto *C = dyn_cast<IntrinsicInst>(&I);
        if (Bf && (!moves(I) || (C && (C->getIntrinsicID() == Intrinsic::fabs ||
                                       C->getIntrinsicID() == Intrinsic::copysign))))
          Ops.push_back(&I);
      }
    for (Instruction *I : Ops)
      expand(*I, Compiled);
  }

  // The declaration of the intrinsic ID for this function type; null if it has no such form.
  Function *intrinsicFor(Intrinsic::ID ID, FunctionType *FT) {
    SmallVector<llvm::Type *, 4> Over;
#if LLVM_VERSION_MAJOR >= 23
    bool Fits = Intrinsic::isSignatureValid(ID, FT, Over);
#else
    SmallVector<Intrinsic::IITDescriptor, 8> Table;
    Intrinsic::getIntrinsicInfoTableEntries(ID, Table);
    ArrayRef<Intrinsic::IITDescriptor> Ref = Table;
    bool Fits = Intrinsic::matchIntrinsicSignature(FT, Ref, Over) == Intrinsic::MatchIntrinsicTypes_Match;
#endif
    Function *F = Fits ? swarog_compat::intrinsicDecl(&M, ID, Over) : nullptr;
    return F && F->getFunctionType() == FT ? F : nullptr;
  }

  void refuse(Instruction &I) {
    std::string What = I.getOpcodeName();
    if (auto *C = dyn_cast<IntrinsicInst>(&I))
      What = C->getCalledFunction()->getName().str();
    Errors.push_back("swarog: cannot lower " + What + " on bfloat in function " +
                     I.getFunction()->getName().str() + " (target without bf16 hardware)");
  }

  void expand(Instruction &I, bool Compiled) {
    IRBuilder<> B(&I);
    Type *Ty = I.getType();
    auto Lanes = [](Type *T) { return T->isVectorTy() ? asVec(T)->getNumElements() : 1u; };
    auto Like = [&](Type *Elt, Type *Shape) -> Type * {
      return Shape->isVectorTy() ? (Type *)vty(Elt, Lanes(Shape)) : Elt;
    };
    auto Bits = [&](Value *V) { return B.CreateBitCast(V, Like(B.getInt16Ty(), V->getType())); };
    // bfloat -> float: exact, no flags
    auto Ext = [&](Value *V) -> Value * {
      if (!V->getType()->getScalarType()->isBFloatTy())
        return V;
      Type *I32 = Like(B.getInt32Ty(), V->getType());
      Value *W = B.CreateShl(B.CreateZExt(Bits(V), I32), ConstantInt::get(I32, 16));
      return B.CreateBitCast(W, Like(B.getFloatTy(), V->getType()));
    };
    // float or double -> bfloat
    auto Trunc = [&](Value *V) -> Value * {
      Type *From = V->getType();
      bool Vector = From->isVectorTy(), Single = From->getScalarType()->isFloatTy();
      unsigned N = Lanes(From);
      if (Single && Compiled) {
        unsigned Wide = (N + 3) & ~3u;
        SmallVector<int, 32> Up, Down;
        for (unsigned K = 0; K < Wide; ++K)
          Up.push_back(std::min(K, N));
        for (unsigned K = 0; K < N; ++K)
          Down.push_back(K);
        Value *W = Vector ? V : B.CreateInsertElement(PoisonValue::get(vty(From, 1)), V, B.getInt32(0));
        W = B.CreateBitCast(W, vty(B.getInt32Ty(), N));
        if (Wide != N)
          W = shuf(B, W, Constant::getNullValue(W->getType()), Up);
        W = B.CreateTrunc(bf16FromFloatBits(B, bf16Opaque(B, W), /*Instruction=*/false), vty(B.getInt16Ty(), Wide));
        if (Wide != N)
          W = shuf(B, W, W, Down);
        if (!Vector)
          W = B.CreateExtractElement(W, B.getInt32(0));
        return B.CreateBitCast(W, Like(B.getBFloatTy(), From));
      }
      // the library function: __truncsfbf2 and its double, x87 and quad forms
      StringRef Lib = Single ? "__truncsfbf2"
                      : From->getScalarType()->isDoubleTy()  ? "__truncdfbf2"
                      : From->getScalarType()->isX86_FP80Ty() ? "__truncxfbf2"
                                                              : "__trunctfbf2";
      FunctionType *FT = FunctionType::get(B.getBFloatTy(), {From->getScalarType()}, false);
      FunctionCallee Fn = M.getOrInsertFunction(Lib, FT);
      auto Call = [&](Value *E) {
        CallInst *C = B.CreateCall(FT, Fn.getCallee(), {E});
        if (I.getFunction()->hasFnAttribute(Attribute::StrictFP))
          C->addFnAttr(Attribute::StrictFP);
        return C;
      };
      if (!Vector)
        return Call(V);
      Value *R = PoisonValue::get(vty(B.getBFloatTy(), N));
      for (unsigned K = 0; K < N; ++K)
        R = B.CreateInsertElement(R, Call(B.CreateExtractElement(V, B.getInt32(K))), B.getInt32(K));
      return R;
    };
    Type *Wide = Ty->getScalarType()->isBFloatTy() ? Like(B.getFloatTy(), Ty) : Ty;
    Value *R = nullptr;
    auto *C = dyn_cast<IntrinsicInst>(&I);
    Intrinsic::ID ID = C ? C->getIntrinsicID() : Intrinsic::not_intrinsic;
    auto Int16 = [&](uint16_t K) { return ConstantInt::get(Like(B.getInt16Ty(), Ty), K); };
    if (isa<FPExtInst>(I)) {
      Value *V = Ext(I.getOperand(0));
      R = V->getType() == Ty ? V : B.CreateFPExt(V, Ty); // double: cvtps2pd
    } else if (isa<FPTruncInst>(I)) {
      if (OptDbgBf16Mut == 201)
        return; // MUTATION TEST ONLY
      Type *From = I.getOperand(0)->getType()->getScalarType();
      if (From->isFloatTy() || From->isDoubleTy() || From->isX86_FP80Ty() || From->isFP128Ty())
        R = Trunc(I.getOperand(0));
    } else if (I.getOpcode() == Instruction::FNeg) {
      R = B.CreateBitCast(B.CreateXor(Bits(I.getOperand(0)), Int16(0x8000)), Ty);
    } else if (ID == Intrinsic::fabs) {
      R = B.CreateBitCast(B.CreateAnd(Bits(C->getArgOperand(0)), Int16(0x7fff)), Ty);
    } else if (ID == Intrinsic::copysign) {
      R = B.CreateBitCast(B.CreateOr(B.CreateAnd(Bits(C->getArgOperand(0)), Int16(0x7fff)),
                                     B.CreateAnd(Bits(C->getArgOperand(1)), Int16(0x8000))),
                          Ty);
    } else if (ID == Intrinsic::arithmetic_fence) {
      R = C->getArgOperand(0); // the value is only moved; integers are not reassociated
    } else if (ID == Intrinsic::experimental_constrained_fpext && Ty != Wide) {
      // not a conversion to bfloat: there is none
    } else if (ID == Intrinsic::experimental_constrained_fpext) {
      Value *V = Ext(C->getArgOperand(0)); // strict code: exact, the bits moved up
      R = V->getType() == Ty ? V : B.CreateConstrainedFPCast(ID, V, Ty);
    } else if (ID == Intrinsic::experimental_constrained_fptrunc && Ty != Wide) {
      R = Trunc(C->getArgOperand(0));
    } else if (isa<ConstrainedFPIntrinsic>(I)) {
      // any other strict operation: the same one on float, between exact extensions and the
      // conversion back (integer to bfloat goes through float, as in the native build)
      SmallVector<Value *, 4> Args;
      SmallVector<Type *, 4> P;
      for (Value *A : C->args()) {
        Args.push_back(Ext(A));
        P.push_back(Args.back()->getType());
      }
      if (Function *Fn = intrinsicFor(ID, FunctionType::get(Wide, P, false))) {
        CallInst *Op = B.CreateCall(Fn, Args);
        Op->addFnAttr(Attribute::StrictFP);
        R = Wide != Ty ? Trunc(Op) : Op;
      }
    } else if (auto *RMW = dyn_cast<AtomicRMWInst>(&I)) {
      // the compare-exchange loop the backend would make, on the 16 bits
      auto Op = RMW->getOperation();
      if (!Ty->isVectorTy() && (Op == AtomicRMWInst::FAdd || Op == AtomicRMWInst::FSub ||
                                Op == AtomicRMWInst::FMax || Op == AtomicRMWInst::FMin)) {
        BasicBlock *Head = I.getParent(), *Tail = Head->splitBasicBlock(RMW);
        BasicBlock *Loop = BasicBlock::Create(M.getContext(), "swarog.bf16.rmw", Head->getParent(), Tail);
        Head->getTerminator()->setSuccessor(0, Loop);
        B.SetInsertPoint(Head->getTerminator());
        Value *Ptr = RMW->getPointerOperand();
        LoadInst *First = B.CreateAlignedLoad(B.getInt16Ty(), Ptr, RMW->getAlign(), RMW->isVolatile());
        First->setAtomic(AtomicOrdering::Monotonic, RMW->getSyncScopeID());
        B.SetInsertPoint(Loop);
        PHINode *Old = B.CreatePHI(B.getInt16Ty(), 2);
        Value *X = Ext(B.CreateBitCast(Old, Ty)), *Y = Ext(RMW->getValOperand()), *Z;
        if (Op == AtomicRMWInst::FAdd)
          Z = B.CreateFAdd(X, Y);
        else if (Op == AtomicRMWInst::FSub)
          Z = B.CreateFSub(X, Y);
        else
          Z = B.CreateBinaryIntrinsic(Op == AtomicRMWInst::FMax ? Intrinsic::maxnum : Intrinsic::minnum, X, Y);
        Value *New = Bits(Trunc(Z));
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
    } else if (isa<BinaryOperator>(I)) {
      R = Trunc(B.CreateBinOp(cast<BinaryOperator>(I).getOpcode(), Ext(I.getOperand(0)), Ext(I.getOperand(1))));
    } else if (auto *Cmp = dyn_cast<FCmpInst>(&I)) {
      R = B.CreateFCmp(Cmp->getPredicate(), Ext(Cmp->getOperand(0)), Ext(Cmp->getOperand(1)));
    } else if (isa<FPToSIInst, FPToUIInst, SIToFPInst, UIToFPInst>(I)) {
      R = B.CreateCast(cast<CastInst>(I).getOpcode(), Ext(I.getOperand(0)), Wide);
      if (Wide != Ty)
        R = Trunc(R);
    } else if (C) {
      SmallVector<Value *, 3> Args;
      for (Value *A : C->args())
        Args.push_back(Ext(A));
      SmallVector<Type *, 2> Over;
      if (ID == Intrinsic::is_fpclass)
        Over = {Args[0]->getType()};
      else if (ID == Intrinsic::fptosi_sat || ID == Intrinsic::fptoui_sat)
        Over = {Ty, Args[0]->getType()};
      else if (ID == Intrinsic::minnum || ID == Intrinsic::maxnum || ID == Intrinsic::minimum ||
               ID == Intrinsic::maximum || ID == Intrinsic::sqrt || ID == Intrinsic::fma ||
               ID == Intrinsic::fmuladd || ID == Intrinsic::floor || ID == Intrinsic::ceil || ID == Intrinsic::trunc ||
               ID == Intrinsic::rint || ID == Intrinsic::nearbyint || ID == Intrinsic::round ||
               ID == Intrinsic::roundeven || ID == Intrinsic::canonicalize || ID == Intrinsic::exp ||
               ID == Intrinsic::exp2 || ID == Intrinsic::log || ID == Intrinsic::log2 || ID == Intrinsic::log10 ||
               ID == Intrinsic::sin || ID == Intrinsic::cos || ID == Intrinsic::pow)
        Over = {Wide};
      if (!Over.empty()) {
        R = B.CreateCall(swarog_compat::intrinsicDecl(&M, ID, Over), Args);
        if (Wide != Ty)
          R = Trunc(R);
      }
    }
    if (!R) {
      refuse(I);
      return;
    }
    I.replaceAllUsesWith(R);
    I.eraseFromParent();
  }

  // Ints: the values are i16, where nofpclass would not be valid IR.
  AttributeList withoutFPClass(AttributeList AL, unsigned Args, bool Ints = false) {
#if LLVM_VERSION_MAJOR >= 17
    if (OptDbgBf16Mut == 202 && !Ints)
      return AL;
    AL = AL.removeAttributeAtIndex(M.getContext(), AttributeList::ReturnIndex, Attribute::NoFPClass);
    for (unsigned K = 0; K < Args; ++K)
      AL = AL.removeAttributeAtIndex(M.getContext(), AttributeList::FirstArgIndex + K, Attribute::NoFPClass);
#endif
    return AL;
  }

  // byval, sret and the like describe memory: there a bfloat is an i16.
  AttributeList memoryTypes(AttributeList AL, unsigned Args) {
    for (unsigned K = 0; K < Args; ++K)
      for (Attribute::AttrKind Kind : {Attribute::ByVal, Attribute::StructRet, Attribute::ByRef, Attribute::ElementType}) {
        unsigned Idx = AttributeList::FirstArgIndex + K;
        if (!AL.hasAttributeAtIndex(Idx, Kind))
          continue;
        if (Type *T = AL.getAttributeAtIndex(Idx, Kind).getValueAsType(); T && has(T))
          AL = AL.replaceAttributeTypeAtIndex(M.getContext(), Idx, Kind, map(T, I16));
      }
    return AL;
  }

  // May F take and return i16? All its callers must be calls in this module that can be
  // rewritten: internal, or an inline function of C++ (every object has its own copy, so this
  // one becomes internal), its address not taken, not named by assembly text.
  static bool callsAreOurs(const Function &F, const std::string &AsmText) {
    if (F.isDeclaration() || F.isIntrinsic() || !(F.hasLocalLinkage() || F.hasLinkOnceODRLinkage()) ||
        F.isVarArg() || F.hasFnAttribute(Attribute::Naked) || F.hasAddressTaken() || !F.hasName() ||
        (F.hasComdat() && F.getComdat()->getName() != F.getName()) ||
        AsmText.find(F.getName().str()) != std::string::npos)
      return false;
    auto MustTail = [](const User *U) {
      auto *C = dyn_cast<CallInst>(U);
      return C && C->isMustTailCall();
    };
    for (const BasicBlock &BB : F)
      for (const Instruction &I : BB)
        if (MustTail(&I))
          return false;
    return llvm::none_of(F.users(), MustTail);
  }

  // Replaces F by a function of the new type (same body, name and attributes): Leaf where
  // the old one had bfloat. With half its arguments become i16 at once.
  void signature(Function *F, Type *Leaf) {
    FunctionType *Old = F->getFunctionType();
    auto *FT = cast<FunctionType>(map(Old, Leaf));
    Function *N = Function::Create(FT, F->getLinkage(), F->getAddressSpace());
    M.getFunctionList().insert(F->getIterator(), N);
    N->copyAttributesFrom(F);
    N->setComdat(F->getComdat());
    if (Leaf == I16) {
      N->setLinkage(GlobalValue::InternalLinkage);
      N->setComdat(nullptr);
      Local.insert(N);
    }
    N->copyMetadata(F, 0);
    N->takeName(F);
    N->setAttributes(withoutFPClass(memoryTypes(N->getAttributes(), N->arg_size()), N->arg_size(), Leaf == I16));
    N->splice(N->begin(), F);
    Instruction *At = N->empty() ? nullptr : &*N->getEntryBlock().getFirstInsertionPt();
    for (auto [I, A] : llvm::enumerate(F->args())) {
      Argument *New = N->getArg(I);
      New->takeName(&A);
      Type *T = Old->getParamType(I);
      A.mutateType(map(T, I16));
      if (A.use_empty() && !A.isUsedByMetadata())
        continue;
      Value *In = New;
      if (has(T) && Leaf != I16) {
        IRBuilder<> B(At);
        if (!A.use_empty())
          In = convert(B, New, T, I16);
        else if (!T->isStructTy() && !T->isArrayTy()) // debug information only
          In = B.CreateBitCast(New, map(T, I16));
        else
          continue;
      }
      A.replaceAllUsesWith(In);
    }
    F->replaceAllUsesWith(N);
    F->eraseFromParent();
  }

  // Memory, locals, constants: every bfloat of the instruction becomes i16.
  void retype(Instruction &I) {
    for (Use &U : I.operands())
      if (auto *C = dyn_cast<Constant>(U.get()); C && !isa<GlobalValue>(C) && has(C->getType())) {
        if (Constant *N = constant(C, map(C->getType(), I16)))
          U.set(N);
        else
          Errors.push_back("swarog: a bfloat constant that cannot be rewritten in function " +
                           I.getFunction()->getName().str());
      }
    if (has(I.getType())) {
      if (isa<FPMathOperator>(I))
        I.copyFastMathFlags(FastMathFlags());
      I.mutateType(map(I.getType(), I16));
      // what a load says of the bfloat value does not hold for its bits
      I.setMetadata("fpmath", nullptr);
      I.setMetadata("nofpclass", nullptr);
    }
    if (auto *A = dyn_cast<AllocaInst>(&I))
      A->setAllocatedType(map(A->getAllocatedType(), I16));
    if (auto *G = dyn_cast<GetElementPtrInst>(&I)) {
      G->setSourceElementType(map(G->getSourceElementType(), I16));
      G->setResultElementType(map(G->getResultElementType(), I16));
    }
  }

  // The result of CB, now of type Produced, converted to i16 for its users.
  void result(CallBase *CB, Type *Orig, Type *Produced) {
    SmallVector<Use *, 8> Users;
    for (Use &U : CB->uses())
      Users.push_back(&U);
    CB->mutateType(Produced);
    if (Users.empty())
      return;
    Instruction *At = CB->getNextNode();
    if (auto *Inv = dyn_cast<InvokeInst>(CB)) { // a block of its own on the normal edge
      BasicBlock *Dest = Inv->getNormalDest();
      BasicBlock *Edge = BasicBlock::Create(M.getContext(), "swarog.bf16", Dest->getParent(), Dest);
      At = BranchInst::Create(Dest, Edge);
      Inv->setNormalDest(Edge);
      for (PHINode &P : Dest->phis())
        P.replaceIncomingBlockWith(Inv->getParent(), Edge);
    } else if (!At) {
      Errors.push_back("swarog: a bfloat result of callbr in function " + CB->getFunction()->getName().str());
      return;
    }
    IRBuilder<> B(At);
    Value *In = convert(B, CB, Orig, I16);
    for (Use *U : Users)
      U->set(In);
  }

  // A call as it was before the rewrite.
  struct Site {
    CallBase *CB;
    FunctionType *Type;
    SmallVector<llvm::Type *, 8> Args;
  };

  void call(Site &S) {
    CallBase *CB = S.CB;
    llvm::Type *Ret = S.Type->getReturnType();
    bool Any = has(S.Type);
    for (llvm::Type *T : S.Args)
      Any |= has(T);
    if (!Any)
      return;
    IRBuilder<> B(CB);
    Function *Callee = CB->getCalledFunction();
    auto ArgsAs = [&](llvm::Type *Leaf) {
      for (unsigned K = 0; K < S.Args.size(); ++K)
        if (has(S.Args[K]))
          CB->setArgOperand(K, convert(B, CB->getArgOperand(K), S.Args[K], Leaf));
    };
    if (Callee && Callee->getName().starts_with("llvm.x86.")) { // a native instruction keeps bfloat
      ArgsAs(BF);
      if (has(Ret))
        result(CB, Ret, Ret);
      return;
    }
    if (Callee && Callee->isIntrinsic()) { // an overloaded intrinsic: the form for i16
      if (OptDbgBf16Mut == 205)
        return;
      auto *FT = cast<FunctionType>(map(S.Type, I16));
      Intrinsic::ID ID = Callee->getIntrinsicID();
      Function *F = intrinsicFor(ID, FT);
      if (!F) {
        Errors.push_back("swarog: cannot lower " + Callee->getName().str() + " on bfloat in function " +
                         CB->getFunction()->getName().str() + " (target without bf16 hardware)");
        return;
      }
      CB->setCalledFunction(F);
      return;
    }
    if (auto *Asm = dyn_cast<InlineAsm>(CB->getCalledOperand())) {
      // a vector operand stays a vector of i16 (no register class takes a vector of half
      // without AVX512-FP16); a scalar one is a half, in an XMM register like a bfloat
      // (several outputs come as a struct: the same holds for each member)
      std::function<llvm::Type *(llvm::Type *)> As = [&](llvm::Type *T) -> llvm::Type * {
        if (auto *St = dyn_cast<StructType>(T); St && has(St) && OptDbgBf16Mut != 210) {
          SmallVector<llvm::Type *, 4> E;
          for (llvm::Type *X : St->elements())
            E.push_back(As(X));
          return StructType::get(M.getContext(), E, St->isPacked());
        }
        return map(T, T->isVectorTy() && OptDbgBf16Mut != 206 ? I16 : Half);
      };
      SmallVector<llvm::Type *, 8> P;
      for (llvm::Type *T : S.Type->params())
        P.push_back(As(T));
      auto *FT = FunctionType::get(As(Ret), P, S.Type->isVarArg());
      auto *New = InlineAsm::get(FT, std::string(Asm->getAsmString()), std::string(Asm->getConstraintString()),
                                 Asm->hasSideEffects(), Asm->isAlignStack(), Asm->getDialect(), Asm->canThrow());
      for (unsigned K = 0; K < S.Args.size(); ++K)
        if (has(S.Args[K]) && As(S.Args[K]) != map(S.Args[K], I16))
          CB->setArgOperand(K, convert(B, CB->getArgOperand(K), S.Args[K], Half));
      CB->mutateFunctionType(FT);
      CB->setCalledOperand(New);
      CB->setAttributes(memoryTypes(CB->getAttributes(), CB->arg_size()));
      if (has(Ret)) {
        if (As(Ret) != map(Ret, I16))
          result(CB, Ret, As(Ret));
        else
          CB->mutateType(As(Ret));
      }
      return;
    }
    if (Local.count(CB->getCalledOperand())) { // the values are i16 already
      CB->mutateFunctionType(cast<FunctionType>(map(S.Type, I16)));
      CB->setAttributes(withoutFPClass(memoryTypes(CB->getAttributes(), CB->arg_size()), CB->arg_size(), true));
      return;
    }
    // the calling convention
    ArgsAs(Half);
    CB->mutateFunctionType(cast<FunctionType>(map(S.Type, Half)));
    if (isa<FPMathOperator>(CB))
      CB->copyFastMathFlags(FastMathFlags());
    CB->setAttributes(withoutFPClass(memoryTypes(CB->getAttributes(), CB->arg_size()), CB->arg_size()));
    if (has(Ret)) {
      if (auto *C = dyn_cast<CallInst>(CB); C && C->isMustTailCall())
        CB->mutateType(map(Ret, Half)); // the return below passes it on untouched
      else
        result(CB, Ret, map(Ret, Half));
    }
  }

  void run(ArrayRef<Function *> Work) {
    std::vector<Site> Sites;
    std::vector<Instruction *> Insts;
    std::vector<std::pair<ReturnInst *, llvm::Type *>> Returns;
    SmallVector<std::pair<Function *, llvm::Type *>, 16> Changed;
#if LLVM_VERSION_MAJOR >= 23
    std::string AsmText;
    for (const auto &A : M.getModuleInlineAsm())
      AsmText += A.Asm;
#else
    std::string AsmText = M.getModuleInlineAsm();
#endif
    for (Function &F : M)
      for (Instruction &I : instructions(F))
        if (auto *C = dyn_cast<CallBase>(&I))
          if (auto *A = dyn_cast<InlineAsm>(C->getCalledOperand()))
            AsmText += std::string(A->getAsmString()) + "\n";
    for (Function *F : Work)
      if (!F->isIntrinsic() && has(F->getFunctionType()))
        Changed.push_back({F, OptDbgBf16Mut != 207 && callsAreOurs(*F, AsmText) ? I16 : Half});
    for (Function *F : Work) {
      llvm::Type *Ret = F->getReturnType();
      bool Abi = llvm::any_of(Changed, [&](auto &P) { return P.first == F && P.second == Half; });
      for (BasicBlock &BB : *F)
        for (Instruction &I : BB) {
          Insts.push_back(&I);
          if (auto *CB = dyn_cast<CallBase>(&I)) {
            Site S{CB, CB->getFunctionType(), {}};
            for (Value *A : CB->args())
              S.Args.push_back(A->getType());
            Sites.push_back(std::move(S));
          } else if (auto *R = dyn_cast<ReturnInst>(&I); R && R->getReturnValue() && Abi && has(Ret))
            Returns.push_back({R, Ret});
        }
    }
    for (auto &[F, Leaf] : Changed)
      signature(F, Leaf);
    for (Instruction *I : Insts)
      retype(*I);
    for (Site &S : Sites)
      call(S);
    for (auto &[R, Ret] : Returns) {
      Value *V = R->getReturnValue();
      auto *C = dyn_cast<CallInst>(V->stripPointerCasts());
      if (auto *Cast = dyn_cast<BitCastInst>(V))
        C = dyn_cast<CallInst>(Cast->getOperand(0));
      if (C && C->isMustTailCall()) {
        R->setOperand(0, C);
        if (V != C && V->use_empty())
          cast<Instruction>(V)->eraseFromParent();
        continue;
      }
      IRBuilder<> B(R);
      R->setOperand(0, convert(B, V, Ret, Half));
    }
  }
};

// True when the module was changed. CompiledBf16(F): was F compiled for bf16 instructions?
bool bf16AsHalf(Module &M, const TargetInfo &T, function_ref<bool(const Function &)> CompiledBf16,
                std::vector<std::string> &Errors) {
  bool Ne = T.has("avxneconvert") && OptDbgBf16Mut != 204;
  if (!T.has("sse2") || T.has("avx512bf16") || (T.has("avxneconvert") && !Ne) || OptDbgBf16Mut == 200)
    return false;
  LLVMContext &C = M.getContext();
  Bf16Retype R{M, Type::getHalfTy(C), Type::getInt16Ty(C), Type::getBFloatTy(C), {}, Errors};
  auto Users = [&] {
    SmallVector<Function *, 16> Work;
    for (Function &F : M)
      if (!F.getName().starts_with("llvm.x86.") && R.uses(F))
        Work.push_back(&F);
    return Work;
  };
  SmallVector<Function *, 16> Work = Users();
  if (Work.empty())
    return false;
  for (Function *F : Work) // on a target with AVX-NE-CONVERT the conversion is the instruction's
    R.expandOps(*F, Ne || CompiledBf16(*F));
  R.run(Users());
  SmallVector<Function *, 8> Dead; // intrinsic declarations for bfloat
  for (Function &F : M)
    if (F.isIntrinsic() && F.use_empty() && !F.getName().starts_with("llvm.x86.") && R.has(F.getFunctionType()))
      Dead.push_back(&F);
  for (Function *F : Dead)
    F->eraseFromParent();
  return true;
}
