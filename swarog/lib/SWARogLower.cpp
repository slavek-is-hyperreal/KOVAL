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
#include "llvm/MC/MCSubtargetInfo.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Passes/PassBuilder.h"
#include "llvm/Passes/PassPlugin.h"
#include "llvm/Support/CommandLine.h"
#include "llvm/Support/ErrorHandling.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Support/Casting.h"
#include "llvm/TargetParser/Triple.h"
#include "llvm/TargetParser/X86TargetParser.h"

#include <cstdlib>
#include <map>
#include <memory>
#include <functional>

using namespace llvm;

static cl::opt<std::string>
    OptTargetCPU("swarog-target-cpu",
                 cl::desc("CPU to lower to (default: $SWAROG_TARGET_CPU or "
                          "x86-64)"),
                 cl::init(""));
static cl::opt<std::string> OptTargetFeatures(
    "swarog-target-features",
    cl::desc("Explicit feature list '+a,+b,-c' applied on top of the CPU "
             "(default CPU 'generic' when only features are given); the "
             "function attributes become exactly this set"),
    cl::init(""));
static cl::list<std::string> OptAllow(
    "swarog-allow", cl::CommaSeparated,
    cl::desc("Opt-in lowerings: rtm-abort, clflush-nop, aes-table "
             "(also $SWAROG_ALLOW)"));
static cl::opt<bool> OptListClasses(
    "swarog-list-classes",
    cl::desc("Print the classification of every llvm.x86.* intrinsic and exit"),
    cl::init(false));
static cl::opt<bool> OptListTable(
    "swarog-list-table",
    cl::desc("Print the key of every lowering-table entry and exit"),
    cl::init(false));
static cl::opt<unsigned> OptDbgCrcPoly(
    "swarog-debug-crc-poly", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: CRC32C polynomial (default 0x82F63B78)"),
    cl::init(0x82F63B78u));
static cl::opt<int> OptDbgBreakAgg(
    "swarog-debug-break-agg", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: invert the result of pcmpstr aggregation N (0..3)"),
    cl::init(-1));
static cl::opt<bool> OptDbgDropNegations(
    "swarog-debug-drop-negations", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: drop negated features (-sse, ...) on rewrite"),
    cl::init(false));
static cl::opt<bool> OptDbgDropModeFeatures(
    "swarog-debug-drop-mode-features", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: drop retpoline/SLS/LVI/soft-float on rewrite"),
    cl::init(false));
static cl::opt<int> OptDbgBmiMut(
    "swarog-debug-bmi-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: 1 bextr length clamp off by one, 2 bzhi index>=width "
             "returns 0, 3 pdep consumes source bits MSB first (loop), 4 pdep/pext "
             "unrolled shift off by one, 5 pext result bit position off by one (loop)"),
    cl::init(0));
