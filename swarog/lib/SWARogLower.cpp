// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWARog: mechanical lowering of x86 target intrinsics (mainly AVX2) to
// target-independent LLVM IR, so that code written for AVX2 can be compiled
// for a CPU that lacks it. LLVM's own legalization then picks the best
// available instruction set (AVX -> SSE -> scalar) per operation.
//
// Properties:
//  * Fixed semantics table (no heuristics, no rewriting of source code).
//  * Every lowering is meant to be bit-identical to the native instruction;
//    this is checked by swarog/test (random + edge-case inputs, native AVX2
//    under Intel SDE as the oracle).
//  * An x86 intrinsic whose ISA feature is missing on the target and that has
//    no table entry is a HARD ERROR (never silently kept).
//  * The "target-cpu"/"target-features" attributes of every function are
//    rewritten so that the backend cannot select instructions above the
//    target CPU.
//
// Usage:
//   SWAROG_TARGET_CPU=ivybridge clang -mavx2 -fpass-plugin=SWARogLower.so ...
//   opt -load-pass-plugin=SWARogLower.so -passes=swarog-lower
//       -swarog-target-cpu=ivybridge in.ll -S  (continued)

#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/ADT/StringExtras.h"
#include "llvm/ADT/StringMap.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/Function.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/Instructions.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/Intrinsics.h"
#include "llvm/IR/IntrinsicsX86.h"
#include "llvm/IR/Module.h"
#include "llvm/Passes/PassBuilder.h"
#include "llvm/Passes/PassPlugin.h"
#include "llvm/Support/CommandLine.h"
#include "llvm/Support/ErrorHandling.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/TargetParser/X86TargetParser.h"

#include <cstdlib>
#include <functional>

using namespace llvm;

static cl::opt<std::string>
    OptTargetCPU("swarog-target-cpu",
                 cl::desc("CPU to lower to (default: $SWAROG_TARGET_CPU or "
                          "x86-64)"),
                 cl::init(""));
static cl::opt<bool> OptStripFeatures(
    "swarog-strip-features",
    cl::desc("Rewrite target-cpu/target-features of every function"),
    cl::init(true));
static cl::opt<bool> OptLowerAll(
    "swarog-lower-all",
    cl::desc("Lower every table intrinsic even if the target supports it"),
    cl::init(false));
static cl::opt<bool> OptGenericOnly(
    "swarog-generic-only",
    cl::desc("Never emit native 128-bit SSSE3 intrinsics; use generic IR only "
             "(also: $SWAROG_GENERIC_ONLY=1)"),
    cl::init(false));
static cl::opt<bool> OptVerbose("swarog-verbose",
                                cl::desc("Print each lowered intrinsic"),
                                cl::init(false));

