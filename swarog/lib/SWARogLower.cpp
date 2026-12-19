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
#include "llvm/IR/PatternMatch.h"
#include "llvm/MC/MCSubtargetInfo.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Passes/PassBuilder.h"
// PassPlugin.h moved from llvm/Passes to llvm/Plugins in LLVM 22.
#if __has_include("llvm/Plugins/PassPlugin.h")
#include "llvm/Plugins/PassPlugin.h"
#else
#include "llvm/Passes/PassPlugin.h"
#endif
#include "llvm/Config/llvm-config.h"
#include "llvm/Support/CommandLine.h"
#include "llvm/Support/ErrorHandling.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Support/Casting.h"
#include "llvm/TargetParser/Triple.h"

#include "llvm/ADT/DenseSet.h"
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <cstdio>
#include <map>
#include <set>
#include <memory>
#include <functional>
#include <cerrno>
#include <fcntl.h>
#include <unistd.h>

using namespace llvm;

// ---------------------------------------------------------------------------
// LLVM version compatibility (one source, one plugin build per LLVM major;
// tested majors: 18, 19, 23). Each guard names the major that changed the API.
// ---------------------------------------------------------------------------
namespace swarog_compat {
// LLVM 20: Intrinsic::getDeclaration -> getOrInsertDeclaration (the old name
// was removed in 22).
inline Function *intrinsicDecl(Module *M, Intrinsic::ID ID,
                               ArrayRef<Type *> Tys = {}) {
#if LLVM_VERSION_MAJOR >= 20
  return Intrinsic::getOrInsertDeclaration(M, ID, Tys);
#else
  return Intrinsic::getDeclaration(M, ID, Tys);
#endif
}
// LLVM 21: TargetRegistry::lookupTarget takes a Triple (the string overload
// was removed in 23).
inline const Target *lookupTarget(const Triple &TT, std::string &Err) {
#if LLVM_VERSION_MAJOR >= 21
  return TargetRegistry::lookupTarget(TT, Err);
#else
  return TargetRegistry::lookupTarget(TT.str(), Err);
#endif
}
// LLVM 22: Target::createMCSubtargetInfo takes a Triple (string overload
// removed in 23).
inline MCSubtargetInfo *createSTI(const Target &Tg, const Triple &TT,
                                  StringRef CPU, StringRef FS) {
#if LLVM_VERSION_MAJOR >= 22
  return Tg.createMCSubtargetInfo(TT, CPU, FS);
#else
  return Tg.createMCSubtargetInfo(TT.str(), CPU, FS);
#endif
}
// LLVM 23: SubtargetFeatureKV::Key / SubtargetSubTypeKV::Key became key().
template <typename KVT> inline StringRef featureKey(const KVT &KV) {
#if LLVM_VERSION_MAJOR >= 23
  return KV.key();
#else
  return KV.Key;
#endif
}
} // namespace swarog_compat

// LLVM 20: the OptimizerEarly/OptimizerLast extension-point callbacks gained a
// ThinOrFullLTOPhase parameter.
#if LLVM_VERSION_MAJOR >= 20
#define SWAROG_EP_PHASE_PARAM , ThinOrFullLTOPhase
#else
#define SWAROG_EP_PHASE_PARAM
#endif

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
    cl::desc("Opt-in lowerings: rtm-abort, clflush-nop, rdtscp-lfence, aes-table, "
             "fma-unfused (also $SWAROG_ALLOW)"));
static cl::opt<bool> OptListClasses(
    "swarog-list-classes",
    cl::desc("Print the classification of every llvm.x86.* intrinsic and exit"),
    cl::init(false));
static cl::opt<bool> OptListFeatures(
    "swarog-list-features",
    cl::desc("Print class and required feature spec of every llvm.x86.* intrinsic, "
             "one per line ('swarog-feature: <name> <class> <spec>'), and exit"),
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
static cl::opt<int> OptDbgCryptoMut(
    "swarog-debug-crypto-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: 1 one S-box output bit flipped, 2 ShiftRows direction "
             "swapped, 3 aeskeygenassist RCON off by one, 4 SHA rotate amount changed "
             "(sha1rnds4 rol5->rol6 / sha256rnds2 Sigma1 ror11->ror12), 5 pclmulqdq imm half "
             "select swapped, 6 pclmul with a data-dependent branch (ct checker must reject)"),
    cl::init(0));
static cl::opt<int> OptDbgFpMut(
    "swarog-debug-fp-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: 1 cmpps/cmppd predicate reduced to imm[2:0] (the old bug), "
             "2 cmp imm >= 8 treated as native SSE (feature rule ignores the immediate), "
             "3 vcvtps2ph imm bit 2 ignores MXCSR.RC (nearest even), 4 vcvtps2ph directed "
             "rounding (imm 1..3) rounds to nearest even"),
    cl::init(0));
static cl::opt<int> OptDbgFmaMut(
    "swarog-debug-fma-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: 1 no NaN fix-up (plain llvm.fma, the old behaviour), "
             "2 NaN priority b before a, 3 no fneg look-through, 4 positive default NaN, "
             "5 exact-FMA helper without the sticky bit (double-rounding style error), "
             "6 f32 round-to-odd FMA without the odd fix-up, 7 f32 round-to-odd FMA with "
             "TwoSum missing its (c - bb) term, 8 f32 round-to-odd fix-up "
             "as 'bits | 1' instead of a step towards the error"),
    cl::init(0));
static cl::opt<std::string> OptFmaImpl(
    "swarog-fma-impl", cl::Hidden,
    cl::desc("Exact f32 FMA implementation: auto (default: round-to-odd in double where the "
             "target has SSE2, else the integer helper), int (integer helper), odd (round-to-odd "
             "in double; needs SSE2). Both are exact; for tests and benchmarks "
             "(also $SWAROG_FMA_IMPL)"),
    cl::init(""));
static cl::opt<bool> OptCtCheck(
    "swarog-ct-check",
    cl::desc("After lowering, run the constant-time taint checker over every crypto helper; "
             "a violation aborts the build (also: $SWAROG_CT_CHECK=1)"),
    cl::init(false));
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
static cl::opt<std::string> OptReport(
    "swarog-report",
    cl::desc("Directory for a JSON report per module: per function, each "
             "x86 intrinsic and what was done with it (also: $SWAROG_REPORT)"),
    cl::init(""));

// Version of the pass, written into the report and the plugin info. The
// commit is passed by the build (-DSWAROG_COMMIT=...), "unknown" otherwise.
#define SWAROG_VERSION "0.5"
#ifndef SWAROG_COMMIT
#define SWAROG_COMMIT "unknown"
#endif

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

// Weak: the official LLVM 19 release tools (statically linked) do not export
// these C entry points, but opt and clang have already initialized every
// target before a plugin pass runs. With a shared libLLVM (Debian LLVM 18) and
// in LLVM 23 they are exported and called, which is harmless (idempotent).
extern "C" void LLVMInitializeX86TargetInfo() __attribute__((weak));
extern "C" void LLVMInitializeX86TargetMC() __attribute__((weak));