static cl::opt<std::string> OptDbgKeepFeature(
    "swarog-debug-keep-feature", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: do not strip this feature"), cl::init(""));
static cl::opt<std::string> OptDbgDropRule(
    "swarog-debug-drop-rule", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: remove this classification rule"),
    cl::init(""));
static cl::opt<bool> OptStripFeatures(
    "swarog-strip-features",
    cl::desc("Rewrite target-cpu/target-features of every function"),
    cl::init(true));
static cl::opt<bool> OptLowerAll(
    "swarog-lower-all",
    cl::desc("Lower every table intrinsic even if the target supports it "
             "(also: $SWAROG_LOWER_ALL=1; use the variable with clang -fpass-plugin)"),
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
  std::vector<std::string> Sorted;
  bool has(StringRef F) const { return Features.count(F); }
  void finish() {
    Sorted.clear();
    for (auto &KV : Features)
      Sorted.push_back(KV.getKey().str());
    llvm::sort(Sorted);
  }
};

extern "C" void LLVMInitializeX86TargetInfo();
extern "C" void LLVMInitializeX86TargetMC();

// Derive the full feature set (implied features included) of a CPU, plus an
// optional explicit "+a,-b" feature string, from LLVM's own X86 subtarget
// tables (MCSubtargetInfo). Returns false if the X86 target is unavailable.
bool targetFromMC(TargetInfo &T, StringRef CPU, StringRef FS, const Triple &TT,
                  StringSet<> *AllKnown) {
  LLVMInitializeX86TargetInfo();
  LLVMInitializeX86TargetMC();
  std::string Err;
  const Target *Tg = TargetRegistry::lookupTarget(TT.str(), Err);
  if (!Tg)
    return false;
  std::unique_ptr<MCSubtargetInfo> STI(
      Tg->createMCSubtargetInfo(TT.str(), CPU, FS));
  if (!STI)
    return false;
  const FeatureBitset &Bits = STI->getFeatureBits();
  for (const SubtargetFeatureKV &KV : STI->getAllProcessorFeatures()) {
    StringRef Name = KV.Key;
    if (AllKnown)
      AllKnown->insert(Name);
    if (!Bits.test(KV.Value))
      continue;
    // Processor-mode bits are derived from the triple by the backend.
    if (Name == "64bit-mode" || Name == "32bit-mode" || Name == "16bit-mode")
      continue;
    T.Features.insert(Name);
  }
  return true;
}

// RDTSCP is not an LLVM subtarget feature. Intel: every SSE4.2 CPU (Nehalem
// and later; Core 2 and Pentium M lack it). AMD: Family 10h and later. K8 is
// treated as lacking it (conservative: an error, never a wrong lowering).
bool hasRdtscp(const TargetInfo &T) {
  if (T.has("rdtscp") || T.has("sse4.2") || T.has("sse4a"))
    return true;
  static const char *Amd[] = {"amdfam10", "barcelona", "btver1", "btver2",
                              "bdver1",   "bdver2",    "bdver3", "bdver4",
                              "znver1",   "znver2",    "znver3", "znver4"};
  for (const char *C : Amd)
    if (T.CPU == C)
      return true;
  return false;
}

TargetInfo makeTarget(StringRef CPUIn, StringRef ExplicitFeaturesIn,
                      const Module &M, StringSet<> *AllKnown = nullptr) {
  TargetInfo T;
  // "+rdtscp" is our synthetic feature (LLVM does not know it): strip it.
  bool ExplicitRdtscp = false;
  std::vector<std::string> Kept;
  {
    SmallVector<StringRef, 16> Parts;
    ExplicitFeaturesIn.split(Parts, ',', -1, false);
    for (StringRef P : Parts) {
      if (P == "+rdtscp" || P == "rdtscp")
        ExplicitRdtscp = true;
      else
        Kept.push_back(P.str());
    }
  }
  std::string ExplicitStr = join(Kept, ",");
  StringRef ExplicitFeatures = ExplicitStr;
  Triple TT(M.getTargetTriple());
  if (TT.getArch() != Triple::x86 && TT.getArch() != Triple::x86_64)
    TT = Triple("x86_64-unknown-linux-gnu");
  std::string CPU = CPUIn.str();
  if (CPU.empty())
    CPU = ExplicitFeatures.empty() ? "x86-64" : "generic";
  if (CPU != "generic" && X86::parseArchX86(CPU) == X86::CK_None)
    report_fatal_error(Twine("swarog: unknown target CPU '") + CPU + "'",
                       /*gen_crash_diag=*/false);
  T.CPU = CPU;
  if (!targetFromMC(T, CPU, ExplicitFeatures, TT, AllKnown)) {
    // Fallback (no X86 target linked into the host): LLVM's CPU parser.
    SmallVector<StringRef, 64> V;
    X86::getFeaturesForCPU(CPU, V, /*NeedPlus=*/false);
    for (StringRef F : V)
      T.Features.insert(F);
    if (T.has("sse3") || T.has("sse"))
      T.Features.insert("sse2");
  }
  if (AllKnown)
    AllKnown->insert("rdtscp");
  if (ExplicitRdtscp || hasRdtscp(T))
    T.Features.insert("rdtscp");
  T.finish();
  return T;
}

// ---------------------------------------------------------------------------
// Classification: one table, first matching prefix wins. The class says what
// the pass may do with an `llvm.x86.<name>` call when the target LACKS the
// feature (when the target has it, the call is kept as a native instruction):
//   Native  - lower if the semantics table has an entry, else error
//   Hard    - never lowered: error (reason in the message)
//   OptIn   - lowered only with -swarog-allow=<Key> (warning per use)
// "Lower" (has a table entry) is derived from the semantics table; it is not
// a column here.
// ---------------------------------------------------------------------------
enum class Cls { Native, Hard, OptIn };

struct Rule {
  const char *Prefix;  // matched against the name after "llvm.x86."
  Cls C;
  const char *Feature; // LLVM feature that makes the intrinsic legal ("" = always)
  const char *Key;     // OptIn key
  const char *Reason;
};

const Rule Rules[] = {
    // ---- hard errors ------------------------------------------------------
    {"rdrand", Cls::Hard, "rdrnd", "", "hardware entropy source; a software PRNG would change the security guarantees"},
    {"rdseed", Cls::Hard, "rdseed", "", "hardware entropy source; a software PRNG would change the security guarantees"},
    {"enclu", Cls::Hard, "sgx", "", "SGX enclave instruction"},
    {"encls", Cls::Hard, "sgx", "", "SGX enclave instruction"},
    {"enclv", Cls::Hard, "sgx", "", "SGX enclave instruction"},
    {"enqcmd", Cls::Hard, "enqcmd", "", "ENQCMD submits work to a device; no software equivalent"},
    {"movdir64b", Cls::Hard, "movdir64b", "", "MOVDIR64B direct store to a device; no software equivalent"},
    {"directstore", Cls::Hard, "movdiri", "", "MOVDIRI direct store to a device; no software equivalent"},
    {"rdpkru", Cls::Hard, "pku", "", "memory protection keys cannot be emulated"},
    {"wrpkru", Cls::Hard, "pku", "", "memory protection keys cannot be emulated"},
    {"rdssp", Cls::Hard, "shstk", "", "CET shadow stack"},
    {"incssp", Cls::Hard, "shstk", "", "CET shadow stack"},
    {"rstorssp", Cls::Hard, "shstk", "", "CET shadow stack"},
    {"saveprevssp", Cls::Hard, "shstk", "", "CET shadow stack"},
    {"setssbsy", Cls::Hard, "shstk", "", "CET shadow stack"},
    {"clrssbsy", Cls::Hard, "shstk", "", "CET shadow stack"},
    {"wrss", Cls::Hard, "shstk", "", "CET shadow stack"},
    {"wruss", Cls::Hard, "shstk", "", "CET shadow stack"},
    {"tile", Cls::Hard, "amx-tile", "", "AMX tile state; no software equivalent"},
    {"ldtilecfg", Cls::Hard, "amx-tile", "", "AMX tile state; no software equivalent"},
    {"sttilecfg", Cls::Hard, "amx-tile", "", "AMX tile state; no software equivalent"},
    {"tdp", Cls::Hard, "amx-tile", "", "AMX tile state; no software equivalent"},
    {"tcmm", Cls::Hard, "amx-tile", "", "AMX tile state; no software equivalent"},
    {"aesenc128kl", Cls::Hard, "kl", "", "Key Locker (wrapped keys); no software equivalent"},
    {"aesdec128kl", Cls::Hard, "kl", "", "Key Locker (wrapped keys); no software equivalent"},
    {"aesenc256kl", Cls::Hard, "kl", "", "Key Locker (wrapped keys); no software equivalent"},
    {"aesdec256kl", Cls::Hard, "kl", "", "Key Locker (wrapped keys); no software equivalent"},
    {"aesencwide", Cls::Hard, "widekl", "", "Key Locker (wrapped keys); no software equivalent"},
    {"aesdecwide", Cls::Hard, "widekl", "", "Key Locker (wrapped keys); no software equivalent"},
    {"encodekey", Cls::Hard, "kl", "", "Key Locker (wrapped keys); no software equivalent"},
    {"loadiwkey", Cls::Hard, "kl", "", "Key Locker (wrapped keys); no software equivalent"},
    {"serialize", Cls::Hard, "serialize", "", "SERIALIZE has no equivalent on the target"},
    {"xsusldtrk", Cls::Hard, "tsxldtrk", "", "TSX load tracking"},
    {"xresldtrk", Cls::Hard, "tsxldtrk", "", "TSX load tracking"},
    {"urdmsr", Cls::Hard, "usermsr", "", "MSR access"},
    {"uwrmsr", Cls::Hard, "usermsr", "", "MSR access"},
    {"xsavec", Cls::Hard, "xsavec", "", "XSAVE state management"},
    {"xsaves", Cls::Hard, "xsaves", "", "XSAVE state management"},
    {"xsaveopt", Cls::Hard, "xsaveopt", "", "XSAVE state management"},
    {"xsave", Cls::Hard, "xsave", "", "XSAVE state management"},
    {"xrstors", Cls::Hard, "xsaves", "", "XSAVE state management"},
    {"xrstor", Cls::Hard, "xsave", "", "XSAVE state management"},
    {"xgetbv", Cls::Hard, "xsave", "", "XSAVE state management"},
    {"xsetbv", Cls::Hard, "xsave", "", "XSAVE state management"},
    {"fxsave", Cls::Hard, "fxsr", "", "FXSAVE state management"},
    {"fxrstor", Cls::Hard, "fxsr", "", "FXSAVE state management"},
    {"rdfsbase", Cls::Hard, "fsgsbase", "", "FS/GS base access"},
    {"rdgsbase", Cls::Hard, "fsgsbase", "", "FS/GS base access"},
    {"wrfsbase", Cls::Hard, "fsgsbase", "", "FS/GS base access"},
    {"wrgsbase", Cls::Hard, "fsgsbase", "", "FS/GS base access"},
    {"rdpid", Cls::Hard, "rdpid", "", "RDPID has no equivalent on the target"},
    {"rdpru", Cls::Hard, "rdpru", "", "RDPRU has no equivalent on the target"},
    {"invpcid", Cls::Hard, "invpcid", "", "privileged instruction"},
    {"ptwrite", Cls::Hard, "ptwrite", "", "Processor Trace write"},
    {"clzero", Cls::Hard, "clzero", "", "CLZERO has no equivalent on the target"},
    {"mwaitx", Cls::Hard, "mwaitx", "", "MWAITX has no equivalent on the target"},
    {"monitorx", Cls::Hard, "mwaitx", "", "MONITORX has no equivalent on the target"},
    {"wbnoinvd", Cls::Hard, "wbnoinvd", "", "privileged cache instruction"},
    {"tpause", Cls::Hard, "waitpkg", "", "WAITPKG has no equivalent on the target"},
    {"umonitor", Cls::Hard, "waitpkg", "", "WAITPKG has no equivalent on the target"},
    {"umwait", Cls::Hard, "waitpkg", "", "WAITPKG has no equivalent on the target"},
    {"clui", Cls::Hard, "uintr", "", "user interrupts"},
    {"stui", Cls::Hard, "uintr", "", "user interrupts"},
    {"testui", Cls::Hard, "uintr", "", "user interrupts"},
    {"senduipi", Cls::Hard, "uintr", "", "user interrupts"},
    {"cmpccxadd", Cls::Hard, "cmpccxadd", "", "CMPccXADD has no lowering"},
    {"aadd", Cls::Hard, "raoint", "", "RAO-INT has no lowering"},
    {"aand", Cls::Hard, "raoint", "", "RAO-INT has no lowering"},
    {"aor", Cls::Hard, "raoint", "", "RAO-INT has no lowering"},
    {"axor", Cls::Hard, "raoint", "", "RAO-INT has no lowering"},
    {"llwpcb", Cls::Hard, "lwp", "", "AMD LWP has no lowering"},
    {"slwpcb", Cls::Hard, "lwp", "", "AMD LWP has no lowering"},
    {"lwpins", Cls::Hard, "lwp", "", "AMD LWP has no lowering"},
    {"lwpval", Cls::Hard, "lwp", "", "AMD LWP has no lowering"},
    // ---- opt-in -----------------------------------------------------------
    {"xbegin", Cls::OptIn, "rtm", "rtm-abort", "xbegin would always report an abort, so the code always takes its fallback path"},
    {"xend", Cls::OptIn, "rtm", "rtm-abort", "xend is dropped (no transaction is ever active)"},
    {"xabort", Cls::OptIn, "rtm", "rtm-abort", "xabort is dropped (no transaction is ever active)"},
    {"xtest", Cls::OptIn, "rtm", "rtm-abort", "xtest would always report 'not in a transaction'"},
    {"clflushopt", Cls::OptIn, "clflushopt", "clflush-nop", "clflushopt would become clflush (or a no-op where clflush is absent): persistence ordering is not preserved"},
    {"clwb", Cls::OptIn, "clwb", "clflush-nop", "clwb would become clflush (or a no-op where clflush is absent): persistence ordering is not preserved"},
    {"aesni.", Cls::OptIn, "aes", "aes-table", "software AES (table based) is not constant time"},
    // LLVM has no RDTSCP feature bit; "rdtscp" is a synthetic feature derived by
    // hasRdtscp() below (CPUID: Nehalem and later, AMD Family 10h and later).
    {"rdtscp", Cls::OptIn, "rdtscp", "rdtscp-lfence", "rdtscp would become 'lfence; rdtsc' and the processor id (IA32_TSC_AUX) would read as 0; the instruction is not atomic with the lfence"},
    // ---- native only on targets that have the feature ----------------------
    {"cldemote", Cls::Native, "cldemote", "", "hint"},
    {"sse2.clflush", Cls::Native, "sse2", "", ""},
    {"pclmulqdq", Cls::Native, "pclmul", "", ""},
    {"sha1", Cls::Native, "sha", "", ""},
    {"sha256", Cls::Native, "sha", "", ""},
    {"vsha512", Cls::Native, "sha512", "", ""},
    {"vsm3", Cls::Native, "sm3", "", ""},
    {"vsm4", Cls::Native, "sm4", "", ""},
    {"vgf2p8", Cls::Native, "gfni", "", ""},
    {"tbm.", Cls::Native, "tbm", "", ""},
    {"bmi.bextr", Cls::Native, "bmi", "", ""},
    {"bmi.", Cls::Native, "bmi2", "", ""},
    {"sse42.", Cls::Native, "sse4.2", "", ""},
    {"sse41.", Cls::Native, "sse4.1", "", ""},
    {"ssse3.", Cls::Native, "ssse3", "", ""},
    {"sse3.", Cls::Native, "sse3", "", ""},
    {"sse2.", Cls::Native, "sse2", "", ""},
    {"sse4a.", Cls::Native, "sse4a", "", ""},
    {"sse.", Cls::Native, "sse", "", ""},
    {"mmx.", Cls::Native, "mmx", "", ""},
    {"3dnowa", Cls::Native, "3dnowa", "", ""},
    {"3dnow", Cls::Native, "3dnow", "", ""},
    {"xop.", Cls::Native, "xop", "", ""},
    {"fma.", Cls::Native, "fma", "", ""},
    {"vcvtps2ph", Cls::Native, "f16c", "", ""},
    {"vcvtph2ps", Cls::Native, "f16c", "", ""},
    {"vcvtne", Cls::Native, "avxneconvert", "", ""},
    {"vbcstne", Cls::Native, "avxneconvert", "", ""},
    {"avx2.vpdpbusd", Cls::Native, "avxvnni", "", ""},
    {"avx2.vpdpwssd", Cls::Native, "avxvnni", "", ""},
    {"avx2.vpdpbs", Cls::Native, "avxvnniint8", "", ""},
    {"avx2.vpdpbuu", Cls::Native, "avxvnniint8", "", ""},
    {"avx2.vpdpwsu", Cls::Native, "avxvnniint16", "", ""},
    {"avx2.vpdpwus", Cls::Native, "avxvnniint16", "", ""},
    {"avx2.vpdpwuu", Cls::Native, "avxvnniint16", "", ""},
    {"avx2.", Cls::Native, "avx2", "", ""},
    {"avx.", Cls::Native, "avx", "", ""},
    {"avx512bf16", Cls::Native, "avx512bf16", "", ""},
    {"avx512fp16", Cls::Native, "avx512fp16", "", ""},
    {"avx512", Cls::Native, "avx512f", "", ""},
    // ---- always available (base ISA / generic IR helpers) -------------------
    {"atomic.", Cls::Native, "", "", ""},
    {"addcarry", Cls::Native, "", "", ""},
    {"subborrow", Cls::Native, "", "", ""},
    {"flags.", Cls::Native, "", "", ""},
    {"cast.", Cls::Native, "", "", ""},
    {"seh.", Cls::Native, "", "", ""},
    {"int", Cls::Native, "", "", ""},
    {"rdtsc", Cls::Native, "", "", ""}, // rdtscp is classified above
    {"rdpmc", Cls::Native, "", "", ""},
    {"wbinvd", Cls::Native, "", "", ""},
};

// Test hook: -swarog-debug-drop-rule=<prefix> removes a rule (mutation tests).
const Rule *classify(StringRef Name, StringRef Dropped) {
  for (const Rule &R : Rules) {
    if (!Dropped.empty() && Dropped == R.Prefix)
      continue;
    if (Name.starts_with(R.Prefix))
      return &R;
  }
  return nullptr;
}

// ---------------------------------------------------------------------------
// Lowering helpers
// ---------------------------------------------------------------------------
struct Ctx {
  IRBuilder<> &B;
  CallInst &CI;
  const TargetInfo &T;
  Module &M;
  std::string Err; // set by a lowering that cannot handle this call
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

// ---- AVX1 / F16C / FMA pieces (lowered only for targets below them) --------
Value *lowerFMax(Ctx &X, bool Max) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  // maxps: a > b ? a : b (second operand wins on NaN / equal)
  Value *C = Max ? B.CreateFCmpOGT(A, Bv) : B.CreateFCmpOLT(A, Bv);
  return B.CreateSelect(C, A, Bv);
}

// "Current direction" rounding (imm bit 2): the result must follow the run-time
// MXCSR.RC, which libm's rint/nearbyint do not do on i386 (x87 control word).
// With SSE2 the classic magic-number trick uses the SSE add/sub, which round
// per MXCSR: for |x| < 2^23 (2^52) the sum with copysign(2^23, x) lands on the
// integer grid. The sign of zero is restored; NaN is quieted (x + x), Inf and
// integral values pass through. Like rint, it may raise "inexact".
Value *roundCurrentDirection(Ctx &X, Value *V) {
  IRBuilder<> &B = X.B;
  Type *Ty = V->getType();
  if (!X.T.has("sse2"))
    return B.CreateUnaryIntrinsic(Intrinsic::rint, V); // no MXCSR to honour
  bool F32 = Ty->getScalarType()->isFloatTy();
  Constant *Mg = ConstantFP::get(Ty, F32 ? 8388608.0 : 4503599627370496.0);
  Value *Small = B.CreateFCmpOLT(B.CreateUnaryIntrinsic(Intrinsic::fabs, V), Mg);
  Value *Sg = B.CreateBinaryIntrinsic(Intrinsic::copysign, Mg, V);
  Value *R = B.CreateFSub(B.CreateFAdd(V, Sg), Sg);
  R = B.CreateBinaryIntrinsic(Intrinsic::copysign, R, V);
  Value *Other = B.CreateSelect(B.CreateFCmpUNO(V, V), B.CreateFAdd(V, V), V);
  return B.CreateSelect(Small, R, Other);
}

Value *roundByImm(Ctx &X, unsigned V, Value *Val) {
  IRBuilder<> &B = X.B;
  Intrinsic::ID ID;
  if (V & 4)
    return roundCurrentDirection(X, Val);
  switch (V & 3) {
  case 0: ID = Intrinsic::roundeven; break;
  case 1: ID = Intrinsic::floor; break;
  case 2: ID = Intrinsic::ceil; break;
  default: ID = Intrinsic::trunc; break;
  }
  return B.CreateUnaryIntrinsic(ID, Val);
}

Value *lowerRound(Ctx &X) {
  auto *Imm = dyn_cast<ConstantInt>(X.arg(1));
  if (!Imm) {
    X.Err = "round: the immediate operand must be a compile-time constant";
    return nullptr;
  }
  return roundByImm(X, Imm->getZExtValue(), X.arg(0));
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

// ---------------------------------------------------------------------------
// SSE4.1 / SSE4.2 lowerings (stage 2)
// ---------------------------------------------------------------------------
bool constImm(Ctx &X, unsigned Idx, const char *What, uint64_t &V) {
  if (auto *C = dyn_cast<ConstantInt>(X.arg(Idx))) {
    V = C->getZExtValue();
    return true;
  }
  X.Err = std::string(What) + ": the immediate operand must be a compile-time constant";
  return false;
}

// blendvps/blendvpd: the sign bit of each mask element picks b, else a.
Value *lowerBlendvFp(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1), *M = X.arg(2);
  FixedVectorType *VT = asVec(M->getType());
  Value *I = B.CreateBitCast(
      M, vty(B.getIntNTy(VT->getScalarSizeInBits()), VT->getNumElements()));
  Value *Neg = B.CreateICmpSLT(I, Constant::getNullValue(I->getType()));
  return B.CreateSelect(Neg, Bv, A);
}

// dpps: products selected by imm[7:4] (others are +0.0), summed as
// ((p0 + p1) + (p2 + p3)) (Intel SDM order), written to the elements selected
// by imm[3:0], the others become +0.0.
Value *lowerDpps(Ctx &X) {
  IRBuilder<> &B = X.B;
  uint64_t Imm;
  if (!constImm(X, 2, "dpps", Imm))
    return nullptr;
  Value *A = X.arg(0), *Bv = X.arg(1);
  Value *P = B.CreateFMul(A, Bv);
  Value *Pm[4];
  for (unsigned I = 0; I < 4; ++I) {
    Value *E = B.CreateExtractElement(P, B.getInt32(I));
    Pm[I] = (Imm >> (4 + I)) & 1 ? E : ConstantFP::get(B.getFloatTy(), 0.0);
  }
  Value *S = B.CreateFAdd(B.CreateFAdd(Pm[0], Pm[1]), B.CreateFAdd(Pm[2], Pm[3]));
  Value *R = Constant::getNullValue(A->getType());
  for (unsigned I = 0; I < 4; ++I)
    if ((Imm >> I) & 1)
      R = B.CreateInsertElement(R, S, B.getInt32(I));
  return R;
}

Value *lowerDppd(Ctx &X) {
  IRBuilder<> &B = X.B;
  uint64_t Imm;
  if (!constImm(X, 2, "dppd", Imm))
    return nullptr;
  Value *A = X.arg(0), *Bv = X.arg(1);
  Value *P = B.CreateFMul(A, Bv);
  Value *Pm[2];
  for (unsigned I = 0; I < 2; ++I) {
    Value *E = B.CreateExtractElement(P, B.getInt32(I));
    Pm[I] = (Imm >> (4 + I)) & 1 ? E : ConstantFP::get(B.getDoubleTy(), 0.0);
  }
  Value *S = B.CreateFAdd(Pm[0], Pm[1]);
  Value *R = Constant::getNullValue(A->getType());
  for (unsigned I = 0; I < 2; ++I)
    if ((Imm >> I) & 1)
      R = B.CreateInsertElement(R, S, B.getInt32(I));
  return R;
}

// insertps: dst = a; dst[imm[5:4]] = b[imm[7:6]]; elements in imm[3:0] zeroed.
Value *lowerInsertps(Ctx &X) {
  IRBuilder<> &B = X.B;
  uint64_t Imm;
  if (!constImm(X, 2, "insertps", Imm))
    return nullptr;
  Value *A = X.arg(0), *Bv = X.arg(1);
  Value *E = B.CreateExtractElement(Bv, B.getInt32((Imm >> 6) & 3));
  Value *R = B.CreateInsertElement(A, E, B.getInt32((Imm >> 4) & 3));
  for (unsigned I = 0; I < 4; ++I)
    if ((Imm >> I) & 1)
      R = B.CreateInsertElement(R, ConstantFP::get(B.getFloatTy(), 0.0), B.getInt32(I));
  return R;
}

// phminposuw: r[0] = min (unsigned), r[1] = index of the first minimum, rest 0.
Value *lowerPhminposuw(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0);
  Value *M = B.CreateIntMinReduce(A, /*IsSigned=*/false);
  Value *Eq = B.CreateICmpEQ(A, B.CreateVectorSplat(8, M));
  Value *Bits = B.CreateZExt(B.CreateBitCast(Eq, B.getInt8Ty()), B.getInt32Ty());
  Value *Idx = B.CreateIntrinsic(Intrinsic::cttz, {B.getInt32Ty()}, {Bits, B.getTrue()});
  Value *R = Constant::getNullValue(A->getType());
  R = B.CreateInsertElement(R, M, B.getInt32(0));
  return B.CreateInsertElement(R, B.CreateTrunc(Idx, B.getInt16Ty()), B.getInt32(1));
}