namespace {

// ---------------------------------------------------------------------------
// Target description
// ---------------------------------------------------------------------------
struct TargetInfo {
  std::string CPU;
  StringSet<> Features; // without the leading '+'
  bool has(StringRef F) const { return Features.count(F); }
};

TargetInfo makeTarget(StringRef CPU) {
  TargetInfo T;
  T.CPU = CPU.str();
  SmallVector<StringRef, 64> V;
  X86::getFeaturesForCPU(CPU, V, /*NeedPlus=*/false);
  for (StringRef F : V)
    T.Features.insert(F);
  // getFeaturesForCPU() does not list SSE2 for any CPU. Add it for every CPU
  // that has it: everything with SSE3+, and all CPUs not in the known
  // pre-SSE2 set.
  static const char *NoSSE2[] = {
      "i386",    "i486",     "i586",     "pentium",   "pentium-mmx",
      "pentiumpro", "i686",  "pentium2", "pentium3",  "pentium3m",
      "winchip-c6", "winchip2", "c3",    "c3-2",      "k6",
      "k6-2",    "k6-3",     "athlon",   "athlon-tbird", "athlon-xp",
      "athlon-mp", "geode",  "lakemont"};
  bool Pre = false;
  for (const char *N : NoSSE2)
    if (CPU == N)
      Pre = true;
  if (T.Features.count("sse3") || (T.Features.count("sse") && !Pre))
    T.Features.insert("sse2");
  return T;
}

// Feature names that form the "vector ISA tower" (and friends). Those listed
// here are removed from functions when the target CPU lacks them.
bool isTowerFeature(StringRef F) {
  static const char *Exact[] = {
      "sse",   "sse2",  "sse3",    "ssse3",    "sse4.1",   "sse4.2", "sse4a",
      "avx",   "avx2",  "f16c",    "fma",      "fma4",     "xop",    "bmi",
      "bmi2",  "lzcnt", "movbe",   "popcnt",   "pclmul",   "aes",    "vaes",
      "vpclmulqdq", "sha", "gfni", "avxvnni",  "avxvnniint8", "avxvnniint16",
      "avxifma", "avxneconvert", "adx", "rdrnd", "rdseed", "fsgsbase", "mmx",
      "cx16", "prfchw", "xsave", "xsaveopt", "xsavec", "xsaves", "fxsr",
      "invpcid", "clflushopt", "clwb", "sahf", "waitpkg", "rtm", "hle",
      "tbm", "clzero", "mwaitx", "wbnoinvd", "serialize", "sm3", "sm4",
      "kl", "widekl", "cmpccxadd", "raoint", "amx-tile", "amx-int8",
      "amx-bf16", "uintr", "pconfig", "ptwrite", "enqcmd", "movdiri",
      "movdir64b", "cldemote", "lwp", "sgx", "shstk", "ibt", "rdpid",
      "vzeroupper", "crc32", "cx8", "x87", "slow-unaligned-mem-16",
      "prefer-256-bit", "prefer-128-bit"};
  for (const char *E : Exact)
    if (F == E)
      return true;
  return F.starts_with("avx512") || F.starts_with("avx10") ||
         F.starts_with("evex512");
}

// Required ISA feature implied by an LLVM x86 intrinsic name (the part after
// "llvm.x86."), or "" when it needs nothing we track.
std::string requiredFeature(StringRef N) {
  if (N.starts_with("avx512"))
    return "avx512f";
  if (N.starts_with("avx2."))
    return "avx2";
  if (N.starts_with("fma."))
    return "fma";
  if (N.starts_with("bmi.")) {
    if (N.starts_with("bmi.pdep") || N.starts_with("bmi.pext") ||
        N.starts_with("bmi.bzhi"))
      return "bmi2";
    return "bmi";
  }
  if (N.starts_with("avx."))
    return "avx";
  if (N.starts_with("vcvtps2ph") || N.starts_with("vcvtph2ps"))
    return "f16c";
  if (N.starts_with("sse42."))
    return "sse4.2";
  if (N.starts_with("sse41."))
    return "sse4.1";
  if (N.starts_with("ssse3."))
    return "ssse3";
  if (N.starts_with("sse3."))
    return "sse3";
  if (N.starts_with("sse2."))
    return "sse2";
  if (N.starts_with("sse."))
    return "sse";
  if (N.starts_with("xop.") || N.starts_with("fma4."))
    return "xop";
  if (N.starts_with("aesni.") || N.starts_with("pclmulqdq") ||
      N.starts_with("sha") || N.starts_with("vgf2p8") || N.starts_with("vaes"))
    return "unsupported-crypto"; // never in any CPU feature list here
  return "";
}

// ---------------------------------------------------------------------------
// Lowering helpers
// ---------------------------------------------------------------------------
struct Ctx {
  IRBuilder<> &B;
  CallInst &CI;
  const TargetInfo &T;
  Module &M;
  Value *arg(unsigned I) { return CI.getArgOperand(I); }
  LLVMContext &C() { return M.getContext(); }
};

FixedVectorType *vty(Type *Elt, unsigned N) { return FixedVectorType::get(Elt, N); }
FixedVectorType *asVec(Type *T) { return cast<FixedVectorType>(T); }
unsigned nelts(Value *V) { return asVec(V->getType())->getNumElements(); }
Type *elt(Value *V) { return asVec(V->getType())->getElementType(); }
unsigned eltBits(Value *V) { return elt(V)->getScalarSizeInBits(); }

Value *shuf(IRBuilder<> &B, Value *A, Value *Bv, ArrayRef<int> Mask) {
  return B.CreateShuffleVector(A, Bv, Mask);
}

// even/odd element extraction of a pair at the given granularity (per 128-bit
// lane), over the concatenation (A,Bv). Returns the (evens, odds) halves for
// horizontal operations.
std::pair<Value *, Value *> hsplit(IRBuilder<> &B, Value *A, Value *Bv) {
  unsigned N = nelts(A);
  unsigned PerLane = 128 / eltBits(A);
  unsigned Lanes = N / PerLane;
  SmallVector<int, 32> Ev, Od;
  for (unsigned L = 0; L < Lanes; ++L) {
    for (unsigned Src = 0; Src < 2; ++Src)
      for (unsigned I = 0; I < PerLane / 2; ++I) {
        Ev.push_back(Src * N + L * PerLane + 2 * I);
        Od.push_back(Src * N + L * PerLane + 2 * I + 1);
      }
  }
  return {shuf(B, A, Bv, Ev), shuf(B, A, Bv, Od)};
}

// Pairwise (adjacent) split of ONE vector: evens and odds, no lane crossing
// issues because adjacent pairs never straddle lanes.
std::pair<Value *, Value *> pairSplit(IRBuilder<> &B, Value *V) {
  unsigned N = nelts(V);
  SmallVector<int, 32> Ev, Od;
  for (unsigned I = 0; I < N / 2; ++I) {
    Ev.push_back(2 * I);
    Od.push_back(2 * I + 1);
  }
  return {shuf(B, V, V, Ev), shuf(B, V, V, Od)};
}

Value *lowerPmaddUbSw(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  unsigned N = nelts(A);
  Type *I16 = vty(B.getInt16Ty(), N);
  // a is unsigned, b is signed. The 16-bit product always fits.
  Value *P = B.CreateMul(B.CreateZExt(A, I16), B.CreateSExt(Bv, I16));
  auto [Ev, Od] = pairSplit(B, P);
  return B.CreateBinaryIntrinsic(Intrinsic::sadd_sat, Ev, Od);
}

Value *lowerPmaddWd(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  unsigned N = nelts(A);
  Type *I32 = vty(B.getInt32Ty(), N);
  Value *P = B.CreateMul(B.CreateSExt(A, I32), B.CreateSExt(Bv, I32));
  auto [Ev, Od] = pairSplit(B, P);
  return B.CreateAdd(Ev, Od); // wraps exactly like the hardware (INT_MIN case)
}

Value *lowerPsign(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *S = X.arg(1);
  Value *Z = Constant::getNullValue(A->getType());
  Value *Neg = B.CreateSub(Z, A);
  Value *IsNeg = B.CreateICmpSLT(S, Z);
  Value *IsZero = B.CreateICmpEQ(S, Z);
  Value *R = B.CreateSelect(IsNeg, Neg, A);
  return B.CreateSelect(IsZero, Z, R);
}

// 128-bit pshufb of <16 x i8>.
Value *pshufb128(Ctx &X, Value *A, Value *S) {
  IRBuilder<> &B = X.B;
  if (X.T.has("ssse3")) {
    Function *F = Intrinsic::getDeclaration(&X.M, Intrinsic::x86_ssse3_pshuf_b_128);
    return B.CreateCall(F, {A, S});
  }
  Type *I8 = B.getInt8Ty();
  Value *R = Constant::getNullValue(A->getType());
  Value *Z8 = ConstantInt::get(I8, 0);
  for (unsigned I = 0; I < 16; ++I) {
    Value *Idx = B.CreateExtractElement(S, B.getInt32(I));
    Value *Sel = B.CreateAnd(Idx, ConstantInt::get(I8, 15));
    Value *V = B.CreateExtractElement(A, Sel);
    Value *Neg = B.CreateICmpSLT(Idx, Z8);
    V = B.CreateSelect(Neg, Z8, V);
    R = B.CreateInsertElement(R, V, B.getInt32(I));
  }
  return R;
}

Value *lowerPshufb128(Ctx &X) { return pshufb128(X, X.arg(0), X.arg(1)); }

Value *lowerPshufb256(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *S = X.arg(1);
  SmallVector<int, 16> Lo, Hi, Cat;
  for (int I = 0; I < 16; ++I) {
    Lo.push_back(I);
    Hi.push_back(16 + I);
  }
  for (int I = 0; I < 32; ++I)
    Cat.push_back(I);
  Value *R0 = pshufb128(X, shuf(B, A, A, Lo), shuf(B, S, S, Lo));
  Value *R1 = pshufb128(X, shuf(B, A, A, Hi), shuf(B, S, S, Hi));
  return shuf(B, R0, R1, Cat);
}

// Rung selection: when the target has SSSE3, split a 256-bit AVX2 operation
// into two native 128-bit SSSE3 operations (exact, because the AVX2 forms work
// per 128-bit lane). Returns nullptr if not applicable.
bool genericOnly() {
  static bool Env = std::getenv("SWAROG_GENERIC_ONLY") != nullptr;
  return OptGenericOnly || Env;
}
Value *trySplit(Ctx &X, Intrinsic::ID ID) {
  if (!X.T.has("ssse3") || genericOnly())
    return nullptr;
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0);
  unsigned N = nelts(A);
  if (N * eltBits(A) != 256)
    return nullptr;
  Function *F = Intrinsic::getDeclaration(&X.M, ID);
  SmallVector<int, 16> Lo, Hi, Cat;
  for (unsigned I = 0; I < N / 2; ++I) {
    Lo.push_back(I);
    Hi.push_back(N / 2 + I);
  }
  for (unsigned I = 0; I < N; ++I)
    Cat.push_back(I);
  Value *R[2];
  for (unsigned H = 0; H < 2; ++H) {
    SmallVector<Value *, 2> Args;
    for (unsigned K = 0; K < 2; ++K) {
      Value *V = X.arg(K);
      Args.push_back(shuf(B, V, V, H ? Hi : Lo));
    }
    R[H] = B.CreateCall(F, Args);
  }
  // result element count may differ from the argument's (pmaddubsw: 16 x i16)
  unsigned RN = nelts(R[0]);
  SmallVector<int, 16> RCat;
  for (unsigned I = 0; I < 2 * RN; ++I)
    RCat.push_back(I);
  return shuf(B, R[0], R[1], RCat);
}
std::function<Value *(Ctx &)> withSplit(Intrinsic::ID ID,
                                        Value *(*Fallback)(Ctx &)) {
  return [ID, Fallback](Ctx &X) {
    if (Value *R = trySplit(X, ID))
      return R;
    return Fallback(X);
  };
}

