// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Lowerings: AVX-512 gather and scatter, the masked half conversions, fused multiply-add with
// embedded rounding. Included by SWARogLower.cpp inside its anonymous namespace; rules:
// rules/mem512.automagicon. Method: docs/stage5b-mem512.md.

static cl::opt<int> OptDbgMem512Mut(
    "swarog-debug-mem512-mutation", cl::init(0), cl::Hidden,
    cl::desc("MUTATION TEST ONLY (stage 5B mem512): 180 gather and scatter ignore the mask, 181 dword indices are "
             "zero extended, 182 scatter writes from the highest element down, 183 masked gather gives zero instead "
             "of the source, 184 masked half conversions ignore the source, 185 embedded rounding of the integer fma "
             "is nearest, 186 the integer fma ignores FTZ, 187 and DAZ, 188 embedded rounding of the hardware fma "
             "is not set, 189 its MXCSR is not restored"));

// ---- gather and scatter ------------------------------------------------------
// The addresses: base + sext(index) * scale in 64 bits, truncated to the pointer width (a GEP
// without inbounds wraps exactly as the address computation of the instruction does).
static Value *mem512Ptrs(Ctx &X, Value *Base, Value *Idx, unsigned N, unsigned ScaleArg) {
  IRBuilder<> &B = X.B;
  uint64_t Scale;
  if (!constImm(X, ScaleArg, "gather/scatter scale", Scale))
    return nullptr;
  if (nelts(Idx) != N) {
    SmallVector<int, 16> Ix;
    for (unsigned I = 0; I < N; ++I)
      Ix.push_back(I);
    Idx = shuf(B, Idx, Idx, Ix);
  }
  Type *I64 = vty(B.getInt64Ty(), N);
  Value *I = OptDbgMem512Mut == 181 ? B.CreateZExt(Idx, I64) : B.CreateSExt(Idx, I64);
  return B.CreateGEP(B.getInt8Ty(), Base, B.CreateMul(I, ConstantInt::get(I64, Scale)));
}

static Value *mem512Low(IRBuilder<> &B, Value *V, unsigned N) {
  if (nelts(V) == N)
    return V;
  SmallVector<int, 16> Ix;
  for (unsigned I = 0; I < N; ++I)
    Ix.push_back(I);
  return shuf(B, V, V, Ix);
}

// avx512[.mask].gather.* / gather3{siv,div}*(src, base, index, mask, scale). The mask is iK or
// <K x i1>. A masked-off element is not read. Elements above the number of indices are zero.
static Value *lowerMem512Gather(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *Src = X.arg(0);
  unsigned NR = nelts(Src), N = std::min(NR, nelts(X.arg(2)));
  Value *Ptrs = mem512Ptrs(X, X.arg(1), X.arg(2), N, 4);
  if (!Ptrs)
    return nullptr;
  Value *M = f512Mask(B, X.arg(3), N);
  if (OptDbgMem512Mut == 180)
    M = ConstantInt::getTrue(M->getType());
  Value *Pass = mem512Low(B, Src, N);
  if (OptDbgMem512Mut == 183)
    Pass = Constant::getNullValue(Pass->getType());
  Value *R = B.CreateMaskedGather(Pass->getType(), Ptrs, Align(1), M, Pass);
  if (N == NR)
    return R;
  SmallVector<int, 16> Ix;
  for (unsigned I = 0; I < NR; ++I)
    Ix.push_back(I < N ? (int)I : (int)N);
  return shuf(B, R, Constant::getNullValue(R->getType()), Ix);
}

// avx512[.mask].scatter.* / scatter{siv,div}*(base, mask, index, data, scale). The elements
// are stored from the lowest to the highest (llvm.masked.scatter keeps that order).
static Value *lowerMem512Scatter(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *Data = X.arg(3);
  unsigned N = std::min(nelts(Data), nelts(X.arg(2)));
  Value *Ptrs = mem512Ptrs(X, X.arg(0), X.arg(2), N, 4);
  if (!Ptrs)
    return nullptr;
  Value *M = f512Mask(B, X.arg(1), N);
  if (OptDbgMem512Mut == 180)
    M = ConstantInt::getTrue(M->getType());
  Data = mem512Low(B, Data, N);
  if (OptDbgMem512Mut == 182) { // MUTATION TEST ONLY
    SmallVector<int, 16> Rev;
    for (unsigned I = 0; I < N; ++I)
      Rev.push_back(N - 1 - I);
    Ptrs = shuf(B, Ptrs, Ptrs, Rev);
    Data = shuf(B, Data, Data, Rev);
    M = shuf(B, M, M, Rev);
  }
  B.CreateMaskedScatter(Data, Ptrs, Align(1), M);
  return nullptr; // void
}