// ptest: z = ((a & b) == 0), c = ((~a & b) == 0), nzc = !z && !c.
Value *lowerPtest(Ctx &X, int Kind) {
  IRBuilder<> &B = X.B;
  Type *I128 = B.getIntNTy(128);
  Value *A = B.CreateBitCast(X.arg(0), I128), *Bv = B.CreateBitCast(X.arg(1), I128);
  Value *Z = B.CreateICmpEQ(B.CreateAnd(A, Bv), ConstantInt::get(I128, 0));
  Value *C = B.CreateICmpEQ(B.CreateAnd(B.CreateNot(A), Bv), ConstantInt::get(I128, 0));
  Value *R = Kind == 0 ? Z : Kind == 1 ? C : B.CreateAnd(B.CreateNot(Z), B.CreateNot(C));
  return B.CreateZExt(R, B.getInt32Ty());
}

// round.ss/sd(a, b, imm): lowest element = round(b[0]), the rest from a.
Value *lowerRoundScalar(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  auto *Imm = dyn_cast<ConstantInt>(X.arg(2));
  if (!Imm) {
    X.Err = "round: the immediate operand must be a compile-time constant";
    return nullptr;
  }
  Value *E = B.CreateExtractElement(Bv, B.getInt32(0));
  return B.CreateInsertElement(A, roundByImm(X, Imm->getZExtValue(), E), B.getInt32(0));
}