Value *lowerPavg(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  unsigned N = nelts(A);
  Type *W = vty(B.getIntNTy(eltBits(A) * 2), N);
  Value *S = B.CreateAdd(B.CreateZExt(A, W), B.CreateZExt(Bv, W));
  S = B.CreateAdd(S, ConstantInt::get(W, 1));
  S = B.CreateLShr(S, ConstantInt::get(W, 1));
  return B.CreateTrunc(S, A->getType());
}

// pack: per 128-bit lane [sat(a lane), sat(b lane)]
Value *lowerPack(Ctx &X, bool Unsigned) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  unsigned N = nelts(A);
  unsigned SrcBits = eltBits(A), DstBits = SrcBits / 2;
  Type *SrcElt = elt(A);
  Type *DstElt = B.getIntNTy(DstBits);
  APInt Max = Unsigned ? APInt::getMaxValue(DstBits).zext(SrcBits)
                       : APInt::getSignedMaxValue(DstBits).sext(SrcBits);
  APInt Min = Unsigned ? APInt(SrcBits, 0)
                       : APInt::getSignedMinValue(DstBits).sext(SrcBits);
  auto Sat = [&](Value *V) {
    Value *Hi = ConstantVector::getSplat(ElementCount::getFixed(N),
                                         ConstantInt::get(SrcElt, Max));
    Value *Lo = ConstantVector::getSplat(ElementCount::getFixed(N),
                                         ConstantInt::get(SrcElt, Min));
    V = B.CreateBinaryIntrinsic(Intrinsic::smin, V, Hi);
    V = B.CreateBinaryIntrinsic(Intrinsic::smax, V, Lo);
    return B.CreateTrunc(V, vty(DstElt, N));
  };
  Value *TA = Sat(A), *TB = Sat(Bv);
  unsigned PerLane = 128 / SrcBits, Lanes = N / PerLane;
  SmallVector<int, 32> Mask;
  for (unsigned L = 0; L < Lanes; ++L) {
    for (unsigned I = 0; I < PerLane; ++I)
      Mask.push_back(L * PerLane + I);
    for (unsigned I = 0; I < PerLane; ++I)
      Mask.push_back(N + L * PerLane + I);
  }
  return shuf(B, TA, TB, Mask);
}

Value *lowerPermVar(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Idx = X.arg(1);
  unsigned N = nelts(A);
  Value *R = PoisonValue::get(A->getType());
  for (unsigned I = 0; I < N; ++I) {
    Value *Ix = B.CreateExtractElement(Idx, B.getInt32(I));
    Ix = B.CreateAnd(Ix, B.getInt32(N - 1));
    R = B.CreateInsertElement(R, B.CreateExtractElement(A, Ix), B.getInt32(I));
  }
  return R;
}