// ---- half conversions, AVX-512 form ------------------------------------------
// mask.vcvtps2ph.{128,256,512}(a, imm, src, mask). Bit 3 of the immediate (no exceptions)
// changes no result. A target with F16C keeps the instruction (8 elements at a time).
static Value *lowerMem512Ps2Ph(Ctx &X) {
  IRBuilder<> &B = X.B;
  uint64_t Imm;
  if (!constImm(X, 1, "vcvtps2ph", Imm))
    return nullptr;
  Value *A = X.arg(0), *R;
  unsigned N = nelts(A);
  if (X.T.has("f16c")) {
    Intrinsic::ID ID = N == 4 ? Intrinsic::x86_vcvtps2ph_128 : Intrinsic::x86_vcvtps2ph_256;
    Function *F = swarog_compat::intrinsicDecl(&X.M, ID);
    if (N == 16) {
      SmallVector<int, 8> Lo, Hi;
      SmallVector<int, 16> All;
      for (unsigned I = 0; I < 8; ++I) {
        Lo.push_back(I);
        Hi.push_back(8 + I);
      }
      for (unsigned I = 0; I < 16; ++I)
        All.push_back(I);
      Value *R0 = B.CreateCall(F, {shuf(B, A, A, Lo), B.getInt32(Imm & 7)});
      Value *R1 = B.CreateCall(F, {shuf(B, A, A, Hi), B.getInt32(Imm & 7)});
      R = shuf(B, R0, R1, All);
    } else {
      R = mem512Low(B, B.CreateCall(F, {A, B.getInt32(Imm & 7)}), N);
    }
  } else if (!(R = cvtPs2PhImm(X, A, Imm))) {
    return nullptr;
  }
  Value *Src = OptDbgMem512Mut == 184 ? nullptr : X.arg(2);
  if (Src && N == 4) // the 4 active elements of an <8 x i16> source
    Src = mem512Low(B, Src, 4);
  if (N == 4) {
    SmallVector<int, 8> Ix = {0, 1, 2, 3, 4, 4, 4, 4};
    Value *Sel = B.CreateSelect(f512Mask(B, X.arg(3), 4), R, Src ? Src : Constant::getNullValue(R->getType()));
    return shuf(B, Sel, Constant::getNullValue(Sel->getType()), Ix);
  }
  return f512Merge(B, X.CI.getType(), R, Src, X.arg(3));
}

// mask.vcvtph2ps.512(a, src, mask, sae): exact, so the "no exceptions" operand changes nothing.
static Value *lowerMem512Ph2Ps(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *R;
  if (X.T.has("f16c"))
    R = B.CreateFPExt(B.CreateBitCast(A, vty(B.getHalfTy(), 16)), X.CI.getType());
  else
    R = inChunks(B, A, 4, [&](Value *P) { return halfToFloat4(B, P); });
  Value *Src = OptDbgMem512Mut == 184 ? nullptr : X.arg(1);
  return f512Merge(B, X.CI.getType(), R, Src, X.arg(2));
}

// ---- fused multiply-add with embedded rounding -------------------------------
// The result is +-(a*b) +- c with one rounding in the given mode (bits 1:0 of the operand, as
// MXCSR.RC) under the DAZ and FTZ of MXCSR; no exception is raised or flagged.
// A target with FMA runs the instruction under that mode; else the integer helpers compute it.