// ---- CRC32C (Castagnoli, reflected polynomial 0x82F63B78) ------------------
// The instruction does not invert; it is the raw table step, byte by byte
// from the least significant byte of the operand.
Value *crcTable(Ctx &X) {
  Module &M = X.M;
  if (GlobalVariable *G = M.getGlobalVariable("swarog.crc32c.table", true))
    return G;
  std::vector<uint32_t> Tab(256);
  for (uint32_t I = 0; I < 256; ++I) {
    uint32_t C = I;
    for (int K = 0; K < 8; ++K)
      C = (C & 1) ? (C >> 1) ^ OptDbgCrcPoly : C >> 1;
    Tab[I] = C;
  }
  Constant *Init = ConstantDataArray::get(M.getContext(), ArrayRef<uint32_t>(Tab));
  auto *G = new GlobalVariable(M, Init->getType(), /*isConstant=*/true,
                               GlobalValue::PrivateLinkage, Init,
                               "swarog.crc32c.table");
  G->setUnnamedAddr(GlobalValue::UnnamedAddr::Global);
  G->setAlignment(Align(4));
  return G;
}

Value *lowerCrc32(Ctx &X, unsigned Bytes, bool Wide) {
  IRBuilder<> &B = X.B;
  Type *I32 = B.getInt32Ty();
  Value *Tab = crcTable(X);
  Value *Crc = X.arg(0);
  if (Wide)
    Crc = B.CreateTrunc(Crc, I32);
  Value *Data = X.arg(1);
  for (unsigned I = 0; I < Bytes; ++I) {
    Value *Byte = I ? B.CreateLShr(Data, ConstantInt::get(Data->getType(), 8 * I)) : Data;
    Byte = B.CreateZExtOrTrunc(B.CreateTrunc(Byte, B.getInt8Ty()), I32);
    Value *Idx = B.CreateAnd(B.CreateXor(Crc, Byte), ConstantInt::get(I32, 255));
    Value *Ptr = B.CreateInBoundsGEP(ArrayType::get(I32, 256), Tab, {B.getInt32(0), Idx});
    Value *Ent = B.CreateAlignedLoad(I32, Ptr, Align(4));
    Crc = B.CreateXor(Ent, B.CreateLShr(Crc, ConstantInt::get(I32, 8)));
  }
  return Wide ? B.CreateZExt(Crc, B.getInt64Ty()) : Crc;
}

// ---- pcmpistr[im] / pcmpestr[im] -------------------------------------------
// The whole string-compare family is implemented, driven by the immediate
// (all 128 combinations of element format, aggregation, polarity and output
// selection). The core is an internal helper function per (imm[5:0], implicit
// or explicit lengths); it returns IntRes2 in bits [15:0], (la < n) in bit 16
// and (lb < n) in bit 17. Per Intel SDM vol. 2 "PCMPISTRI/PCMPESTRI".
Function *pcmpstrHelper(Ctx &X, unsigned Imm6, bool Explicit) {
  Module &M = X.M;
  std::string Name = std::string("swarog.pcmpstr.") + (Explicit ? "e." : "i.") +
                     utostr(Imm6);
  if (Function *F = M.getFunction(Name))
    return F;
  LLVMContext &C = M.getContext();
  Type *I32 = Type::getInt32Ty(C);
  Type *V16 = FixedVectorType::get(Type::getInt8Ty(C), 16);
  FunctionType *FT = FunctionType::get(I32, {V16, I32, V16, I32}, false);
  Function *F = Function::Create(FT, GlobalValue::InternalLinkage, Name, &M);
  F->addFnAttr(Attribute::NoUnwind);
  F->addFnAttr(Attribute::WillReturn);
  F->addFnAttr(Attribute::NoRecurse);
  F->setDoesNotAccessMemory();
  BasicBlock *BB = BasicBlock::Create(C, "entry", F);
  IRBuilder<> B(BB);

  bool Words = Imm6 & 1, Signed = Imm6 & 2;
  unsigned Agg = (Imm6 >> 2) & 3, Pol = (Imm6 >> 4) & 3;
  unsigned N = Words ? 8 : 16;
  IntegerType *ET = B.getIntNTy(Words ? 16 : 8);
  FixedVectorType *VT = vty(ET, N);
  FixedVectorType *MT = vty(B.getInt1Ty(), N);
  auto It = F->arg_begin();
  Value *A = B.CreateBitCast(&*It++, VT);
  Value *La = &*It++;
  Value *Bv = B.CreateBitCast(&*It++, VT);
  Value *Lb = &*It++;

  auto Len = [&](Value *Vec, Value *Raw) -> Value * {
    if (Explicit) {
      Value *R = B.CreateSExt(Raw, B.getInt64Ty());
      Value *Abs = B.CreateSelect(B.CreateICmpSLT(R, B.getInt64(0)), B.CreateNeg(R), R);
      Value *Cl = B.CreateBinaryIntrinsic(Intrinsic::umin, Abs, B.getInt64(N));
      return B.CreateTrunc(Cl, I32);
    }
    Value *Z = B.CreateICmpEQ(Vec, Constant::getNullValue(VT));
    Value *Bits = B.CreateZExt(B.CreateBitCast(Z, B.getIntNTy(N)), I32);
    Bits = B.CreateOr(Bits, ConstantInt::get(I32, 1u << N));
    return B.CreateIntrinsic(Intrinsic::cttz, {I32}, {Bits, B.getFalse()});
  };
  Value *LA = Len(A, La), *LB = Len(Bv, Lb);
  SmallVector<Constant *, 16> Iota;
  for (unsigned I = 0; I < N; ++I)
    Iota.push_back(ConstantInt::get(ET, I));
  Constant *IotaV = ConstantVector::get(Iota);
  Value *Av = B.CreateICmpULT(IotaV, B.CreateVectorSplat(N, B.CreateTrunc(LA, ET)));
  Value *Bval = B.CreateICmpULT(IotaV, B.CreateVectorSplat(N, B.CreateTrunc(LB, ET)));
  Value *AllTrue = Constant::getAllOnesValue(MT);
  Value *R = Constant::getNullValue(MT);

  switch (Agg) {
  case 0: // equal any
    for (unsigned I = 0; I < N; ++I) {
      Value *Ai = B.CreateExtractElement(A, B.getInt32(I));
      Value *Eq = B.CreateICmpEQ(Bv, B.CreateVectorSplat(N, Ai));
      Eq = B.CreateAnd(Eq, Bval);
      Value *AiValid = B.CreateICmpULT(B.getInt32(I), LA);
      R = B.CreateOr(R, B.CreateSelect(AiValid, Eq, Constant::getNullValue(MT)));
    }
    break;
  case 1: // ranges: pairs (lo, hi) in a
    for (unsigned P = 0; P < N / 2; ++P) {
      Value *Lo = B.CreateVectorSplat(N, B.CreateExtractElement(A, B.getInt32(2 * P)));
      Value *Hi = B.CreateVectorSplat(N, B.CreateExtractElement(A, B.getInt32(2 * P + 1)));
      Value *Ge = Signed ? B.CreateICmpSGE(Bv, Lo) : B.CreateICmpUGE(Bv, Lo);
      Value *Le = Signed ? B.CreateICmpSLE(Bv, Hi) : B.CreateICmpULE(Bv, Hi);
      Value *T = B.CreateAnd(B.CreateAnd(Ge, Le), Bval);
      Value *PValid = B.CreateICmpULT(B.getInt32(2 * P + 1), LA); // lo and hi valid
      R = B.CreateOr(R, B.CreateSelect(PValid, T, Constant::getNullValue(MT)));
    }
    break;
  case 2: { // equal each: both invalid -> true, one invalid -> false
    Value *Eq = B.CreateAnd(B.CreateAnd(B.CreateICmpEQ(A, Bv), Av), Bval);
    Value *BothBad = B.CreateAnd(B.CreateNot(Av), B.CreateNot(Bval));
    R = B.CreateOr(Eq, BothBad);
    break;
  }
  case 3: { // equal ordered: a is a needle searched in b
    R = AllTrue;
    Value *ZeroV = Constant::getNullValue(VT);
    Value *ZeroM = Constant::getNullValue(MT);
    for (unsigned K = 0; K < N; ++K) {
      SmallVector<int, 16> Sh;
      SmallVector<Constant *, 16> OutOfRange;
      for (unsigned J = 0; J < N; ++J) {
        Sh.push_back(J + K < N ? (int)(J + K) : (int)N);
        OutOfRange.push_back(ConstantInt::getBool(C, J + K >= N));
      }
      Value *Bs = shuf(B, Bv, ZeroV, Sh);
      Value *Bvs = shuf(B, Bval, ZeroM, Sh);
      Value *Ak = B.CreateExtractElement(A, B.getInt32(K));
      Value *T = B.CreateAnd(B.CreateICmpEQ(Bs, B.CreateVectorSplat(N, Ak)), Bvs);
      T = B.CreateOr(T, ConstantVector::get(OutOfRange));
      Value *AkValid = B.CreateICmpULT(B.getInt32(K), LA);
      R = B.CreateAnd(R, B.CreateSelect(AkValid, T, AllTrue));
    }
    break;
  }
  }
  if ((int)Agg == OptDbgBreakAgg) // mutation hook: wrong result for one aggregation
    R = B.CreateXor(R, AllTrue);
  if (Pol == 1)
    R = B.CreateXor(R, AllTrue);
  else if (Pol == 3)
    R = B.CreateXor(R, Bval);
  Value *Mask = B.CreateZExt(B.CreateBitCast(R, B.getIntNTy(N)), I32);
  Value *FA = B.CreateShl(B.CreateZExt(B.CreateICmpNE(LA, B.getInt32(N)), I32), 16);
  Value *FB = B.CreateShl(B.CreateZExt(B.CreateICmpNE(LB, B.getInt32(N)), I32), 17);
  B.CreateRet(B.CreateOr(B.CreateOr(Mask, FA), FB));
  return F;
}