Value *lowerMovmsk(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0);
  unsigned N = nelts(A);
  Value *M = B.CreateICmpSLT(A, Constant::getNullValue(A->getType()));
  Value *I = B.CreateBitCast(M, B.getIntNTy(N));
  return N == 32 ? I : B.CreateZExt(I, B.getInt32Ty());
}

enum class ShKind { Shl, LShr, AShr };

// Elementwise variable shift with x86 out-of-range semantics. Counts are the
// vector Cnt (same type as A), treated as unsigned.
Value *varShift(IRBuilder<> &B, ShKind K, Value *A, Value *Cnt) {
  unsigned W = eltBits(A);
  Type *VT = A->getType();
  Value *Width = ConstantInt::get(VT, W);
  Value *InRange = B.CreateICmpULT(Cnt, Width);
  if (K == ShKind::AShr) {
    Value *C = B.CreateSelect(InRange, Cnt, ConstantInt::get(VT, W - 1));
    return B.CreateAShr(A, C);
  }
  Value *C = B.CreateSelect(InRange, Cnt, Constant::getNullValue(VT));
  Value *R = K == ShKind::Shl ? B.CreateShl(A, C) : B.CreateLShr(A, C);
  return B.CreateSelect(InRange, R, Constant::getNullValue(VT));
}

Value *lowerPsxxv(Ctx &X, ShKind K) {
  return varShift(X.B, K, X.arg(0), X.arg(1));
}

// Shift by a scalar count: either an i32 immediate/variable (pslli etc.) or
// the low 64 bits of an xmm register (psll etc.).
Value *lowerPsxx(Ctx &X, ShKind K, bool FromXmm) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *C = X.arg(1);
  unsigned N = nelts(A), W = eltBits(A);
  Value *C64;
  if (FromXmm) {
    Value *Q = B.CreateBitCast(C, vty(B.getInt64Ty(), 2));
    C64 = B.CreateExtractElement(Q, B.getInt32(0));
  } else {
    C64 = B.CreateZExt(C, B.getInt64Ty()); // count is treated as unsigned
  }
  Value *InRange = B.CreateICmpULT(C64, ConstantInt::get(B.getInt64Ty(), W));
  Value *CC = B.CreateSelect(
      InRange, C64,
      ConstantInt::get(B.getInt64Ty(), K == ShKind::AShr ? W - 1 : 0));
  Value *Cn = B.CreateTrunc(CC, elt(A));
  Value *Splat = B.CreateVectorSplat(N, Cn);
  if (K == ShKind::AShr)
    return B.CreateAShr(A, Splat);
  Value *R = K == ShKind::Shl ? B.CreateShl(A, Splat) : B.CreateLShr(A, Splat);
  return B.CreateSelect(InRange, R, Constant::getNullValue(A->getType()));
}

enum class HK { Add, Sub, AddSat, SubSat };
Value *lowerHoriz(Ctx &X, HK K) {
  IRBuilder<> &B = X.B;
  auto [Ev, Od] = hsplit(B, X.arg(0), X.arg(1));
  switch (K) {
  case HK::Add: return B.CreateAdd(Ev, Od);
  case HK::Sub: return B.CreateSub(Ev, Od);
  case HK::AddSat: return B.CreateBinaryIntrinsic(Intrinsic::sadd_sat, Ev, Od);
  case HK::SubSat: return B.CreateBinaryIntrinsic(Intrinsic::ssub_sat, Ev, Od);
  }
  llvm_unreachable("bad HK");
}

Value *lowerPsad(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  unsigned N = nelts(A), Groups = N / 8;
  Type *I16 = vty(B.getInt16Ty(), N);
  Value *D = B.CreateSub(B.CreateZExt(A, I16), B.CreateZExt(Bv, I16));
  D = B.CreateBinaryIntrinsic(Intrinsic::abs, D, B.getFalse());
  Value *R = Constant::getNullValue(vty(B.getInt64Ty(), Groups));
  for (unsigned G = 0; G < Groups; ++G) {
    SmallVector<int, 8> M;
    for (unsigned I = 0; I < 8; ++I)
      M.push_back(G * 8 + I);
    Value *Part = shuf(B, D, D, M);
    Value *S = B.CreateAddReduce(Part);
    R = B.CreateInsertElement(R, B.CreateZExt(S, B.getInt64Ty()), B.getInt32(G));
  }
  return R;
}

Value *lowerPmulhrsw(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  unsigned N = nelts(A);
  Type *I32 = vty(B.getInt32Ty(), N);
  Value *P = B.CreateMul(B.CreateSExt(A, I32), B.CreateSExt(Bv, I32));
  P = B.CreateAShr(P, ConstantInt::get(I32, 14));
  P = B.CreateAdd(P, ConstantInt::get(I32, 1));
  P = B.CreateAShr(P, ConstantInt::get(I32, 1));
  return B.CreateTrunc(P, A->getType());
}

Value *lowerPmulh(Ctx &X, bool Unsigned) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  unsigned N = nelts(A);
  Type *I32 = vty(B.getInt32Ty(), N);
  Value *EA = Unsigned ? B.CreateZExt(A, I32) : B.CreateSExt(A, I32);
  Value *EB = Unsigned ? B.CreateZExt(Bv, I32) : B.CreateSExt(Bv, I32);
  Value *P = B.CreateMul(EA, EB);
  P = Unsigned ? B.CreateLShr(P, ConstantInt::get(I32, 16))
               : B.CreateAShr(P, ConstantInt::get(I32, 16));
  return B.CreateTrunc(P, A->getType());
}