// NegP and NegC select among the four forms (no NaN is negated, unlike with an fneg);
// AddSub (the flags differ per element): NegC[0] true is fmaddsub (even elements subtract), false fmsubadd.
static Value *mem512FmaAsm(Ctx &X, Value *A, Value *Bv, Value *C, bool NegP, ArrayRef<bool> NegC, unsigned Rc) {
  IRBuilder<> &B = X.B;
  Type *Ty = A->getType();
  bool F32 = Ty->getScalarType()->isFloatTy(), Scalar = !Ty->isVectorTy();
  unsigned Bytes = Ty->getPrimitiveSizeInBits() / 8;
  bool AddSub = !llvm::all_of(NegC, [&](bool V) { return V == NegC[0]; });
  std::string Mn = AddSub ? (NegC[0] ? "vfmaddsub231" : "vfmsubadd231")
                          : std::string("vf") + (NegP ? "n" : "") + (NegC[0] ? "msub231" : "madd231");
  Mn += Scalar ? (F32 ? "ss" : "sd") : (F32 ? "ps" : "pd");
  std::string Mov = Scalar ? (F32 ? "vmovss" : "vmovsd") : "vmovups";

  Function *F = X.CI.getFunction();
  IRBuilder<> EB(&*F->getEntryBlock().getFirstInsertionPt());
  Type *Buf = ArrayType::get(B.getInt8Ty(), 64 * 3 + 8);
  AllocaInst *S = EB.CreateAlloca(Buf, nullptr, "swarog.fmarc");
  S->setAlignment(Align(16));
  auto At = [&](unsigned Off) { return B.CreateConstInBoundsGEP2_32(Buf, S, 0, Off); };
  B.CreateAlignedStore(A, At(0), Align(16));
  B.CreateAlignedStore(Bv, At(64), Align(16));
  B.CreateAlignedStore(C, At(128), Align(16));
  Value *Old = readMxcsr(X);
  Value *New = B.CreateOr(B.CreateAnd(Old, B.getInt32(~0x6000u)), B.getInt32(((Rc & 3) << 13) | 0x1F80));
  if (OptDbgMem512Mut == 188)
    New = Old;
  B.CreateStore(New, At(192));
  B.CreateStore(OptDbgMem512Mut == 189 ? New : Old, At(196));
  std::string Code = "vldmxcsr 192($0)\n";
  for (unsigned K = 0; K < (Scalar ? 1u : Bytes / 16); ++K) {
    std::string IA = std::to_string(K * 16), IB = std::to_string(64 + K * 16), IC = std::to_string(128 + K * 16);
    Code += Mov + " " + IC + "($0), %xmm0\n"; // the addend and destination
    Code += Mov + " " + IA + "($0), %xmm1\n";
    Code += Mn + " " + IB + "($0), %xmm1, %xmm0\n";
    Code += Mov + " %xmm0, " + IC + "($0)\n";
  }
  Code += "vldmxcsr 196($0)\n";
  InlineAsm *Asm = InlineAsm::get(FunctionType::get(B.getVoidTy(), {S->getType()}, false), Code,
                                  "r,~{xmm0},~{xmm1},~{memory},~{dirflag},~{fpsr},~{flags}",
                                  /*hasSideEffects=*/true);
  B.CreateCall(Asm, {S});
  return B.CreateAlignedLoad(Ty, At(128), Align(16));
}

static Value *fmaRounded(Ctx &X, Value *A, Value *Bv, Value *C, bool NegP, ArrayRef<bool> NegC, unsigned Rc) {
  if (!f512NeedsSSE2(X))
    return nullptr;
  if (X.T.has("fma") && !genericOnly())
    return mem512FmaAsm(X, A, Bv, C, NegP, NegC, Rc);
  IRBuilder<> &B = X.B;
  Type *Ty = A->getType();
  bool F32 = Ty->getScalarType()->isFloatTy();
  Value *Csr = readMxcsr(X);
  unsigned Mode = OptDbgMem512Mut == 185 ? 0 : Rc & 3;
  Value *Ctl = B.getInt32(Mode);
  if (OptDbgMem512Mut != 187)
    Ctl = B.CreateOr(Ctl, B.CreateAnd(B.CreateLShr(Csr, 4), 4)); // DAZ: MXCSR bit 6
  if (OptDbgMem512Mut != 186)
    Ctl = B.CreateOr(Ctl, B.CreateAnd(B.CreateLShr(Csr, 12), 8)); // FTZ: MXCSR bit 15
  Function *H = bitcodeHelper(X, F32 ? "fma_rc_f32" : "fma_rc_f64");
  unsigned N = Ty->isVectorTy() ? asVec(Ty)->getNumElements() : 1;
  Value *R = PoisonValue::get(Ty);
  for (unsigned I = 0; I < N; ++I) {
    auto El = [&](Value *V) { return Ty->isVectorTy() ? B.CreateExtractElement(V, B.getInt32(I)) : V; };
    Value *a = El(A), *b = El(Bv), *c = El(C);
    if (NegP)
      a = B.CreateFNeg(a);
    if (NegC[NegC.size() == 1 ? 0 : I])
      c = B.CreateFNeg(c);
    Value *V = B.CreateCall(H, {a, b, c, Ctl});
    R = Ty->isVectorTy() ? B.CreateInsertElement(R, V, B.getInt32(I)) : V;
  }
  return fmaNaN(B, A, Bv, C, R);
}