// Out: 'i' index (ECX), 'm' mask (XMM0), or a flag: 'a' 'c' 'o' 's' 'z'.
Value *lowerPcmpstr(Ctx &X, bool Explicit, char Out) {
  IRBuilder<> &B = X.B;
  uint64_t Imm;
  const char *What = Explicit ? "pcmpestr" : "pcmpistr";
  if (!constImm(X, Explicit ? 4 : 2, What, Imm))
    return nullptr;
  if (Imm & 0x80) {
    X.Err = std::string(What) + ": imm8 bit 7 is reserved (mode 0x" + utohexstr(Imm) +
            " is not implemented)";
    return nullptr;
  }
  bool Words = Imm & 1;
  unsigned N = Words ? 8 : 16;
  Function *H = pcmpstrHelper(X, Imm & 0x3F, Explicit);
  Value *Z = B.getInt32(0);
  Value *Packed = Explicit ? B.CreateCall(H, {X.arg(0), X.arg(1), X.arg(2), X.arg(3)})
                           : B.CreateCall(H, {X.arg(0), Z, X.arg(1), Z});
  Type *I32 = B.getInt32Ty();
  Value *Res2 = B.CreateAnd(Packed, B.getInt32((1u << N) - 1));
  Value *Nz = B.CreateICmpNE(Res2, Z);
  switch (Out) {
  case 'i': {
    if (!(Imm & 0x40)) {
      Value *S = B.CreateOr(Res2, B.getInt32(1u << N));
      return B.CreateIntrinsic(Intrinsic::cttz, {I32}, {S, B.getFalse()});
    }
    Value *Lz = B.CreateIntrinsic(Intrinsic::ctlz, {I32}, {Res2, B.getTrue()});
    return B.CreateSelect(Nz, B.CreateSub(B.getInt32(31), Lz), B.getInt32(N));
  }
  case 'm': {
    if (!(Imm & 0x40))
      return B.CreateBitCast(B.CreateZExt(Res2, B.getIntNTy(128)), vty(B.getInt8Ty(), 16));
    Value *Bits = B.CreateBitCast(B.CreateTrunc(Res2, B.getIntNTy(N)), vty(B.getInt1Ty(), N));
    Value *Ext = B.CreateSExt(Bits, vty(Words ? B.getInt16Ty() : B.getInt8Ty(), N));
    return B.CreateBitCast(Ext, vty(B.getInt8Ty(), 16));
  }
  case 'c': return B.CreateZExt(Nz, I32);
  case 'o': return B.CreateAnd(Res2, B.getInt32(1));
  case 's': return B.CreateAnd(B.CreateLShr(Packed, B.getInt32(16)), B.getInt32(1));
  case 'z': return B.CreateAnd(B.CreateLShr(Packed, B.getInt32(17)), B.getInt32(1));
  case 'a': {
    Value *LbFull = B.CreateICmpEQ(B.CreateAnd(B.CreateLShr(Packed, B.getInt32(17)), B.getInt32(1)), Z);
    return B.CreateZExt(B.CreateAnd(B.CreateNot(Nz), LbFull), I32);
  }
  }
  llvm_unreachable("bad pcmpstr output kind");
}

// rdtscp (opt-in "rdtscp-lfence"): lfence; rdtsc, processor id (aux) = 0.
Value *lowerRdtscp(Ctx &X) {
  IRBuilder<> &B = X.B;
  if (!X.T.has("sse2")) {
    X.Err = "rdtscp-lfence needs LFENCE (SSE2)";
    return nullptr;
  }
  B.CreateCall(Intrinsic::getDeclaration(&X.M, Intrinsic::x86_sse2_lfence));
  Value *Tsc = B.CreateCall(Intrinsic::getDeclaration(&X.M, Intrinsic::x86_rdtsc));
  Value *S = PoisonValue::get(X.CI.getType());
  S = B.CreateInsertValue(S, Tsc, 0);
  return B.CreateInsertValue(S, B.getInt32(0), 1);
}


// ---- BMI1/BMI2/TBM (stage 3) -------------------------------------------------
// bextr (SDM): START = ctl[7:0], LEN = ctl[15:8]; the field is taken from the
// source as if it were infinitely wide: START >= width gives 0, LEN >= width
// gives an all-ones mask, LEN = 0 gives 0. (Same field rule for TBM BEXTR with
// an immediate control word.)
Value *bextrCore(IRBuilder<> &B, Value *Src, Value *Ctl) {
  Type *Ty = Src->getType();
  unsigned W = Ty->getIntegerBitWidth();
  Value *C255 = ConstantInt::get(Ty, 255);
  Value *Start = B.CreateAnd(Ctl, C255);
  Value *Len = B.CreateAnd(B.CreateLShr(Ctl, ConstantInt::get(Ty, 8)), C255);
  Value *WM1 = ConstantInt::get(Ty, W - 1);
  Value *Sh = B.CreateLShr(Src, B.CreateAnd(Start, WM1));
  Sh = B.CreateSelect(B.CreateICmpULT(Start, ConstantInt::get(Ty, W)), Sh,
                      Constant::getNullValue(Ty));
  Value *Low = B.CreateSub(B.CreateShl(ConstantInt::get(Ty, 1), B.CreateAnd(Len, WM1)),
                           ConstantInt::get(Ty, 1));
  unsigned Lim = OptDbgBmiMut == 1 ? W - 1 : W;
  Value *Mask = B.CreateSelect(B.CreateICmpULT(Len, ConstantInt::get(Ty, Lim)), Low,
                               Constant::getAllOnesValue(Ty));
  return B.CreateAnd(Sh, Mask);
}
Value *lowerBextr(Ctx &X) { return bextrCore(X.B, X.arg(0), X.arg(1)); }
Value *lowerBextri(Ctx &X) {
  if (!isa<ConstantInt>(X.arg(1))) {
    X.Err = "bextri: the control word must be a compile-time constant";
    return nullptr;
  }
  return bextrCore(X.B, X.arg(0), X.arg(1));
}