// mpsadbw(a, b, imm): per 128-bit lane, 8 sums of 4 absolute differences.
Value *lowerMpsadbw(Ctx &X) {
  IRBuilder<> &B = X.B;
  auto *Imm = dyn_cast<ConstantInt>(X.arg(2));
  if (!Imm)
    report_fatal_error("swarog: mpsadbw immediate must be constant");
  Value *A = X.arg(0), *Bv = X.arg(1);
  unsigned N = nelts(A), Lanes = N / 16, V = Imm->getZExtValue();
  Type *I16 = vty(B.getInt16Ty(), Lanes * 8);
  Value *Sum = Constant::getNullValue(I16);
  for (unsigned K = 0; K < 4; ++K) {
    SmallVector<int, 32> MA, MB;
    for (unsigned L = 0; L < Lanes; ++L) {
      // lane 0 uses imm[2:0], lane 1 uses imm[5:3]
      unsigned Ctl = (V >> (3 * L)) & 7;
      unsigned OffA = ((Ctl >> 2) & 1) * 4, OffB = (Ctl & 3) * 4;
      for (unsigned J = 0; J < 8; ++J) {
        MA.push_back(L * 16 + OffA + J + K);
        MB.push_back(L * 16 + OffB + K);
      }
    }
    Value *EA = B.CreateZExt(shuf(B, A, A, MA), I16);
    Value *EB = B.CreateZExt(shuf(B, Bv, Bv, MB), I16);
    Value *D = B.CreateBinaryIntrinsic(Intrinsic::abs, B.CreateSub(EA, EB), B.getFalse());
    Sum = B.CreateAdd(Sum, D);
  }
  return Sum;
}

Value *lowerPblendvb(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *Mask = X.arg(2);
  Value *Neg = B.CreateICmpSLT(Mask, Constant::getNullValue(Mask->getType()));
  return B.CreateSelect(Neg, X.arg(1), X.arg(0));
}

Value *intMaskToI1(IRBuilder<> &B, Value *M) {
  // M may be float/double typed (gather/maskload ps/pd): look at the sign bit.
  FixedVectorType *VT = asVec(M->getType());
  Type *IT = B.getIntNTy(VT->getScalarSizeInBits());
  Value *I = B.CreateBitCast(M, vty(IT, VT->getNumElements()));
  return B.CreateICmpSLT(I, Constant::getNullValue(I->getType()));
}

Value *lowerMaskLoad(Ctx &X) {
  IRBuilder<> &B = X.B;
  Type *RT = X.CI.getType();
  Value *Mk = intMaskToI1(B, X.arg(1));
  return B.CreateMaskedLoad(RT, X.arg(0), Align(1), Mk,
                            Constant::getNullValue(RT));
}

Value *lowerMaskStore(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *Mk = intMaskToI1(B, X.arg(1));
  B.CreateMaskedStore(X.arg(2), X.arg(0), Align(1), Mk);
  return nullptr; // void
}

// avx2.gather.{d,q}.{ps,pd,d,q}[.256](src, base, index, mask, scale)
Value *lowerGather(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *Src = X.arg(0), *Base = X.arg(1), *Idx = X.arg(2), *Mask = X.arg(3);
  auto *Sc = dyn_cast<ConstantInt>(X.arg(4));
  if (!Sc)
    report_fatal_error("swarog: gather scale must be a constant");
  unsigned NR = nelts(Src), NI = nelts(Idx);
  unsigned N = std::min(NR, NI);
  auto Trim = [&](Value *V) -> Value * {
    if (nelts(V) == N)
      return V;
    SmallVector<int, 8> M;
    for (unsigned I = 0; I < N; ++I)
      M.push_back(I);
    return shuf(B, V, V, M);
  };
  Value *IdxT = Trim(Idx);
  Value *Idx64 = B.CreateSExt(IdxT, vty(B.getInt64Ty(), N));
  Value *Off = B.CreateMul(
      Idx64, ConstantVector::getSplat(ElementCount::getFixed(N),
                                      B.getInt64(Sc->getZExtValue())));
  Value *Ptrs = B.CreateGEP(B.getInt8Ty(), Base, Off);
  Value *M1 = intMaskToI1(B, Trim(Mask));
  Value *Pass = Trim(Src);
  Value *R = B.CreateMaskedGather(Pass->getType(), Ptrs, Align(1), M1, Pass);
  if (N == NR)
    return R;
  // 128-bit q-index with 32-bit data: upper result lanes are zeroed.
  SmallVector<int, 8> M;
  for (unsigned I = 0; I < NR; ++I)
    M.push_back(I < N ? (int)I : (int)N);
  return shuf(B, R, Constant::getNullValue(R->getType()), M);
}

Value *lowerVperm2i128(Ctx &X) {
  IRBuilder<> &B = X.B;
  auto *Imm = dyn_cast<ConstantInt>(X.arg(2));
  if (!Imm)
    report_fatal_error("swarog: vperm2i128 immediate must be constant");
  Value *A = X.arg(0), *Bv = X.arg(1);
  unsigned Ctl = Imm->getZExtValue();
  // Treat as <4 x i64>: sel 0=a.lo 1=a.hi 2=b.lo 3=b.hi
  SmallVector<int, 4> M;
  for (unsigned H = 0; H < 2; ++H) {
    unsigned C = (Ctl >> (4 * H)) & 0xF;
    unsigned Sel = C & 3;
    M.push_back(Sel * 2);
    M.push_back(Sel * 2 + 1);
  }
  Value *R = shuf(B, A, Bv, M);
  bool ZLo = Ctl & 0x8, ZHi = Ctl & 0x80;
  if (!ZLo && !ZHi)
    return R;
  SmallVector<int, 4> M2;
  for (unsigned H = 0; H < 2; ++H) {
    bool Z = H == 0 ? ZLo : ZHi;
    for (unsigned I = 0; I < 2; ++I)
      M2.push_back(Z ? 4 : (int)(H * 2 + I));
  }
  return shuf(B, R, Constant::getNullValue(R->getType()), M2);
}