// Derive the full feature set (implied features included) of a CPU, plus an
// optional explicit "+a,-b" feature string, from LLVM's own X86 subtarget
// tables (MCSubtargetInfo). Returns false if the X86 target is unavailable.
bool targetFromMC(TargetInfo &T, StringRef CPU, StringRef FS, const Triple &TT,
                  StringSet<> *AllKnown) {
  if (LLVMInitializeX86TargetInfo && LLVMInitializeX86TargetMC) {
    LLVMInitializeX86TargetInfo();
    LLVMInitializeX86TargetMC();
  }
  std::string Err;
  const Target *Tg = swarog_compat::lookupTarget(TT, Err);
  if (!Tg)
    return false;
  std::unique_ptr<MCSubtargetInfo> STI(
      swarog_compat::createSTI(*Tg, TT, CPU, FS));
  if (!STI)
    return false;
  const FeatureBitset &Bits = STI->getFeatureBits();
  for (const SubtargetFeatureKV &KV : STI->getAllProcessorFeatures()) {
    StringRef Name = swarog_compat::featureKey(KV);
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

// Is CPU a valid -march / -mcpu name? The same set as X86::parseArchX86
// (Only64Bit = false), taken from the MC processor table: that table also holds
// the cpu_dispatch spellings with '_' (core_2_duo_ssse3, ...) and "generic",
// which parseArchX86 rejects (checked equal for LLVM 18, 19 and 23). Not
// X86::parseArchX86 itself: the statically linked official release opt/llc do
// not export it, so a plugin that calls it fails to load there.
bool x86CpuKnown(StringRef CPU, const Triple &TT) {
  if (LLVMInitializeX86TargetInfo && LLVMInitializeX86TargetMC) {
    LLVMInitializeX86TargetInfo();
    LLVMInitializeX86TargetMC();
  }
  std::string Err;
  const Target *Tg = swarog_compat::lookupTarget(TT, Err);
  if (!Tg)
    return false;
  std::unique_ptr<MCSubtargetInfo> STI(
      swarog_compat::createSTI(*Tg, TT, "generic", ""));
  if (!STI || CPU.contains('_') || CPU == "generic")
    return false;
  for (const SubtargetSubTypeKV &KV : STI->getAllProcessorDescriptions())
    if (swarog_compat::featureKey(KV) == CPU)
      return true;
  return false;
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

// CPUs that have AES-NI in hardware but whose LLVM feature set lacks "aes"
// (checked: the MC tables of LLVM 18, 19 and 23 all omit it; pclmul is present)
// (clang -march=<cpu> does not define __AES__ for them).
bool hasAesNiCpu(StringRef CPU) {
  static const char *L[] = {"westmere", "sandybridge", "ivybridge", "haswell", "broadwell",
                            "silvermont", "slm", "corei7-avx", "core-avx-i", "core-avx2"};
  for (const char *C : L)
    if (CPU == C)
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
  if (CPU != "generic" && !x86CpuKnown(CPU, TT))
    report_fatal_error(Twine("swarog: unknown target CPU '") + CPU + "'",
                       /*gen_crash_diag=*/false);
  T.CPU = CPU;
  if (!targetFromMC(T, CPU, ExplicitFeatures, TT, AllKnown))
    report_fatal_error("swarog: the X86 target is not available in this LLVM",
                       /*gen_crash_diag=*/false);
  if (AllKnown)
    AllKnown->insert("rdtscp");
  if (ExplicitRdtscp || hasRdtscp(T))
    T.Features.insert("rdtscp");
  // LLVM 18, 19 and 23 do not list AES among the features of the Intel CPUs Westmere ...
  // Broadwell (and Silvermont), although every one of them has AES-NI (Westmere
  // introduced it). Without this, "-mcpu=ivybridge" would lower AES-NI that the
  // CPU executes natively. The generic IR path stays available with an explicit
  // "-aes" (or SWAROG_LOWER_ALL=1).
  bool ExplicitNoAes = false;
  for (const std::string &K : Kept)
    if (K == "-aes")
      ExplicitNoAes = true;
  if (hasAesNiCpu(CPU) && !ExplicitNoAes)
    T.Features.insert("aes");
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
    // (SGX ENCLU/ENCLS/ENCLV have no llvm.x86 intrinsic in LLVM 18..23: clang's
    // sgxintrin.h uses inline asm, which scan-asm sees and the pass cannot.)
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
#if LLVM_VERSION_MAJOR >= 23
    // AMX families new in the LLVM 23 intrinsic set (before the generic "tile"/"tdp").
    // Feature specs checked against llc 23 (selects with the spec, fails without
    // any one part); see docs/llvm-versions.md.
    {"tcvtrow", Cls::Hard, "amx-avx512+avx10.2", "", "AMX tile state; no software equivalent"},
    {"tilemovrow", Cls::Hard, "amx-avx512+avx10.2", "", "AMX tile state; no software equivalent"},
    {"tileloaddrs", Cls::Hard, "amx-movrs", "", "AMX tile state; no software equivalent"},
    {"tdpbf8ps", Cls::Hard, "amx-fp8", "", "AMX tile state; no software equivalent"},
    {"tdpbhf8ps", Cls::Hard, "amx-fp8", "", "AMX tile state; no software equivalent"},
    {"tdphbf8ps", Cls::Hard, "amx-fp8", "", "AMX tile state; no software equivalent"},
    {"tdphf8ps", Cls::Hard, "amx-fp8", "", "AMX tile state; no software equivalent"},
#endif
    {"tile", Cls::Hard, "amx-tile", "", "AMX tile state; no software equivalent"},
    {"ldtilecfg", Cls::Hard, "amx-tile", "", "AMX tile state; no software equivalent"},
    {"sttilecfg", Cls::Hard, "amx-tile", "", "AMX tile state; no software equivalent"},
    {"tdpbf16ps", Cls::Hard, "amx-bf16", "", "AMX tile state; no software equivalent"},
    {"tdpfp16ps", Cls::Hard, "amx-fp16", "", "AMX tile state; no software equivalent"},
    {"tdp", Cls::Hard, "amx-int8", "", "AMX tile state; no software equivalent"},
    {"tcmm", Cls::Hard, "amx-complex", "", "AMX tile state; no software equivalent"},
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
    // LLVM has no RDTSCP feature bit; "rdtscp" is a synthetic feature derived by
    // hasRdtscp() below (CPUID: Nehalem and later, AMD Family 10h and later).
    {"rdtscp", Cls::OptIn, "rdtscp", "rdtscp-lfence", "rdtscp would become 'lfence; rdtsc' and the processor id (IA32_TSC_AUX) would read as 0; the instruction is not atomic with the lfence"},
    // ---- native only on targets that have the feature ----------------------
    {"cldemote", Cls::Native, "cldemote", "", "hint"},
    {"sse2.clflush", Cls::Native, "sse2", "", ""},
    // Stage 4. AES: the default lowering is the constant-time bit-sliced circuit; the opt-in
    // "aes-table" (-swarog-allow=aes-table) switches the S-box to a table (not constant time).
    // A feature "a+b" means: legal only on a target that has both.
    // VAES / VPCLMULQDQ: the VEX.256 forms need the feature and AVX (SDM Vol. 2A AESENC,
    // PCLMULQDQ opcode tables), the EVEX.512 forms AVX512F. The 128-bit forms are the
    // legacy AES-NI / PCLMULQDQ ones. (A rule "pclmulqdq" -> pclmul for every width let
    // llvm.x86.pclmulqdq.256 through on Ivy Bridge, and llc aborted.)
    {"aesni.aesenc.256", Cls::Native, "vaes+avx", "", ""},
    {"aesni.aesenclast.256", Cls::Native, "vaes+avx", "", ""},
    {"aesni.aesdec.256", Cls::Native, "vaes+avx", "", ""},
    {"aesni.aesdeclast.256", Cls::Native, "vaes+avx", "", ""},
    {"aesni.aesenc.512", Cls::Native, "vaes+avx512f", "", ""},
    {"aesni.aesenclast.512", Cls::Native, "vaes+avx512f", "", ""},
    {"aesni.aesdec.512", Cls::Native, "vaes+avx512f", "", ""},
    {"aesni.aesdeclast.512", Cls::Native, "vaes+avx512f", "", ""},
    {"aesni.", Cls::Native, "aes", "", ""},
    {"pclmulqdq.256", Cls::Native, "vpclmulqdq+avx", "", ""},
    {"pclmulqdq.512", Cls::Native, "vpclmulqdq+avx512f", "", ""},
    {"pclmulqdq", Cls::Native, "pclmul", "", ""},
    {"sha1", Cls::Native, "sha", "", ""},
    {"sha256", Cls::Native, "sha", "", ""},
    {"vsha512", Cls::Native, "sha512", "", ""},
    {"vsm3", Cls::Native, "sm3", "", ""},
#if LLVM_VERSION_MAJOR >= 23
    {"vsm4key4512", Cls::Native, "sm4+avx10.2", "", ""},
    {"vsm4rnds4512", Cls::Native, "sm4+avx10.2", "", ""},
#endif
    {"vsm4", Cls::Native, "sm4", "", ""},
    // GFNI: one LLVM intrinsic per width serves the legacy/VEX and the masked EVEX
    // forms (the mask is a separate select), so the unmasked encoding decides.
    {"vgf2p8affineinvqb.256", Cls::Native, "gfni+avx", "", ""},
    {"vgf2p8affineqb.256", Cls::Native, "gfni+avx", "", ""},
    {"vgf2p8mulb.256", Cls::Native, "gfni+avx", "", ""},
    {"vgf2p8affineinvqb.512", Cls::Native, "gfni+avx512f", "", ""},
    {"vgf2p8affineqb.512", Cls::Native, "gfni+avx512f", "", ""},
    {"vgf2p8mulb.512", Cls::Native, "gfni+avx512f", "", ""},
    {"vgf2p8", Cls::Native, "gfni", "", ""},
    {"tbm.", Cls::Native, "tbm", "", ""},
    {"bmi.bextr", Cls::Native, "bmi", "", ""},
    {"bmi.", Cls::Native, "bmi2", "", ""},
    // LLVM 18 selects CRC32 only with the separate "crc32" feature (clang's
    // _mm_crc32_* are target("crc32")); every SSE4.2 CPU in LLVM has it.
    {"sse42.crc32", Cls::Native, "crc32", "", ""},
    {"sse42.", Cls::Native, "sse4.2", "", ""},
    {"sse41.", Cls::Native, "sse4.1", "", ""},
    {"ssse3.", Cls::Native, "ssse3", "", ""},
    {"sse3.", Cls::Native, "sse3", "", ""},
    {"sse2.", Cls::Native, "sse2", "", ""},
    {"sse4a.", Cls::Native, "sse4a", "", ""},
    // MMX-register forms added by SSE2 (SDM Vol. 2: CVTPD2PI, CVTPI2PD, CVTTPD2PI)
    {"sse.cvtpd2pi", Cls::Native, "sse2+mmx", "", ""},
    {"sse.cvtpi2pd", Cls::Native, "sse2+mmx", "", ""},
    {"sse.cvttpd2pi", Cls::Native, "sse2+mmx", "", ""},
    {"sse.", Cls::Native, "sse", "", ""},
    // MMX instructions added by SSE ("MMX extensions"), SSE2 and SSSE3
    {"mmx.pavg.", Cls::Native, "mmx+sse", "", ""},
    {"mmx.pmaxs.w", Cls::Native, "mmx+sse", "", ""},
    {"mmx.pmaxu.b", Cls::Native, "mmx+sse", "", ""},
    {"mmx.pmins.w", Cls::Native, "mmx+sse", "", ""},
    {"mmx.pminu.b", Cls::Native, "mmx+sse", "", ""},
    {"mmx.pmovmskb", Cls::Native, "mmx+sse", "", ""},
    {"mmx.pmulhu.w", Cls::Native, "mmx+sse", "", ""},
    {"mmx.psad.bw", Cls::Native, "mmx+sse", "", ""},
    {"mmx.pextr.w", Cls::Native, "mmx+sse", "", ""},
    {"mmx.pinsr.w", Cls::Native, "mmx+sse", "", ""},
    {"mmx.maskmovq", Cls::Native, "mmx+sse", "", ""},
    {"mmx.movnt.dq", Cls::Native, "mmx+sse", "", ""},
    {"mmx.padd.q", Cls::Native, "mmx+sse2", "", ""},
    {"mmx.psub.q", Cls::Native, "mmx+sse2", "", ""},
    {"mmx.pmulu.dq", Cls::Native, "mmx+sse2", "", ""},
    {"mmx.palignr.b", Cls::Native, "mmx+ssse3", "", ""},
    {"mmx.", Cls::Native, "mmx", "", ""},
#if LLVM_VERSION_MAJOR < 19
    // LLVM 19 removed 3DNow! (the intrinsics and the 3dnow/3dnowa features).
    {"3dnowa", Cls::Native, "3dnowa", "", ""},
    {"3dnow", Cls::Native, "3dnow", "", ""},
#endif
    {"xop.", Cls::Native, "xop", "", ""},
    {"fma.", Cls::Native, "fma", "", ""},
    {"vcvtps2ph", Cls::Native, "f16c", "", ""},
    // (vcvtph2ps is generic IR, fpext, in LLVM 18..23: no llvm.x86 name.)
    {"vcvtne", Cls::Native, "avxneconvert", "", ""},
    {"vbcstne", Cls::Native, "avxneconvert", "", ""},
    // (AVX-VNNI vpdpbusd/vpdpwssd share llvm.x86.avx512.vpdp*.128/256: see avx512Feature.)
    {"avx2.vpdpbs", Cls::Native, "avxvnniint8", "", ""},
    {"avx2.vpdpbuu", Cls::Native, "avxvnniint8", "", ""},
    {"avx2.vpdpwsu", Cls::Native, "avxvnniint16", "", ""},
    {"avx2.vpdpwus", Cls::Native, "avxvnniint16", "", ""},
    {"avx2.vpdpwuu", Cls::Native, "avxvnniint16", "", ""},
    {"avx2.", Cls::Native, "avx2", "", ""},
    {"avx.", Cls::Native, "avx", "", ""},
#if LLVM_VERSION_MAJOR >= 23
    // AVX10.2 and MOVRS (new in the LLVM 23 intrinsic set); no lowering, so a
    // target without them gets a hard error naming the call.
    {"avx10.vmovrs", Cls::Native, "movrs+avx10.2", "", ""},
    {"avx10.", Cls::Native, "avx10.2", "", ""},
    {"movrs", Cls::Native, "movrs", "", ""},
    {"prefetchrs", Cls::Native, "movrs", "", ""},
#endif
    {"avx512bf16", Cls::Native, "avx512bf16", "", ""},
    {"avx512fp16", Cls::Native, "avx512fp16", "", ""},
    {"avx512", Cls::Native, "avx512f", "", ""}, // refined per name: avx512Feature()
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
bool allowedKey(StringRef Key) {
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

// Rule features: "a", "a+b" (all of them needed) or alternatives "a+b|c" (any one
// alternative suffices, e.g. AVX512-VNNI+VL or AVX-VNNI for the 128/256-bit vpdpbusd).
bool featuresOK(const TargetInfo &T, StringRef Spec) {
  if (Spec.empty())
    return true;
  SmallVector<StringRef, 2> Alts;
  Spec.split(Alts, '|');
  for (StringRef Alt : Alts) {
    SmallVector<StringRef, 3> P;
    Alt.split(P, '+');
    bool All = true;
    for (StringRef F : P)
      if (!T.has(F))
        All = false;
    if (All)
      return true;
  }
  return false;
}

// Exact features of an llvm.x86.avx512.* / avx512bf16.* name (the Rules[] prefix
// "avx512" -> avx512f was too weak: on an AVX512F-only target it kept BW/DQ/VL/CD/...
// instructions "native"). Family by name, plus AVX512VL for the 128/256-bit forms.
// Sources: SDM Vol. 2 opcode tables (CPUID Feature Flag column) of each instruction;
// cross-checked against the Intel Intrinsics Guide by tools/doccheck.
std::string avx512Feature(StringRef Full) {
  bool BF16 = Full.starts_with("avx512bf16.");
  StringRef N = Full.drop_front(BF16 ? strlen("avx512bf16.") : strlen("avx512."));
  // vector width: explicit .128/.256/.512 suffix or the overload mangling (.v16i8 ...)
  unsigned Width = 512;
  unsigned EltBits = 0;
  if (N.ends_with(".128"))
    Width = 128;
  else if (N.ends_with(".256"))
    Width = 256;
  {
    size_t P = N.find(".v");
    while (P != StringRef::npos) {
      StringRef T = N.substr(P + 2);
      unsigned Cnt = 0, Bits = 0;
      size_t I = 0;
      while (I < T.size() && isDigit(T[I]))
        Cnt = Cnt * 10 + (T[I++] - '0');
      if (Cnt && I < T.size() && (T[I] == 'i' || T[I] == 'f')) {
        ++I;
        while (I < T.size() && isDigit(T[I]))
          Bits = Bits * 10 + (T[I++] - '0');
        if (Bits) {
          Width = Cnt * Bits;
          EltBits = Bits;
          break;
        }
      }
      P = N.find(".v", P + 1);
    }
  }
  // GCC-style mode mangling (LLVM 23 avx512.vbmacor.v16hi / .v32hi): count x mode
  if (N.ends_with(".v16hi"))
    Width = 256;
  // the 128/256-bit gathers/scatters and the 256->128 cvtpd2ps have no width suffix
  if (N.starts_with("gather3") || N.starts_with("mask.gather3") ||
      N.starts_with("scatterdiv") || N.starts_with("scattersiv") ||
      N.starts_with("mask.scatterdiv") || N.starts_with("mask.scattersiv") ||
      N == "mask.cvtpd2ps")
    Width = 256;
  bool VL = Width < 512;
  if (BF16)
    return VL ? "avx512bf16+avx512vl" : "avx512bf16";
  struct Fam { const char *Prefix; const char *F; };
  static const Fam Fams[] = {
      // AVX512BW
      {"dbpsadbw", "avx512bw"}, {"mask.pmov.wb", "avx512bw"}, {"mask.pmovs.wb", "avx512bw"},
      {"mask.pmovus.wb", "avx512bw"}, {"packss", "avx512bw"}, {"packus", "avx512bw"},
      {"pavg.", "avx512bw"}, {"pmaddubs.w", "avx512bw"}, {"pmaddw.d", "avx512bw"},
      {"pmul.hr.sw", "avx512bw"}, {"pmulhu.w", "avx512bw"}, {"pmulh.w", "avx512bw"},
      {"psad.bw", "avx512bw"}, {"pshuf.b", "avx512bw"}, {"psll.w", "avx512bw"},
      {"pslli.w", "avx512bw"}, {"psllv.w", "avx512bw"}, {"psra.w", "avx512bw"},
      {"psrai.w", "avx512bw"}, {"psrav.w", "avx512bw"}, {"psrl.w", "avx512bw"},
      {"psrli.w", "avx512bw"}, {"psrlv.w", "avx512bw"}, {"permvar.hi", "avx512bw"},
      {"vpermi2var.hi", "avx512bw"}, {"kadd.d", "avx512bw"}, {"kadd.q", "avx512bw"},
      {"ktestc.d", "avx512bw"}, {"ktestc.q", "avx512bw"}, {"ktestz.d", "avx512bw"},
      {"ktestz.q", "avx512bw"},
      // AVX512DQ
      {"mask.cvtpd2qq", "avx512dq"}, {"mask.cvtpd2uqq", "avx512dq"}, {"mask.cvtps2qq", "avx512dq"},
      {"mask.cvtps2uqq", "avx512dq"}, {"mask.cvttpd2qq", "avx512dq"}, {"mask.cvttpd2uqq", "avx512dq"},
      {"mask.cvttps2qq", "avx512dq"}, {"mask.cvttps2uqq", "avx512dq"}, {"mask.cvtqq2ps", "avx512dq"},
      {"mask.cvtuqq2ps", "avx512dq"}, {"mask.range", "avx512dq"}, {"mask.reduce", "avx512dq"},
      {"mask.fpclass", "avx512dq"}, {"fpclass", "avx512dq"}, {"kadd.b", "avx512dq"},
      {"kadd.w", "avx512dq"}, {"ktestc.b", "avx512dq"}, {"ktestc.w", "avx512dq"},
      {"ktestz.b", "avx512dq"}, {"ktestz.w", "avx512dq"},
      // AVX512CD
      {"conflict", "avx512cd"}, {"broadcastm", "avx512cd"},
      // AVX512_VBMI
      {"permvar.qi", "avx512vbmi"}, {"vpermi2var.qi", "avx512vbmi"}, {"pmultishift.qb", "avx512vbmi"},
      // AVX512_BITALG, AVX512_VP2INTERSECT
      {"vpshufbitqmb", "avx512bitalg"}, {"vp2intersect", "avx512vp2intersect"},
#if LLVM_VERSION_MAJOR >= 23
      // AVX512_BMM (bit matrix multiply), new in the LLVM 23 intrinsic set
      {"vbmac", "avx512bmm"},
#endif
#if LLVM_VERSION_MAJOR < 19
      // AVX512ER / AVX512PF (Xeon Phi); their intrinsics were removed in LLVM 19
      {"exp2", "avx512er"}, {"rcp28", "avx512er"}, {"rsqrt28", "avx512er"},
      {"gatherpf", "avx512pf"}, {"scatterpf", "avx512pf"},
#endif
  };
  // AVX512_VNNI / AVX512_IFMA: the 128/256-bit forms also exist as VEX (AVX-VNNI, AVX-IFMA)
  if (N.starts_with("vpdpbusd") || N.starts_with("vpdpwssd"))
    return VL ? "avx512vnni+avx512vl|avxvnni" : "avx512vnni";
  if (N.starts_with("vpmadd52"))
    return VL ? "avx512ifma+avx512vl|avxifma" : "avx512ifma";
  // compress/expand of bytes/words: AVX512_VBMI2 (overloaded, element size from the mangling)
  std::string F = "avx512f";
  if ((N.starts_with("mask.compress") || N.starts_with("mask.expand")) &&
      (EltBits == 8 || EltBits == 16))
    F = "avx512vbmi2";
  // int64 -> fp conversions with rounding (vcvtqq2pd/ps, vcvtuqq2pd/ps): AVX512DQ
  else if ((N.starts_with("sitofp.round") || N.starts_with("uitofp.round")) &&
           N.contains("i64"))
    F = "avx512dq";
  else
    for (const Fam &Fm : Fams)
      if (N.starts_with(Fm.Prefix)) {
        F = Fm.F;
        break;
      }
  return VL ? F + "+avx512vl" : F;
}

// The feature spec that makes llvm.x86.<Name> legal (Rules[] feature, refined for
// the AVX-512 families).
std::string featureOf(StringRef Name, const Rule *R) {
  if (R && R->C == Cls::Native &&
      (Name.starts_with("avx512.") || Name.starts_with("avx512bf16.")))
    return avx512Feature(Name);
  return R ? R->Feature : "";
}

// A feature that depends on the immediate, not on the name: the SSE cmpps/cmppd/
// cmpss/cmpsd encodings take a 3-bit predicate; predicates 8..31 exist only in the
// VEX encoding (SDM Vol. 2A CMPPS, Table 3-1), so they need AVX. Without AVX the
// backend silently used imm[2:0] (EQ_UQ became EQ_OQ, ...).
const char *immFeature(StringRef Name, const CallInst &CI) {
  if (Name == "sse.cmp.ps" || Name == "sse.cmp.ss" || Name == "sse2.cmp.pd" ||
      Name == "sse2.cmp.sd") {
    auto *C = dyn_cast<ConstantInt>(CI.getArgOperand(2));
    if (OptDbgFpMut == 2)
      return "";
    if (!C || (C->getZExtValue() & 0x18))
      return "avx";
  }
  return "";
}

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
  // set by a lowering that took an opt-in variant of a default lowering (aes-table)
  const char *OptInKey = nullptr;
  std::string OptInReason;
  Value *arg(unsigned I) { return CI.getArgOperand(I); }
  LLVMContext &C() { return M.getContext(); }
};

FixedVectorType *vty(Type *Elt, unsigned N) { return FixedVectorType::get(Elt, N); }
bool constImm(Ctx &X, unsigned Idx, const char *What, uint64_t &V);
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
    Function *F = swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_ssse3_pshuf_b_128);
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
  Function *F = swarog_compat::intrinsicDecl(&X.M, ID);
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
  // (immarg in LLVM 18, so the verifier already rejects a non-constant; kept as a
  // clean diagnostic, never a crash)
  auto *Imm = dyn_cast<ConstantInt>(X.arg(2));
  if (!Imm) {
    X.Err = "mpsadbw: the immediate operand must be a compile-time constant";
    return nullptr;
  }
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
  if (!Sc) { // immarg: unreachable through the verifier; a diagnostic, not a crash
    X.Err = "gather: the scale operand must be a compile-time constant";
    return nullptr;
  }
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

// ---- FMA (SDM Vol. 1 14.5.1 / 14.5.2, Table 14-17 "FMA Numeric Behavior") ----
// r = +-(x*y) +- z with one rounding. NaN rules of the instruction: if any input is
// a NaN the result is that input quieted (Q(x), else Q(y), else Q(z): x the
// multiplicand, y the multiplier, z the addend), never negated by the -(x*y) / -z
// of the form; an invalid operation (inf*0, inf-inf) without NaN input gives the
// QNaN indefinite (sign 1: 0xFFC00000 / 0xFFF8000000000000). For an intrinsic
// fma(a, b, c) = (a*b)+c the lowering takes x = a, y = b, z = c (the operand order
// of the intrinsic definition). The hardware result for two NaN multiplicands also
// depends on which 132/213/231 form the compiler picked (it may swap a and b), so
// native code itself is not stable there; see docs/fixes-2026-12.md.
// The value for non-NaN inputs is computed exactly in integers (fmaSoftHelper), so
// no libm fmaf/fma is needed (freestanding builds link). Negations written as fneg on an operand (clang and Rust
// express fmsub/fnmadd/fnmsub that way, the backend folds them into vfmsub/...) are
// taken as part of the instruction, so a NaN operand keeps its sign.
Value *stripFNeg(IRBuilder<> &B, Value *V, bool &Neg) {
  using namespace PatternMatch;
  if (OptDbgFmaMut == 3)
    return V;
  for (;;) {
    Value *X;
    if (match(V, m_FNeg(m_Value(X)))) {
      Neg = !Neg;
      V = X;
      continue;
    }
    if (auto *EE = dyn_cast<ExtractElementInst>(V))
      if (match(EE->getVectorOperand(), m_FNeg(m_Value(X)))) {
        Neg = !Neg;
        V = B.CreateExtractElement(X, EE->getIndexOperand());
        continue;
      }
    return V;
  }
}

// Exact fused multiply-add of one float/double element, in integers (i128), round to
// nearest even: no libm (fmaf/fma would be missing in a freestanding build) and no
// dependence on the x87 precision. Finite inputs: value = m * 2^E with an integer
// significand m; the product is exact in 106 bits; both terms are normalized to bit
// 125, the smaller one shifted right with a sticky bit (its 20+ zero low bits and the
// 70+ guard bits below the result's 53 make one sticky bit enough), added, normalized
// to bit 127 and rounded once (denormal results: extra right shift; overflow: inf).
// Non-finite inputs: inf/NaN arithmetic of the plain operations (the caller replaces
// every NaN by the instruction's NaN rule).
Function *fmaSoftHelper(Module &M, Type *FT) {
  bool F64 = FT->isDoubleTy();
  std::string Name = F64 ? "swarog.fma.f64" : "swarog.fma.f32";
  if (Function *F = M.getFunction(Name))
    return F;
  LLVMContext &C = M.getContext();
  Function *F = Function::Create(FunctionType::get(FT, {FT, FT, FT}, false),
                                 GlobalValue::InternalLinkage, Name, M);
  F->addFnAttr(Attribute::NoUnwind);
  F->setDoesNotAccessMemory();
  IRBuilder<> B(BasicBlock::Create(C, "entry", F));
  const unsigned W = F64 ? 64 : 32, MB = F64 ? 52 : 23, P = MB + 1;
  const int Bias = F64 ? 1023 : 127, EMax = F64 ? 2047 : 255;
  Type *IW = B.getIntNTy(W), *I128 = B.getIntNTy(128), *I32 = B.getInt32Ty();
  auto K = [&](Type *T, uint64_t V) { return ConstantInt::get(T, V); };
  auto KS = [&](int64_t V) { return ConstantInt::getSigned(I32, V); };
  Value *A = F->getArg(0), *Bv = F->getArg(1), *Cv = F->getArg(2);
  struct Dec { Value *S, *M, *E, *Fin; };
  auto Decode = [&](Value *X) {
    Value *U = B.CreateBitCast(X, IW);
    Value *Ex = B.CreateTrunc(B.CreateLShr(U, K(IW, MB)), I32);
    Ex = B.CreateAnd(Ex, K(I32, EMax));
    Value *Fr = B.CreateAnd(U, K(IW, (uint64_t(1) << MB) - 1));
    Value *EZ = B.CreateICmpEQ(Ex, K(I32, 0));
    Value *Mi = B.CreateSelect(EZ, Fr, B.CreateOr(Fr, K(IW, uint64_t(1) << MB)));
    Value *E = B.CreateSub(B.CreateSelect(EZ, K(I32, 1), Ex), KS(Bias + MB));
    return Dec{B.CreateTrunc(B.CreateLShr(U, K(IW, W - 1)), B.getInt1Ty()),
               B.CreateZExt(Mi, I128), E, B.CreateICmpNE(Ex, K(I32, EMax))};
  };
  Dec DA = Decode(A), DB = Decode(Bv), DC = Decode(Cv);
  Value *Sp = B.CreateXor(DA.S, DB.S), *Sc = DC.S;
  Value *Mp = B.CreateMul(DA.M, DB.M), *Ep = B.CreateAdd(DA.E, DB.E);
  auto Ctlz = [&](Value *V) {
    return B.CreateTrunc(B.CreateBinaryIntrinsic(Intrinsic::ctlz, V, B.getFalse()), I32);
  };
  // normalize to bit 125 (a zero term: N = 0, exponent far below the other term)
  auto Norm = [&](Value *Mv, Value *E, Value *&N, Value *&X) {
    Value *Sh = B.CreateSub(Ctlz(Mv), KS(2));
    Value *Z = B.CreateICmpEQ(Mv, K(I128, 0));
    Sh = B.CreateSelect(Z, KS(0), Sh);
    N = B.CreateShl(Mv, B.CreateZExt(Sh, I128));
    X = B.CreateSub(E, Sh);
  };
  Value *Np, *Xp, *Nc, *Xc;
  Norm(Mp, Ep, Np, Xp);
  Norm(DC.M, DC.E, Nc, Xc);
  Value *PZ = B.CreateICmpEQ(Mp, K(I128, 0)), *CZ = B.CreateICmpEQ(DC.M, K(I128, 0));
  Xp = B.CreateSelect(PZ, B.CreateSub(Xc, KS(400)), Xp);
  Xc = B.CreateSelect(CZ, B.CreateSub(Xp, KS(400)), Xc);
  Value *PBig = B.CreateICmpSGE(Xp, Xc);
  Value *Nb = B.CreateSelect(PBig, Np, Nc), *Ns = B.CreateSelect(PBig, Nc, Np);
  Value *Sb = B.CreateSelect(PBig, Sp, Sc), *Ss = B.CreateSelect(PBig, Sc, Sp);
  Value *Xb = B.CreateSelect(PBig, Xp, Xc);
  Value *D = B.CreateSub(Xb, B.CreateSelect(PBig, Xc, Xp)); // >= 0
  Value *Far = B.CreateICmpSGE(D, KS(127));
  Value *D128 = B.CreateZExt(B.CreateSelect(Far, KS(127), D), I128);
  Value *Lost = B.CreateICmpNE(B.CreateAnd(Ns, B.CreateSub(B.CreateShl(K(I128, 1), D128), K(I128, 1))),
                               K(I128, 0));
  if (OptDbgFmaMut == 5) // MUTATION TEST ONLY: drop the sticky bit (wrong rounding)
    Lost = B.getFalse();
  Value *NsS = B.CreateOr(B.CreateLShr(Ns, D128), B.CreateZExt(Lost, I128));
  NsS = B.CreateSelect(Far, OptDbgFmaMut == 5 ? K(I128, 0)
                                               : B.CreateZExt(B.CreateICmpNE(Ns, K(I128, 0)), I128),
                       NsS);
  Value *Same = B.CreateICmpEQ(Sb, Ss);
  Value *BGe = B.CreateICmpUGE(Nb, NsS);
  Value *S = B.CreateSelect(Same, B.CreateAdd(Nb, NsS),
                            B.CreateSelect(BGe, B.CreateSub(Nb, NsS), B.CreateSub(NsS, Nb)));
  Value *Sign = B.CreateSelect(Same, Sb, B.CreateSelect(BGe, Sb, Ss));
  Value *SZ = B.CreateICmpEQ(S, K(I128, 0));
  // normalize to bit 127; exponent of the leading bit T = X + 127
  Value *Lz = B.CreateSelect(SZ, KS(0), Ctlz(S));
  S = B.CreateShl(S, B.CreateZExt(Lz, I128));
  Value *Be = B.CreateAdd(B.CreateSub(Xb, Lz), KS(127 + Bias));
  Value *Den = B.CreateICmpSLT(Be, KS(1));
  Value *Sh = B.CreateAdd(KS(128 - P), B.CreateSelect(Den, B.CreateSub(KS(1), Be), KS(0)));
  Be = B.CreateSelect(Den, KS(1), Be);
  Value *ShC = B.CreateZExt(B.CreateSelect(B.CreateICmpSGT(Sh, KS(127)), KS(127), Sh), I128);
  Value *Q = B.CreateLShr(S, ShC);
  Value *Rem = B.CreateAnd(S, B.CreateSub(B.CreateShl(K(I128, 1), ShC), K(I128, 1)));
  Value *Half = B.CreateShl(K(I128, 1), B.CreateSub(ShC, K(I128, 1)));
  Value *Up = B.CreateOr(B.CreateICmpUGT(Rem, Half),
                         B.CreateAnd(B.CreateICmpEQ(Rem, Half),
                                     B.CreateICmpNE(B.CreateAnd(Q, K(I128, 1)), K(I128, 0))));
  // shift >= 128: everything is below the smallest denormal's half, except S > 2^127 at 128
  Value *Sh128 = B.CreateICmpEQ(Sh, KS(128)), *ShHuge = B.CreateICmpSGT(Sh, KS(127));
  APInt Top = APInt::getOneBitSet(128, 127);
  Up = B.CreateSelect(ShHuge, B.CreateAnd(Sh128, B.CreateICmpUGT(S, ConstantInt::get(I128, Top))), Up);
  Q = B.CreateSelect(ShHuge, K(I128, 0), Q);
  Value *Bits = B.CreateAdd(B.CreateShl(B.CreateZExt(B.CreateSub(Be, KS(1)), IW), K(IW, MB)),
                            B.CreateAdd(B.CreateTrunc(Q, IW), B.CreateZExt(Up, IW)));
  Value *Inf = K(IW, uint64_t(EMax) << MB);
  Bits = B.CreateSelect(B.CreateICmpSGE(Be, KS(EMax)), Inf, Bits);
  Bits = B.CreateSelect(SZ, K(IW, 0), Bits);
  Value *SignF = B.CreateSelect(SZ, B.CreateAnd(Sp, Sc), Sign);
  Bits = B.CreateOr(Bits, B.CreateShl(B.CreateZExt(SignF, IW), K(IW, W - 1)));
  Value *Fin = B.CreateBitCast(Bits, FT);
  // non-finite inputs: plain arithmetic gives inf / NaN correctly, except a finite
  // product that overflows against an infinite addend (the exact result is the addend)
  Value *AllFin = B.CreateAnd(DA.Fin, B.CreateAnd(DB.Fin, DC.Fin));
  Value *Plain = B.CreateFAdd(B.CreateFMul(A, Bv), Cv);
  Value *COnly = B.CreateAnd(B.CreateAnd(DA.Fin, DB.Fin), B.CreateNot(DC.Fin));
  Plain = B.CreateSelect(COnly, Cv, Plain);
  B.CreateRet(B.CreateSelect(AllFin, Fin, Plain));
  return F;
}

// ---- f32 FMA by rounding to odd in double ------------------------------------
// Method of S. Boldo and G. Melquiond, "Emulation of FMA and correctly rounded sums:
// proved algorithms using rounding to odd", IEEE Trans. Computers 57(4), 2008: if
// the exact value is first rounded to odd at a precision of at least 2p+2 bits and
// that result is then rounded to nearest at p bits, the final result is the
// correctly rounded one. Here p = 24 and the intermediate format is double (53 bits):
//  1. a*b in double is exact (24+24 <= 53 bits; exponents -298..+256, far inside
//     the normal double range, so no overflow or underflow);
//  2. s = p+c rounded to nearest, e = the exact error of that addition by the
//     TwoSum algorithm (Knuth / Moller; six additions, no ordering of the operands,
//     error-free under round to nearest when nothing overflows);
//  3. s is the nearest double; if e != 0 and s is even, the round-to-odd value is
//     the neighbour of s on the side of e: bit pattern +1 when e has the sign of s,
//     -1 otherwise (valid across binade boundaries: s != 0 whenever e != 0, since
//     p and c are multiples of 2^-298 and their sum cannot round to zero);
//  4. one fptrunc to float: round to nearest even of the round-to-odd value, so
//     denormal results, overflow to infinity and the signed zero of an exact zero
//     sum (+0, or -0 when both terms are -0) come out as from a fused operation.
// Non-finite inputs: s and e become inf/NaN; the test "e != 0" is ordered (fcmp
// one), so a NaN error leaves s untouched and the caller's NaN rules decide.
// Assumptions: the double operations are SSE2 (x87 extended precision breaks TwoSum;
// the caller checks the target) and MXCSR.RC is round to nearest (TwoSum needs it;
// the integer helper always rounds to nearest even as well).
Value *fmaOddBody(IRBuilder<> &B, Value *A, Value *Bv, Value *C) {
  Type *Ty = A->getType();
  Type *DT = B.getDoubleTy(), *IT = B.getInt64Ty();
  if (auto *VT = dyn_cast<FixedVectorType>(Ty)) {
    DT = vty(DT, VT->getNumElements());
    IT = vty(IT, VT->getNumElements());
  }
  Value *A64 = B.CreateFPExt(A, DT), *B64 = B.CreateFPExt(Bv, DT), *C64 = B.CreateFPExt(C, DT);
  Value *P = B.CreateFMul(A64, B64); // exact
  Value *S = B.CreateFAdd(P, C64);
  // TwoSum: E = (p - (s - bb)) + (c - bb) with bb = s - p
  Value *Bb = B.CreateFSub(S, P);
  Value *Da = B.CreateFSub(P, B.CreateFSub(S, Bb)), *Db = B.CreateFSub(C64, Bb);
  Value *E = OptDbgFmaMut == 7 ? Da // MUTATION TEST ONLY: TwoSum without its (c - bb) term
                               : B.CreateFAdd(Da, Db);
  Value *SI = B.CreateBitCast(S, IT);
  Value *One = ConstantInt::get(IT, 1), *Zero = Constant::getNullValue(IT);
  Value *Inexact = B.CreateFCmpONE(E, Constant::getNullValue(DT));
  Value *Even = B.CreateICmpEQ(B.CreateAnd(SI, One), Zero);
  Value *SameSign = B.CreateICmpSGE(B.CreateXor(SI, B.CreateBitCast(E, IT)), Zero);
  Value *Odd = OptDbgFmaMut == 8 ? B.CreateOr(SI, One) // MUTATION TEST ONLY
                                 : B.CreateAdd(SI, B.CreateSelect(SameSign, One, Constant::getAllOnesValue(IT)));
  Value *RO = OptDbgFmaMut == 6 ? SI // MUTATION TEST ONLY: no round-to-odd fix-up
                                : B.CreateSelect(B.CreateAnd(Inexact, Even), Odd, SI);
  return B.CreateFPTrunc(B.CreateBitCast(RO, DT), Ty);
}

// Function attributes under which the backend may treat FP arithmetic as real
// arithmetic (reassociate, assume no NaN/inf); TwoSum would then fold to e = 0.
bool looseFPFunction(const Function &F) {
  for (const char *A : {"unsafe-fp-math", "no-nans-fp-math", "no-infs-fp-math",
                        "no-signed-zeros-fp-math", "approx-func-fp-math"})
    if (F.getFnAttribute(A).getValueAsString() == "true")
      return true;
  return false;
}

// The round-to-odd sequence is emitted inline (vector IR, legalized to SSE2 pairs);
// in a function with loose FP attributes it goes into a separate noinline function
// without them (the instructions themselves never carry fast-math flags).
Value *fmaOdd(IRBuilder<> &B, Module &M, Value *A, Value *Bv, Value *C) {
  Function *Caller = B.GetInsertBlock()->getParent();
  if (!looseFPFunction(*Caller))
    return fmaOddBody(B, A, Bv, C);
  Type *Ty = A->getType();
  std::string Name = "swarog.fma.f32.odd";
  if (auto *VT = dyn_cast<FixedVectorType>(Ty))
    Name += ".v" + std::to_string(VT->getNumElements());
  Function *F = M.getFunction(Name);
  if (!F) {
    F = Function::Create(FunctionType::get(Ty, {Ty, Ty, Ty}, false),
                         GlobalValue::InternalLinkage, Name, M);
    F->addFnAttr(Attribute::NoUnwind);
    F->addFnAttr(Attribute::NoInline);
    F->setDoesNotAccessMemory();
    IRBuilder<> HB(BasicBlock::Create(M.getContext(), "entry", F));
    HB.CreateRet(fmaOddBody(HB, F->getArg(0), F->getArg(1), F->getArg(2)));
  }
  return B.CreateCall(F, {A, Bv, C});
}

// Exact f32 implementation: round to odd in double (fast) where the function's
// effective target has SSE2, else the integer helper. -swarog-fma-impl / $SWAROG_FMA_IMPL
// (int | odd) force one of them (tests, benchmarks).
bool fmaUseOdd(const TargetInfo &T) {
  std::string Impl = OptFmaImpl;
  if (Impl.empty())
    if (const char *E = std::getenv("SWAROG_FMA_IMPL"))
      Impl = E;
  if (Impl == "int")
    return false;
  if (Impl == "odd")
    return true;
  return T.has("sse2");
}

Value *fmaSoft(IRBuilder<> &B, Module &M, const TargetInfo &T, Value *A, Value *Bv, Value *C) {
  Type *Ty = A->getType();
  if (Ty->getScalarType()->isFloatTy() && fmaUseOdd(T))
    return fmaOdd(B, M, A, Bv, C);
  Function *H = fmaSoftHelper(M, Ty->getScalarType());
  if (!Ty->isVectorTy())
    return B.CreateCall(H, {A, Bv, C});
  Value *R = PoisonValue::get(Ty);
  for (unsigned I = 0, N = asVec(Ty)->getNumElements(); I < N; ++I) {
    Value *Ix = B.getInt32(I);
    R = B.CreateInsertElement(R, B.CreateCall(H, {B.CreateExtractElement(A, Ix),
                                                  B.CreateExtractElement(Bv, Ix),
                                                  B.CreateExtractElement(C, Ix)}), Ix);
  }
  return R;
}

// Opt-in "fma-unfused": multiply, then add (two roundings, like a target without FMA
// compiling a*b+c). NOT the fused result: it differs whenever the product is inexact.
const char *const FmaUnfusedKey = "fma-unfused";
const char *const FmaUnfusedReason =
    "the fused multiply-add becomes a multiply and an add (two roundings): results differ "
    "from FMA hardware in the last bits, more under cancellation";
bool allowedKey(StringRef Key);

// NegC: one flag per element (fmaddsub/fmsubadd differ per element) or one flag.
Value *fmaHw(IRBuilder<> &B, Module &M, const TargetInfo &T, Value *A, Value *Bv, Value *C,
             bool NegP, ArrayRef<bool> NegC) {
  Type *Ty = A->getType();
  Type *ST = Ty->getScalarType();
  unsigned W = ST->getPrimitiveSizeInBits();
  unsigned N = Ty->isVectorTy() ? asVec(Ty)->getNumElements() : 1;
  Type *IT = Ty->isVectorTy() ? (Type *)vty(B.getIntNTy(W), N) : B.getIntNTy(W);
  Value *Cs;
  bool AllSame = llvm::all_of(NegC, [&](bool F) { return F == NegC[0]; });
  if (AllSame)
    Cs = NegC[0] ? B.CreateFNeg(C) : C;
  else {
    SmallVector<int, 16> Mk;
    for (unsigned I = 0; I < N; ++I)
      Mk.push_back(NegC[I] ? (int)(N + I) : (int)I);
    Cs = B.CreateShuffleVector(C, B.CreateFNeg(C), Mk);
  }
  Value *An = NegP ? B.CreateFNeg(A) : A;
  if (OptDbgFmaMut == 1) // the old lowering: llvm.fma (libm), no NaN rules
    return B.CreateIntrinsic(Intrinsic::fma, {Ty}, {An, Bv, Cs});
  Value *R = allowedKey(FmaUnfusedKey) ? B.CreateFAdd(B.CreateFMul(An, Bv), Cs)
                                       : fmaSoft(B, M, T, An, Bv, Cs);
  APInt Q = APInt::getOneBitSet(W, W == 32 ? 22 : 51);
  APInt Def = APInt::getHighBitsSet(W, W == 32 ? 10 : 13); // sign, exponent, quiet bit
  if (OptDbgFmaMut == 4)
    Def.clearBit(W - 1);
  Constant *QC = ConstantInt::get(IT, Q), *DefC = ConstantInt::get(IT, Def);
  Value *NA = B.CreateFCmpUNO(A, A), *NB = B.CreateFCmpUNO(Bv, Bv), *NC = B.CreateFCmpUNO(C, C);
  Value *IA = B.CreateOr(B.CreateBitCast(A, IT), QC);
  Value *IB = B.CreateOr(B.CreateBitCast(Bv, IT), QC);
  Value *IC = B.CreateOr(B.CreateBitCast(C, IT), QC);
  Value *NaNIn = OptDbgFmaMut == 2 ? B.CreateSelect(NB, IB, B.CreateSelect(NA, IA, IC))
                                   : B.CreateSelect(NA, IA, B.CreateSelect(NB, IB, IC));
  Value *Any = B.CreateOr(NA, B.CreateOr(NB, NC));
  Value *Out = B.CreateSelect(B.CreateFCmpUNO(R, R), DefC, B.CreateBitCast(R, IT));
  return B.CreateBitCast(B.CreateSelect(Any, NaNIn, Out), Ty);
}

// llvm.fma / llvm.fmuladd in a function compiled for FMA (vfmadd/vfmsub/vfnmadd/vfnmsub)
Value *lowerFmaGeneric(IRBuilder<> &B, Module &M, const TargetInfo &T, CallInst &CI) {
  bool NA = false, NB = false, NC = false;
  Value *A = stripFNeg(B, CI.getArgOperand(0), NA);
  Value *Bv = stripFNeg(B, CI.getArgOperand(1), NB);
  Value *C = stripFNeg(B, CI.getArgOperand(2), NC);
  return fmaHw(B, M, T, A, Bv, C, NA != NB, {NC});
}

// fmaddsub (even elements a*b-c, odd a*b+c); fmsubadd is fmaddsub(a, b, -c) in
// clang and Rust. AVX-512 forms carry a rounding operand: only 4 (current
// direction) has the same meaning as the VEX form.
Value *lowerFmaAddSub(Ctx &X) {
  if (X.CI.arg_size() > 3) {
    uint64_t Rc;
    if (!constImm(X, 3, "vfmaddsub", Rc))
      return nullptr;
    if (Rc != 4) {
      X.Err = "embedded rounding (rounding operand " + std::to_string(Rc) +
              ", not 4 = current direction) is not implemented";
      return nullptr;
    }
  }
  bool NA = false, NB = false, NC = false;
  Value *A = stripFNeg(X.B, X.arg(0), NA);
  Value *Bv = stripFNeg(X.B, X.arg(1), NB);
  Value *C = stripFNeg(X.B, X.arg(2), NC);
  unsigned N = nelts(A);
  SmallVector<bool, 16> Neg;
  for (unsigned I = 0; I < N; ++I)
    Neg.push_back((I % 2 == 0) != NC);
  if (allowedKey(FmaUnfusedKey)) {
    X.OptInKey = FmaUnfusedKey;
    X.OptInReason = FmaUnfusedReason;
  }
  return fmaHw(X.B, X.M, X.T, A, Bv, C, NA != NB, Neg);
}

// avx512.vfmadd.ps.512 / pd.512 / f32 / f64 with a rounding operand
Value *lowerFmaRound(Ctx &X) {
  uint64_t Rc;
  if (!constImm(X, 3, "vfmadd", Rc))
    return nullptr;
  if (Rc != 4) {
    X.Err = "embedded rounding (rounding operand " + std::to_string(Rc) +
            ", not 4 = current direction) is not implemented";
    return nullptr;
  }
  bool NA = false, NB = false, NC = false;
  Value *A = stripFNeg(X.B, X.arg(0), NA);
  Value *Bv = stripFNeg(X.B, X.arg(1), NB);
  Value *C = stripFNeg(X.B, X.arg(2), NC);
  if (allowedKey(FmaUnfusedKey)) {
    X.OptInKey = FmaUnfusedKey;
    X.OptInReason = FmaUnfusedReason;
  }
  return fmaHw(X.B, X.M, X.T, A, Bv, C, NA != NB, {NC});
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
  if (!X.T.has("sse2")) {
    X.Err = "the lowering of cvtps2dq needs SSE2 (cvtps2dq) on the target";
    return nullptr;
  }
  Value *A = X.arg(0);
  SmallVector<int, 4> Lo = {0, 1, 2, 3}, Hi = {4, 5, 6, 7};
  SmallVector<int, 8> Cat = {0, 1, 2, 3, 4, 5, 6, 7};
  Function *F = swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_sse2_cvtps2dq);
  Value *R0 = B.CreateCall(F, {shuf(B, A, A, Lo)});
  Value *R1 = B.CreateCall(F, {shuf(B, A, A, Hi)});
  return shuf(B, R0, R1, Cat);
}

// vcvtps2ph (SDM Vol. 2C VCVTPS2PH, Table 1-1 "Immediate Byte Encoding for 16-bit
// Floating-Point Conversion Instructions"): imm[1:0] = rounding (00 nearest even,
// 01 down, 10 up, 11 truncate) when imm[2] = 0; imm[2] = 1 takes the rounding from
// MXCSR.RC (bits 14:13, same encoding); imm[7:3] ignored. Underflow gives
// denormals, MXCSR.FTZ is ignored. NaN: quieted, payload truncated to its top bits.
// Done in integers per element (no fptrunc: a half conversion libcall may itself
// follow MXCSR.RC, which would break the static modes; and none is needed).
// Value of a finite input: m * 2^(E-150), m = 24-bit significand.
Value *cvtPs2PhInt(IRBuilder<> &B, Value *A, Value *Mode) {
  unsigned N = nelts(A);
  Type *I32V = vty(B.getInt32Ty(), N), *I64V = vty(B.getInt64Ty(), N);
  auto C32 = [&](uint32_t V) { return ConstantInt::get(I32V, V); };
  auto C64 = [&](uint64_t V) { return ConstantInt::get(I64V, V); };
  Value *U = B.CreateBitCast(A, I32V);
  Value *S = B.CreateLShr(U, C32(31));
  Value *E = B.CreateAnd(B.CreateLShr(U, C32(23)), C32(0xFF));
  Value *F = B.CreateAnd(U, C32(0x7FFFFF));
  Value *EZ = B.CreateICmpEQ(E, C32(0));
  Value *M = B.CreateSelect(EZ, F, B.CreateOr(F, C32(0x800000)));
  Value *Eb = B.CreateSelect(EZ, C32(1), E);
  // exponent of the leading bit: T = Eb - 127 - (ctlz(m) - 8)
  Value *Lz = B.CreateSub(B.CreateBinaryIntrinsic(Intrinsic::ctlz, M, B.getFalse()), C32(8));
  Value *T = B.CreateSub(B.CreateSub(Eb, C32(127)), Lz);
  Value *He = B.CreateAdd(T, C32(15)); // biased half exponent (<= 0: denormal)
  Value *Sub = B.CreateICmpSLT(He, C32(1));
  // drop the bits below the result's lsb: lsb exponent max(T-10, -24) vs Eb-150
  Value *LsbExp = B.CreateSelect(Sub, C32((uint32_t)-24), B.CreateSub(T, C32(10)));
  Value *Sh = B.CreateSub(LsbExp, B.CreateSub(Eb, C32(150)));
  Sh = B.CreateSelect(B.CreateICmpSGT(Sh, C32(40)), C32(40), Sh); // all bits are below half
  Value *Sh64 = B.CreateZExt(Sh, I64V), *M64 = B.CreateZExt(M, I64V);
  Value *Q = B.CreateLShr(M64, Sh64);
  Value *Rem = B.CreateAnd(M64, B.CreateSub(B.CreateShl(C64(1), Sh64), C64(1)));
  Value *Half = B.CreateShl(C64(1), B.CreateSub(Sh64, C64(1)));
  Value *Inexact = B.CreateICmpNE(Rem, C64(0));
  Value *Md = B.CreateVectorSplat(N, Mode);
  auto IsMode = [&](uint32_t K) { return B.CreateICmpEQ(Md, C32(K)); };
  Value *Neg = B.CreateICmpNE(S, C32(0));
  Value *RneUp = B.CreateOr(B.CreateICmpUGT(Rem, Half),
                            B.CreateAnd(B.CreateICmpEQ(Rem, Half),
                                        B.CreateICmpNE(B.CreateAnd(Q, C64(1)), C64(0))));
  Value *Up = B.CreateSelect(IsMode(0), RneUp,
              B.CreateSelect(IsMode(1), B.CreateAnd(Neg, Inexact),
              B.CreateSelect(IsMode(2), B.CreateAnd(B.CreateNot(Neg), Inexact),
                             ConstantInt::getFalse(vty(B.getInt1Ty(), N)))));
  // (he-1) << 10 + q (+ the implicit bit carries into the exponent field)
  Value *HeEff = B.CreateSelect(Sub, C32(1), He);
  Value *Hb = B.CreateAdd(B.CreateAdd(B.CreateShl(B.CreateSub(HeEff, C32(1)), C32(10)),
                                      B.CreateTrunc(Q, I32V)),
                          B.CreateZExt(Up, I32V));
  Value *ToInf = B.CreateOr(IsMode(0), B.CreateOr(B.CreateAnd(IsMode(2), B.CreateNot(Neg)),
                                                  B.CreateAnd(IsMode(1), Neg)));
  Hb = B.CreateSelect(B.CreateICmpUGE(Hb, C32(0x7C00)),
                      B.CreateSelect(ToInf, C32(0x7C00), C32(0x7BFF)), Hb);
  Hb = B.CreateSelect(B.CreateICmpEQ(M, C32(0)), C32(0), Hb); // +-0
  Value *IsMax = B.CreateICmpEQ(E, C32(0xFF));
  Value *NanBits = B.CreateOr(C32(0x7E00), B.CreateLShr(F, C32(13)));
  Value *Special = B.CreateSelect(B.CreateICmpNE(F, C32(0)), NanBits, C32(0x7C00));
  Hb = B.CreateSelect(IsMax, Special, Hb);
  Value *R = B.CreateOr(B.CreateShl(S, C32(15)), Hb);
  return B.CreateTrunc(R, vty(B.getInt16Ty(), N));
}

Value *lowerCvtPs2Ph(Ctx &X) {
  IRBuilder<> &B = X.B;
  uint64_t Imm;
  if (!constImm(X, 1, "vcvtps2ph", Imm))
    return nullptr;
  Value *Mode;
  if (Imm & 4) {
    // MXCSR.RC at run time. MXCSR exists only with SSE.
    if (!X.T.has("sse")) {
      X.Err = "vcvtps2ph imm8 bit 2 (rounding from MXCSR.RC) needs MXCSR, and the target has no SSE";
      return nullptr;
    }
    Function *F = X.CI.getFunction();
    IRBuilder<> EB(&*F->getEntryBlock().getFirstInsertionPt());
    AllocaInst *Slot = EB.CreateAlloca(B.getInt32Ty(), nullptr, "swarog.mxcsr");
    B.CreateCall(swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_sse_stmxcsr), {Slot});
    Value *Csr = B.CreateLoad(B.getInt32Ty(), Slot);
    Mode = B.CreateAnd(B.CreateLShr(Csr, 13), 3);
    if (OptDbgFpMut == 3)
      Mode = B.getInt32(0);
  } else {
    Mode = B.getInt32(OptDbgFpMut == 4 ? 0 : Imm & 3);
  }
  Value *A = X.arg(0);
  unsigned N = nelts(A);
  Value *I = cvtPs2PhInt(B, A, Mode);
  if (N == 8)
    return I;
  SmallVector<int, 8> M = {0, 1, 2, 3, 4, 4, 4, 4};
  return shuf(B, I, Constant::getNullValue(I->getType()), M);
}

// cmpps/cmppd/cmpss/cmpsd with the AVX predicate immediate (SDM Vol. 2A CMPPS,
// Table 3-1 "Comparison Predicate for CMPPD and CMPPS Instructions"). imm[4:0]
// selects one of 32 predicates; imm[4] only changes QNaN signalling (exceptions are
// not modelled), so predicate k and k+16 give the same mask. The legacy SSE
// encoding has imm[2:0] only: a predicate >= 8 needs AVX (see immFeature()).
// Result: all ones / all zeros per element. Scalar forms: element 0 is the mask,
// the upper elements come from the first operand.
const CmpInst::Predicate CmpPred[16] = {
    CmpInst::FCMP_OEQ,   CmpInst::FCMP_OLT, CmpInst::FCMP_OLE, CmpInst::FCMP_UNO,  // 0-3
    CmpInst::FCMP_UNE,   CmpInst::FCMP_UGE, CmpInst::FCMP_UGT, CmpInst::FCMP_ORD,  // 4-7
    CmpInst::FCMP_UEQ,   CmpInst::FCMP_ULT, CmpInst::FCMP_ULE, CmpInst::FCMP_FALSE, // 8-11
    CmpInst::FCMP_ONE,   CmpInst::FCMP_OGE, CmpInst::FCMP_OGT, CmpInst::FCMP_TRUE}; // 12-15

Value *lowerCmpFp(Ctx &X, bool Scalar) {
  IRBuilder<> &B = X.B;
  uint64_t Imm;
  if (!constImm(X, 2, "cmp", Imm))
    return nullptr;
  CmpInst::Predicate P = CmpPred[Imm & 15];
  if (OptDbgFpMut == 1) // MUTATION TEST ONLY: the bug this fixes (imm reduced to imm[2:0])
    P = CmpPred[Imm & 7];
  Value *A = X.arg(0), *Bv = X.arg(1);
  FixedVectorType *VT = asVec(A->getType());
  Type *IT = B.getIntNTy(VT->getScalarSizeInBits());
  if (Scalar) {
    Value *C = B.CreateFCmp(P, B.CreateExtractElement(A, B.getInt32(0)),
                            B.CreateExtractElement(Bv, B.getInt32(0)));
    Value *M = B.CreateBitCast(B.CreateSExt(C, IT), VT->getElementType());
    return B.CreateInsertElement(A, M, B.getInt32(0));
  }
  Value *C = B.CreateFCmp(P, A, Bv);
  return B.CreateBitCast(B.CreateSExt(C, vty(IT, VT->getNumElements())), VT);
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
  B.CreateCall(swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_sse2_lfence));
  Value *Tsc = B.CreateCall(swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_rdtsc));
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