// bzhi (SDM): INDEX = ctl[7:0]; INDEX >= width leaves the source unchanged (CF = 1).
Value *lowerBzhi(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *Src = X.arg(0);
  Type *Ty = Src->getType();
  unsigned W = Ty->getIntegerBitWidth();
  Value *Idx = B.CreateAnd(X.arg(1), ConstantInt::get(Ty, 255));
  Value *Low = B.CreateSub(
      B.CreateShl(ConstantInt::get(Ty, 1), B.CreateAnd(Idx, ConstantInt::get(Ty, W - 1))),
      ConstantInt::get(Ty, 1));
  Value *Cut = B.CreateAnd(Src, Low);
  Value *Big = OptDbgBmiMut == 2 ? (Value *)Constant::getNullValue(Ty) : Src;
  return B.CreateSelect(B.CreateICmpULT(Idx, ConstantInt::get(Ty, W)), Cut, Big);
}

// pdep / pext. LLVM 18 has no generic llvm.pdep/llvm.pext, so there is an
// internal helper function per width: a loop over the set bits of the mask
// (popcount(mask) iterations, mask &= mask - 1). If the mask is a constant
// after inlining, swarogConstMasks() replaces the call by straight-line code:
// one shift+and per run of consecutive mask bits.
Function *bitHelper(Module &M, bool Pdep, unsigned W) {
  std::string Name = std::string(Pdep ? "swarog.pdep.i" : "swarog.pext.i") + std::to_string(W);
  if (Function *F = M.getFunction(Name))
    return F;
  LLVMContext &C = M.getContext();
  Type *Ty = Type::getIntNTy(C, W);
  Function *F = Function::Create(FunctionType::get(Ty, {Ty, Ty}, false),
                                 GlobalValue::LinkOnceODRLinkage, Name, &M);
  // Not internal: IPSCCP/DeadArgElim rewrite the arguments of internal functions
  // (a constant mask would be folded into the helper and its signature changed),
  // which would hide the call from swarogConstMasks(). linkonce_odr + hidden is
  // merged across translation units and never preempted.
  F->setVisibility(GlobalValue::HiddenVisibility);
  F->setComdat(M.getOrInsertComdat(Name));
  F->addFnAttr(Attribute::NoUnwind);
  F->addFnAttr(Attribute::NoInline);
  F->addFnAttr(Attribute::NoRecurse);
  F->setDoesNotAccessMemory();
  Value *Src = F->getArg(0), *Mask = F->getArg(1);
  BasicBlock *Entry = BasicBlock::Create(C, "entry", F);
  BasicBlock *Head = BasicBlock::Create(C, "head", F);
  BasicBlock *Body = BasicBlock::Create(C, "body", F);
  BasicBlock *Exit = BasicBlock::Create(C, "exit", F);
  IRBuilder<> B(Entry);
  B.CreateBr(Head);
  B.SetInsertPoint(Head);
  PHINode *Res = B.CreatePHI(Ty, 2, "res");
  PHINode *M2 = B.CreatePHI(Ty, 2, "m");
  PHINode *S = B.CreatePHI(Ty, 2, "s"); // pdep: remaining source; pext: unused
  PHINode *K = B.CreatePHI(Ty, 2, "k"); // pext: output bit position
  B.CreateCondBr(B.CreateICmpEQ(M2, ConstantInt::get(Ty, 0)), Exit, Body);
  B.SetInsertPoint(Body);
  Value *Zero = ConstantInt::get(Ty, 0), *One = ConstantInt::get(Ty, 1);
  Value *Low = B.CreateAnd(M2, B.CreateSub(Zero, M2)); // lowest set bit of the mask
  Value *NRes, *NS = S, *NK = K;
  if (Pdep) {
    Value *Bit = OptDbgBmiMut == 3 ? B.CreateLShr(S, ConstantInt::get(Ty, W - 1))
                                   : B.CreateAnd(S, One);
    Value *Sel = B.CreateSub(Zero, B.CreateAnd(Bit, One)); // all ones if the bit is set
    NRes = B.CreateOr(Res, B.CreateAnd(Low, Sel));
    NS = OptDbgBmiMut == 3 ? B.CreateShl(S, One) : B.CreateLShr(S, One);
  } else {
    Value *Hit = B.CreateZExt(B.CreateICmpNE(B.CreateAnd(Src, Low), Zero), Ty);
    Value *Pos = OptDbgBmiMut == 5 ? B.CreateAdd(K, One) : K;
    NRes = B.CreateOr(Res, B.CreateShl(Hit, Pos));
    NK = B.CreateAdd(K, One);
  }
  Value *NM = B.CreateAnd(M2, B.CreateSub(M2, One));
  B.CreateBr(Head);
  Res->addIncoming(Zero, Entry);
  Res->addIncoming(NRes, Body);
  M2->addIncoming(Mask, Entry);
  M2->addIncoming(NM, Body);
  S->addIncoming(Src, Entry);
  S->addIncoming(NS, Body);
  K->addIncoming(Zero, Entry);
  K->addIncoming(NK, Body);
  B.SetInsertPoint(Exit);
  B.CreateRet(Res);
  return F;
}

Value *lowerPdepPext(Ctx &X, bool Pdep) {
  unsigned W = X.CI.getType()->getIntegerBitWidth();
  Function *H = bitHelper(X.M, Pdep, W);
  return X.B.CreateCall(H, {X.arg(0), X.arg(1)});
}

// Straight-line pdep/pext for a constant mask.
Value *constMaskBits(IRBuilder<> &B, bool Pdep, Value *Src, const APInt &Mask) {
  Type *Ty = Src->getType();
  unsigned W = Mask.getBitWidth();
  Value *Res = Constant::getNullValue(Ty);
  unsigned Taken = 0; // source bits (pdep) / result bits (pext) used so far
  for (unsigned P = 0; P < W;) {
    if (!Mask[P]) { ++P; continue; }
    unsigned N = 0;
    while (P + N < W && Mask[P + N]) ++N;
    // run of N mask bits at position P; it pairs with compact bits [Taken, Taken+N)
    unsigned From = Pdep ? Taken : P, To = Pdep ? P : Taken;
    if (OptDbgBmiMut == 4)
      ++To;
    APInt Run = APInt::getLowBitsSet(W, N).shl(To < W ? To : W - 1);
    Value *V;
    if (To >= From)
      V = B.CreateShl(Src, ConstantInt::get(Ty, To - From));
    else
      V = B.CreateLShr(Src, ConstantInt::get(Ty, From - To));
    Res = B.CreateOr(Res, B.CreateAnd(V, ConstantInt::get(Ty, Run)));
    Taken += N;
    P += N;
  }
  return Res;
}