// ---- AVX1 / F16C / FMA pieces (lowered only for targets below them) --------
Value *lowerFMax(Ctx &X, bool Max) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  // maxps: a > b ? a : b (second operand wins on NaN / equal)
  Value *C = Max ? B.CreateFCmpOGT(A, Bv) : B.CreateFCmpOLT(A, Bv);
  return B.CreateSelect(C, A, Bv);
}

Value *lowerRound(Ctx &X) {
  IRBuilder<> &B = X.B;
  auto *Imm = dyn_cast<ConstantInt>(X.arg(1));
  if (!Imm)
    report_fatal_error("swarog: round immediate must be constant");
  unsigned V = Imm->getZExtValue();
  Intrinsic::ID ID;
  if (V & 4)
    ID = (V & 8) ? Intrinsic::nearbyint : Intrinsic::rint;
  else
    switch (V & 3) {
    case 0: ID = Intrinsic::roundeven; break;
    case 1: ID = Intrinsic::floor; break;
    case 2: ID = Intrinsic::ceil; break;
    default: ID = Intrinsic::trunc; break;
    }
  return B.CreateUnaryIntrinsic(ID, X.arg(0));
}

Value *lowerCvtPs2Dq256(Ctx &X) {
  IRBuilder<> &B = X.B;
  if (!X.T.has("sse2"))
    report_fatal_error("swarog: llvm.x86.avx.cvt.ps2dq.256 needs SSE2 at least");
  Value *A = X.arg(0);
  SmallVector<int, 4> Lo = {0, 1, 2, 3}, Hi = {4, 5, 6, 7};
  SmallVector<int, 8> Cat = {0, 1, 2, 3, 4, 5, 6, 7};
  Function *F = Intrinsic::getDeclaration(&X.M, Intrinsic::x86_sse2_cvtps2dq);
  Value *R0 = B.CreateCall(F, {shuf(B, A, A, Lo)});
  Value *R1 = B.CreateCall(F, {shuf(B, A, A, Hi)});
  return shuf(B, R0, R1, Cat);
}

Value *lowerCvtPs2Ph(Ctx &X) {
  IRBuilder<> &B = X.B;
  auto *Imm = dyn_cast<ConstantInt>(X.arg(1));
  if (!Imm || !((Imm->getZExtValue() & 4) || (Imm->getZExtValue() & 3) == 0))
    report_fatal_error("swarog: vcvtps2ph only supports round-to-nearest-even "
                       "(imm 0 or MXCSR) when lowered");
  Value *A = X.arg(0);
  unsigned N = nelts(A);
  Value *H = B.CreateFPTrunc(A, vty(Type::getHalfTy(X.C()), N));
  Value *I = B.CreateBitCast(H, vty(B.getInt16Ty(), N));
  if (N == 8)
    return I;
  SmallVector<int, 8> M = {0, 1, 2, 3, 4, 4, 4, 4};
  return shuf(B, I, Constant::getNullValue(I->getType()), M);
}

Value *lowerCvtPh2Ps(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0); // <8 x i16>
  unsigned N = asVec(X.CI.getType())->getNumElements();
  Value *Src = A;
  if (N == 4) {
    SmallVector<int, 4> M = {0, 1, 2, 3};
    Src = shuf(B, A, A, M);
  }
  Value *H = B.CreateBitCast(Src, vty(Type::getHalfTy(X.C()), N));
  return B.CreateFPExt(H, vty(B.getFloatTy(), N));
}

// fma family: a*b+c with sign variants.
Value *lowerFmaPacked(Ctx &X, bool NegMul, bool NegAdd) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1), *C = X.arg(2);
  if (NegMul)
    A = B.CreateFNeg(A);
  if (NegAdd)
    C = B.CreateFNeg(C);
  return B.CreateIntrinsic(Intrinsic::fma, {A->getType()}, {A, Bv, C});
}

// ---------------------------------------------------------------------------
// The semantics table
// ---------------------------------------------------------------------------
struct Entry {
  std::function<Value *(Ctx &)> Fn;
};