// LLVM 23+: generic llvm.pdep / llvm.pext on i32 / i64 (BMI2 semantics). 0 = no,
// 1 = pdep, 2 = pext. Other widths and vectors are left to LLVM's own expansion.
int genericPdepPext(const CallInst &CI) {
#if LLVM_VERSION_MAJOR >= 23
  const Function *Callee = CI.getCalledFunction();
  if (!Callee)
    return 0;
  Intrinsic::ID ID = Callee->getIntrinsicID();
  if (ID != Intrinsic::pdep && ID != Intrinsic::pext)
    return 0;
  Type *Ty = CI.getType();
  if (!Ty->isIntegerTy(32) && !Ty->isIntegerTy(64))
    return 0;
  return ID == Intrinsic::pdep ? 1 : 2;
#else
  (void)CI;
  return 0;
#endif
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

// ---- AES / PCLMULQDQ / SHA (stage 4) -------------------------------------------
// Every function below is a "crypto helper": an out-of-line function that
// holds the whole computation, so that (a) the code is emitted once per
// translation unit (linkonce_odr + hidden, like the BMI helpers), and (b) the
// constant-time checker (swarogCtCheck) has a well defined unit to analyse.
// Design rule: the data path contains NO data-dependent branch and NO
// data-dependent memory address (the only exception is the opt-in "aes-table"
// variant, which the checker flags on purpose).
//
// State layout: AES / PCLMUL operands are <2 x i64> (the clang type of __m128i);
// byte i of the block is byte i of the vector in memory order, exactly as for
// the instructions. SHA operands are <4 x i32>.

bool allowedKey(StringRef Key);

Function *cryptoHelper(Module &M, StringRef Name, FunctionType *FT,
                       ArrayRef<const char *> ArgNames,
                       function_ref<void(IRBuilder<> &, Function *)> Body) {
  if (Function *F = M.getFunction(Name))
    return F;
  Function *F = Function::Create(FT, GlobalValue::LinkOnceODRLinkage, Name, &M);
  F->setVisibility(GlobalValue::HiddenVisibility); // see bitHelper: not internal
  F->setComdat(M.getOrInsertComdat(Name));
  F->addFnAttr(Attribute::NoUnwind);
  F->addFnAttr(Attribute::NoInline);
  F->addFnAttr(Attribute::NoRecurse);
  F->addFnAttr(Attribute::WillReturn);
  F->setDoesNotAccessMemory();
  unsigned I = 0;
  for (Argument &A : F->args())
    A.setName(ArgNames[I++]);
  BasicBlock *BB = BasicBlock::Create(M.getContext(), "entry", F);
  IRBuilder<> B(BB);
  Body(B, F);
  return F;
}

FixedVectorType *v2i64(LLVMContext &C) { return FixedVectorType::get(Type::getInt64Ty(C), 2); }
FixedVectorType *v4i32(LLVMContext &C) { return FixedVectorType::get(Type::getInt32Ty(C), 4); }

Constant *splat2(LLVMContext &C, uint64_t V) {
  return ConstantVector::getSplat(ElementCount::getFixed(2),
                                  ConstantInt::get(Type::getInt64Ty(C), V));
}

// Constant byte permutation of a 128-bit value: out[i] = in[Mask[i]].
Value *bytePerm(IRBuilder<> &B, Value *V, ArrayRef<int> Mask) {
  Value *Y = B.CreateBitCast(V, vty(B.getInt8Ty(), 16));
  Y = B.CreateShuffleVector(Y, Mask);
  return B.CreateBitCast(Y, V->getType());
}

// FIPS-197 state byte index = 4*column + row.
// 1 = ShiftRows (row r rotated left by r columns), 0 = InvShiftRows.
void shiftRowsMask(bool Fwd, int Out[16]) {
  for (int C = 0; C < 4; ++C)
    for (int R = 0; R < 4; ++R)
      Out[4 * C + R] = Fwd ? 4 * ((C + R) % 4) + R : 4 * ((C - R + 4) % 4) + R;
}

// Each byte of V is rotated within its column: out[4c+r] = in[4c + (r+K)%4].
Value *colRot(IRBuilder<> &B, Value *V, int K) {
  int M[16];
  for (int C = 0; C < 4; ++C)
    for (int R = 0; R < 4; ++R)
      M[4 * C + R] = 4 * C + (R + K) % 4;
  return bytePerm(B, V, M);
}

// xtime on all 16 bytes at once, no table, no branch.
Value *xtime16(IRBuilder<> &B, Value *V) {
  LLVMContext &C = B.getContext();
  Value *Hi = B.CreateAnd(B.CreateLShr(V, splat2(C, 7)), splat2(C, 0x0101010101010101ull));
  Value *Sh = B.CreateAnd(B.CreateShl(V, splat2(C, 1)), splat2(C, 0xFEFEFEFEFEFEFEFEull));
  // Hi * 0x1b == Hi ^ Hi<<1 ^ Hi<<3 ^ Hi<<4 (Hi is 0/1 per byte: no carries)
  Value *Red = B.CreateXor(B.CreateXor(Hi, B.CreateShl(Hi, splat2(C, 1))),
                           B.CreateXor(B.CreateShl(Hi, splat2(C, 3)), B.CreateShl(Hi, splat2(C, 4))));
  return B.CreateXor(Sh, Red);
}

// MixColumns: out_r = 2 a_r ^ 3 a_{r+1} ^ a_{r+2} ^ a_{r+3}
Value *mixColumns(IRBuilder<> &B, Value *A) {
  Value *R1 = colRot(B, A, 1), *R2 = colRot(B, A, 2), *R3 = colRot(B, A, 3);
  Value *T = xtime16(B, B.CreateXor(A, R1));
  return B.CreateXor(B.CreateXor(T, R1), B.CreateXor(R2, R3));
}

// InvMixColumns = MixColumns after a pre-step (Daemen/Rijmen, "The Design of Rijndael" 4.1.3):
// a_r ^= 4 (a_r ^ a_{r+2}).
Value *invMixColumns(IRBuilder<> &B, Value *A) {
  Value *T = xtime16(B, xtime16(B, B.CreateXor(A, colRot(B, A, 2))));
  return mixColumns(B, B.CreateXor(A, T));
}

// ---- the S-box: Boyar-Peralta circuit ---------------------------------------
// J. Boyar and R. Peralta, "A small depth-16 circuit for the AES S-box", IFIP SEC
// 2012 (IFIP AICT 376, pp. 287-298): 128 gates (34 AND, 94 XOR/XNOR),
// depth 16. The gate list was written out from the published circuit (the same
// circuit is used by BearSSL's aes_ct, MIT licensed; no BearSSL code was copied).
// U0..U7 is the input byte MSB first, S0..S7 the output MSB first. A "wire" is a
// <2 x i64> that holds ONE bit per byte (bit 0 of each of the 16 bytes, all
// other bits zero), so every gate acts on all 16 bytes of the block at once, and
// XNOR is XOR with the constant 0x0101.. The tests compare the result with the
// hardware instruction for all 256 inputs (aesenclast / aesdeclast, zero key) and
// with random blocks; the S-box is also checked against its definition.
Value *sboxBP(IRBuilder<> &B, Value *Vin, int Mut) {
  LLVMContext &C = B.getContext();
  Constant *One = splat2(C, 0x0101010101010101ull);
  auto X = [&](Value *A, Value *Bv) { return B.CreateXor(A, Bv); };
  auto A = [&](Value *Av, Value *Bv) { return B.CreateAnd(Av, Bv); };
  auto N = [&](Value *Av, Value *Bv) { return B.CreateXor(B.CreateXor(Av, Bv), One); };
  Value *U[8]; // U[0] is the MSB (bit 7)
  for (int I = 0; I < 8; ++I)
    U[I] = B.CreateAnd(B.CreateLShr(Vin, splat2(C, 7 - I)), One);
  Value *U0 = U[0], *U1 = U[1], *U2 = U[2], *U3 = U[3], *U4 = U[4], *U5 = U[5], *U6 = U[6], *U7 = U[7];
  // top linear layer
  Value *T1 = X(U0, U3), *T2 = X(U0, U5), *T3 = X(U0, U6), *T4 = X(U3, U5), *T5 = X(U4, U6);
  Value *T6 = X(T1, T5), *T7 = X(U1, U2), *T8 = X(U7, T6), *T9 = X(U7, T7), *T10 = X(T6, T7);
  Value *T11 = X(U1, U5), *T12 = X(U2, U5), *T13 = X(T3, T4), *T14 = X(T6, T11), *T15 = X(T5, T11);
  Value *T16 = X(T5, T12), *T17 = X(T9, T16), *T18 = X(U3, U7), *T19 = X(T7, T18), *T20 = X(T1, T19);
  Value *T21 = X(U6, U7), *T22 = X(T7, T21), *T23 = X(T2, T22), *T24 = X(T2, T10), *T25 = X(T20, T17);
  Value *T26 = X(T3, T16), *T27 = X(T1, T12);
  // shared non-linear middle
  Value *M1 = A(T13, T6), *M2 = A(T23, T8), *M3 = X(T14, M1), *M4 = A(T19, U7), *M5 = X(M4, M1);
  Value *M6 = A(T3, T16), *M7 = A(T22, T9), *M8 = X(T26, M6), *M9 = A(T20, T17), *M10 = X(M9, M6);
  Value *M11 = A(T1, T15), *M12 = A(T4, T27), *M13 = X(M12, M11), *M14 = A(T2, T10), *M15 = X(M14, M11);
  Value *M16 = X(M3, M2), *M17 = X(M5, T24), *M18 = X(M8, M7), *M19 = X(M10, M15), *M20 = X(M16, M13);
  Value *M21 = X(M17, M15), *M22 = X(M18, M13), *M23 = X(M19, T25), *M24 = X(M22, M23), *M25 = A(M22, M20);
  Value *M26 = X(M21, M25), *M27 = X(M20, M21), *M28 = X(M23, M25), *M29 = A(M28, M27), *M30 = A(M26, M24);
  Value *M31 = A(M20, M23), *M32 = A(M27, M31), *M33 = X(M27, M25), *M34 = A(M21, M22), *M35 = A(M24, M34);
  Value *M36 = X(M24, M25), *M37 = X(M21, M29), *M38 = X(M32, M33), *M39 = X(M23, M30), *M40 = X(M35, M36);
  Value *M41 = X(M38, M40), *M42 = X(M37, M39), *M43 = X(M37, M38), *M44 = X(M39, M40), *M45 = X(M42, M41);
  Value *M46 = A(M44, T6), *M47 = A(M40, T8), *M48 = A(M39, U7), *M49 = A(M43, T16), *M50 = A(M38, T9);
  Value *M51 = A(M37, T17), *M52 = A(M42, T15), *M53 = A(M45, T27), *M54 = A(M41, T10), *M55 = A(M44, T13);
  Value *M56 = A(M40, T23), *M57 = A(M39, T19), *M58 = A(M43, T3), *M59 = A(M38, T22), *M60 = A(M37, T20);
  Value *M61 = A(M42, T1), *M62 = A(M45, T4), *M63 = A(M41, T2);
  // bottom linear layer
  Value *L0 = X(M61, M62), *L1 = X(M50, M56), *L2 = X(M46, M48), *L3 = X(M47, M55), *L4 = X(M54, M58);
  Value *L5 = X(M49, M61), *L6 = X(M62, L5), *L7 = X(M46, L3), *L8 = X(M51, M59), *L9 = X(M52, M53);
  Value *L10 = X(M53, L4), *L11 = X(M60, L2), *L12 = X(M48, M51), *L13 = X(M50, L0), *L14 = X(M52, M61);
  Value *L15 = X(M55, L1), *L16 = X(M56, L0), *L17 = X(M57, L1), *L18 = X(M58, L8), *L19 = X(M63, L4);
  Value *L20 = X(L0, L1), *L21 = X(L1, L7), *L22 = X(L3, L12), *L23 = X(L18, L2), *L24 = X(L15, L9);
  Value *L25 = X(L6, L10), *L26 = X(L7, L9), *L27 = X(L8, L10), *L28 = X(L11, L14), *L29 = X(L11, L17);
  Value *S[8];
  S[0] = X(L6, L24);
  // Mutation 1 (tests only): one output bit of the S-box flipped (XNOR -> XOR).
  S[1] = Mut == 1 ? X(L16, L26) : N(L16, L26);
  S[2] = N(L19, L28);
  S[3] = X(L6, L21);
  S[4] = X(L20, L22);
  S[5] = X(L25, L29);
  S[6] = N(L13, L27);
  S[7] = N(L6, L23);
  Value *R = Constant::getNullValue(Vin->getType());
  for (int I = 0; I < 8; ++I)
    R = B.CreateOr(R, B.CreateShl(S[I], splat2(C, 7 - I)));
  return R;
}

// The AES affine map on all 16 bytes: forward (Fwd) or inverse. Bit planes are
// handled with shifts and masks only.
Value *affine16(IRBuilder<> &B, Value *V, bool Fwd) {
  LLVMContext &C = B.getContext();
  Constant *One = splat2(C, 0x0101010101010101ull);
  Value *P[8];
  for (int I = 0; I < 8; ++I)
    P[I] = B.CreateAnd(B.CreateLShr(V, splat2(C, I)), One);
  Value *R = Constant::getNullValue(V->getType());
  for (int I = 0; I < 8; ++I) {
    Value *O;
    if (Fwd) { // b_i ^ b_{i+4} ^ b_{i+5} ^ b_{i+6} ^ b_{i+7} ^ c_i, c = 0x63
      O = B.CreateXor(B.CreateXor(P[I], P[(I + 4) % 8]),
                      B.CreateXor(P[(I + 5) % 8], B.CreateXor(P[(I + 6) % 8], P[(I + 7) % 8])));
      if ((0x63 >> I) & 1) O = B.CreateXor(O, One);
    } else {   // b_{i+2} ^ b_{i+5} ^ b_{i+7} ^ d_i, d = 0x05
      O = B.CreateXor(P[(I + 2) % 8], B.CreateXor(P[(I + 5) % 8], P[(I + 7) % 8]));
      if ((0x05 >> I) & 1) O = B.CreateXor(O, One);
    }
    R = B.CreateOr(R, B.CreateShl(O, splat2(C, I)));
  }
  return R;
}

// ---- reference tables (opt-in "aes-table" only) -------------------------------
// The S-box is computed from its definition (multiplicative inverse in
// GF(2^8) mod x^8+x^4+x^3+x+1, then the affine map): no pasted constants.
void buildSboxTables(uint8_t Sb[256], uint8_t Inv[256]) {
  auto Mul = [](uint8_t A, uint8_t B) {
    uint8_t P = 0;
    for (int I = 0; I < 8; ++I) {
      if (B & 1) P ^= A;
      bool Hi = A & 0x80;
      A <<= 1;
      if (Hi) A ^= 0x1b;
      B >>= 1;
    }
    return P;
  };
  for (int X = 0; X < 256; ++X) {
    uint8_t Z = 1; // x^254 is the inverse of x (and 0 for x = 0)
    for (int K = 0; K < 254; ++K) Z = Mul(Z, (uint8_t)X);
    uint8_t Y = Z;
    uint8_t S = 0;
    for (int I = 0; I < 8; ++I) {
      int Bit = ((Y >> I) ^ (Y >> ((I + 4) % 8)) ^ (Y >> ((I + 5) % 8)) ^
                 (Y >> ((I + 6) % 8)) ^ (Y >> ((I + 7) % 8)) ^ (0x63 >> I)) & 1;
      S |= (uint8_t)(Bit << I);
    }
    Sb[X] = S;
  }
  for (int X = 0; X < 256; ++X)
    Inv[Sb[X]] = (uint8_t)X;
}

GlobalVariable *sboxGlobal(Module &M, bool Inverse) {
  const char *N = Inverse ? "swarog.aes.tbl.isbox" : "swarog.aes.tbl.sbox";
  if (GlobalVariable *G = M.getGlobalVariable(N, true))
    return G;
  uint8_t Sb[256], Inv[256];
  buildSboxTables(Sb, Inv);
  LLVMContext &C = M.getContext();
  std::vector<Constant *> E;
  for (int I = 0; I < 256; ++I)
    E.push_back(ConstantInt::get(Type::getInt8Ty(C), Inverse ? Inv[I] : Sb[I]));
  ArrayType *AT = ArrayType::get(Type::getInt8Ty(C), 256);
  return new GlobalVariable(M, AT, true, GlobalValue::PrivateLinkage,
                            ConstantArray::get(AT, E), N);
}

// Table based SubBytes (NOT constant time: secret-indexed loads).
Value *subBytesTable(IRBuilder<> &B, Module &M, Value *V, bool Inverse) {
  GlobalVariable *G = sboxGlobal(M, Inverse);
  Value *Y = B.CreateBitCast(V, vty(B.getInt8Ty(), 16));
  Value *R = PoisonValue::get(Y->getType());
  for (unsigned I = 0; I < 16; ++I) {
    Value *Ix = B.CreateZExt(B.CreateExtractElement(Y, B.getInt32(I)), B.getInt32Ty());
    Value *P = B.CreateInBoundsGEP(G->getValueType(), G, {B.getInt32(0), Ix});
    R = B.CreateInsertElement(R, B.CreateLoad(B.getInt8Ty(), P), B.getInt32(I));
  }
  return B.CreateBitCast(R, V->getType());
}

Value *subBytes(IRBuilder<> &B, Module &M, Value *V, bool Inverse, bool Table, int Mut) {
  if (Table)
    return subBytesTable(B, M, V, Inverse);
  if (!Inverse)
    return sboxBP(B, V, Mut);
  // S^-1 = A^-1 o S o A^-1 (S = A o inversion)
  return affine16(B, sboxBP(B, affine16(B, V, false), 0), false);
}

// One AES round function as a helper. Kind: 0 enc, 1 enclast, 2 dec, 3 declast
Function *aesRoundHelper(Module &M, unsigned Kind, bool Table) {
  static const char *KN[] = {"enc", "enclast", "dec", "declast"};
  std::string Name = std::string(Table ? "swarog.aes.tbl." : "swarog.aes.") + KN[Kind];
  LLVMContext &C = M.getContext();
  Type *V = v2i64(C);
  int Mut = OptDbgCryptoMut;
  return cryptoHelper(M, Name, FunctionType::get(V, {V, V}, false), {"state", "key"},
                      [&](IRBuilder<> &B, Function *F) {
    bool Dec = Kind >= 2, Last = Kind & 1;
    Value *S = F->getArg(0);
    int Sr[16];
    // Mutation 2 (tests only): the ShiftRows direction is swapped.
    shiftRowsMask(Mut == 2 ? Dec : !Dec, Sr);
    S = bytePerm(B, S, Sr);
    S = subBytes(B, M, S, Dec, Table, Mut);
    if (!Last)
      S = Dec ? invMixColumns(B, S) : mixColumns(B, S);
    B.CreateRet(B.CreateXor(S, F->getArg(1)));
  });
}

Function *aesImcHelper(Module &M) {
  LLVMContext &C = M.getContext();
  Type *V = v2i64(C);
  return cryptoHelper(M, "swarog.aes.imc", FunctionType::get(V, {V}, false), {"state"},
                      [&](IRBuilder<> &B, Function *F) {
    B.CreateRet(invMixColumns(B, F->getArg(0)));
  });
}

// aeskeygenassist: dest = { RotWord(SubWord(X3)) ^ RCON, SubWord(X3),
//                           RotWord(SubWord(X1)) ^ RCON, SubWord(X1) }
// (X1 = src[63:32], X3 = src[127:96]; RotWord rotates the word right by 8 bits.)
Function *aesKeygenHelper(Module &M, bool Table) {
  LLVMContext &C = M.getContext();
  Type *V = v2i64(C);
  int Mut = OptDbgCryptoMut;
  return cryptoHelper(M, Table ? "swarog.aes.tbl.keygen" : "swarog.aes.keygen",
                      FunctionType::get(V, {V, Type::getInt32Ty(C)}, false), {"state", "pub.imm"},
                      [&](IRBuilder<> &B, Function *F) {
    Value *S = subBytes(B, M, F->getArg(0), false, Table, Mut);
    // word w (bytes 4w..4w+3) of the result
    int Mk[16] = {4, 5, 6, 7,  5, 6, 7, 4,  12, 13, 14, 15,  13, 14, 15, 12};
    Value *R = bytePerm(B, S, Mk);
    // RCON (zero-extended imm8, a PUBLIC value) is xored into words 1 and 3
    Value *Rc = B.CreateAnd(F->getArg(1), B.getInt32(0xFF));
    // Mutation 3 (tests only): RCON off by one.
    if (Mut == 3)
      Rc = B.CreateAdd(Rc, B.getInt32(1));
    Value *W = Constant::getNullValue(vty(B.getInt32Ty(), 4));
    W = B.CreateInsertElement(W, Rc, B.getInt32(1));
    W = B.CreateInsertElement(W, Rc, B.getInt32(3));
    B.CreateRet(B.CreateXor(R, B.CreateBitCast(W, V)));
  });
}

// ---- lowerings -------------------------------------------------------------
// Split a 256/512-bit operand into its 128-bit lanes and rejoin the results.
Value *lane128(IRBuilder<> &B, Value *V, unsigned L) {
  SmallVector<int, 2> M = {(int)(2 * L), (int)(2 * L + 1)};
  return B.CreateShuffleVector(V, M);
}
Value *concat128(IRBuilder<> &B, ArrayRef<Value *> Parts) {
  if (Parts.size() == 1)
    return Parts[0];
  SmallVector<Value *, 4> P(Parts.begin(), Parts.end());
  while (P.size() > 1) {
    SmallVector<Value *, 4> Nx;
    for (size_t I = 0; I < P.size(); I += 2) {
      unsigned N = nelts(P[I]) * 2;
      SmallVector<int, 8> M;
      for (unsigned K = 0; K < N; ++K) M.push_back(K);
      Nx.push_back(B.CreateShuffleVector(P[I], P[I + 1], M));
    }
    P = Nx;
  }
  return P[0];
}

Value *lowerAesRound(Ctx &X, unsigned Kind) {
  bool Table = allowedKey("aes-table");
  if (Table) {
    X.OptInKey = "aes-table";
    X.OptInReason = "software AES uses secret-indexed S-box table lookups: it is NOT constant time (cache-timing side channel)";
  }
  Function *H = aesRoundHelper(X.M, Kind, Table);
  unsigned Lanes = nelts(X.arg(0)) / 2;
  SmallVector<Value *, 4> R;
  for (unsigned L = 0; L < Lanes; ++L)
    R.push_back(X.B.CreateCall(H, {lane128(X.B, X.arg(0), L), lane128(X.B, X.arg(1), L)}));
  return concat128(X.B, R);
}

Value *lowerAesImc(Ctx &X) {
  return X.B.CreateCall(aesImcHelper(X.M), {X.arg(0)});
}

Value *lowerAesKeygen(Ctx &X) {
  uint64_t Imm;
  if (!constImm(X, 1, "aeskeygenassist", Imm))
    return nullptr;
  bool Table = allowedKey("aes-table");
  if (Table) {
    X.OptInKey = "aes-table";
    X.OptInReason = "software AES uses secret-indexed S-box table lookups: it is NOT constant time (cache-timing side channel)";
  }
  return X.B.CreateCall(aesKeygenHelper(X.M, Table), {X.arg(0), X.B.getInt32((uint32_t)Imm)});
}

// ---- carry-less multiplication ---------------------------------------------
// 64x64 -> 128. A fixed loop over all 64 bits of b: mask = -(bit i of b),
// accumulate (a << i) & mask into a 128-bit (lo, hi) pair. No data-dependent
// branch (the only branch is on the public counter), no table.
// LLVM 18 has no generic carry-less multiply intrinsic; trunk has llvm.clmul
// (not in 18), which would replace this loop.
Function *clmulHelper(Module &M) {
  LLVMContext &C = M.getContext();
  Type *I64 = Type::getInt64Ty(C);
  int Mut = OptDbgCryptoMut;
  return cryptoHelper(M, "swarog.clmul64", FunctionType::get(v2i64(C), {I64, I64}, false),
                      {"a", "b"}, [&](IRBuilder<> &B, Function *F) {
    Value *A = F->getArg(0), *Bv = F->getArg(1);
    BasicBlock *Entry = B.GetInsertBlock();
    BasicBlock *Loop = BasicBlock::Create(C, "loop", F);
    BasicBlock *Exit = BasicBlock::Create(C, "exit", F);
    B.CreateBr(Loop);
    B.SetInsertPoint(Loop);
    PHINode *I = B.CreatePHI(I64, 2, "i");
    PHINode *Lo = B.CreatePHI(I64, 2, "lo");
    PHINode *Hi = B.CreatePHI(I64, 2, "hi");
    Value *Bit = B.CreateAnd(B.CreateLShr(Bv, I), B.getInt64(1));
    Value *Mask = B.CreateSub(B.getInt64(0), Bit);
    Value *NLo, *NHi;
    if (Mut == 6) {
      // Mutation 6 (constant-time checker test only): the usual "skip zero bits" shortcut,
      // a data-dependent branch. swarogCtCheck must reject this.
      BasicBlock *Take = BasicBlock::Create(C, "take", F);
      BasicBlock *Join = BasicBlock::Create(C, "join", F);
      B.CreateCondBr(B.CreateICmpNE(Bit, B.getInt64(0)), Take, Join);
      B.SetInsertPoint(Take);
      Value *TLo = B.CreateXor(Lo, B.CreateShl(A, I));
      Value *THi = B.CreateXor(Hi, B.CreateLShr(B.CreateLShr(A, B.getInt64(1)), B.CreateSub(B.getInt64(63), I)));
      B.CreateBr(Join);
      B.SetInsertPoint(Join);
      PHINode *PL = B.CreatePHI(I64, 2), *PH = B.CreatePHI(I64, 2);
      PL->addIncoming(TLo, Take); PL->addIncoming(Lo, Loop);
      PH->addIncoming(THi, Take); PH->addIncoming(Hi, Loop);
      NLo = PL; NHi = PH;
    } else {
      NLo = B.CreateXor(Lo, B.CreateAnd(B.CreateShl(A, I), Mask));
      // (a >> 1) >> (63 - i) == a >> (64 - i), and is 0 (not poison) for i == 0
      Value *HiPart = B.CreateLShr(B.CreateLShr(A, B.getInt64(1)), B.CreateSub(B.getInt64(63), I));
      NHi = B.CreateXor(Hi, B.CreateAnd(HiPart, Mask));
    }
    Value *NI = B.CreateAdd(I, B.getInt64(1));
    BasicBlock *Latch = B.GetInsertBlock();
    B.CreateCondBr(B.CreateICmpNE(NI, B.getInt64(64)), Loop, Exit);
    I->addIncoming(B.getInt64(0), Entry);
    I->addIncoming(NI, Latch);
    Lo->addIncoming(B.getInt64(0), Entry);
    Lo->addIncoming(NLo, Latch);
    Hi->addIncoming(B.getInt64(0), Entry);
    Hi->addIncoming(NHi, Latch);
    B.SetInsertPoint(Exit);
    Value *R = PoisonValue::get(v2i64(C));
    R = B.CreateInsertElement(R, NLo, B.getInt32(0));
    R = B.CreateInsertElement(R, NHi, B.getInt32(1));
    B.CreateRet(R);
  });
}

// pclmulqdq(a, b, imm): imm[0] picks the quadword of a, imm[4] the one of b
// (imm[3:1] and imm[7:5] are ignored). 256/512-bit forms (VPCLMULQDQ) do the
// same in every 128-bit lane with the same imm.
Value *lowerPclmul(Ctx &X) {
  uint64_t Imm;
  if (!constImm(X, 2, "pclmulqdq", Imm))
    return nullptr;
  IRBuilder<> &B = X.B;
  Function *H = clmulHelper(X.M);
  // Mutation 5 (tests only): the half selection of the two operands is swapped.
  unsigned SelA = OptDbgCryptoMut == 5 ? (Imm >> 4) & 1 : Imm & 1;
  unsigned SelB = OptDbgCryptoMut == 5 ? Imm & 1 : (Imm >> 4) & 1;
  unsigned Lanes = nelts(X.arg(0)) / 2;
  SmallVector<Value *, 4> R;
  for (unsigned L = 0; L < Lanes; ++L) {
    Value *Av = B.CreateExtractElement(X.arg(0), B.getInt32(2 * L + SelA));
    Value *Bv = B.CreateExtractElement(X.arg(1), B.getInt32(2 * L + SelB));
    R.push_back(B.CreateCall(H, {Av, Bv}));
  }
  return concat128(B, R);
}

// ---- SHA (SHA-NI semantics, Intel SDM vol. 2) -----------------------------
// Plain arithmetic and boolean operations on 32-bit words: no table, no branch,
// so these are constant time by construction. Lane 3 (bits 127:96) is the
// "first" word in every description below.
Value *rotl32(IRBuilder<> &B, Value *V, unsigned N) {
  return B.CreateIntrinsic(Intrinsic::fshl, {V->getType()}, {V, V, ConstantInt::get(V->getType(), N)});
}
Value *rotr32(IRBuilder<> &B, Value *V, unsigned N) {
  return B.CreateIntrinsic(Intrinsic::fshr, {V->getType()}, {V, V, ConstantInt::get(V->getType(), N)});
}
Value *lane(IRBuilder<> &B, Value *V, unsigned I) { return B.CreateExtractElement(V, B.getInt32(I)); }
Value *mk4(IRBuilder<> &B, Value *W3, Value *W2, Value *W1, Value *W0) {
  Value *R = PoisonValue::get(vty(B.getInt32Ty(), 4));
  R = B.CreateInsertElement(R, W0, B.getInt32(0));
  R = B.CreateInsertElement(R, W1, B.getInt32(1));
  R = B.CreateInsertElement(R, W2, B.getInt32(2));
  return B.CreateInsertElement(R, W3, B.getInt32(3));
}

Function *shaHelper(Module &M, StringRef Name, unsigned NArgs,
                    function_ref<void(IRBuilder<> &, Function *)> Body) {
  LLVMContext &C = M.getContext();
  SmallVector<Type *, 3> Ts(NArgs, v4i32(C));
  static const char *AN[] = {"a", "b", "c"};
  return cryptoHelper(M, Name, FunctionType::get(v4i32(C), Ts, false), AN, Body);
}

Value *lowerSha1Rnds4(Ctx &X) {
  uint64_t Imm;
  if (!constImm(X, 2, "sha1rnds4", Imm))
    return nullptr;
  unsigned Fn = Imm & 3;
  Function *H = shaHelper(X.M, "swarog.sha1rnds4." + utostr(Fn), 2, [&](IRBuilder<> &B, Function *F) {
    static const uint32_t K[4] = {0x5A827999u, 0x6ED9EBA1u, 0x8F1BBCDCu, 0xCA62C1D6u};
    Value *S1 = F->getArg(0), *S2 = F->getArg(1);
    Value *A = lane(B, S1, 3), *Bb = lane(B, S1, 2), *Cc = lane(B, S1, 1), *D = lane(B, S1, 0);
    Value *E = B.getInt32(0);
    Value *Wv[4] = {lane(B, S2, 3), lane(B, S2, 2), lane(B, S2, 1), lane(B, S2, 0)}; // W0+E, W1, W2, W3
    for (int R = 0; R < 4; ++R) {
      Value *Fv;
      switch (Fn) {
      case 0: Fv = B.CreateXor(B.CreateAnd(Bb, Cc), B.CreateAnd(B.CreateNot(Bb), D)); break;
      case 2: Fv = B.CreateOr(B.CreateOr(B.CreateAnd(Bb, Cc), B.CreateAnd(Bb, D)), B.CreateAnd(Cc, D)); break;
      default: Fv = B.CreateXor(B.CreateXor(Bb, Cc), D); break;
      }
      Value *T = B.CreateAdd(B.CreateAdd(Fv, rotl32(B, A, OptDbgCryptoMut == 4 ? 6 : 5)),
                             B.CreateAdd(B.CreateAdd(Wv[R], E), B.getInt32(K[Fn])));
      E = D; D = Cc; Cc = rotl32(B, Bb, 30); Bb = A; A = T;
    }
    B.CreateRet(mk4(B, A, Bb, Cc, D));
  });
  return X.B.CreateCall(H, {X.arg(0), X.arg(1)});
}

Value *lowerSha1Nexte(Ctx &X) {
  Function *H = shaHelper(X.M, "swarog.sha1nexte", 2, [&](IRBuilder<> &B, Function *F) {
    Value *T = B.CreateAdd(rotl32(B, lane(B, F->getArg(0), 3), 30), lane(B, F->getArg(1), 3));
    B.CreateRet(B.CreateInsertElement(F->getArg(1), T, B.getInt32(3)));
  });
  return X.B.CreateCall(H, {X.arg(0), X.arg(1)});
}

Value *lowerSha1Msg1(Ctx &X) {
  Function *H = shaHelper(X.M, "swarog.sha1msg1", 2, [&](IRBuilder<> &B, Function *F) {
    Value *D = F->getArg(0), *S = F->getArg(1);
    // W0..W3 = dest[127:96]..dest[31:0]; W4, W5 = src[127:96], src[95:64]
    B.CreateRet(mk4(B, B.CreateXor(lane(B, D, 1), lane(B, D, 3)), B.CreateXor(lane(B, D, 0), lane(B, D, 2)),
                    B.CreateXor(lane(B, S, 3), lane(B, D, 1)), B.CreateXor(lane(B, S, 2), lane(B, D, 0))));
  });
  return X.B.CreateCall(H, {X.arg(0), X.arg(1)});
}

Value *lowerSha1Msg2(Ctx &X) {
  Function *H = shaHelper(X.M, "swarog.sha1msg2", 2, [&](IRBuilder<> &B, Function *F) {
    Value *D = F->getArg(0), *S = F->getArg(1);
    Value *W16 = rotl32(B, B.CreateXor(lane(B, D, 3), lane(B, S, 2)), 1);
    Value *W17 = rotl32(B, B.CreateXor(lane(B, D, 2), lane(B, S, 1)), 1);
    Value *W18 = rotl32(B, B.CreateXor(lane(B, D, 1), lane(B, S, 0)), 1);
    Value *W19 = rotl32(B, B.CreateXor(lane(B, D, 0), W16), 1);
    B.CreateRet(mk4(B, W16, W17, W18, W19));
  });
  return X.B.CreateCall(H, {X.arg(0), X.arg(1)});
}

Value *lowerSha256Rnds2(Ctx &X) {
  Function *H = shaHelper(X.M, "swarog.sha256rnds2", 3, [&](IRBuilder<> &B, Function *F) {
    Value *S1 = F->getArg(0), *S2 = F->getArg(1), *Wk = F->getArg(2);
    // SRC1 (the destination register) = C D G H, SRC2 = A B E F
    Value *A = lane(B, S2, 3), *Bb = lane(B, S2, 2), *E = lane(B, S2, 1), *Ff = lane(B, S2, 0);
    Value *Cc = lane(B, S1, 3), *D = lane(B, S1, 2), *G = lane(B, S1, 1), *Hh = lane(B, S1, 0);
    // Mutation 4 (tests only): a rotate amount of Sigma1 changed (11 -> 12).
    unsigned R1b = OptDbgCryptoMut == 4 ? 12 : 11;
    for (int R = 0; R < 2; ++R) {
      Value *Ch = B.CreateXor(B.CreateAnd(E, Ff), B.CreateAnd(B.CreateNot(E), G));
      Value *Maj = B.CreateXor(B.CreateXor(B.CreateAnd(A, Bb), B.CreateAnd(A, Cc)), B.CreateAnd(Bb, Cc));
      Value *S0 = B.CreateXor(B.CreateXor(rotr32(B, A, 2), rotr32(B, A, 13)), rotr32(B, A, 22));
      Value *S1v = B.CreateXor(B.CreateXor(rotr32(B, E, 6), rotr32(B, E, R1b)), rotr32(B, E, 25));
      Value *T1 = B.CreateAdd(B.CreateAdd(Hh, S1v), B.CreateAdd(Ch, lane(B, Wk, R)));
      Value *T2 = B.CreateAdd(S0, Maj);
      Hh = G; G = Ff; Ff = E; E = B.CreateAdd(D, T1);
      D = Cc; Cc = Bb; Bb = A; A = B.CreateAdd(T1, T2);
    }
    B.CreateRet(mk4(B, A, Bb, E, Ff));
  });
  return X.B.CreateCall(H, {X.arg(0), X.arg(1), X.arg(2)});
}

Value *lowerSha256Msg1(Ctx &X) {
  Function *H = shaHelper(X.M, "swarog.sha256msg1", 2, [&](IRBuilder<> &B, Function *F) {
    Value *D = F->getArg(0), *S = F->getArg(1);
    auto Sg0 = [&](Value *V) {
      return B.CreateXor(B.CreateXor(rotr32(B, V, 7), rotr32(B, V, 18)), B.CreateLShr(V, B.getInt32(3)));
    };
    // W0..W3 = dest[31:0]..dest[127:96], W4 = src[31:0]
    B.CreateRet(mk4(B, B.CreateAdd(lane(B, D, 3), Sg0(lane(B, S, 0))), B.CreateAdd(lane(B, D, 2), Sg0(lane(B, D, 3))),
                    B.CreateAdd(lane(B, D, 1), Sg0(lane(B, D, 2))), B.CreateAdd(lane(B, D, 0), Sg0(lane(B, D, 1)))));
  });
  return X.B.CreateCall(H, {X.arg(0), X.arg(1)});
}

Value *lowerSha256Msg2(Ctx &X) {
  Function *H = shaHelper(X.M, "swarog.sha256msg2", 2, [&](IRBuilder<> &B, Function *F) {
    Value *D = F->getArg(0), *S = F->getArg(1);
    auto Sg1 = [&](Value *V) {
      return B.CreateXor(B.CreateXor(rotr32(B, V, 17), rotr32(B, V, 19)), B.CreateLShr(V, B.getInt32(10)));
    };
    Value *W16 = B.CreateAdd(lane(B, D, 0), Sg1(lane(B, S, 2)));
    Value *W17 = B.CreateAdd(lane(B, D, 1), Sg1(lane(B, S, 3)));
    Value *W18 = B.CreateAdd(lane(B, D, 2), Sg1(W16));
    Value *W19 = B.CreateAdd(lane(B, D, 3), Sg1(W17));
    B.CreateRet(mk4(B, W19, W18, W17, W16));
  });
  return X.B.CreateCall(H, {X.arg(0), X.arg(1)});
}

// ---- constant-time checker ------------------------------------------------
// A taint walk over every crypto helper: all arguments are secret except those
// whose name starts with "pub". A violation is a conditional branch / switch /
// select on a tainted value, a memory access (GEP, load, store) whose address
// is tainted, a tainted shift amount or divisor, or a call to something that is
// neither an LLVM intrinsic nor another swarog helper.
bool isCryptoHelperName(StringRef N) {
  return N.starts_with("swarog.aes.") || N.starts_with("swarog.clmul") || N.starts_with("swarog.sha");
}

unsigned ctCheckFunction(Function &F, raw_ostream &OS) {
  DenseSet<const Value *> Taint;
  for (Argument &A : F.args())
    if (!A.getName().starts_with("pub"))
      Taint.insert(&A);
  bool Changed = true;
  while (Changed) {
    Changed = false;
    for (BasicBlock &BB : F)
      for (Instruction &I : BB) {
        if (Taint.count(&I) || I.getType()->isVoidTy())
          continue;
        for (Value *Op : I.operands())
          if (Taint.count(Op)) {
            Taint.insert(&I);
            Changed = true;
            break;
          }
      }
  }
  unsigned Bad = 0;
  auto T = [&](const Value *V) { return Taint.count(V) != 0; };
  auto Report = [&](const char *What, const Instruction &I) {
    ++Bad;
    OS << "swarog-ct: " << F.getName() << ": VIOLATION " << What << ": ";
    I.print(OS);
    OS << "\n";
  };
  for (BasicBlock &BB : F)
    for (Instruction &I : BB) {
      // LLVM 23 split BranchInst into CondBrInst / UncondBrInst.
#if LLVM_VERSION_MAJOR >= 23
      if (auto *Br = dyn_cast<CondBrInst>(&I)) {
        if (T(Br->getCondition()))
          Report("conditional branch on secret data", I);
#else
      if (auto *Br = dyn_cast<BranchInst>(&I)) {
        if (Br->isConditional() && T(Br->getCondition()))
          Report("conditional branch on secret data", I);
#endif
      } else if (auto *Sw = dyn_cast<SwitchInst>(&I)) {
        if (T(Sw->getCondition()))
          Report("switch on secret data", I);
      } else if (isa<IndirectBrInst>(&I)) {
        Report("indirect branch", I);
      } else if (auto *Se = dyn_cast<SelectInst>(&I)) {
        if (T(Se->getCondition()))
          Report("select on secret condition", I);
      } else if (auto *G = dyn_cast<GetElementPtrInst>(&I)) {
        for (Value *Ix : G->indices())
          if (T(Ix)) { Report("secret-dependent address (GEP index)", I); break; }
      } else if (auto *L = dyn_cast<LoadInst>(&I)) {
        if (T(L->getPointerOperand()))
          Report("load from a secret-dependent address", I);
      } else if (auto *St = dyn_cast<StoreInst>(&I)) {
        if (T(St->getPointerOperand()))
          Report("store to a secret-dependent address", I);
      } else if (I.isShift()) {
        if (T(I.getOperand(1)))
          Report("shift by a secret amount", I);
      } else if (I.getOpcode() == Instruction::UDiv || I.getOpcode() == Instruction::SDiv ||
                 I.getOpcode() == Instruction::URem || I.getOpcode() == Instruction::SRem) {
        if (T(I.getOperand(0)) || T(I.getOperand(1)))
          Report("variable-time division on secret data", I);
      } else if (auto *Ca = dyn_cast<CallInst>(&I)) {
        Function *Callee = Ca->getCalledFunction();
        if (!Callee || !(Callee->isIntrinsic() || isCryptoHelperName(Callee->getName())))
          Report("call to a function that is not an intrinsic or a checked helper", I);
        else if (Callee->isIntrinsic() &&
                 (Callee->getIntrinsicID() == Intrinsic::masked_gather ||
                  Callee->getIntrinsicID() == Intrinsic::masked_scatter ||
                  Callee->getIntrinsicID() == Intrinsic::masked_load ||
                  Callee->getIntrinsicID() == Intrinsic::masked_store))
          Report("masked memory access", I);
      }
    }
  unsigned NT = 0, NI = 0;
  for (BasicBlock &BB : F)
    for (Instruction &I : BB) {
      ++NI;
      NT += T(&I);
    }
  OS << "swarog-ct: " << F.getName() << ": " << (Bad ? "FAIL" : "ok") << " (" << NI
     << " instructions, " << NT << " secret-derived, " << Bad << " violation(s))\n";
  return Bad;
}

unsigned swarogCtCheck(Module &M, raw_ostream &OS) {
  unsigned Bad = 0, N = 0;
  for (Function &F : M)
    if (!F.isDeclaration() && isCryptoHelperName(F.getName())) {
      Bad += ctCheckFunction(F, OS);
      ++N;
    }
  OS << "swarog-ct: " << N << " crypto helper(s) checked, " << Bad << " violation(s)\n";
  return Bad;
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
  // cmp with the 32-predicate AVX immediate: the 256-bit forms below AVX, the SSE
  // forms when the immediate is >= 8 (see immFeature)
  Add("avx.cmp.ps.256", [](Ctx &X) { return lowerCmpFp(X, false); });
  Add("avx.cmp.pd.256", [](Ctx &X) { return lowerCmpFp(X, false); });
  Add("sse.cmp.ps", [](Ctx &X) { return lowerCmpFp(X, false); });
  Add("sse2.cmp.pd", [](Ctx &X) { return lowerCmpFp(X, false); });
  Add("sse.cmp.ss", [](Ctx &X) { return lowerCmpFp(X, true); });
  Add("sse2.cmp.sd", [](Ctx &X) { return lowerCmpFp(X, true); });
  // F16C (vcvtps2ph only; vcvtph2ps is generic IR)
  Add("vcvtps2ph.128", lowerCvtPs2Ph);
  Add("vcvtps2ph.256", lowerCvtPs2Ph);
  // FMA: clang emits llvm.fma / fmuladd for all FMA3 intrinsics (the old
  // llvm.x86.fma.vfmadd.* names no longer exist); llvm.fma / fmuladd are handled in
  // run() (lowerFmaGeneric), the add/sub-alternating and rounding forms here.
  for (const char *S : {"fma.vfmaddsub.ps", "fma.vfmaddsub.pd", "fma.vfmaddsub.ps.256",
                        "fma.vfmaddsub.pd.256", "avx512.vfmaddsub.ps.512", "avx512.vfmaddsub.pd.512"})
    Add(S, lowerFmaAddSub);
  for (const char *S : {"avx512.vfmadd.ps.512", "avx512.vfmadd.pd.512", "avx512.vfmadd.f32",
                        "avx512.vfmadd.f64"})
    Add(S, lowerFmaRound);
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
#if LLVM_VERSION_MAJOR < 23
  // LLVM 23 removed llvm.x86.bmi.pdep/pext (clang emits, and AutoUpgrade turns
  // old IR into, the generic llvm.pdep/llvm.pext); those are routed to the same
  // helper in run() (isGenericPdepPext).
  Add("bmi.pdep.32", [](Ctx &X) { return lowerPdepPext(X, true); });
  Add("bmi.pdep.64", [](Ctx &X) { return lowerPdepPext(X, true); });
  Add("bmi.pext.32", [](Ctx &X) { return lowerPdepPext(X, false); });
  Add("bmi.pext.64", [](Ctx &X) { return lowerPdepPext(X, false); });
#endif
  Add("tbm.bextri.u32", lowerBextri);
  Add("tbm.bextri.u64", lowerBextri);
  // ---- crypto (stage 4) -------------------------------------------------------
  // AES (default: constant-time bit-sliced; opt-in aes-table), PCLMULQDQ (constant-time
  // fixed loop), SHA-1/SHA-256 (plain 32-bit arithmetic). 256/512-bit VAES / VPCLMULQDQ
  // are 2x / 4x the 128-bit lowering.
  for (const char *W : {"", ".256", ".512"}) {
    Add((Twine("aesni.aesenc") + W).str(), [](Ctx &X) { return lowerAesRound(X, 0); });
    Add((Twine("aesni.aesenclast") + W).str(), [](Ctx &X) { return lowerAesRound(X, 1); });
    Add((Twine("aesni.aesdec") + W).str(), [](Ctx &X) { return lowerAesRound(X, 2); });
    Add((Twine("aesni.aesdeclast") + W).str(), [](Ctx &X) { return lowerAesRound(X, 3); });
    Add((Twine("pclmulqdq") + W).str(), lowerPclmul);
  }
  Add("aesni.aesimc", lowerAesImc);
  Add("aesni.aeskeygenassist", lowerAesKeygen);
  Add("sha1rnds4", lowerSha1Rnds4);
  Add("sha1nexte", lowerSha1Nexte);
  Add("sha1msg1", lowerSha1Msg1);
  Add("sha1msg2", lowerSha1Msg2);
  Add("sha256rnds2", lowerSha256Rnds2);
  Add("sha256msg1", lowerSha256Msg1);
  Add("sha256msg2", lowerSha256Msg2);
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
      X.B.CreateCall(swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_sse2_clflush),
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

// ---------------------------------------------------------------------------
// Report (-swarog-report=<dir> / $SWAROG_REPORT=<dir>): one JSON file per
// module, so that parallel compilations never write the same file. Written
// with plain POSIX calls (no llvm::json, no llvm::sys::fs): the statically
// linked release tools do not export every LLVM symbol a plugin could use.
// ---------------------------------------------------------------------------
struct Report {
  bool On = false; // only collect when a report was asked for
  // user function -> (intrinsic, action) -> count
  std::map<std::string, std::map<std::pair<std::string, std::string>, unsigned>> Calls;
  // function -> ISA features removed from its target-features
  std::map<std::string, std::vector<std::string>> Dropped;
  void add(const Function &F, StringRef Intr, StringRef Action) {
    if (!On)
      return;
    std::vector<Site> Sites;
    collectSites(&F, nullptr, Sites, 0);
    for (const Site &S : Sites)
      ++Calls[S.Fn->getName().str()][{Intr.str(), Action.str()}];
  }
};

std::string jsonStr(StringRef S) {
  std::string O = "\"";
  for (unsigned char C : S) {
    switch (C) {
    case '"': O += "\\\""; break;
    case '\\': O += "\\\\"; break;
    case '\n': O += "\\n"; break;
    case '\t': O += "\\t"; break;
    case '\r': O += "\\r"; break;
    default:
      if (C < 0x20) {
        char B[8];
        snprintf(B, sizeof B, "\\u%04x", C);
        O += B;
      } else {
        O += (char)C; // UTF-8 bytes pass through
      }
    }
  }
  return O + "\"";
}

std::string reportJson(const Module &M, const TargetInfo &T, StringRef Feats,
                       const Report &R) {
  std::string O = "{\"schema\":1,\"swarog\":" + jsonStr(SWAROG_VERSION) +
                  ",\"commit\":" + jsonStr(SWAROG_COMMIT) +
                  ",\"llvm\":" + jsonStr(LLVM_VERSION_STRING) +
                  ",\"source\":" + jsonStr(M.getSourceFileName()) +
                  ",\"target_cpu\":" + jsonStr(T.CPU) +
                  ",\"target_features\":" + jsonStr(Feats) + ",\"allow\":[";
  std::vector<std::string> Allow(OptAllow.begin(), OptAllow.end());
  if (const char *E = std::getenv("SWAROG_ALLOW")) {
    SmallVector<StringRef, 4> V;
    StringRef(E).split(V, ',', -1, false);
    for (StringRef A : V)
      Allow.push_back(A.str());
  }
  llvm::sort(Allow);
  Allow.erase(std::unique(Allow.begin(), Allow.end()), Allow.end());
  for (size_t I = 0; I < Allow.size(); ++I)
    O += (I ? "," : "") + jsonStr(Allow[I]);
  O += "],\"functions\":[";
  std::set<std::string> Names;
  for (auto &KV : R.Calls)
    Names.insert(KV.first);
  for (auto &KV : R.Dropped)
    Names.insert(KV.first);
  bool FirstF = true;
  for (const std::string &N : Names) {
    O += FirstF ? "" : ",";
    FirstF = false;
    O += "{\"name\":" + jsonStr(N) + ",\"intrinsics\":[";
    auto It = R.Calls.find(N);
    if (It != R.Calls.end()) {
      bool First = true;
      for (auto &E : It->second) {
        O += First ? "" : ",";
        First = false;
        O += "{\"intrinsic\":" + jsonStr(E.first.first) + ",\"action\":" +
             jsonStr(E.first.second) + ",\"count\":" + std::to_string(E.second) + "}";
      }
    }
    O += "],\"dropped_features\":[";
    auto Dt = R.Dropped.find(N);
    if (Dt != R.Dropped.end())
      for (size_t I = 0; I < Dt->second.size(); ++I)
        O += (I ? "," : "") + jsonStr(Dt->second[I]);
    O += "]}";
  }
  return O + "]}\n";
}

// Creates <dir>/<pid>-<n>.json with O_EXCL (never overwrites another
// module's report) and writes it in full. Any failure is a fatal error: a
// build that asked for a report must not silently lose it.
void writeReport(StringRef Dir, const std::string &Text) {
  std::string Err;
  for (unsigned N = 0; N < 100000; ++N) {
    std::string Path = Dir.str() + "/" + std::to_string((long)getpid()) + "-" +
                       std::to_string(N) + ".json";
    int Fd = ::open(Path.c_str(), O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0644);
    if (Fd < 0) {
      if (errno == EEXIST)
        continue;
      Err = Path + ": " + strerror(errno);
      break;
    }
    size_t Off = 0;
    bool Ok = true;
    while (Off < Text.size()) {
      ssize_t W = ::write(Fd, Text.data() + Off, Text.size() - Off);
      if (W < 0 && errno == EINTR)
        continue;
      if (W <= 0) {
        Ok = false;
        Err = Path + ": " + strerror(errno);
        break;
      }
      Off += (size_t)W;
    }
    if (::close(Fd) != 0 && Ok) {
      Ok = false;
      Err = Path + ": " + strerror(errno);
    }
    if (Ok)
      return;
    break;
  }
  if (Err.empty())
    Err = "no free file name in " + Dir.str();
  report_fatal_error(Twine("swarog: cannot write the report: ") + Err,
                     /*gen_crash_diag=*/false);
}

// Runs after the inliner has made masks visible as constants (see bitHelper).
struct SWARogConstMasksPass : PassInfoMixin<SWARogConstMasksPass> {
  PreservedAnalyses run(Module &M, ModuleAnalysisManager &) {
    return swarogConstMasks(M) ? PreservedAnalyses::none() : PreservedAnalyses::all();
  }
  static bool isRequired() { return true; }
};

// Standalone checker, for use after the optimizer (opt -passes='swarog-lower,default<O2>,swarog-ct-check').
struct SWARogCtCheckPass : PassInfoMixin<SWARogCtCheckPass> {
  PreservedAnalyses run(Module &M, ModuleAnalysisManager &) {
    if (swarogCtCheck(M, errs())) {
      errs() << "swarog: constant-time check FAILED; aborting\n";
      exit(1);
    }
    return PreservedAnalyses::all();
  }
  static bool isRequired() { return true; }
};

struct SWARogLowerPass : PassInfoMixin<SWARogLowerPass> {
  static bool allowed(StringRef Key) { return allowedKey(Key); }

  // Print the class of every LLVM x86 intrinsic and check the table itself.
  void listClasses(const TargetInfo &T, const StringSet<> &Known) {
    auto &Tab = table();
    std::map<std::string, unsigned> Count;
    std::vector<std::string> Unclassified, BadFeature;
    for (const Rule &R : Rules)
      if (R.Feature[0]) {
        SmallVector<StringRef, 3> P;
        StringRef(R.Feature).split(P, '+');
        for (StringRef F : P)
          if (!Known.count(F))
            BadFeature.push_back(std::string(R.Prefix) + " -> " + R.Feature);
      }
    for (unsigned ID = 1; ID < Intrinsic::num_intrinsics; ++ID) {
      StringRef N = Intrinsic::getBaseName((Intrinsic::ID)ID);
      if (!N.starts_with("llvm.x86."))
        continue;
      N = N.drop_front(9);
      const Rule *R = classify(N, OptDbgDropRule);
      {
        std::string Spec = featureOf(N, R);
        SmallVector<StringRef, 6> P;
        StringRef(Spec).split(P, '|');
        for (StringRef Alt : P) {
          SmallVector<StringRef, 3> Fs;
          Alt.split(Fs, '+');
          for (StringRef Fe : Fs)
            if (!Fe.empty() && !Known.count(Fe))
              BadFeature.push_back(N.str() + " -> " + Spec);
        }
      }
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
    // every classification rule must match at least one intrinsic of this LLVM
    // (rules for intrinsics a version removed are compiled out per version)
    for (const Rule &R : Rules) {
      bool Any = false;
      for (auto &KV : Real)
        if (KV.getKey().starts_with(R.Prefix)) {
          Any = true;
          break;
        }
      if (!Any)
        errs() << "swarog-classes: rule prefix matches no LLVM intrinsic: " << R.Prefix << "\n";
    }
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
    if (OptListFeatures) {
      for (unsigned ID = 1; ID < Intrinsic::num_intrinsics; ++ID) {
        StringRef N = Intrinsic::getBaseName((Intrinsic::ID)ID);
        if (!N.starts_with("llvm.x86."))
          continue;
        N = N.drop_front(9);
        const Rule *R = classify(N, OptDbgDropRule);
        const char *C = !R ? "Unclassified" : R->C == Cls::OptIn ? "OptIn"
                      : R->C == Cls::Hard ? "Hard" : "Native";
        std::string Spec = featureOf(N, R);
        errs() << "swarog-feature: " << N << " " << C << " " << (Spec.empty() ? "-" : Spec) << "\n";
      }
      return PreservedAnalyses::all();
    }
    if (OptListTable) {
      std::vector<std::string> Keys;
      for (auto &KV : table())
        Keys.push_back(KV.getKey().str());
      llvm::sort(Keys);
      for (const std::string &K : Keys)
        errs() << "swarog-table: " << K << "\n";
#if LLVM_VERSION_MAJOR >= 23
      // generic (non-x86) intrinsics the pass lowers on a target without BMI2
      errs() << "swarog-generic: pdep\nswarog-generic: pext\n";
#endif
      return PreservedAnalyses::all();
    }
    bool Changed = false;
    auto &Tab = table();
    std::string ReportDir = OptReport;
    if (ReportDir.empty())
      if (const char *E = std::getenv("SWAROG_REPORT"))
        ReportDir = E;
    Report Rep;
    Rep.On = !ReportDir.empty();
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
      // compiled for FMA3 (AVX512F implies it): llvm.fma there would be vfmadd*
      bool HadFMA = llvm::is_contained(FF.Pos, "fma") || llvm::is_contained(FF.Pos, "avx512f");
      bool LowerAllNow = OptLowerAll || std::getenv("SWAROG_LOWER_ALL");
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
                  (HadFMA && (!TF.has("fma") || LowerAllNow) &&
                   (Callee->getIntrinsicID() == Intrinsic::fmuladd ||
                    Callee->getIntrinsicID() == Intrinsic::fma)) ||
                  (genericPdepPext(*CI) && (!TF.has("bmi2") || LowerAllNow)))
                Calls.push_back(CI);
      for (CallInst *CI : Calls) {
        Function *Callee = CI->getCalledFunction();
        IRBuilder<> B(CI);
        if (Callee->getIntrinsicID() == Intrinsic::fmuladd ||
            Callee->getIntrinsicID() == Intrinsic::fma) {
          // Native FMA fuses (single rounding); keep that: an exact software FMA
          // (round to odd in double for f32 with SSE2, else the integer helper),
          // plus the instruction's NaN rules (lowerFmaGeneric). Opt-in
          // fma-unfused: multiply and add, with a warning per use.
          if (allowedKey(FmaUnfusedKey)) {
            std::vector<Site> Sites;
            collectSites(&F, nullptr, Sites, 0);
            for (const Site &S : Sites)
              Warnings.push_back(std::string("swarog: warning: opt-in '") + FmaUnfusedKey +
                                 "': lowering " + Callee->getName().str() + " in function " +
                                 siteName(S) + ": " + FmaUnfusedReason + " (target " + T.CPU + ")");
            Rep.add(F, Callee->getName(), std::string("lowered-optin:") + FmaUnfusedKey);
          } else
            Rep.add(F, Callee->getName(), "lowered");
          Value *R = lowerFmaGeneric(B, M, TF, *CI);
          CI->replaceAllUsesWith(R);
          CI->eraseFromParent();
          Changed = true;
          continue;
        }
        if (int PD = genericPdepPext(*CI)) {
          // LLVM 23+: same helper (and constant-mask unrolling) as the former
          // llvm.x86.bmi.pdep/pext; native pdep/pext where the target has BMI2.
          if (OptVerbose)
            errs() << "swarog: lowering " << Callee->getName() << " in " << F.getName() << "\n";
          Rep.add(F, Callee->getName(), "lowered");
          Ctx X{B, *CI, TF, M, ""};
          Value *R = lowerPdepPext(X, PD == 1);
          CI->replaceAllUsesWith(R);
          CI->eraseFromParent();
          Changed = true;
          continue;
        }
        StringRef Full = Callee->getName();
        StringRef Name = Full.drop_front(strlen("llvm.x86."));
        // A name this LLVM no longer defines and does not auto-upgrade (3DNow!,
        // AVX512ER/PF since 19) parses as a plain external function: never keep it.
        if (Callee->getIntrinsicID() == Intrinsic::not_intrinsic) {
          Fail(Full, F, "not an intrinsic of LLVM " LLVM_VERSION_STRING
                        " (removed from this LLVM and not auto-upgraded)");
          continue;
        }
        const Rule *R = classify(Name, OptDbgDropRule);
        if (!R) {
          Fail(Full, F, "unclassified x86 intrinsic (not in the SWARog classification table)");
          continue;
        }
        auto It = Tab.find(Name);
        bool HasImpl = It != Tab.end();
        std::string Need = featureOf(Name, R);
        if (const char *Extra = immFeature(Name, *CI); *Extra)
          Need = Need.empty() ? Extra : Need + "+" + Extra;
        bool FeatOK = featuresOK(TF, Need);
        if (FeatOK && !(HasImpl && (OptLowerAll || std::getenv("SWAROG_LOWER_ALL")))) {
          Rep.add(F, Full, "native");
          continue; // legal on the target: stays a native instruction
        }
        if (!HasImpl) {
          switch (R->C) {
          case Cls::Hard:
            Fail(Full, F, Twine(R->Reason) + "; never lowered, target lacks " + Need);
            break;
          case Cls::OptIn:
            if (!allowed(R->Key))
              Fail(Full, F, Twine("target lacks ") + Need + "; opt-in '" + R->Key +
                                "' (-swarog-allow=" + R->Key + "): " + R->Reason);
            else
              Fail(Full, F, Twine("opt-in '") + R->Key + "' has no implementation for this intrinsic yet");
            break;
          case Cls::Native:
            Fail(Full, F, Twine("target lacks ") + Need + " and no lowering exists");
            break;
          }
          continue;
        }
        if (R->C == Cls::OptIn) {
          if (!allowed(R->Key)) {
            Fail(Full, F, Twine("target lacks ") + Need + "; opt-in '" + R->Key +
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
        if (X.OptInKey) {
          std::vector<Site> Sites;
          collectSites(&F, nullptr, Sites, 0);
          for (const Site &S : Sites)
            Warnings.push_back(std::string("swarog: warning: opt-in '") + X.OptInKey +
                               "': lowering " + Full.str() + " in function " + siteName(S) +
                               ": " + X.OptInReason + " (target " + T.CPU + ")");
        }
        if (R->C == Cls::OptIn)
          Rep.add(F, Full, std::string("lowered-optin:") + R->Key);
        else if (X.OptInKey)
          Rep.add(F, Full, std::string("lowered-optin:") + X.OptInKey);
        else
          Rep.add(F, Full, "lowered");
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
        // Header wrappers (always_inline, internal) disappear into their
        // callers; the report names the user's functions only.
        bool HeaderWrapper = F.hasFnAttribute(Attribute::AlwaysInline) &&
                             (F.hasLocalLinkage() || F.hasLinkOnceODRLinkage());
        if (!ReportDir.empty() && !HeaderWrapper) {
          FnFeatures Before = parseFnFeatures(F);
          SmallVector<StringRef, 32> AfterParts;
          std::string After = rewrittenFeatures(Before, T);
          StringRef(After).split(AfterParts, ',', -1, false);
          std::vector<std::string> Gone;
          for (const std::string &P : Before.Pos)
            if (!isModeFeature(P) && !llvm::is_contained(AfterParts, "+" + P))
              Gone.push_back(P);
          llvm::sort(Gone);
          Gone.erase(std::unique(Gone.begin(), Gone.end()), Gone.end());
          if (!Gone.empty())
            Rep.Dropped[F.getName().str()] = Gone;
        }
        rewriteAttributes(F, T);
        Changed = true;
      }
    }
    if (swarogConstMasks(M))
      Changed = true;
    if (OptCtCheck || std::getenv("SWAROG_CT_CHECK")) {
      if (swarogCtCheck(M, errs())) {
        errs() << "swarog: constant-time check FAILED; aborting\n";
        exit(1);
      }
    }
    if (!ReportDir.empty())
      writeReport(ReportDir, reportJson(M, T, Feats, Rep));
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
  return {LLVM_PLUGIN_API_VERSION, "SWARogLower", SWAROG_VERSION,
          [](PassBuilder &PB) {
            PB.registerPipelineParsingCallback(
                [](StringRef Name, ModulePassManager &MPM,
                   ArrayRef<PassBuilder::PipelineElement>) {
                  if (Name == "swarog-lower") {
                    MPM.addPass(SWARogLowerPass());
                    return true;
                  }
                  if (Name == "swarog-ct-check") {
                    MPM.addPass(SWARogCtCheckPass());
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
                [](ModulePassManager &MPM, OptimizationLevel SWAROG_EP_PHASE_PARAM) {
                  MPM.addPass(SWARogConstMasksPass());
                });
          }};
}