// Replace calls of the swarog.pdep/pext helpers whose mask is a constant.
bool swarogConstMasks(Module &M) {
  if (OptDbgBmiMut == 3 || OptDbgBmiMut == 5)
    return false; // mutation of the loop path: keep the (broken) loop
  bool Changed = false;
  SmallVector<Function *, 4> Helpers;
  for (Function &F : M)
    if (F.getName().starts_with("swarog.pdep.i") || F.getName().starts_with("swarog.pext.i"))
      Helpers.push_back(&F);
  for (Function *H : Helpers) {
    bool Pdep = H->getName().starts_with("swarog.pdep.i");
    SmallVector<CallInst *, 8> Calls;
    for (User *U : H->users())
      if (auto *CI = dyn_cast<CallInst>(U))
        if (CI->getCalledFunction() == H && CI->arg_size() == 2 &&
            isa<ConstantInt>(CI->getArgOperand(1)))
          Calls.push_back(CI);
    for (CallInst *CI : Calls) {
      IRBuilder<> B(CI);
      Value *R = constMaskBits(B, Pdep, CI->getArgOperand(0),
                               cast<ConstantInt>(CI->getArgOperand(1))->getValue());
      CI->replaceAllUsesWith(R);
      CI->eraseFromParent();
      Changed = true;
    }
    if (H->use_empty())
      H->eraseFromParent();
  }
  return Changed;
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
  // AVX1 (only when the target is below AVX)
  for (const char *S : {"ps.256", "pd.256"}) {
    Add((Twine("avx.max.") + S).str(), [](Ctx &X) { return lowerFMax(X, true); });
    Add((Twine("avx.min.") + S).str(), [](Ctx &X) { return lowerFMax(X, false); });
    Add((Twine("avx.round.") + S).str(), lowerRound);
  }
  Add("avx.cvt.ps2dq.256", lowerCvtPs2Dq256);
  // F16C (vcvtps2ph only; vcvtph2ps is generic IR)
  Add("vcvtps2ph.128", lowerCvtPs2Ph);
  Add("vcvtps2ph.256", lowerCvtPs2Ph);
  // FMA: clang emits llvm.fma / fmuladd for all FMA3 intrinsics (the old
  // llvm.x86.fma.vfmadd.* names no longer exist); fmuladd is handled in run().
  // F16C vcvtph2ps is generic IR (fpext) in LLVM 18.
  // ---- SSE4.1 (stage 2): the intrinsics clang still emits as llvm.x86.sse41.*
  Add("sse41.pblendvb", lowerPblendvb);
  Add("sse41.blendvps", lowerBlendvFp);
  Add("sse41.blendvpd", lowerBlendvFp);
  Add("sse41.dpps", lowerDpps);
  Add("sse41.dppd", lowerDppd);
  Add("sse41.insertps", lowerInsertps);
  Add("sse41.mpsadbw", lowerMpsadbw);
  Add("sse41.packusdw", [](Ctx &X) { return lowerPack(X, true); });
  Add("sse41.phminposuw", lowerPhminposuw);
  Add("sse41.ptestz", [](Ctx &X) { return lowerPtest(X, 0); });
  Add("sse41.ptestc", [](Ctx &X) { return lowerPtest(X, 1); });
  Add("sse41.ptestnzc", [](Ctx &X) { return lowerPtest(X, 2); });
  Add("sse41.round.ps", lowerRound);
  Add("sse41.round.pd", lowerRound);
  Add("sse41.round.ss", lowerRoundScalar);
  Add("sse41.round.sd", lowerRoundScalar);
  // ---- SSE4.2 (stage 2)
  Add("sse42.crc32.32.8", [](Ctx &X) { return lowerCrc32(X, 1, false); });
  Add("sse42.crc32.32.16", [](Ctx &X) { return lowerCrc32(X, 2, false); });
  Add("sse42.crc32.32.32", [](Ctx &X) { return lowerCrc32(X, 4, false); });
  Add("sse42.crc32.64.64", [](Ctx &X) { return lowerCrc32(X, 8, true); });
  for (bool E : {false, true}) {
    const char *P = E ? "sse42.pcmpestr" : "sse42.pcmpistr";
    for (char O : {'i', 'a', 'c', 'o', 's', 'z', 'm'}) {
      // pcmpistri128 (index), pcmpistrm128 (mask), pcmpistri{a,c,o,s,z}128 (flags)
      std::string Suffix = O == 'i' ? "i" : O == 'm' ? "m" : std::string("i") + O;
      Add((Twine(P) + Suffix + "128").str(),
          [E, O](Ctx &X) { return lowerPcmpstr(X, E, O); });
    }
  }
  // RDTSCP (opt-in "rdtscp-lfence")
  Add("rdtscp", lowerRdtscp);
  // ---- BMI1 / BMI2 / TBM (stage 3)
  Add("bmi.bextr.32", lowerBextr);
  Add("bmi.bextr.64", lowerBextr);
  Add("bmi.bzhi.32", lowerBzhi);
  Add("bmi.bzhi.64", lowerBzhi);
  Add("bmi.pdep.32", [](Ctx &X) { return lowerPdepPext(X, true); });
  Add("bmi.pdep.64", [](Ctx &X) { return lowerPdepPext(X, true); });
  Add("bmi.pext.32", [](Ctx &X) { return lowerPdepPext(X, false); });
  Add("bmi.pext.64", [](Ctx &X) { return lowerPdepPext(X, false); });
  Add("tbm.bextri.u32", lowerBextri);
  Add("tbm.bextri.u64", lowerBextri);
  // ---- non-SIMD (stage 1) ---------------------------------------------------
  // RTM (opt-in "rtm-abort"): no transaction ever starts. xbegin reports an
  // abort with status 0 ("abort, cause unspecified, do not retry"), so the
  // caller takes its fallback path; xtest says "not in a transaction"; xend and
  // xabort outside a transaction are no-ops (xabort is architecturally a nop
  // there).
  Add("xbegin", [](Ctx &X) -> Value * { return ConstantInt::get(X.CI.getType(), 0); });
  Add("xtest", [](Ctx &X) -> Value * { return ConstantInt::get(X.CI.getType(), 0); });
  Add("xend", [](Ctx &) -> Value * { return nullptr; });
  Add("xabort", [](Ctx &) -> Value * { return nullptr; });
  // CLFLUSHOPT/CLWB (opt-in "clflush-nop"): clflush where the target has it
  // (stronger ordering, slower; CLWB additionally evicts the line), else no-op.
  // CLFLUSH has no LLVM feature bit: it is implied by SSE2.
  auto Flush = [](Ctx &X) -> Value * {
    if (X.T.has("sse2"))
      X.B.CreateCall(Intrinsic::getDeclaration(&X.M, Intrinsic::x86_sse2_clflush),
                     {X.arg(0)});
    return nullptr;
  };
  Add("clflushopt", Flush);
  Add("clwb", Flush);
  // CLDEMOTE is a pure performance hint.
  Add("cldemote", [](Ctx &) -> Value * { return nullptr; });
  return T;
}

// ---------------------------------------------------------------------------
// Attribute rewriting. The function's target-features become
//   (the function's ISA features that the target has)
//   + (the function's mode/mitigation features, kept verbatim)
//   + (the function's negations, kept verbatim)
// and target-cpu becomes the target CPU. An ISA feature the target lacks is
// never added or kept; a negation is never dropped (-sse, -x87, ...).
// ---------------------------------------------------------------------------
// Mode / mitigation / tuning-policy features: not instruction sets, so they
// are not subject to the target's ISA set.
bool isModeFeature(StringRef F) {
  return F.starts_with("retpoline") || F.starts_with("harden-sls") ||
         F.starts_with("lvi-") || F == "soft-float" || F.starts_with("prefer-");
}

struct FnFeatures {
  std::vector<std::string> Pos;
  std::vector<std::string> Neg;
};

FnFeatures parseFnFeatures(const Function &F) {
  FnFeatures R;
  SmallVector<StringRef, 32> Parts;
  F.getFnAttribute("target-features").getValueAsString().split(Parts, ',', -1, false);
  for (StringRef P : Parts) {
    if (P.size() > 1 && P[0] == '+')
      R.Pos.push_back(P.drop_front().str());
    else if (P.size() > 1 && P[0] == '-')
      R.Neg.push_back(P.drop_front().str());
  }
  return R;
}

std::string rewrittenFeatures(const FnFeatures &FF, const TargetInfo &T) {
  StringSet<> Negated;
  for (const std::string &N : FF.Neg)
    Negated.insert(N);
  std::vector<std::string> Out;
  StringSet<> Seen;
  for (const std::string &P : FF.Pos) {
    bool Keep = (isModeFeature(P) && !OptDbgDropModeFeatures) ||
                (!isModeFeature(P) && T.has(P) && !Negated.count(P));
    // Mutation-test hook only.
    if (!Keep && !OptDbgKeepFeature.empty() && P == OptDbgKeepFeature)
      Keep = true;
    if (Keep && Seen.insert(P).second)
      Out.push_back("+" + P);
  }
  llvm::sort(Out);
  std::vector<std::string> Negs;
  for (const std::string &N : FF.Neg)
    if (!OptDbgDropNegations && Seen.insert("-" + N).second)
      Negs.push_back("-" + N);
  llvm::sort(Negs);
  Out.insert(Out.end(), Negs.begin(), Negs.end()); // negations last: they win
  return join(Out, ",");
}

void rewriteAttributes(Function &F, const TargetInfo &T) {
  FnFeatures FF = parseFnFeatures(F);
  F.addFnAttr("target-features", rewrittenFeatures(FF, T));
  F.addFnAttr("target-cpu", T.CPU);
}

// clang's intrinsic headers wrap each builtin in a small always_inline
// function; at pipeline start those are not inlined yet, so an llvm.x86 call
// sits in the wrapper. Diagnostics must name the USER's function, once per
// user call site: walk the wrapper's callers (nested wrappers included).
struct Site {
  const Function *Fn;  // function to name
  const Function *Via; // outermost wrapper, or null
};

void collectSites(const Function *F, const Function *Via,
                  std::vector<Site> &Out, unsigned Depth) {
  bool Wrapper = F->hasFnAttribute(Attribute::AlwaysInline) &&
                 (F->hasLocalLinkage() || F->hasLinkOnceODRLinkage()) && Depth < 8;
  bool Any = false;
  if (Wrapper)
    for (const User *U : F->users())
      if (auto *C = dyn_cast<CallBase>(U))
        if (C->getCalledFunction() == F) {
          Any = true;
          collectSites(C->getFunction(), Via ? Via : F, Out, Depth + 1);
        }
  if (!Any)
    Out.push_back({F, Via});
}

std::string siteName(const Site &S) {
  std::string N = S.Fn->getName().str();
  if (S.Via && S.Via != S.Fn)
    N += " (via " + S.Via->getName().str() + ")";
  return N;
}

// Runs after the inliner has made masks visible as constants (see bitHelper).
struct SWARogConstMasksPass : PassInfoMixin<SWARogConstMasksPass> {
  PreservedAnalyses run(Module &M, ModuleAnalysisManager &) {
    return swarogConstMasks(M) ? PreservedAnalyses::none() : PreservedAnalyses::all();
  }
  static bool isRequired() { return true; }
};

struct SWARogLowerPass : PassInfoMixin<SWARogLowerPass> {
  static bool allowed(StringRef Key) {
    for (const std::string &A : OptAllow)
      if (A == Key)
        return true;
    if (const char *E = std::getenv("SWAROG_ALLOW")) {
      SmallVector<StringRef, 4> V;
      StringRef(E).split(V, ',', -1, false);
      for (StringRef A : V)
        if (A == Key)
          return true;
    }
    return false;
  }