StringMap<Entry> &table() {
  static StringMap<Entry> T;
  if (!T.empty())
    return T;
  auto Add = [&](StringRef N, std::function<Value *(Ctx &)> F) {
    T[N] = Entry{std::move(F)};
  };
  // AVX2 integer
  Add("avx2.pmadd.ub.sw", withSplit(Intrinsic::x86_ssse3_pmadd_ub_sw_128, lowerPmaddUbSw));
  Add("ssse3.pmadd.ub.sw.128", lowerPmaddUbSw);
  Add("avx2.pmadd.wd", lowerPmaddWd);
  for (const char *S : {"b", "w", "d"}) {
    Intrinsic::ID PS = std::string(S) == "b"   ? Intrinsic::x86_ssse3_psign_b_128
                       : std::string(S) == "w" ? Intrinsic::x86_ssse3_psign_w_128
                                               : Intrinsic::x86_ssse3_psign_d_128;
    Add((Twine("avx2.psign.") + S).str(), withSplit(PS, lowerPsign));
    Add((Twine("ssse3.psign.") + S + ".128").str(), lowerPsign);
  }
  Add("avx2.pshuf.b", lowerPshufb256);
  Add("ssse3.pshuf.b.128", lowerPshufb128);
  Add("avx2.pavg.b", lowerPavg);
  Add("avx2.pavg.w", lowerPavg);
  Add("avx2.packsswb", [](Ctx &X) { return lowerPack(X, false); });
  Add("avx2.packssdw", [](Ctx &X) { return lowerPack(X, false); });
  Add("avx2.packuswb", [](Ctx &X) { return lowerPack(X, true); });
  Add("avx2.packusdw", [](Ctx &X) { return lowerPack(X, true); });
  Add("avx2.permd", lowerPermVar);
  Add("avx2.permps", lowerPermVar);
  Add("avx2.pmovmskb", lowerMovmsk);
  for (const char *S : {"d", "q", "d.256", "q.256"}) {
    Add((Twine("avx2.psllv.") + S).str(),
        [](Ctx &X) { return lowerPsxxv(X, ShKind::Shl); });
    Add((Twine("avx2.psrlv.") + S).str(),
        [](Ctx &X) { return lowerPsxxv(X, ShKind::LShr); });
  }
  for (const char *S : {"d", "d.256"})
    Add((Twine("avx2.psrav.") + S).str(),
        [](Ctx &X) { return lowerPsxxv(X, ShKind::AShr); });
  for (const char *S : {"w", "d", "q"}) {
    Add((Twine("avx2.psll.") + S).str(),
        [](Ctx &X) { return lowerPsxx(X, ShKind::Shl, true); });
    Add((Twine("avx2.psrl.") + S).str(),
        [](Ctx &X) { return lowerPsxx(X, ShKind::LShr, true); });
    Add((Twine("avx2.pslli.") + S).str(),
        [](Ctx &X) { return lowerPsxx(X, ShKind::Shl, false); });
    Add((Twine("avx2.psrli.") + S).str(),
        [](Ctx &X) { return lowerPsxx(X, ShKind::LShr, false); });
  }
  for (const char *S : {"w", "d"}) {
    Add((Twine("avx2.psra.") + S).str(),
        [](Ctx &X) { return lowerPsxx(X, ShKind::AShr, true); });
    Add((Twine("avx2.psrai.") + S).str(),
        [](Ctx &X) { return lowerPsxx(X, ShKind::AShr, false); });
  }
  for (const char *S : {"w", "d", "sw"}) {
    HK Ka = std::string(S) == "sw" ? HK::AddSat : HK::Add;
    HK Ks = std::string(S) == "sw" ? HK::SubSat : HK::Sub;
    std::string Sf = S;
    Intrinsic::ID IA = Sf == "w"   ? Intrinsic::x86_ssse3_phadd_w_128
                       : Sf == "d" ? Intrinsic::x86_ssse3_phadd_d_128
                                   : Intrinsic::x86_ssse3_phadd_sw_128;
    Intrinsic::ID IS = Sf == "w"   ? Intrinsic::x86_ssse3_phsub_w_128
                       : Sf == "d" ? Intrinsic::x86_ssse3_phsub_d_128
                                   : Intrinsic::x86_ssse3_phsub_sw_128;
    Add((Twine("avx2.phadd.") + S).str(), [Ka, IA](Ctx &X) {
      if (Value *R = trySplit(X, IA))
        return R;
      return lowerHoriz(X, Ka);
    });
    Add((Twine("avx2.phsub.") + S).str(), [Ks, IS](Ctx &X) {
      if (Value *R = trySplit(X, IS))
        return R;
      return lowerHoriz(X, Ks);
    });
    Add((Twine("ssse3.phadd.") + S + ".128").str(),
        [Ka](Ctx &X) { return lowerHoriz(X, Ka); });
    Add((Twine("ssse3.phsub.") + S + ".128").str(),
        [Ks](Ctx &X) { return lowerHoriz(X, Ks); });
  }
  Add("avx2.psad.bw", lowerPsad);
  Add("avx2.pmul.hr.sw", withSplit(Intrinsic::x86_ssse3_pmul_hr_sw_128, lowerPmulhrsw));
  Add("ssse3.pmul.hr.sw.128", lowerPmulhrsw);
  Add("avx2.pblendvb", lowerPblendvb);
  Add("avx2.pmulh.w", [](Ctx &X) { return lowerPmulh(X, false); });
  Add("avx2.pmulhu.w", [](Ctx &X) { return lowerPmulh(X, true); });
  Add("avx2.mpsadbw", lowerMpsadbw);
  for (const char *S : {"d", "q", "d.256", "q.256"}) {
    Add((Twine("avx2.maskload.") + S).str(), lowerMaskLoad);
    Add((Twine("avx2.maskstore.") + S).str(), lowerMaskStore);
  }
  for (const char *I : {"d", "q"})
    for (const char *E : {"ps", "pd", "d", "q"})
      for (const char *W : {"", ".256"})
        Add((Twine("avx2.gather.") + I + "." + E + W).str(), lowerGather);
  Add("avx2.vperm2i128", lowerVperm2i128);
  // AVX1 (only when the target is below AVX)
  for (const char *S : {"ps.256", "pd.256"}) {
    Add((Twine("avx.max.") + S).str(), [](Ctx &X) { return lowerFMax(X, true); });
    Add((Twine("avx.min.") + S).str(), [](Ctx &X) { return lowerFMax(X, false); });
    Add((Twine("avx.round.") + S).str(), lowerRound);
  }
  Add("avx.cvt.ps2dq.256", lowerCvtPs2Dq256);
  // F16C
  Add("vcvtps2ph.128", lowerCvtPs2Ph);
  Add("vcvtps2ph.256", lowerCvtPs2Ph);
  Add("vcvtph2ps.128", lowerCvtPh2Ps);
  Add("vcvtph2ps.256", lowerCvtPh2Ps);
  // FMA (packed). Scalar variants are emitted by clang as llvm.fma already.
  for (const char *S : {"ps", "pd", "ps.256", "pd.256"}) {
    Add((Twine("fma.vfmadd.") + S).str(), [](Ctx &X) { return lowerFmaPacked(X, false, false); });
    Add((Twine("fma.vfmsub.") + S).str(), [](Ctx &X) { return lowerFmaPacked(X, false, true); });
    Add((Twine("fma.vfnmadd.") + S).str(), [](Ctx &X) { return lowerFmaPacked(X, true, false); });
    Add((Twine("fma.vfnmsub.") + S).str(), [](Ctx &X) { return lowerFmaPacked(X, true, true); });
  }
  return T;
}