  // Print the class of every LLVM x86 intrinsic and check the table itself.
  void listClasses(const TargetInfo &T, const StringSet<> &Known) {
    auto &Tab = table();
    std::map<std::string, unsigned> Count;
    std::vector<std::string> Unclassified, BadFeature;
    for (const Rule &R : Rules)
      if (R.Feature[0] && !Known.count(R.Feature))
        BadFeature.push_back(std::string(R.Prefix) + " -> " + R.Feature);
    for (unsigned ID = 1; ID < Intrinsic::num_intrinsics; ++ID) {
      StringRef N = Intrinsic::getBaseName((Intrinsic::ID)ID);
      if (!N.starts_with("llvm.x86."))
        continue;
      N = N.drop_front(9);
      const Rule *R = classify(N, OptDbgDropRule);
      const char *C;
      if (!R) { C = "Unclassified(hard error)"; Unclassified.push_back(N.str()); }
      else if (R->C == Cls::OptIn) C = "OptIn";
      else if (R->C == Cls::Hard) C = "HardError";
      else if (Tab.count(N)) C = "Lower";
      else C = "NativeOnTarget";
      Count[C]++;
    }
    for (auto &KV : Count)
      errs() << "swarog-classes: " << KV.first << " " << KV.second << "\n";
    for (auto &S : Unclassified)
      errs() << "swarog-classes: unclassified " << S << "\n";
    for (auto &S : BadFeature)
      errs() << "swarog-classes: rule feature unknown to LLVM: " << S << "\n";
    errs() << "swarog-classes: lowering-table entries " << Tab.size() << "\n";
    StringSet<> Real;
    for (unsigned ID = 1; ID < Intrinsic::num_intrinsics; ++ID) {
      StringRef N = Intrinsic::getBaseName((Intrinsic::ID)ID);
      if (N.starts_with("llvm.x86."))
        Real.insert(N.drop_front(9));
    }
    for (auto &KV : Tab)
      if (!Real.count(KV.getKey()))
        errs() << "swarog-classes: table key matches no LLVM intrinsic: " << KV.getKey() << "\n";
    (void)T;
  }

  PreservedAnalyses run(Module &M, ModuleAnalysisManager &) {
    std::string CPU = OptTargetCPU;
    if (CPU.empty())
      if (const char *E = std::getenv("SWAROG_TARGET_CPU"))
        CPU = E;
    std::string Feats = OptTargetFeatures;
    if (Feats.empty())
      if (const char *E = std::getenv("SWAROG_TARGET_FEATURES"))
        Feats = E;
    StringSet<> Known;
    TargetInfo T = makeTarget(CPU, Feats, M, &Known);
    if (OptListClasses) {
      listClasses(T, Known);
      return PreservedAnalyses::all();
    }
    if (OptListTable) {
      std::vector<std::string> Keys;
      for (auto &KV : table())
        Keys.push_back(KV.getKey().str());
      llvm::sort(Keys);
      for (const std::string &K : Keys)
        errs() << "swarog-table: " << K << "\n";
      return PreservedAnalyses::all();
    }
    bool Changed = false;
    auto &Tab = table();
    std::map<std::string, TargetInfo> EffCache;
    std::vector<std::string> Errors;
    std::vector<std::string> Warnings;

    auto Fail = [&](StringRef Intr, const Function &F, const Twine &Why) {
      std::vector<Site> Sites;
      collectSites(&F, nullptr, Sites, 0);
      std::string W = Why.str();
      for (const Site &S : Sites)
        Errors.push_back("swarog: cannot lower " + Intr.str() + " in function " +
                         siteName(S) + ": " + W + " (target " + T.CPU + ")");
    };

    for (Function &F : M) {
      if (F.isDeclaration())
        continue;
      FnFeatures FF = parseFnFeatures(F);
      bool HadFMA = llvm::is_contained(FF.Pos, "fma");
      // Effective target of THIS function: the target CPU minus the function's
      // own negations (-mno-sse, ...), so a lowering never picks a rung the
      // function was compiled without.
      const TargetInfo *TFp = &T;
      if (!FF.Neg.empty()) {
        std::vector<std::string> Ng = FF.Neg;
        llvm::sort(Ng);
        std::string Key = join(Ng, ",");
        auto Itf = EffCache.find(Key);
        if (Itf == EffCache.end()) {
          std::string Fs = Feats;
          for (const std::string &N : Ng)
            Fs += (Fs.empty() ? "-" : ",-") + N;
          Itf = EffCache.emplace(Key, makeTarget(T.CPU, Fs, M)).first;
          if (T.has("rdtscp"))
            Itf->second.Features.insert("rdtscp");
        }
        TFp = &Itf->second;
      }
      const TargetInfo &TF = *TFp;
      SmallVector<CallInst *, 16> Calls;
      for (BasicBlock &BB : F)
        for (Instruction &I : BB)
          if (auto *CI = dyn_cast<CallInst>(&I))
            if (Function *Callee = CI->getCalledFunction())
              if (Callee->getName().starts_with("llvm.x86.") ||
                  (HadFMA && !TF.has("fma") &&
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
        StringRef Full = Callee->getName();
        StringRef Name = Full.drop_front(strlen("llvm.x86."));
        const Rule *R = classify(Name, OptDbgDropRule);
        if (!R) {
          Fail(Full, F, "unclassified x86 intrinsic (not in the SWARog classification table)");
          continue;
        }
        auto It = Tab.find(Name);
        bool HasImpl = It != Tab.end();
        bool FeatOK = !R->Feature[0] || TF.has(R->Feature);
        if (FeatOK && !(HasImpl && (OptLowerAll || std::getenv("SWAROG_LOWER_ALL"))))
          continue; // legal on the target: stays a native instruction
        if (!HasImpl) {
          switch (R->C) {
          case Cls::Hard:
            Fail(Full, F, Twine(R->Reason) + "; never lowered, target lacks " + R->Feature);
            break;
          case Cls::OptIn:
            if (!allowed(R->Key))
              Fail(Full, F, Twine("target lacks ") + R->Feature + "; opt-in '" + R->Key +
                                "' (-swarog-allow=" + R->Key + "): " + R->Reason);
            else
              Fail(Full, F, Twine("opt-in '") + R->Key + "' has no implementation for this intrinsic yet");
            break;
          case Cls::Native:
            Fail(Full, F, Twine("target lacks ") + R->Feature + " and no lowering exists");
            break;
          }
          continue;
        }
        if (R->C == Cls::OptIn) {
          if (!allowed(R->Key)) {
            Fail(Full, F, Twine("target lacks ") + R->Feature + "; opt-in '" + R->Key +
                              "' (-swarog-allow=" + R->Key + "): " + R->Reason);
            continue;
          }
          std::vector<Site> Sites;
          collectSites(&F, nullptr, Sites, 0);
          for (const Site &S : Sites)
            Warnings.push_back(std::string("swarog: warning: opt-in '") + R->Key +
                               "': lowering " + Full.str() + " in function " +
                               siteName(S) + ": " + R->Reason + " (target " + T.CPU + ")");
        }
        if (OptVerbose)
          errs() << "swarog: lowering " << Full << " in " << F.getName() << "\n";
        Ctx X{B, *CI, TF, M, ""};
        Value *Res = It->second.Fn(X);
        if (!X.Err.empty()) {
          Fail(Full, F, X.Err);
          continue;
        }
        if (Res) {
          if (Res->getType() != CI->getType()) {
            Fail(Full, F, "internal type mismatch in lowering");
            continue;
          }
          CI->replaceAllUsesWith(Res);
        } else if (!CI->getType()->isVoidTy()) {
          Fail(Full, F, "internal error: lowering produced no value");
          continue;
        }
        CI->eraseFromParent();
        Changed = true;
      }
    }
    for (const std::string &W : Warnings)
      errs() << W << "\n";
    if (!Errors.empty()) {
      for (const std::string &E : Errors)
        errs() << E << "\n";
      errs() << "swarog: " << Errors.size() << " unsupported x86 intrinsic call(s); aborting\n";
      exit(1);
    }
    if (OptStripFeatures) {
      for (Function &F : M) {
        if (F.isDeclaration())
          continue;
        rewriteAttributes(F, T);
        Changed = true;
      }
    }
    if (swarogConstMasks(M))
      Changed = true;
    // Drop unused declarations of lowered intrinsics.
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
  return {LLVM_PLUGIN_API_VERSION, "SWARogLower", "0.3",
          [](PassBuilder &PB) {
            PB.registerPipelineParsingCallback(
                [](StringRef Name, ModulePassManager &MPM,
                   ArrayRef<PassBuilder::PipelineElement>) {
                  if (Name == "swarog-lower") {
                    MPM.addPass(SWARogLowerPass());
                    return true;
                  }
                  if (Name == "swarog-const-masks") {
                    MPM.addPass(SWARogConstMasksPass());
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
            // pdep/pext with a constant mask: after inlining and constant
            // propagation, before the rest of the optimizer.
            PB.registerOptimizerEarlyEPCallback(
                [](ModulePassManager &MPM, OptimizationLevel) {
                  MPM.addPass(SWARogConstMasksPass());
                });
          }};
}