// ---------------------------------------------------------------------------
// Attribute rewriting
// ---------------------------------------------------------------------------
void rewriteAttributes(Function &F, const TargetInfo &T) {
  StringRef Old = F.getFnAttribute("target-features").getValueAsString();
  SmallVector<StringRef, 32> Parts;
  Old.split(Parts, ',', -1, false);
  std::vector<std::string> Out;
  StringSet<> Seen;
  for (StringRef P : Parts) {
    if (P.empty())
      continue;
    StringRef Name = P.drop_front(1);
    if (P[0] == '+' && isTowerFeature(Name) && !T.has(Name))
      continue; // feature above the target: drop
    if (P[0] == '+' || P[0] == '-') {
      if (Seen.insert(Name).second)
        Out.push_back(P.str());
    }
  }
  for (auto &KV : T.Features)
    if (Seen.insert(KV.getKey()).second)
      Out.push_back(("+" + KV.getKey()).str());
  std::string Joined = join(Out, ",");
  F.addFnAttr("target-features", Joined);
  F.addFnAttr("target-cpu", T.CPU);
}

struct SWARogLowerPass : PassInfoMixin<SWARogLowerPass> {
  PreservedAnalyses run(Module &M, ModuleAnalysisManager &) {
    std::string CPU = OptTargetCPU;
    if (CPU.empty())
      if (const char *E = std::getenv("SWAROG_TARGET_CPU"))
        CPU = E;
    if (CPU.empty())
      CPU = "x86-64";
    TargetInfo T = makeTarget(CPU);
    bool Changed = false;
    auto &Tab = table();

    for (Function &F : M) {
      if (F.isDeclaration())
        continue;
      bool HadFMA = false;
      {
        SmallVector<StringRef, 32> Parts;
        F.getFnAttribute("target-features").getValueAsString().split(Parts, ',');
        for (StringRef P : Parts)
          if (P == "+fma")
            HadFMA = true;
      }
      SmallVector<CallInst *, 16> Calls;
      for (BasicBlock &BB : F)
        for (Instruction &I : BB)
          if (auto *CI = dyn_cast<CallInst>(&I))
            if (Function *Callee = CI->getCalledFunction())
              if (Callee->getName().starts_with("llvm.x86.") ||
                  (HadFMA && !T.has("fma") &&
                   Callee->getIntrinsicID() == Intrinsic::fmuladd))
                Calls.push_back(CI);
      for (CallInst *CI : Calls) {
        Function *Callee = CI->getCalledFunction();
        IRBuilder<> B(CI);
        if (Callee->getIntrinsicID() == Intrinsic::fmuladd) {
          // Native FMA fuses (single rounding); keep that: fmuladd -> fma
          // (libm fmaf/fma on targets without FMA; exact but slow).
          Value *R = B.CreateIntrinsic(Intrinsic::fma, {CI->getType()},
                                       {CI->getArgOperand(0), CI->getArgOperand(1),
                                        CI->getArgOperand(2)});
          CI->replaceAllUsesWith(R);
          CI->eraseFromParent();
          Changed = true;
          continue;
        }
        StringRef Name = Callee->getName().drop_front(strlen("llvm.x86."));
        // Strip type-mangling suffixes are not used for x86 intrinsics.
        std::string Req = requiredFeature(Name);
        auto It = Tab.find(Name);
        bool Missing = !Req.empty() && !T.has(Req);
        if (It == Tab.end()) {
          if (Missing)
            report_fatal_error(Twine("swarog: unsupported intrinsic ") +
                               Callee->getName() + " (needs " + Req +
                               ", target " + CPU + " lacks it; function " +
                               F.getName() + ")");
          continue; // legal on the target
        }
        if (!Missing && !OptLowerAll)
          continue;
        if (OptVerbose)
          errs() << "swarog: lowering " << Callee->getName() << " in "
                 << F.getName() << "\n";
        Ctx X{B, *CI, T, M};
        Value *R = It->second.Fn(X);
        if (R) {
          if (R->getType() != CI->getType())
            report_fatal_error(Twine("swarog: internal type mismatch lowering ") +
                               Callee->getName());
          CI->replaceAllUsesWith(R);
        }
        CI->eraseFromParent();
        Changed = true;
      }
    }
    if (OptStripFeatures) {
      for (Function &F : M) {
        if (F.isDeclaration())
          continue;
        rewriteAttributes(F, T);
        Changed = true;
      }
    }
    // Leftover declarations of lowered intrinsics are harmless; drop unused
    // ones so no stale llvm.x86.* declaration remains.
    SmallVector<Function *, 8> Dead;
    for (Function &F : M)
      if (F.isDeclaration() && F.use_empty() &&
          F.getName().starts_with("llvm.x86.") &&
          table().count(F.getName().drop_front(9)))
        Dead.push_back(&F);
    for (Function *F : Dead)
      F->eraseFromParent();
    return Changed ? PreservedAnalyses::none() : PreservedAnalyses::all();
  }
  static bool isRequired() { return true; }
};

} // namespace

extern "C" LLVM_ATTRIBUTE_WEAK PassPluginLibraryInfo llvmGetPassPluginInfo() {
  return {LLVM_PLUGIN_API_VERSION, "SWARogLower", "0.1",
          [](PassBuilder &PB) {
            PB.registerPipelineParsingCallback(
                [](StringRef Name, ModulePassManager &MPM,
                   ArrayRef<PassBuilder::PipelineElement>) {
                  if (Name == "swarog-lower") {
                    MPM.addPass(SWARogLowerPass());
                    return true;
                  }
                  return false;
                });
            // For clang -fpass-plugin: run before any optimization so that
            // InstCombine etc. see only generic IR.
            PB.registerPipelineStartEPCallback(
                [](ModulePassManager &MPM, OptimizationLevel) {
                  MPM.addPass(SWARogLowerPass());
                });
          }};
}
