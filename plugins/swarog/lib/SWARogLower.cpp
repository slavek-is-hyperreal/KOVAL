// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// SWARog: mechanical lowering of x86 target intrinsics (mainly AVX2) to
// target-independent LLVM IR, so that code written for AVX2 can be compiled
// for a CPU that lacks it. LLVM's own legalization then picks the best
// available instruction set (AVX -> SSE -> scalar) per operation.
//
// Properties:
//  * Fixed rules, rules/*.automagicon (no heuristics, no rewriting of source code).
//  * Every lowering is meant to be bit-identical to the native instruction
//    (known exceptions: the opt-ins, dpps NaN payloads, double FMA and the integer
//    float FMA helper under MXCSR.RC other than nearest); this is checked by plugins/swarog/test (random + edge-case inputs, native AVX2
//    under Intel SDE as the oracle).
//  * An x86 intrinsic whose ISA feature is missing on the target and that has
//    no lowering is a HARD ERROR (never silently kept).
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
#include "llvm/Bitcode/BitcodeReader.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/Function.h"
#include "llvm/IR/InlineAsm.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/InstIterator.h"
#include "llvm/IR/Instructions.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/Intrinsics.h"
#include "llvm/IR/IntrinsicsX86.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/PatternMatch.h"
#include "llvm/IR/Verifier.h"
#include "llvm/Linker/IRMover.h"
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
#include <array>
#include <functional>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <cstdio>
#include <map>
#include <set>
#include <memory>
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
    cl::desc("Opt-in lowerings, by the opt_in key of their rule (rules/*.automagicon; "
             "also $SWAROG_ALLOW)"));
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
static cl::opt<bool> OptListCells(
    "swarog-list-cells",
    cl::desc("Print what the pass does with every intrinsic on the target CPU (input of the "
             "support matrix, tools/automagicon/matrix.py) and exit: 'swarog-target: <cpu> "
             "<features>', then 'swarog-cell: <name> <rule> <feature spec> <decision>'"),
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
             "rounding (imm 1..3) rounds to nearest even, 5 floor/ceil compare the fraction with "
             "0 instead of x with trunc(x) (wrong under FTZ), 6 f32 rounding truncates with "
             "cvtps2dq (depends on MXCSR.RC), 7 half to float does not quiet a signalling NaN, "
             "8 float to half ignores MXCSR.DAZ, 9 half to float gives -0 for +0 under RC = down"),
    cl::init(0));
static cl::opt<int> OptDbgBaMut(
    "swarog-debug-review-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY (test/groups/badactor-mutation.sh): 150 the rounding constant is visible, 151 no "
             "feature of another alternative, 152 a minus of the target is not written, 153 fast-math attributes stay, "
             "154 constants stay visible (LLVM 18), 155 256-bit min and max as compare and select, 156 wide variable arguments stay direct, "
             "157 a feature implied by another one is lost, 158 the table of a run-time shuffle is not frozen"),
    cl::init(0));
static cl::opt<int> OptDbgF512Mut(
    "swarog-debug-f512-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY (stage 5B float512): 130 vcvtps2ph ignores DAZ with a directed immediate, "
             "131 unsigned to fp keeps -0 and embedded rounding of int to fp is nearest, 132 half fma ignores MXCSR.RC, 133 embedded rounding not set, "
             "134 MXCSR not restored, 135 float to integer range one bit too narrow and compare predicate reduced to 3 bits, 136 rndscale ignores the "
             "scale, 137 scalef ignores FTZ, 138 range -0/+0 order, fpclass denormal, fixupimm +1 token, "
             "139 getmant exponent parity and getexp of zero"),
    cl::init(0));
static cl::opt<int> OptDbgFmaMut(
    "swarog-debug-fma-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: 1 no NaN fix-up (plain llvm.fma, the old behaviour), "
             "2 NaN priority b before a, 3 no fneg look-through, 4 positive default NaN, "
             "6 f32 round-to-odd FMA without the odd fix-up, 7 f32 round-to-odd FMA with "
             "TwoSum missing its (c - bb) term, 8 f32 round-to-odd fix-up "
             "as 'bits | 1' instead of a step towards the error, 9 f32 FMA fast path without "
             "the midpoint test, 10 f32 FMA fast path also for denormal results"),
    cl::init(0));
static cl::opt<int> OptDbgAmxMut(
    "swarog-debug-amx-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY (test/groups/amx-mutation.sh): 160 a load keeps the split form, 161 a zeroed or "
             "written destination keeps it, 162 a load drops it only after the copy, 163 unsigned bytes split as "
             "signed, 164 a new configuration does not zero the tiles, 165 start_row stays, 166 the tile state is "
             "private to the object, 167 a __tile product does not start from its accumulator, 168 ldtilecfg takes "
             "any configuration, 170 a partial row copies 64 bytes, 171 start_row ignored by loads and stores, "
             "172 split form of the other signedness reused, 173 signedness of the operands swapped, "
             "174 VNNI without the column sums (ssd), 175 VNNI without the row sum (uud), 176 the saturating "
             "vpdpbusds, 177 zero skipping looks at half a dword, 178 BF16 fast path from "
             "exponent sum 120, 179 NaN of b before a, 180 MXCSR not restored, 182 a float "
             "product takes any split form, 183 no NaN order in the last two additions, 184 the accumulation order "
             "of VDPBF16PS, 185 MXCSR not set, 186 the real part adds its second term, 187 "
             "the imaginary part pairs the halves as the real one, 190 ties of float to BF16 away from even, 191 "
             "the high form written into the low half, 192 int to float under the caller's rounding, 193 FP8 sum in one double, 194 FP8 destination added "
             "before the sum is rounded, 195 HF8 and BF8 swapped in the mixed forms, 196 a function that forbids features shares its copies, "
             "197 start_row is not kept during a load, 198 __tile_zero takes any shape. Not mutations, for measurements: 1000 never "
             "skip zeros, 1001 always, 1002 no VNNI kernel"),
    cl::init(0));
static cl::opt<bool> OptDbgAmxEmit(
    "swarog-debug-amx-emit-runtime", cl::Hidden,
    cl::desc("TEST ONLY: add the AMX runtime to the module under the names swarog_amx_test_*"), cl::init(false));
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
    cl::desc("MUTATION TEST ONLY: remove the rule with this id"),
    cl::init(""));
static cl::opt<bool> OptDbgKeepHelperAttrs(
    "swarog-debug-keep-helper-attributes", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: link bitcode helpers with the attributes rustc gave them"),
    cl::init(false));
static cl::opt<bool> OptStripFeatures(
    "swarog-strip-features",
    cl::desc("Rewrite target-cpu/target-features of every function"),
    cl::init(true));
static cl::opt<bool> OptLowerAll(
    "swarog-lower-all",
    cl::desc("Lower every intrinsic that has a lowering even if the target supports it "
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
static cl::opt<std::string> OptX87(
    "swarog-x87",
    cl::desc("Floating-point arithmetic on x87 targets: fast (default: keep 80-bit "
             "intermediates and warn) or exact (round each float result through a "
             "32-bit volatile store/load; double is not exact yet) (also: $SWAROG_X87)"),
    cl::init(""));
static cl::opt<int> OptDbgX87Mut(
    "swarog-debug-x87-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: 1 skip all float rounding in x87 exact mode, "
             "2 use non-volatile store/load, 3 skip fadd, 4 skip fsub, 5 skip fmul, "
             "6 skip fdiv, 7 skip sqrt, 8 suppress x87 warning, 9 warn on SSE2/int, "
             "10 duplicate per-function warnings, 11 suppress double warning in exact mode, "
             "12 skip integer conversions, 13 leave a*b+c to the backend, 14 leave sums over a "
             "vector to the backend, 15 skip results of calls"),
    cl::init(0));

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
  std::vector<std::string> Extra;   // features that CPU does not bring: only the function attributes can
  std::vector<std::string> Without; // taken away from the CPU by the explicit feature list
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
  // target-cpu brings the features of the CPU back into every function: the minus goes there, too
  for (const std::string &K : Kept)
    if (K.size() > 1 && K[0] == '-' && K != "-rdtscp" && !T.has(StringRef(K).drop_front()))
      T.Without.push_back(K.substr(1));
  T.finish();
  TargetInfo Bare;
  targetFromMC(Bare, CPU, "", TT, nullptr);
  for (const std::string &F : T.Sorted)
    if (F != "rdtscp" && !Bare.has(F))
      T.Extra.push_back(F);
  return T;
}

// ---------------------------------------------------------------------------
// Rules. Which intrinsic is handled how is data: rules/*.automagicon
// (docs/rules.md), compiled by tools/automagicon into the tables included
// below the lowering functions. The action says what the pass may do with a
// call when the target LACKS the required feature (when the target has it, the
// call is kept as a native instruction):
//   Native  - error: no lowering exists
//   Error   - error: never lowered (reason in the message)
//   OptIn   - lowered only with -swarog-allow=<Key> (warning per use)
//   Lower   - lowered; with a Key, -swarog-allow=<Key> selects a weaker variant
//             of the lowering (warning per use)
// ---------------------------------------------------------------------------
enum class Action { Native, Error, OptIn, Lower };

struct Ctx;
struct Rule {
  const char *Match; // intrinsic name (ExactRules) or name prefix (PrefixRules)
  const char *Id;
  Action A;
  const char *Feature;       // feature spec that makes the intrinsic legal ("" = always)
  const char *NarrowFeature; // instead of Feature for 128/256-bit forms, or null
  // One more feature by operand, or null. For a null call: the feature it may ask for.
  const char *(*OperandFeature)(const CallInst *);
  const char *Key;    // opt-in key ("" = none)
  const char *Reason; // Error, or what the opt-in costs
  Value *(*Fn)(Ctx &);
  const char *Helpers; // bitcode helpers the lowering may link, "a,b" ("" = none)
};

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

// Is this the 128 or 256-bit form of an intrinsic (Rule::NarrowFeature)? By the width
// suffix, or else the first vector type of the overload mangling (.v16i8 ...).
bool isNarrow(StringRef Name) {
  if (Name.ends_with(".128") || Name.ends_with(".256"))
    return true;
  for (size_t P = Name.find(".v"); P != StringRef::npos; P = Name.find(".v", P + 1)) {
    StringRef T = Name.substr(P + 2);
    unsigned Cnt, Bits;
    if (!T.consumeInteger(10, Cnt) && (T.consume_front("i") || T.consume_front("f")) &&
        !T.consumeInteger(10, Bits))
      return Cnt * Bits < 512;
  }
  return false;
}

// The feature spec that makes an intrinsic legal.
std::string featureOf(StringRef Name, const Rule *R) {
  if (!R)
    return "";
  return R->NarrowFeature && isNarrow(Name) ? R->NarrowFeature : R->Feature;
}

// requires_operand: the SSE cmpps/cmppd/cmpss/cmpsd encodings take a 3-bit predicate;
// predicates 8..31 exist only in the VEX encoding (SDM Vol. 2A CMPPS, Table 3-1), so
// they need AVX. Without AVX the backend silently used imm[2:0] (EQ_UQ became EQ_OQ, ...).
const char *sseCmpPredicate(const CallInst *CI) {
  if (!CI)
    return "avx";
  auto *C = dyn_cast<ConstantInt>(CI->getArgOperand(2));
  if (OptDbgFpMut == 2)
    return "";
  return !C || (C->getZExtValue() & 0x18) ? "avx" : "";
}

// ---------------------------------------------------------------------------
// Lowering helpers
// ---------------------------------------------------------------------------
struct Ctx {
  IRBuilder<> &B;
  Instruction &CI; // a call, or for the llvm.*.half rules a conversion instruction
  const TargetInfo &T;
  Module &M;
  const Rule &R;
  std::string Err; // set by a lowering that cannot handle this call
  bool Variant = false; // the lowering took the opt-in variant of its rule
  // Was the opt-in variant of this rule (action "lower" with "opt_in") asked for?
  bool variant() { return Variant = R.Key[0] && allowedKey(R.Key); }
  Value *arg(unsigned I) { return CI.getOperand(I); }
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

// Mutations of the variable shuffles (tests only).
static cl::opt<int> OptDbgShufMut(
    "swarog-debug-shuffle-mutation", cl::init(0), cl::Hidden,
    cl::desc("1: pshufb ignores index bit 7; 2: vpermd compares index bit 3 too; 3: element extracts with a variable index"));

// All index elements known at compile time: the plain shuffle mask, else an empty vector.
// Element I is Low bits of the index, or N (the zero vector) when bit ZeroBit is set.
SmallVector<int, 16> constantIndex(Value *Idx, unsigned N, unsigned ZeroBit) {
  auto *C = dyn_cast<Constant>(Idx);
  SmallVector<int, 16> M;
  for (unsigned I = 0; C && I < N; ++I) {
    auto *E = dyn_cast_or_null<ConstantInt>(C->getAggregateElement(I));
    if (!E)
      return {};
    uint64_t V = E->getZExtValue();
    M.push_back(ZeroBit && (V & ZeroBit) ? (int)N : (int)(V & (N - 1)));
  }
  return M;
}

// The table of a run-time shuffle whose lowering reads every element and masks away those not asked for. In LLVM
// and/or with a poison element is poison, although the instruction (and shufflevector) ignores an element that no
// index selects: a frozen table has some value there.
Value *frozenTable(IRBuilder<> &B, Value *V) {
  if (auto *C = dyn_cast<Constant>(V); C && !C->containsUndefOrPoisonElement() && !isa<UndefValue>(C))
    return V;
  return OptDbgBaMut == 158 || isa<FreezeInst>(V) ? V : B.CreateFreeze(V);
}

// OR over K of P[K] where D == K, with D = index ^ position. No address and no branch depends
// on the index: the native instructions are constant time, and code relies on that.
Value *selectXorPerm(IRBuilder<> &B, ArrayRef<Value *> P, Value *D) {
  Type *VT = D->getType();
  Value *R = nullptr;
  for (unsigned K = 0; K < P.size(); ++K) {
    Value *Eq = B.CreateSExt(B.CreateICmpEQ(D, ConstantInt::get(VT, K)), VT);
    Value *T = B.CreateAnd(Eq, B.CreateBitCast(P[K], VT));
    R = R ? B.CreateOr(R, T) : T;
  }
  return R;
}
Constant *iotaVec(Type *VT) {
  SmallVector<Constant *, 16> V;
  for (unsigned I = 0; I < cast<FixedVectorType>(VT)->getNumElements(); ++I)
    V.push_back(ConstantInt::get(cast<FixedVectorType>(VT)->getElementType(), I));
  return ConstantVector::get(V);
}

// 128-bit pshufb of <16 x i8>. Without SSSE3: the 16 permutations P[K][J] = A[J ^ K] (one byte
// swap, the others are word and dword shuffles of it); byte J takes P[K] where K == J ^ index.
// Index bit 7 stays in the comparison and matches no K, so those bytes are zero.
Value *pshufb128(Ctx &X, Value *A, Value *S) {
  IRBuilder<> &B = X.B;
  if (X.T.has("ssse3")) {
    Function *F = swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_ssse3_pshuf_b_128);
    return B.CreateCall(F, {A, S});
  }
  Type *VT = A->getType();
  if (OptDbgShufMut == 3) {
    Value *R = Constant::getNullValue(VT), *Z8 = B.getInt8(0);
    for (unsigned I = 0; I < 16; ++I) {
      Value *Ix = B.CreateExtractElement(S, B.getInt32(I));
      Value *V = B.CreateExtractElement(A, B.CreateAnd(Ix, B.getInt8(15)));
      R = B.CreateInsertElement(R, B.CreateSelect(B.CreateICmpSLT(Ix, Z8), Z8, V), B.getInt32(I));
    }
    return R;
  }
  if (auto M = constantIndex(S, 16, 0x80); !M.empty())
    return shuf(B, A, Constant::getNullValue(VT), M);
  A = frozenTable(B, A);
  Type *W = vty(B.getInt16Ty(), 8), *Dw = vty(B.getInt32Ty(), 4);
  auto Words = [&](Value *V) { V = B.CreateBitCast(V, W); return shuf(B, V, V, {1, 0, 3, 2, 5, 4, 7, 6}); };
  auto Dwords = [&](Value *V, ArrayRef<int> M) { V = B.CreateBitCast(V, Dw); return shuf(B, V, V, M); };
  Value *P[16];
  P[0] = A;
  Value *Aw = B.CreateBitCast(A, W);
  P[1] = B.CreateOr(B.CreateShl(Aw, ConstantInt::get(W, 8)), B.CreateLShr(Aw, ConstantInt::get(W, 8)));
  P[2] = Words(P[0]);
  P[3] = Words(P[1]);
  for (unsigned K = 0; K < 4; ++K) {
    P[4 + K] = Dwords(P[K], {1, 0, 3, 2});
    P[8 + K] = Dwords(P[K], {2, 3, 0, 1});
    P[12 + K] = Dwords(P[K], {3, 2, 1, 0});
  }
  Value *D = B.CreateXor(B.CreateAnd(S, ConstantInt::get(VT, OptDbgShufMut == 1 ? 0x0f : 0x8f)), iotaVec(VT));
  return selectXorPerm(B, P, D);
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

// Rung selection: when the target has the 128-bit instruction (SSE2 or SSSE3, by its
// name), split a 256-bit AVX2 operation into two native 128-bit operations (exact,
// because the AVX2 forms work per 128-bit lane). Returns nullptr if not applicable.
bool genericOnly() {
  static bool Env = std::getenv("SWAROG_GENERIC_ONLY") != nullptr;
  return OptGenericOnly || Env;
}
Value *trySplit(Ctx &X, Intrinsic::ID ID) {
  const char *Need = Intrinsic::getBaseName(ID).starts_with("llvm.x86.sse2.") ? "sse2" : "ssse3";
  if (!X.T.has(Need) || genericOnly())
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

static cl::opt<int> OptDbgLogicMut(
    "swarog-debug-logic-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: 1 pternlog takes operand b for c and c for b"),
    cl::init(0));

static cl::opt<bool> OptDebugJoinMask(
    "swarog-debug-join-mask", cl::Hidden,
    cl::desc("Tests only: join the pieces of a wide vector with masks that are too long"));
static cl::opt<int> OptDbgRtMut(
    "swarog-debug-runtime-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: 1 the system call is marked free of side effects (two RDRAND "
             "may become one), 2 a failed getrandom reports success, 3 the node number is "
             "placed at bit 8 of TSC_AUX"),
    cl::init(0));

static cl::opt<int> OptDbgPermMut(
    "swarog-debug-perm-mutation", cl::Hidden,
    cl::desc("MUTATION TEST ONLY: 1 permd/permps on AVX picks the 128-bit half by index bit 3 "
             "instead of bit 2, 2 the halves swapped"),
    cl::init(0));

// vpermd / vpermps (r[i] = a[idx[i] & 7]). With AVX (Ivy Bridge): vpermilps on the low half
// copied to both halves and on the high half copied to both, each with idx[1:0] per element,
// then vblendvps picks the second where idx bit 2 is set (moved to the sign bit; blendv reads
// only that bit). Data movement only: no arithmetic, so MXCSR and NaN payloads do not matter.
Value *lowerPermVar(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Idx = X.arg(1);
  unsigned N = nelts(A);
  if (N == 8 && X.T.has("avx") && !genericOnly()) {
    Type *FT = vty(B.getFloatTy(), 8);
    Value *Af = B.CreateBitCast(A, FT);
    Value *Lo = shuf(B, Af, Af, {0, 1, 2, 3, 0, 1, 2, 3}), *Hi = shuf(B, Af, Af, {4, 5, 6, 7, 4, 5, 6, 7});
    if (OptDbgPermMut == 2)
      std::swap(Lo, Hi);
    Function *Pv = swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_avx_vpermilvar_ps_256);
    Value *PL = B.CreateCall(Pv, {Lo, Idx}), *PH = B.CreateCall(Pv, {Hi, Idx});
    Value *Sel = B.CreateShl(Idx, ConstantInt::get(Idx->getType(), OptDbgPermMut == 1 ? 28 : 29));
    Function *Bl = swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_avx_blendv_ps_256);
    return B.CreateBitCast(B.CreateCall(Bl, {PL, PH, B.CreateBitCast(Sel, FT)}), A->getType());
  }
  if (OptDbgShufMut == 3) {
    Value *R = PoisonValue::get(A->getType());
    for (unsigned I = 0; I < N; ++I) {
      Value *Ix = B.CreateAnd(B.CreateExtractElement(Idx, B.getInt32(I)), B.getInt32(N - 1));
      R = B.CreateInsertElement(R, B.CreateExtractElement(A, Ix), B.getInt32(I));
    }
    return R;
  }
  if (auto M = constantIndex(Idx, N, 0); !M.empty())
    return shuf(B, A, A, M);
  // As pshufb128: permutation K holds A[J ^ K] in element J.
  Type *IT = Idx->getType();
  Value *Ai = B.CreateBitCast(frozenTable(B, A), IT);
  SmallVector<Value *, 16> P;
  for (unsigned K = 0; K < N; ++K) {
    SmallVector<int, 16> M;
    for (unsigned J = 0; J < N; ++J)
      M.push_back(J ^ K);
    P.push_back(K ? shuf(B, Ai, Ai, M) : Ai);
  }
  Value *D = B.CreateXor(B.CreateAnd(Idx, ConstantInt::get(IT, OptDbgShufMut == 2 ? 2 * N - 1 : N - 1)), iotaVec(IT));
  return B.CreateBitCast(selectXorPerm(B, P, D), A->getType());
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

// vpternlogd/q (SDM Vol. 2C VPTERNLOGD): every result bit is bit
// (a<<2 | b<<1 | c) of the immediate, taken from the bits of a, b and c at
// that position. Split on a: each half is one of the 16 functions of b and c.
Value *logicOfTwo(IRBuilder<> &B, unsigned Table, Value *Y, Value *Z) {
  Value *Zero = Constant::getNullValue(Y->getType());
  Value *Ones = Constant::getAllOnesValue(Y->getType());
  switch (Table & 15) { // bit (y<<1 | z) is the result
  case 0: return Zero;
  case 1: return B.CreateNot(B.CreateOr(Y, Z));
  case 2: return B.CreateAnd(B.CreateNot(Y), Z);
  case 3: return B.CreateNot(Y);
  case 4: return B.CreateAnd(Y, B.CreateNot(Z));
  case 5: return B.CreateNot(Z);
  case 6: return B.CreateXor(Y, Z);
  case 7: return B.CreateNot(B.CreateAnd(Y, Z));
  case 8: return B.CreateAnd(Y, Z);
  case 9: return B.CreateNot(B.CreateXor(Y, Z));
  case 10: return Z;
  case 11: return B.CreateOr(B.CreateNot(Y), Z);
  case 12: return Y;
  case 13: return B.CreateOr(Y, B.CreateNot(Z));
  case 14: return B.CreateOr(Y, Z);
  default: return Ones;
  }
}

Value *lowerPternlog(Ctx &X) {
  auto *Imm = dyn_cast<ConstantInt>(X.arg(3));
  if (!Imm) {
    X.Err = "pternlog: the immediate operand must be a compile-time constant";
    return nullptr;
  }
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Y = X.arg(1), *Z = X.arg(2);
  if (OptDbgLogicMut == 1)
    std::swap(Y, Z);
  unsigned T = Imm->getZExtValue() & 255, T0 = T & 15, T1 = T >> 4;
  if (T0 == T1) // does not depend on a
    return logicOfTwo(B, T0, Y, Z);
  if (T1 == (T0 ^ 15))
    return B.CreateXor(A, logicOfTwo(B, T0, Y, Z));
  Value *IfSet = logicOfTwo(B, T1, Y, Z), *IfClear = logicOfTwo(B, T0, Y, Z);
  if (T0 == 0)
    return B.CreateAnd(A, IfSet);
  if (T1 == 0)
    return B.CreateAnd(B.CreateNot(A), IfClear);
  return B.CreateOr(B.CreateAnd(A, IfSet), B.CreateAnd(B.CreateNot(A), IfClear));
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

// The addresses of a gather or scatter: base + offset as the instruction computes them, integers that
// wrap at the pointer width. Not a GEP: that would say that every address lies in the object of the
// base, and the optimizer would drop stores to other objects, or the whole function for a null base.
Value *gatherPtrs(Ctx &X, Value *Base, Value *Off64) {
  IRBuilder<> &B = X.B;
  unsigned N = nelts(Off64);
  Type *IP = X.CI.getModule()->getDataLayout().getIntPtrType(Base->getType());
  Value *Sum = B.CreateAdd(B.CreateVectorSplat(N, B.CreatePtrToInt(Base, IP)), B.CreateTrunc(Off64, vty(IP, N)));
  return B.CreateIntToPtr(Sum, vty(Base->getType(), N));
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
  Value *Ptrs = gatherPtrs(X, Base, Off);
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
// native code itself is not stable there; see docs/guarantees.md.
// The value for non-NaN inputs is computed exactly (fmaSoft), so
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

// ---- bitcode helpers (helpers/, docs/helpers.md) ------------------------------
// HelperBitcode: helpers/src compiled by rustc when the plugin was built.
#include "SWARogHelpers.inc"

// The helper Name of the current rule as function "swarog.<Name with '.' for '_'>" of the
// module; linked from the embedded bitcode on first use. The program's module gets an
// internal function without any attribute of the Rust build (target-cpu, probe-stack, ...):
// like every function it then takes the CPU and features of the target (rewriteAttributes).
// IRMover and not Linker: the statically linked opt 19 and 23 do not export Linker.
Function *linkBitcodeHelper(Module &M, LLVMContext &C, StringRef Name) {
  auto Fatal = [&](const Twine &Why) {
    report_fatal_error("swarog: helper " + Name + ": " + Why, /*gen_crash_diag=*/false);
  };
  std::string As = "swarog." + Name.str();
  std::replace(As.begin(), As.end(), '_', '.');
  if (Function *F = M.getFunction(As))
    return F;
  StringRef Bytes(reinterpret_cast<const char *>(HelperBitcode), sizeof HelperBitcode);
  Expected<std::unique_ptr<Module>> Parsed = parseBitcodeFile(MemoryBufferRef(Bytes, "swarog-helpers"), C);
  if (!Parsed)
    Fatal("cannot read the bitcode: " + toString(Parsed.takeError()));
  std::unique_ptr<Module> HM = std::move(*Parsed);
  Function *H = HM->getFunction("swarog_" + Name.str());
  if (!H || H->isDeclaration())
    Fatal("not in the bitcode");
  // The helpers are scalar code without memory access, so they do not depend on the data
  // layout they were compiled with (x86-64) and also serve 32-bit modules.
  HM->setDataLayout(M.getDataLayout());
  HM->setTargetTriple(M.getTargetTriple());
  for (const char *MD : {"llvm.module.flags", "llvm.ident"})
    if (NamedMDNode *N = HM->getNamedMetadata(MD))
      N->eraseFromParent();
  if (!HM->global_empty())
    Fatal("the bitcode has global variables");
  for (Function &F : *HM) {
    if (F.isDeclaration()) {
      if (!F.isIntrinsic() || F.getName().starts_with("llvm.x86."))
        Fatal("calls " + F.getName());
      continue;
    }
    F.clearMetadata();
    F.setUnnamedAddr(GlobalValue::UnnamedAddr::None);
    if (OptDbgKeepHelperAttrs)
      continue;
    F.setAttributes(AttributeList());
    F.addFnAttr(Attribute::NoUnwind);
    F.setDoesNotAccessMemory();
  }
  H->setName(As);
  IRMover Mover(M);
  if (Error E = Mover.move(std::move(HM), {H}, [](GlobalValue &, IRMover::ValueAdder) {}, false))
    Fatal("cannot link: " + toString(std::move(E)));
  Function *F = M.getFunction(As);
  F->setLinkage(GlobalValue::InternalLinkage);
  return F;
}

Function *bitcodeHelper(Ctx &X, StringRef Name) {
  if (!llvm::is_contained(llvm::split(X.R.Helpers, ','), Name))
    report_fatal_error("swarog: helper " + Name + ": not named by rule " + X.R.Id, /*gen_crash_diag=*/false);
  return linkBitcodeHelper(X.M, X.C(), Name);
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
// the caller checks the target). The TwoSum proof assumes round to nearest; under a
// directed MXCSR.RC the odd step only needs the sign of e, and the generated tests
// (LLVM 18) give the directed result (the integer helper rounds to nearest even).
// Steps 2-4 for s = p + c already computed (DT, IT: the double and i64 types of the shape).
Value *fmaOddFinish(IRBuilder<> &B, Type *Ty, Value *P, Value *C64, Value *S) {
  Type *DT = S->getType(), *IT = B.getInt64Ty();
  if (auto *VT = dyn_cast<FixedVectorType>(DT))
    IT = vty(IT, VT->getNumElements());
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

// The fast path (-swarog-fma-impl=odd-always / $SWAROG_FMA_IMPL turns it off, for comparisons).
bool fmaFastPath() {
  std::string Impl = OptFmaImpl;
  if (Impl.empty())
    if (const char *E = std::getenv("SWAROG_FMA_IMPL"))
      Impl = E;
  return Impl != "odd-always";
}

Value *fmaOddBody(IRBuilder<> &B, Value *A, Value *Bv, Value *C) {
  Type *Ty = A->getType();
  Type *DT = B.getDoubleTy();
  if (auto *VT = dyn_cast<FixedVectorType>(Ty))
    DT = vty(DT, VT->getNumElements());
  Value *A64 = B.CreateFPExt(A, DT), *B64 = B.CreateFPExt(Bv, DT), *C64 = B.CreateFPExt(C, DT);
  Value *P = B.CreateFMul(A64, B64); // exact
  return fmaOddFinish(B, Ty, P, C64, B.CreateFAdd(P, C64));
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

// Emits Body(V) inline, or, in a function with loose FP attributes, in a separate noinline
// function without them, for a sequence that is only right if every step is done as written.
Value *exactFP(IRBuilder<> &B, Module &M, StringRef Name, Value *V,
               function_ref<Value *(IRBuilder<> &, Value *)> Body) {
  if (!looseFPFunction(*B.GetInsertBlock()->getParent()))
    return Body(B, V);
  Type *Ty = V->getType();
  std::string N = ("swarog." + Name + "." +
                   (Ty->isVectorTy() ? "v" + Twine(asVec(Ty)->getNumElements()) : Twine("")) +
                   (Ty->getScalarType()->isFloatTy() ? "f32" : "f64")).str();
  Function *F = M.getFunction(N);
  if (!F) {
    F = Function::Create(FunctionType::get(Ty, {Ty}, false), GlobalValue::InternalLinkage, N, M);
    F->addFnAttr(Attribute::NoUnwind);
    F->addFnAttr(Attribute::NoInline);
    F->setDoesNotAccessMemory();
    IRBuilder<> HB(BasicBlock::Create(M.getContext(), "entry", F));
    HB.CreateRet(Body(HB, F->getArg(0)));
  }
  return B.CreateCall(F, {V});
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
// effective target has SSE2, else the integer helper (helpers/src/fma.rs, also for f64). -swarog-fma-impl / $SWAROG_FMA_IMPL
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

Value *fmaSoft(Ctx &X, Value *A, Value *Bv, Value *C) {
  IRBuilder<> &B = X.B;
  Type *Ty = A->getType();
  bool F32 = Ty->getScalarType()->isFloatTy();
  if (F32 && fmaUseOdd(X.T))
    return fmaOdd(B, X.M, A, Bv, C);
  Function *H = bitcodeHelper(X, F32 ? "fma_f32" : "fma_f64");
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

// The f32 fast path. s = RN53(p + c) is monotonic in the exact value and every midpoint of
// two adjacent floats is a double, so where s is not such a midpoint, RN24(s) = RN24(p + c):
// the round-to-odd fix-up only matters at a midpoint. In the normal float range a midpoint is
// a double whose low 29 significand bits are 1 and 28 zeros. Below 2^-126 the float grid is
// coarser: a nonzero |s| < 2^-126 takes the exact path; s = 0 is exact (p and c are
// multiples of 2^-298, so a nonzero sum cannot round to 0). A NaN s (NaN input or invalid
// operation) takes the exact path, which applies the NaN rules; inf is s itself. Returns
// fptrunc(s) and the condition "some element needs the exact path".
std::pair<Value *, Value *> fmaFastSum(IRBuilder<> &B, Value *A, Value *Bv, Value *C) {
  Type *Ty = A->getType();
  Type *DT = B.getDoubleTy(), *IT = B.getInt64Ty();
  if (auto *VT = dyn_cast<FixedVectorType>(Ty)) {
    DT = vty(DT, VT->getNumElements());
    IT = vty(IT, VT->getNumElements());
  }
  Value *P = B.CreateFMul(B.CreateFPExt(A, DT), B.CreateFPExt(Bv, DT)); // exact
  Value *S = B.CreateFAdd(P, B.CreateFPExt(C, DT));
  // midpoint: the low 32 bits of each double, shifted left by 3, are 0x80000000
  unsigned N = Ty->isVectorTy() ? asVec(Ty)->getNumElements() : 1;
  Value *Lo;
  if (Ty->isVectorTy()) {
    SmallVector<int, 16> Ev;
    for (unsigned I = 0; I < N; ++I)
      Ev.push_back(2 * I);
    Value *W = B.CreateBitCast(S, vty(B.getInt32Ty(), 2 * N));
    Lo = B.CreateShuffleVector(W, W, Ev);
  } else {
    Lo = B.CreateTrunc(B.CreateBitCast(S, IT), B.getInt32Ty());
  }
  Type *LT = Lo->getType();
  Value *Mid = B.CreateICmpEQ(B.CreateShl(Lo, ConstantInt::get(LT, 3)), ConstantInt::get(LT, 0x80000000u));
  if (OptDbgFmaMut == 9) // MUTATION TEST ONLY
    Mid = ConstantInt::getFalse(Mid->getType());
  // not (|s| >= 2^-126 or s == 0): a nonzero value below the normal floats, or NaN
  // (s is never a denormal double, so MXCSR.DAZ does not change these compares)
  Value *Abs = B.CreateUnaryIntrinsic(Intrinsic::fabs, S);
  Value *Tiny = B.CreateAnd(B.CreateFCmpULT(Abs, ConstantFP::get(DT, 0x1p-126)),
                            B.CreateFCmpUNE(S, ConstantFP::get(DT, 0.0)));
  if (OptDbgFmaMut == 10) // MUTATION TEST ONLY: denormal results on the fast path (NaN still not)
    Tiny = B.CreateFCmpUNO(S, S);
  Value *Need = B.CreateOr(Mid, Tiny);
  if (Need->getType()->isVectorTy())
    Need = B.CreateOrReduce(Need);
  return {B.CreateFPTrunc(S, Ty), Need};
}

// The NaN rules of the instruction around a value R computed for the operands (a, b, c as
// written, before the negations of the form).
Value *fmaNaN(IRBuilder<> &B, Value *A, Value *Bv, Value *C, Value *R) {
  Type *Ty = A->getType();
  unsigned W = Ty->getScalarType()->getPrimitiveSizeInBits();
  Type *IT = Ty->isVectorTy() ? (Type *)vty(B.getIntNTy(W), asVec(Ty)->getNumElements()) : B.getIntNTy(W);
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

// Opt-in "fma-unfused": multiply, then add (two roundings, like a target without FMA
// compiling a*b+c). NOT the fused result: it differs whenever the product is inexact.
// NegC: one flag per element (fmaddsub/fmsubadd differ per element) or one flag.
Value *fmaHw(Ctx &X, Value *A, Value *Bv, Value *C, bool NegP, ArrayRef<bool> NegC, bool Unfused) {
  IRBuilder<> &B = X.B;
  Type *Ty = A->getType();
  Type *ST = Ty->getScalarType();
  unsigned W = ST->getPrimitiveSizeInBits();
  unsigned N = Ty->isVectorTy() ? asVec(Ty)->getNumElements() : 1;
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
  // The opt-in gives up the exact value, so it does not pay for exact NaN payloads
  // either: NaN inputs give a NaN, with the bits mulps/addps produce.
  if (Unfused)
    return B.CreateFAdd(B.CreateFMul(An, Bv), Cs);
  // f32 fast path (fmaFastSum): if (some element needs it) { the exact path, NaN rules
  // included } else fptrunc(s). Not in functions with loose FP attributes: the backend could
  // there turn fptrunc(fpext(a) * fpext(b) + fpext(c)) into float arithmetic.
  Value *Fast = nullptr;
  BasicBlock *Head = nullptr, *Tail = nullptr;
  if (W == 32 && fmaUseOdd(X.T) && fmaFastPath() && !looseFPFunction(*B.GetInsertBlock()->getParent())) {
    Value *Need;
    std::tie(Fast, Need) = fmaFastSum(B, An, Bv, Cs);
    Head = B.GetInsertBlock();
    Tail = Head->splitBasicBlock(B.GetInsertPoint(), "swarog.fma.join");
    Head->getTerminator()->eraseFromParent();
    BasicBlock *Exact = BasicBlock::Create(B.getContext(), "swarog.fma.exact", Head->getParent(), Tail);
    IRBuilder<>(Head).CreateCondBr(Need, Exact, Tail);
    B.SetInsertPoint(Exact);
  }
  Value *Res = fmaNaN(B, A, Bv, C, fmaSoft(X, An, Bv, Cs));
  if (!Fast)
    return Res;
  BasicBlock *ExactEnd = B.GetInsertBlock();
  B.CreateBr(Tail);
  B.SetInsertPoint(&*Tail->begin());
  PHINode *Phi = B.CreatePHI(Ty, 2, "swarog.fma");
  Phi->addIncoming(Fast, Head);
  Phi->addIncoming(Res, ExactEnd);
  return Phi;
}

// llvm.fma / llvm.fmuladd in a function compiled for FMA (vfmadd/vfmsub/vfnmadd/vfnmsub)
Value *lowerFmaGeneric(Ctx &X) {
  bool NA = false, NB = false, NC = false;
  Value *A = stripFNeg(X.B, X.arg(0), NA);
  Value *Bv = stripFNeg(X.B, X.arg(1), NB);
  Value *C = stripFNeg(X.B, X.arg(2), NC);
  return fmaHw(X, A, Bv, C, NA != NB, {NC}, X.variant());
}

// lower/mem512.inc: the forms whose rounding operand is not 4
static Value *fmaRounded(Ctx &X, Value *A, Value *Bv, Value *C, bool NegP, ArrayRef<bool> NegC, unsigned Rc);

// fmaddsub (even elements a*b-c, odd a*b+c); fmsubadd is fmaddsub(a, b, -c) in
// clang and Rust. AVX-512 forms carry a rounding operand: 4 (current direction)
// has the same meaning as the VEX form.
Value *lowerFmaAddSub(Ctx &X) {
  uint64_t Rc = 4;
  if (cast<CallInst>(X.CI).arg_size() > 3 && !constImm(X, 3, "vfmaddsub", Rc))
    return nullptr;
  bool NA = false, NB = false, NC = false;
  // (there is no negated fmaddsub: with an embedded rounding, fnegs of a or b stay)
  Value *A = Rc == 4 ? stripFNeg(X.B, X.arg(0), NA) : X.arg(0);
  Value *Bv = Rc == 4 ? stripFNeg(X.B, X.arg(1), NB) : X.arg(1);
  Value *C = stripFNeg(X.B, X.arg(2), NC);
  unsigned N = nelts(A);
  SmallVector<bool, 16> Neg;
  for (unsigned I = 0; I < N; ++I)
    Neg.push_back((I % 2 == 0) != NC);
  if (Rc != 4)
    return fmaRounded(X, A, Bv, C, false, Neg, Rc);
  return fmaHw(X, A, Bv, C, NA != NB, Neg, X.variant());
}

// avx512.vfmadd.ps.512 / pd.512 / f32 / f64 with a rounding operand
Value *lowerFmaRound(Ctx &X) {
  uint64_t Rc;
  if (!constImm(X, 3, "vfmadd", Rc))
    return nullptr;
  bool NA = false, NB = false, NC = false;
  Value *A = stripFNeg(X.B, X.arg(0), NA);
  Value *Bv = stripFNeg(X.B, X.arg(1), NB);
  Value *C = stripFNeg(X.B, X.arg(2), NC);
  if (Rc != 4) // never the unfused opt-in: it would ignore the rounding
    return fmaRounded(X, A, Bv, C, NA != NB, {NC}, Rc);
  return fmaHw(X, A, Bv, C, NA != NB, {NC}, X.variant());
}

// ---- AVX1 / F16C / FMA pieces (lowered only for targets below them) --------
Value *concat128(IRBuilder<> &B, ArrayRef<Value *> Parts);

Value *lowerFMax(Ctx &X, bool Max) {
  IRBuilder<> &B = X.B;
  Value *A = X.arg(0), *Bv = X.arg(1);
  // The 128-bit instruction on both halves: it obeys MXCSR.DAZ. (A compare and select returns the
  // operand itself, and the optimizer may drop the compare.)
  bool PS = A->getType()->getScalarType()->isFloatTy();
  if (X.T.has(PS ? "sse" : "sse2") && !genericOnly() && OptDbgBaMut != 155) {
    Intrinsic::ID ID = PS ? (Max ? Intrinsic::x86_sse_max_ps : Intrinsic::x86_sse_min_ps)
                          : (Max ? Intrinsic::x86_sse2_max_pd : Intrinsic::x86_sse2_min_pd);
    Function *F = swarog_compat::intrinsicDecl(&X.M, ID);
    unsigned N = nelts(A), H = PS ? 4 : 2;
    SmallVector<Value *, 4> R;
    for (unsigned I = 0; I < N; I += H) {
      SmallVector<int, 4> M;
      for (unsigned J = 0; J < H; ++J)
        M.push_back(I + J);
      R.push_back(B.CreateCall(F, {shuf(B, A, A, M), shuf(B, Bv, Bv, M)}));
    }
    return concat128(B, R);
  }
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
Value *roundCurrentBody(IRBuilder<> &B, Value *V) {
  Type *Ty = V->getType();
  bool F32 = Ty->getScalarType()->isFloatTy();
  Constant *Mg = ConstantFP::get(Ty, F32 ? 8388608.0 : 4503599627370496.0);
  Value *Small = B.CreateFCmpOLT(B.CreateUnaryIntrinsic(Intrinsic::fabs, V), Mg);
  // The optimizer computes an add of constants in the default direction. V may become a constant
  // later (inlining), so the magic number goes through an empty asm that hides its value.
  Type *Sc = Ty->getScalarType();
  Value *Hidden = B.CreateCall(InlineAsm::get(FunctionType::get(Sc, {Sc}, false), "", "=x,0", false),
                               {ConstantFP::get(Sc, F32 ? 8388608.0 : 4503599627370496.0)});
  if (OptDbgBaMut == 150)
    Hidden = ConstantFP::get(Sc, F32 ? 8388608.0 : 4503599627370496.0);
  if (auto *VT = dyn_cast<FixedVectorType>(Ty))
    Hidden = B.CreateVectorSplat(VT->getNumElements(), Hidden);
  Value *Sg = B.CreateBinaryIntrinsic(Intrinsic::copysign, Hidden, V);
  Value *R = B.CreateFSub(B.CreateFAdd(V, Sg), Sg);
  R = B.CreateBinaryIntrinsic(Intrinsic::copysign, R, V);
  Value *Other = B.CreateSelect(B.CreateFCmpUNO(V, V), B.CreateFAdd(V, V), V);
  return B.CreateSelect(Small, R, Other);
}

Value *roundCurrentDirection(Ctx &X, Value *V) {
  if (!X.T.has("sse2"))
    return X.B.CreateUnaryIntrinsic(Intrinsic::rint, V); // no MXCSR to honour
  return exactFP(X.B, X.M, "round.cur", V, roundCurrentBody);
}

// Applies Fn to V in pieces of K elements (a scalar is one piece; missing elements are
// zero) and joins the results.
Value *inChunks(IRBuilder<> &B, Value *V, unsigned K, function_ref<Value *(Value *)> Fn) {
  auto *VT = dyn_cast<FixedVectorType>(V->getType());
  if (!VT) {
    Value *W = Constant::getNullValue(vty(V->getType(), K));
    return B.CreateExtractElement(Fn(B.CreateInsertElement(W, V, B.getInt32(0))), B.getInt32(0));
  }
  unsigned N = VT->getNumElements();
  auto Seq = [](unsigned From, unsigned Len, unsigned End) {
    SmallVector<int, 32> M;
    for (unsigned I = From; I < From + Len; ++I)
      M.push_back(std::min(I, End));
    return M;
  };
  SmallVector<Value *, 8> Parts;
  for (unsigned I = 0; I < N; I += K)
    Parts.push_back(Fn(N == K ? V : shuf(B, V, Constant::getNullValue(VT), Seq(I, K, N))));
  while (Parts.size() > 1) {
    if (Parts.size() % 2)
      Parts.push_back(PoisonValue::get(Parts[0]->getType()));
    unsigned Len = nelts(Parts[0]); // before the loop replaces Parts[0] with a joined vector
    for (unsigned I = 0; I < Parts.size() / 2; ++I)
      Parts[I] = shuf(B, Parts[2 * I], Parts[2 * I + 1],
                      Seq(0, 2 * (OptDebugJoinMask ? nelts(Parts[0]) : Len), ~0u));
    Parts.resize(Parts.size() / 2);
  }
  return nelts(Parts[0]) == N ? Parts[0] : shuf(B, Parts[0], Parts[0], Seq(0, N, ~0u));
}

// Rounding to an integer in a fixed direction with SSE2 only (roundps/roundpd imm 0..3 and
// C round()), for one <4 x float> or <2 x double>. Without it LLVM calls libm (floorf,
// roundevenf, ...) once per element on a target below SSE4.1.
// MXCSR: the steps have exact results, or a result that is corrected whatever its
// rounding was, so RC does not matter. DAZ: the instruction reads a denormal input as zero;
// so do the compares below. FTZ: the instruction ignores it, therefore no compare may use
// x - trunc(x): for a denormal x that difference is x itself and would be flushed.
enum class Rnd { Nearest = 0, Floor = 1, Ceil = 2, Trunc = 3, Away = 4 };
Value *roundStaticBody(IRBuilder<> &B, Value *V, Rnd R) {
  Type *Ty = V->getType();
  bool F32 = Ty->getScalarType()->isFloatTy();
  unsigned W = F32 ? 32 : 64;
  auto *IT = vty(B.getIntNTy(W), F32 ? 4 : 2);
  Constant *SignC = ConstantInt::get(IT, APInt::getSignMask(W));
  Constant *One = ConstantFP::get(Ty, 1.0), *Mg = ConstantFP::get(Ty, F32 ? 0x1p23 : 0x1p52);
  auto Int = [&](Value *A) { return B.CreateBitCast(A, IT); };
  auto Fp = [&](Value *A) { return B.CreateBitCast(A, Ty); };
  auto OneIf = [&](Value *C) { return Fp(B.CreateAnd(B.CreateSExt(C, IT), Int(One))); };
  Value *I = Int(V), *Sign = B.CreateAnd(I, SignC);
  Value *Ax = Fp(B.CreateAnd(I, B.CreateNot(SignC)));
  Value *Small = B.CreateFCmpOLT(Ax, Mg); // else: already integral, inf or NaN
  // T = trunc(V) with the sign of V, for the small elements; OddV: T is odd
  Value *T, *OddV = nullptr;
  if (F32) {
    Module *M = B.GetInsertBlock()->getModule();
    Intrinsic::ID Cvt = OptDbgFpMut == 6 ? Intrinsic::x86_sse2_cvtps2dq : Intrinsic::x86_sse2_cvttps2dq;
    Value *N = B.CreateCall(swarog_compat::intrinsicDecl(M, Cvt), {V}); // truncates whatever RC is
    T = B.CreateSIToFP(N, Ty);
    OddV = B.CreateAnd(N, ConstantInt::get(IT, 1));
  } else {
    // |V| + 2^52 - 2^52 is |V| rounded to one of its two integer neighbours (RC picks which)
    Value *Q = B.CreateFSub(B.CreateFAdd(Ax, Mg), Mg);
    Value *At = B.CreateFSub(Q, OneIf(B.CreateFCmpOGT(Q, Ax)));
    if (R == Rnd::Nearest)
      OddV = B.CreateAnd(Int(B.CreateFAdd(At, Mg)), ConstantInt::get(IT, 1));
    T = Fp(B.CreateOr(Int(At), Sign));
  }
  Value *Res = T;
  if (R == Rnd::Floor || R == Rnd::Ceil) {
    bool Fl = R == Rnd::Floor;
    Value *L = V, *Rt = T;
    if (OptDbgFpMut == 5) { // MUTATION TEST ONLY (the fence keeps the optimizer from undoing it)
      L = B.CreateIntrinsic(Intrinsic::arithmetic_fence, {Ty}, {B.CreateFSub(V, T)});
      Rt = Constant::getNullValue(Ty);
    }
    Value *Adj = OneIf(Fl ? B.CreateFCmpOLT(L, Rt) : B.CreateFCmpOGT(L, Rt));
    Res = Fl ? B.CreateFSub(T, Adj) : B.CreateFAdd(T, Adj);
  } else if (R != Rnd::Trunc) {
    auto Abs = [&](Value *A) { return Fp(B.CreateAnd(Int(A), B.CreateNot(SignC))); };
    Value *At = Abs(T), *D = B.CreateFSub(Ax, At); // the fraction, exact (flushed only far below 0.5)
    Constant *Half = ConstantFP::get(Ty, 0.5);
    Value *Up = R == Rnd::Away
                    ? B.CreateFCmpOGE(D, Half)
                    : B.CreateOr(B.CreateFCmpOGT(D, Half),
                                 B.CreateAnd(B.CreateFCmpOEQ(D, Half),
                                             B.CreateICmpNE(OddV, Constant::getNullValue(IT))));
    Res = B.CreateFAdd(At, OneIf(Up));
  }
  // the result has the sign of V, also when it is zero
  Value *RI = B.CreateOr(B.CreateAnd(Int(Res), B.CreateNot(SignC)), Sign);
  Constant *Quiet = ConstantInt::get(IT, APInt::getOneBitSet(W, F32 ? 22 : 51));
  Value *Big = B.CreateOr(I, B.CreateAnd(B.CreateSExt(B.CreateFCmpUNO(V, V), IT), Quiet));
  return Fp(B.CreateSelect(Small, RI, Big));
}

Value *roundStatic(Ctx &X, Value *V, Rnd R) {
  static const char *Names[] = {"round.nearest", "round.floor", "round.ceil", "round.trunc", "round.away"};
  return inChunks(X.B, V, V->getType()->getScalarType()->isFloatTy() ? 4 : 2, [&](Value *P) {
    return exactFP(X.B, X.M, Names[(int)R], P, [&](IRBuilder<> &B, Value *A) { return roundStaticBody(B, A, R); });
  });
}

bool lowerAll() {
  static bool Env = std::getenv("SWAROG_LOWER_ALL") != nullptr;
  return OptLowerAll || Env;
}

Value *roundByImm(Ctx &X, unsigned V, Value *Val) {
  IRBuilder<> &B = X.B;
  Intrinsic::ID ID;
  if (V & 4)
    return roundCurrentDirection(X, Val);
  // with SSE4.1 (vroundps for a target without AVX) LLVM has the instruction
  if (X.T.has("sse2") && (!X.T.has("sse4.1") || lowerAll()))
    return roundStatic(X, Val, (Rnd)(V & 3));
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

// llvm.floor, ceil, trunc, roundeven, rint, nearbyint and round in a function compiled for
// SSE4.1, where the backend would have used roundps/roundpd.
Value *lowerRoundGeneric(Ctx &X) {
  Value *V = X.arg(0);
  switch (cast<CallInst>(X.CI).getIntrinsicID()) {
  case Intrinsic::floor: return roundStatic(X, V, Rnd::Floor);
  case Intrinsic::ceil: return roundStatic(X, V, Rnd::Ceil);
  case Intrinsic::trunc: return roundStatic(X, V, Rnd::Trunc);
  case Intrinsic::roundeven: return roundStatic(X, V, Rnd::Nearest);
  case Intrinsic::round: return roundStatic(X, V, Rnd::Away);
  default: return roundCurrentDirection(X, V); // rint, nearbyint
  }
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

Value *readMxcsr(Ctx &X) {
  Function *F = X.CI.getFunction();
  IRBuilder<> EB(&*F->getEntryBlock().getFirstInsertionPt());
  AllocaInst *Slot = EB.CreateAlloca(X.B.getInt32Ty(), nullptr, "swarog.mxcsr");
  X.B.CreateCall(swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_sse_stmxcsr), {Slot});
  return X.B.CreateLoad(X.B.getInt32Ty(), Slot);
}

// Denormal elements of a float vector become zeros of their sign where Daz (i1) is set.
Value *dazPs(IRBuilder<> &B, Value *V, Value *Daz) {
  unsigned N = nelts(V);
  auto *IT = vty(B.getInt32Ty(), N);
  Value *I = B.CreateBitCast(V, IT);
  Value *Den = B.CreateICmpEQ(B.CreateAnd(I, ConstantInt::get(IT, 0x7F800000)), Constant::getNullValue(IT));
  Value *Z = B.CreateAnd(Den, B.CreateVectorSplat(N, Daz));
  return B.CreateBitCast(B.CreateSelect(Z, B.CreateAnd(I, ConstantInt::get(IT, 0x80000000u)), I), V->getType());
}

// <N x float> to <N x i16> as vcvtps2ph with the immediate Imm does it.
Value *cvtPs2PhImm(Ctx &X, Value *A, uint64_t Imm) {
  IRBuilder<> &B = X.B;
  Value *Csr = X.T.has("sse") ? readMxcsr(X) : nullptr; // RC (imm bit 2) and DAZ
  Value *Mode;
  if (Imm & 4) {
    // MXCSR.RC at run time. MXCSR exists only with SSE.
    if (!X.T.has("sse")) {
      X.Err = "vcvtps2ph imm8 bit 2 (rounding from MXCSR.RC) needs MXCSR, and the target has no SSE";
      return nullptr;
    }
    Mode = B.CreateAnd(B.CreateLShr(Csr, 13), 3);
    if (OptDbgFpMut == 3)
      Mode = B.getInt32(0);
  } else {
    Mode = B.getInt32(OptDbgFpMut == 4 ? 0 : Imm & 3);
  }
  // the instruction reads a denormal input as zero under MXCSR.DAZ, whatever the immediate
  if (Csr && !(OptDbgF512Mut == 130 && !(Imm & 4)))
    A = dazPs(B, A, B.CreateICmpNE(B.CreateAnd(Csr, 0x40), B.getInt32(0)));
  return cvtPs2PhInt(B, A, Mode);
}

Value *lowerCvtPs2Ph(Ctx &X) {
  IRBuilder<> &B = X.B;
  uint64_t Imm;
  if (!constImm(X, 1, "vcvtps2ph", Imm))
    return nullptr;
  Value *I = cvtPs2PhImm(X, X.arg(0), Imm);
  if (!I || nelts(I) == 8)
    return I;
  SmallVector<int, 8> M = {0, 1, 2, 3, 4, 4, 4, 4};
  return shuf(B, I, Constant::getNullValue(I->getType()), M);
}

// fptrunc float to half in a function compiled for F16C: vcvtps2ph with imm 4, i.e.
// MXCSR.RC; like the instruction it reads a denormal input as zero when MXCSR.DAZ is set.
// Without this LLVM calls __truncsfhf2 (compiler-rt / libgcc) per element.
Value *lowerFpTruncHalf(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *Csr = readMxcsr(X), *V = X.arg(0);
  Value *Mode = B.CreateAnd(B.CreateLShr(Csr, 13), 3);
  Value *Daz = B.CreateICmpNE(B.CreateAnd(Csr, 0x40), B.getInt32(0));
  if (OptDbgFpMut == 8)
    Daz = B.getFalse();
  Value *R = inChunks(B, V, 4, [&](Value *P) {
    return cvtPs2PhInt(B, dazPs(B, P, Daz), Mode);
  });
  return B.CreateBitCast(R, X.CI.getType());
}

// fpext of half in a function compiled for F16C: vcvtph2ps, exact for every input. A
// signalling NaN is quieted; a denormal half gives its (normal) value whatever DAZ and FTZ are.
// Without this LLVM calls __extendhfsf2 (compiler-rt / libgcc) per element.
Value *halfToFloat4(IRBuilder<> &B, Value *H) { // <4 x i16>
  auto *IT = vty(B.getInt32Ty(), 4);
  Type *FT = vty(B.getFloatTy(), 4);
  auto C = [&](uint32_t V) { return ConstantInt::get(IT, V); };
  auto F = [&](Value *V) { return B.CreateBitCast(V, FT); };
  Value *U = B.CreateZExt(H, IT), *Em = B.CreateAnd(U, C(0x7FFF));
  Value *Sign = B.CreateShl(B.CreateAnd(U, C(0x8000)), C(16));
  // Exponent field 1..31: the bits moved into place with the exponent rebased by +224, i.e. the
  // value times 2^112, then one multiply by 2^-112. Both factors are normal and the product
  // is exact, so RC, DAZ and FTZ cannot change it; inf stays inf and the multiply quiets a
  // signalling NaN, keeping its payload, as vcvtph2ps does.
  Value *Up = B.CreateAdd(B.CreateShl(Em, C(13)), C(224u << 23));
  Value *Nm = B.CreateFMul(F(Up), ConstantFP::get(FT, 0x1p-112));
  if (OptDbgFpMut == 7) // MUTATION TEST ONLY: NaN not quieted (the value without the multiply)
    Nm = B.CreateSelect(B.CreateICmpUGT(Em, C(0x7C00)),
                        F(B.CreateOr(B.CreateShl(Em, C(13)), C(0x7F800000))), Nm);
  // Exponent field 0 (denormal or zero): 0.5 + m * 2^-24 is exact, and subtracting 0.5 leaves
  // m * 2^-24 exactly (a normal float). Zero gives -0 when RC rounds down: the sign is set below.
  Value *Dn = B.CreateFSub(F(B.CreateOr(Em, C(126u << 23))), ConstantFP::get(FT, 0.5));
  Value *DnI = B.CreateBitCast(Dn, IT);
  if (OptDbgFpMut != 9) // MUTATION TEST ONLY: keeps the -0 of RC = down
    DnI = B.CreateAnd(DnI, C(0x7FFFFFFF));
  Value *R = B.CreateSelect(B.CreateICmpULT(Em, C(0x400)), DnI, B.CreateBitCast(Nm, IT));
  return F(B.CreateOr(R, Sign));
}

Value *lowerFpExtHalf(Ctx &X) {
  IRBuilder<> &B = X.B;
  Value *V = X.arg(0);
  Type *IT = B.getInt16Ty();
  if (auto *VT = dyn_cast<FixedVectorType>(V->getType()))
    IT = vty(IT, VT->getNumElements());
  Value *R = inChunks(B, B.CreateBitCast(V, IT), 4, [&](Value *P) { return halfToFloat4(B, P); });
  return B.CreateFPExt(R, X.CI.getType()); // no-op for float; double: cvtps2pd, exact
}

// lower/fp16a.inc: half arithmetic, square root and reductions without F16C
static Value *fp16Generic(Instruction &I, const TargetInfo &T);
static void fp16ExpandReductions(Function &F);
void keepFPSemantics(Function &F);

// The first instruction of F whose result is a computed half (not a moved one), or null. On a target without
// SSE2 the backend calls __truncsfhf2 or __truncdfhf2 for it and reads the result from eax; the library is
// compiled with SSE2 (no compiler has _Float16 without it) and returns it in xmm0. Extensions of a half are right:
// the operand is on the stack, the result in st(0).
const Instruction *halfResult(const Function &F) {
  for (const Instruction &I : instructions(F)) {
    if (!I.getType()->getScalarType()->isHalfTy())
      continue;
    if (isa<BinaryOperator, UnaryOperator, FPTruncInst, SIToFPInst, UIToFPInst>(I))
      return &I;
    if (auto *A = dyn_cast<AtomicRMWInst>(&I); A && A->getOperation() != AtomicRMWInst::Xchg)
      return &I;
    if (auto *II = dyn_cast<IntrinsicInst>(&I))
      if (!II->getCalledFunction()->getName().starts_with("llvm.x86.") && !II->isAssumeLikeIntrinsic())
        return &I;
  }
  return nullptr;
}

// Arithmetic, compares and integer conversions written directly on half: the backend does
// them in float with a conversion before and after. Writes these conversions out, so that the
// two rules above see them. Shuffles, element moves and selects of half vectors are done on
// i16 instead: the backend would also widen them to float (with a library call each way).
// True when it wrote arithmetic of its own in float (lower/fp16a.inc), which must be run as written.
bool expandHalfOps(Function &F, const TargetInfo &T) {
  bool Exact = false;
  fp16ExpandReductions(F);
  SmallVector<Instruction *, 8> Ops;
  auto IsHalf = [](Type *T) { return T->getScalarType()->isHalfTy(); };
  // to an integral value: done in float, for which there are rules (else a library call for every element)
  auto IsRound = [](const Instruction &I) {
    switch (cast<IntrinsicInst>(I).getIntrinsicID()) {
    case Intrinsic::floor: case Intrinsic::ceil: case Intrinsic::trunc: case Intrinsic::rint:
    case Intrinsic::nearbyint: case Intrinsic::round: case Intrinsic::roundeven: return true;
    default: return false;
    }
  };
  for (BasicBlock &BB : F)
    for (Instruction &I : BB)
      if ((isa<BinaryOperator, SIToFPInst, UIToFPInst, ShuffleVectorInst, InsertElementInst, SelectInst>(I) &&
           IsHalf(I.getType())) ||
          (isa<FCmpInst, FPToSIInst, FPToUIInst, ExtractElementInst>(I) && IsHalf(I.getOperand(0)->getType())) ||
          (isa<IntrinsicInst>(I) && IsHalf(I.getType()) &&
           (cast<IntrinsicInst>(I).getIntrinsicID() == Intrinsic::sqrt || IsRound(I))))
        Ops.push_back(&I);
  for (Instruction *I : Ops) {
    IRBuilder<> B(I);
    auto AsInt = [&](Value *V) {
      Type *T = V->getType(), *I16 = B.getInt16Ty();
      return B.CreateBitCast(V, T->isVectorTy() ? (Type *)vty(I16, asVec(T)->getNumElements()) : I16);
    };
    if (isa<ShuffleVectorInst, InsertElementInst, ExtractElementInst, SelectInst>(I)) {
      Value *R;
      if (auto *Sv = dyn_cast<ShuffleVectorInst>(I))
        R = B.CreateShuffleVector(AsInt(Sv->getOperand(0)), AsInt(Sv->getOperand(1)), Sv->getShuffleMask());
      else if (auto *Ie = dyn_cast<InsertElementInst>(I))
        R = B.CreateInsertElement(AsInt(Ie->getOperand(0)), AsInt(Ie->getOperand(1)), Ie->getOperand(2));
      else if (auto *Ee = dyn_cast<ExtractElementInst>(I))
        R = B.CreateExtractElement(AsInt(Ee->getVectorOperand()), Ee->getIndexOperand());
      else
        R = B.CreateSelect(I->getOperand(0), AsInt(I->getOperand(1)), AsInt(I->getOperand(2)));
      I->replaceAllUsesWith(B.CreateBitCast(R, I->getType()));
      I->eraseFromParent();
      continue;
    }
    if (Value *R = T.has("sse2") ? fp16Generic(*I, T) : nullptr) {
      I->replaceAllUsesWith(R);
      I->eraseFromParent();
      Exact = true;
      continue;
    }
    auto Float = [&](Type *T) -> Type * {
      auto *VT = dyn_cast<FixedVectorType>(T);
      return VT ? (Type *)vty(B.getFloatTy(), VT->getNumElements()) : B.getFloatTy();
    };
    auto Ext = [&](unsigned K) { return B.CreateFPExt(I->getOperand(K), Float(I->getOperand(K)->getType())); };
    Value *R;
    if (auto *Bo = dyn_cast<BinaryOperator>(I))
      R = B.CreateBinOp(Bo->getOpcode(), Ext(0), Ext(1));
    else if (auto *Cm = dyn_cast<FCmpInst>(I))
      R = B.CreateFCmp(Cm->getPredicate(), Ext(0), Ext(1));
    else if (isa<FPToSIInst, FPToUIInst>(I))
      R = B.CreateCast(cast<CastInst>(I)->getOpcode(), Ext(0), I->getType());
    else if (auto *II = dyn_cast<IntrinsicInst>(I))
      R = B.CreateUnaryIntrinsic(II->getIntrinsicID(), Ext(0));
    else
      R = B.CreateCast(cast<CastInst>(I)->getOpcode(), I->getOperand(0), Float(I->getType()));
    if (auto *RI = dyn_cast<Instruction>(R); RI && isa<FPMathOperator>(RI) && isa<FPMathOperator>(I))
      RI->copyFastMathFlags(I);
    if (IsHalf(I->getType()))
      R = B.CreateFPTrunc(R, I->getType());
    I->replaceAllUsesWith(R);
    I->eraseFromParent();
  }
  return Exact;
}

// cmpps/cmppd/cmpss/cmpsd with the AVX predicate immediate (SDM Vol. 2A CMPPS,
// Table 3-1 "Comparison Predicate for CMPPD and CMPPS Instructions"). imm[4:0]
// selects one of 32 predicates; imm[4] only changes QNaN signalling (exceptions are
// not modelled), so predicate k and k+16 give the same mask. The legacy SSE
// encoding has imm[2:0] only: a predicate >= 8 needs AVX (see sseCmpPredicate()).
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

// ---- SWARog Runtime, stage R2: the operating system instead of the hardware ------
// (docs/runtime.md). The calls go to the kernel directly, without libc, so the result
// links in every Linux program. The functions are built here and not in the Rust
// helpers: those are pure functions in x86-64 bitcode that also serves 32-bit programs.

// Can this function call the Linux kernel? Otherwise sets X.Err to Why + the reason.
bool runtimeUsable(Ctx &X, StringRef Why) {
  Triple TT(X.M.getTargetTriple());
  const Function &F = *X.CI.getFunction();
  const char *No = nullptr;
  if (!TT.isOSLinux() || TT.isX32())
    No = "the target is not x86-64 or i386 Linux";
  else if (F.hasFnAttribute("no-builtins"))
    No = "the code is built freestanding (-ffreestanding or -fno-builtin)";
  else if (F.hasFnAttribute(Attribute::NoRedZone) || X.M.getCodeModel() == CodeModel::Kernel)
    No = "the code looks like a kernel (no red zone or the kernel code model)";
  if (No)
    X.Err = (Why + "; the replacement asks the Linux kernel, and " + No).str();
  return !No;
}

// An empty internal function of the runtime. It has no memory attribute on purpose: with
// one, LLVM could merge two calls, and two random numbers would be the same number.
Function *runtimeFunction(Module &M, StringRef Name, Type *Ret) {
  Function *F = Function::Create(FunctionType::get(Ret, false), GlobalValue::InternalLinkage, Name, &M);
  F->addFnAttr(Attribute::NoUnwind);
  if (OptDbgRtMut == 1) { // MUTATION TEST ONLY
    F->addFnAttr(Attribute::WillReturn);
    F->setDoesNotAccessMemory();
  }
  BasicBlock::Create(M.getContext(), "entry", F);
  return F;
}

// A system call with three arguments; the result is the kernel's (negative errno on failure).
Value *systemCall(IRBuilder<> &B, Module &M, unsigned Nr64, unsigned Nr32, std::array<Value *, 3> A) {
  bool Is64 = Triple(M.getTargetTriple()).isArch64Bit();
  Type *W = Is64 ? B.getInt64Ty() : B.getInt32Ty();
  SmallVector<Value *, 4> Args{ConstantInt::get(W, Is64 ? Nr64 : Nr32)};
  for (Value *V : A)
    Args.push_back(V->getType()->isPointerTy() ? B.CreatePtrToInt(V, W) : B.CreateZExtOrTrunc(V, W));
  InlineAsm *Asm = InlineAsm::get(
      FunctionType::get(W, {W, W, W, W}, false), Is64 ? "syscall" : "int $$0x80",
      Is64 ? "={rax},{rax},{rdi},{rsi},{rdx},~{rcx},~{r11},~{memory},~{dirflag},~{fpsr},~{flags}"
           : "={eax},{eax},{ebx},{ecx},{edx},~{memory},~{dirflag},~{fpsr},~{flags}",
      /*hasSideEffects=*/true);
  return B.CreateCall(Asm, Args);
}

// rdrand/rdseed -> getrandom(&v, size, GRND_NONBLOCK). The contract of the instruction is
// "a random value and CF = 1, or 0 and CF = 0". Everything but a full read (the generator is
// not seeded yet, a kernel before 3.17, a seccomp filter) is the failure; there is no weaker
// fallback.
Value *lowerRandom(Ctx &X) {
  if (!runtimeUsable(X, "hardware entropy source"))
    return nullptr;
  auto *Ret = cast<StructType>(X.CI.getType());
  auto *Ty = cast<IntegerType>(Ret->getElementType(0));
  std::string Name = "swarog.rt.random." + utostr(Ty->getBitWidth());
  Function *F = X.M.getFunction(Name);
  if (!F) {
    F = runtimeFunction(X.M, Name, Ret);
    IRBuilder<> B(&F->getEntryBlock());
    uint64_t Size = Ty->getBitWidth() / 8;
    Value *Buf = B.CreateAlloca(Ty);
    B.CreateStore(ConstantInt::get(Ty, 0), Buf);
    Value *N = systemCall(B, X.M, /*getrandom*/ 318, 355, {Buf, B.getInt32(Size), B.getInt32(1)});
    Value *Ok = OptDbgRtMut == 2 ? B.getTrue() : B.CreateICmpEQ(N, ConstantInt::get(N->getType(), Size));
    Value *V = B.CreateSelect(Ok, B.CreateLoad(Ty, Buf), ConstantInt::get(Ty, 0));
    Value *R = B.CreateInsertValue(PoisonValue::get(Ret), V, 0);
    B.CreateRet(B.CreateInsertValue(R, B.CreateZExt(Ok, Ret->getElementType(1)), 1));
  }
  return X.B.CreateCall(F);
}

// What Linux keeps in IA32_TSC_AUX: node << 12 | cpu (vdso_encode_cpunode in
// arch/x86/include/asm/segment.h), here from getcpu().
Function *cpuNodeFunction(Module &M) {
  if (Function *F = M.getFunction("swarog.rt.cpunode"))
    return F;
  Function *F = runtimeFunction(M, "swarog.rt.cpunode", Type::getInt32Ty(M.getContext()));
  IRBuilder<> B(&F->getEntryBlock());
  Type *I32 = B.getInt32Ty();
  Value *Cpu = B.CreateAlloca(I32), *Node = B.CreateAlloca(I32);
  B.CreateStore(B.getInt32(0), Cpu);
  B.CreateStore(B.getInt32(0), Node);
  systemCall(B, M, /*getcpu*/ 309, 318, {Cpu, Node, B.getInt32(0)});
  Value *High = B.CreateShl(B.CreateLoad(I32, Node), OptDbgRtMut == 3 ? 8 : 12);
  B.CreateRet(B.CreateOr(High, B.CreateLoad(I32, Cpu)));
  return F;
}

// rdpid: the same value as the aux of rdtscp. A CPU with RDTSCP needs no system call.
Value *lowerRdpid(Ctx &X) {
  if (X.T.has("rdtscp"))
    return X.B.CreateExtractValue(X.B.CreateCall(swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_rdtscp)), 1);
  if (!runtimeUsable(X, "RDPID reads the processor number"))
    return nullptr;
  return X.B.CreateCall(cpuNodeFunction(X.M));
}

// rdtscp: lfence; rdtsc between two readings of the processor number, repeated until both
// are the same, so that the time and the number belong to one processor.
Value *rdtscpFromSystem(Ctx &X) {
  if (!runtimeUsable(X, "RDTSCP reads the processor number"))
    return nullptr;
  Function *F = X.M.getFunction("swarog.rt.rdtscp");
  if (!F) {
    Function *Id = cpuNodeFunction(X.M);
    F = runtimeFunction(X.M, "swarog.rt.rdtscp", X.CI.getType());
    BasicBlock *Loop = BasicBlock::Create(X.C(), "again", F), *Done = BasicBlock::Create(X.C(), "done", F);
    IRBuilder<> B(&F->getEntryBlock());
    B.CreateBr(Loop);
    B.SetInsertPoint(Loop);
    Value *Before = B.CreateCall(Id);
    B.CreateCall(swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_sse2_lfence));
    Value *Tsc = B.CreateCall(swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_rdtsc));
    Value *After = B.CreateCall(Id);
    B.CreateCondBr(B.CreateICmpEQ(Before, After), Done, Loop);
    B.SetInsertPoint(Done);
    Value *S = B.CreateInsertValue(PoisonValue::get(X.CI.getType()), Tsc, 0);
    B.CreateRet(B.CreateInsertValue(S, After, 1));
  }
  return X.B.CreateCall(F);
}

// rdtscp. With the opt-in "rdtscp-lfence": lfence; rdtsc, processor id (aux) = 0, which
// needs no operating system and no system call.
Value *lowerRdtscp(Ctx &X) {
  IRBuilder<> &B = X.B;
  if (!X.T.has("sse2")) {
    X.Err = "rdtscp-lfence needs LFENCE (SSE2)";
    return nullptr;
  }
  if (!X.variant())
    return rdtscpFromSystem(X);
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
// With InCol / OutCol the circuit also applies an affine map (columns and constant) to its
// input and to its output, on the bit planes (the SM4 and GFNI lowerings).
Value *sboxBP(IRBuilder<> &B, Value *Vin, int Mut, const uint8_t *InCol = nullptr, uint8_t InC = 0,
              const uint8_t *OutCol = nullptr, uint8_t OutC = 0) {
  LLVMContext &C = B.getContext();
  Constant *One = splat2(C, 0x0101010101010101ull);
  auto X = [&](Value *A, Value *Bv) { return B.CreateXor(A, Bv); };
  auto A = [&](Value *Av, Value *Bv) { return B.CreateAnd(Av, Bv); };
  auto N = [&](Value *Av, Value *Bv) { return B.CreateXor(B.CreateXor(Av, Bv), One); };
  Value *U[8]; // U[0] is the MSB (bit 7)
  for (int I = 0; I < 8; ++I)
    U[I] = B.CreateAnd(B.CreateLShr(Vin, splat2(C, 7 - I)), One);
  // bit i of the mapped byte = XOR of the planes j whose column j has bit i
  auto Mapped = [&](Value *const Plane[8], const uint8_t *Col, uint8_t K, int Bit) {
    Value *R = (K >> Bit & 1) ? One : Constant::getNullValue(Vin->getType());
    for (int J = 0; J < 8; ++J)
      if (Col[J] >> Bit & 1)
        R = X(R, Plane[J]);
    return R;
  };
  if (InCol) {
    Value *Plane[8];
    for (int J = 0; J < 8; ++J)
      Plane[J] = U[7 - J];
    for (int I = 0; I < 8; ++I)
      U[7 - I] = Mapped(Plane, InCol, InC, I);
  }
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
  if (OutCol) {
    Value *Plane[8], *Out[8];
    for (int J = 0; J < 8; ++J)
      Plane[J] = S[7 - J];
    for (int I = 0; I < 8; ++I)
      Out[7 - I] = Mapped(Plane, OutCol, OutC, I);
    std::copy(Out, Out + 8, S);
  }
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
  Function *H = aesRoundHelper(X.M, Kind, X.variant());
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
  return X.B.CreateCall(aesKeygenHelper(X.M, X.variant()), {X.arg(0), X.B.getInt32((uint32_t)Imm)});
}

// ---- carry-less multiplication ---------------------------------------------
// 64x64 -> 128 by integer multiplies on operands with holes (helpers/src/clmul.rs, method of
// T. Pornin, BearSSL): no branch, no table, no loop. 64-bit targets: clmul_ct64 (32 64-bit
// imul, bit reversal for the high half); 32-bit targets: clmul_ct32 (48 32x32->64 mul,
// Karatsuba). The out-of-line linkonce function swarog.clmul64 is the unit the constant-time
// checker analyses; the helper is inlined into it.
Function *clmulHelper(Ctx &X) {
  LLVMContext &C = X.C();
  Type *I64 = Type::getInt64Ty(C);
  bool M32 = Triple(X.M.getTargetTriple()).getArch() == Triple::x86;
  Function *H = OptDbgCryptoMut == 6 ? nullptr : bitcodeHelper(X, M32 ? "clmul_ct32" : "clmul_ct64");
  if (H)
    H->addFnAttr(Attribute::AlwaysInline);
  return cryptoHelper(X.M, "swarog.clmul64", FunctionType::get(v2i64(C), {I64, I64}, false),
                      {"a", "b"}, [&](IRBuilder<> &B, Function *F) {
    Value *A = F->getArg(0), *Bv = F->getArg(1);
    if (!H) {
      // Mutation 6 (constant-time checker test only): the usual "zero operand" shortcut, a
      // data-dependent branch, around the old loop-free product. swarogCtCheck must reject it.
      BasicBlock *Zero = BasicBlock::Create(C, "zero", F), *Mul = BasicBlock::Create(C, "mul", F);
      B.CreateCondBr(B.CreateICmpEQ(A, B.getInt64(0)), Zero, Mul);
      B.SetInsertPoint(Zero);
      B.CreateRet(Constant::getNullValue(v2i64(C)));
      B.SetInsertPoint(Mul);
      H = bitcodeHelper(X, M32 ? "clmul_ct32" : "clmul_ct64");
    }
    Value *P = B.CreateBitCast(B.CreateCall(H, {A, Bv}), v2i64(C)); // i128: lo in element 0
    B.CreateRet(P);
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
  Function *H = clmulHelper(X);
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
// Functions of a test (ct_shuffle.c) that the checker analyses like a helper.
bool isCtProbeName(StringRef N) { return N.starts_with("swarog_ct_probe_"); }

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
        // whether a value is a compile-time constant says nothing about it at run time
        if (auto *II = dyn_cast<IntrinsicInst>(&I); II && II->getIntrinsicID() == Intrinsic::is_constant)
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
        // A vector select is a blend; InstCombine makes one of a compare and an AND. The
        // probes are also checked as machine code.
        if (T(Se->getCondition()) && !(isCtProbeName(F.getName()) && Se->getCondition()->getType()->isVectorTy()))
          Report("select on secret condition", I);
      } else if (isa<ExtractElementInst>(&I) || isa<InsertElementInst>(&I)) {
        // The backend goes through the stack with a computed address.
        if (T(I.getOperand(I.getNumOperands() - 1)))
          Report("vector element selected by a secret index", I);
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
    if (!F.isDeclaration() && (isCryptoHelperName(F.getName()) || isCtProbeName(F.getName()))) {
      Bad += ctCheckFunction(F, OS);
      ++N;
    }
  OS << "swarog-ct: " << N << " crypto helper(s) checked, " << Bad << " violation(s)\n";
  return Bad;
}

// ---- non-SIMD ---------------------------------------------------------------
// RTM (opt-in): no transaction ever starts. xbegin reports an abort with status 0
// ("abort, cause unspecified, do not retry"), so the caller takes its fallback path;
// xtest says "not in a transaction"; xend and xabort outside a transaction are no-ops
// (xabort is architecturally a nop there).
Value *lowerZero(Ctx &X) { return ConstantInt::get(X.CI.getType(), 0); }
Value *lowerNop(Ctx &) { return nullptr; }

// CLFLUSHOPT/CLWB (opt-in): clflush where the target has it (stronger ordering, slower;
// CLWB additionally evicts the line), else no-op. CLFLUSH has no LLVM feature bit: it is
// implied by SSE2.
Value *lowerClflush(Ctx &X) {
  if (X.T.has("sse2"))
    X.B.CreateCall(swarog_compat::intrinsicDecl(&X.M, Intrinsic::x86_sse2_clflush), {X.arg(0)});
  return nullptr;
}

// MUTATION TEST ONLY (stage 5C fp16a; here because float512.inc holds some of its code)
static cl::opt<int> OptDbgFp16aMut(
    "swarog-debug-fp16a-mutation", cl::init(0), cl::Hidden,
    cl::desc("MUTATION TEST ONLY (stage 5C fp16a): 210 half rounding ignores the mode, 211 ties go up, "
             "212 subnormal rounding drops the sticky bits, 213 integer multiply loses the bits shifted out of a subnormal result, "
             "214 add without the tiny-operand step, 215 sign of an exact zero sum, 216 the second NaN wins, "
             "217 reassociable reductions in element order, 218 min/max give the first operand for a NaN, "
             "219 embedded rounding replaced by MXCSR.RC, 220 a square root rounded up onto a midpoint stays, "
             "221 fmaddsub subtracts in the odd lanes, 222 rcp/rsqrt round ties down, "
             "223 the half special functions obey DAZ, 224 half 0/0 is left to the float division, "
             "225 reductions of an odd length forget the last element"));
#include "lower/sse3avx.inc"
#include "lower/wide512.inc"
#include "lower/intext.inc"
#include "lower/float512.inc"
#include "lower/mem512.inc"
#include "lower/bf16.inc"
#include "lower/fp16a.inc"
#include "lower/fp16b.inc"
#include "lower/half_nosse2.inc"
#include "lower/amx.inc"

// ---------------------------------------------------------------------------
// The rule tables: ExactRules (sorted by name), PrefixRules (longest first), OptInKeys
// ---------------------------------------------------------------------------
#include "SWARogRules.inc"

// The rule that decides an intrinsic: its exact name, else the longest prefix.
const Rule *classify(StringRef Name) {
  auto Dropped = [](const Rule &R) { return !OptDbgDropRule.empty() && OptDbgDropRule == R.Id; };
  const Rule *E = llvm::lower_bound(ExactRules, Name, [](const Rule &R, StringRef N) { return StringRef(R.Match) < N; });
  if (E != std::end(ExactRules) && Name == E->Match && !Dropped(*E))
    return E;
  // overloaded names with one rule for their float and double results (not FP16 ones)
  for (StringRef Base : {"llvm.x86.avx512.sitofp.round", "llvm.x86.avx512.uitofp.round"})
    if (Name.size() > Base.size() && Name.starts_with(Base) && !Name.contains("f16.") &&
        (Name.ends_with(".v8i64") || Name.ends_with(".v16i32")))
      return classify(Base);
  for (const Rule &R : PrefixRules)
    if (Name.starts_with(R.Match) && !Dropped(R))
      return &R;
  return nullptr;
}

// Some instructions have rules as well, under names in the style of an intrinsic.
const char *halfKey(const Instruction &I) {
  if (auto *CI = dyn_cast<CallInst>(&I); CI && I.getType()->getScalarType()->isHalfTy() && CI->getCalledFunction()) {
    Intrinsic::ID ID = CI->getCalledFunction()->getIntrinsicID();
    if (ID == Intrinsic::fma || ID == Intrinsic::fmuladd || ID == Intrinsic::experimental_constrained_fma ||
        ID == Intrinsic::experimental_constrained_fmuladd)
      return "llvm.fma.half"; // vfmadd*ph/sh
  }
  if (isa<FPExtInst>(I) && I.getOperand(0)->getType()->getScalarType()->isHalfTy())
    return "llvm.fpext.half";
  // the same conversion in strictfp code (-ffp-model=strict, -frounding-math)
  if (auto *C = dyn_cast<IntrinsicInst>(&I);
      C && C->getIntrinsicID() == Intrinsic::experimental_constrained_fpext &&
      C->getArgOperand(0)->getType()->getScalarType()->isHalfTy())
    return "llvm.fpext.half";
  // double to half is a library call (__truncdfhf2) with F16C, too
  auto *Strict = dyn_cast<IntrinsicInst>(&I);
  if ((isa<FPTruncInst>(I) || (Strict && Strict->getIntrinsicID() == Intrinsic::experimental_constrained_fptrunc)) &&
      I.getType()->getScalarType()->isHalfTy()) {
    Type *From = I.getOperand(0)->getType()->getScalarType();
    if (From->isFloatTy())
      return "llvm.fptrunc.half";
    if (From->isDoubleTy())
      return "llvm.fptrunc.double.half"; // only in functions compiled for AVX512-FP16
  }
  return nullptr;
}

// The rule for a call of a generic intrinsic that must be lowered, else null. These are
// legal on every target, so the pass touches only the calls whose LLVM expansion would be
// wrong or slow, and only if the target lacks the feature (or everything is lowered):
//  * llvm.fma / llvm.fmuladd in a function compiled for FMA (there it would be vfmadd*)
//  * LLVM 23+ llvm.pdep / llvm.pext on i32 / i64; other types are left to LLVM
//  * llvm.floor & co. on float / double in a function compiled for SSE4.1, and fpext /
//    fptrunc of half in one compiled for F16C (else a libm / compiler-rt call per element).
//    Without SSE2 they are left to LLVM. Had(f): was the function compiled for feature f?
const Rule *genericRule(const Instruction &I, const TargetInfo &T, bool HadFMA, bool LowerAll,
                        function_ref<bool(StringRef)> Had) {
  if (const char *Key = halfKey(I)) {
    const Rule *R = classify(Key);
    // half llvm.fma is one rounding wherever it comes from: any function with a fused
    // multiply-add, not only AVX512-FP16 (without this rule the double helpers would get it)
    // (AVX512-FP16 has the conversions, too; it implies F16C in LLVM through AVX512F, so this is only a second lock)
    bool Compiled = R && (Had(R->Feature) || Had("avx512fp16") || (HadFMA && StringRef(Key) == "llvm.fma.half"));
    return Compiled && T.has("sse2") && (!featuresOK(T, R->Feature) || LowerAll) ? R : nullptr;
  }
  auto *CI = dyn_cast<CallInst>(&I);
  // x86 names are decided by their full name (an overloaded one, such as
  // mask.compress.v4f32, must not be judged by the rule of its base name)
  if (!CI || !CI->getCalledFunction() || CI->getCalledFunction()->getName().starts_with("llvm.x86."))
    return nullptr;
  Intrinsic::ID ID = CI->getCalledFunction()->getIntrinsicID();
  const Rule *R = ID == Intrinsic::not_intrinsic ? nullptr : classify(Intrinsic::getBaseName(ID));
  if (!R || (featuresOK(T, R->Feature) && !LowerAll))
    return nullptr;
  Type *Ty = I.getType(), *El = Ty->getScalarType();
  bool Applies;
  if (ID == Intrinsic::fma || ID == Intrinsic::fmuladd)
    Applies = HadFMA;
  else if (El->isFloatingPointTy())
    Applies = (El->isFloatTy() || El->isDoubleTy()) && !isa<ScalableVectorType>(Ty) && T.has("sse2") &&
              Had(R->Feature);
  else
    Applies = Ty->isIntegerTy(32) || Ty->isIntegerTy(64);
  return Applies ? R : nullptr;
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
  for (const std::string &N : T.Without)
    if (OptDbgBaMut != 152 && Seen.insert("-" + N).second)
      Negs.push_back("-" + N);
  llvm::sort(Negs);
  Out.insert(Out.end(), Negs.begin(), Negs.end()); // negations last: they win
  return join(Out, ",");
}

// A rule can name alternatives ("avx512vnni+avx512vl|avxvnni"): code compiled for one of them stays
// native on a target that has the other one. The backend selects the instruction only if the function
// has that feature, and with a target given as a feature list no target-cpu brings it.
std::vector<std::string> otherAlternatives(const TargetInfo &Had, const TargetInfo &T) {
  static const std::vector<StringRef> Specs = [] {
    std::vector<StringRef> V;
    auto Add = [&](const Rule &R) {
      for (const char *S : {R.Feature, R.NarrowFeature})
        if (S && StringRef(S).contains('|') && !llvm::is_contained(V, StringRef(S)))
          V.push_back(S);
    };
    for (const Rule &R : ExactRules)
      Add(R);
    for (const Rule &R : PrefixRules)
      Add(R);
    return V;
  }();
  std::vector<std::string> Out;
  if (OptDbgBaMut == 151)
    return Out;
  for (StringRef Spec : Specs) {
    if (!featuresOK(Had, Spec))
      continue;
    SmallVector<StringRef, 3> Alts, Parts;
    Spec.split(Alts, '|');
    if (llvm::any_of(Alts, [&](StringRef A) { return featuresOK(Had, A) && featuresOK(T, A); }))
      continue; // the function keeps the features it was compiled for
    for (StringRef A : Alts)
      if (featuresOK(T, A)) {
        A.split(Parts, '+');
        for (StringRef P : Parts)
          Out.push_back(P.str());
        break;
      }
  }
  return Out;
}

// The user's -ffast-math speaks about the user's arithmetic. A lowered instruction still has to see a NaN
// and the sign of a zero as the instruction does, so a function that holds one loses the attributes that
// let the backend ignore them (the fast-math flags of the user's own operations stay). Inlining keeps such
// an attribute only if both functions have it.
void dropNoFPClass(Function &F) {
#if LLVM_VERSION_MAJOR >= 17
  F.removeRetAttr(Attribute::NoFPClass);
  for (unsigned I = 0; I < F.arg_size(); ++I)
    F.removeParamAttr(I, Attribute::NoFPClass);
#endif
}

void keepFPSemantics(Function &F) {
  if (OptDbgBaMut == 153)
    return;
  for (const char *A : {"unsafe-fp-math", "no-nans-fp-math", "no-infs-fp-math", "no-signed-zeros-fp-math",
                        "approx-func-fp-math"})
    F.removeFnAttr(A);
  // "Never a NaN" also stands on the function, on every call, and on the header functions they name
  // (_mm_loadu_ps; those are done after the last lowering, see run()).
  dropNoFPClass(F);
  for (Instruction &I : instructions(F)) {
    auto *CB = dyn_cast<CallBase>(&I);
    if (!CB)
      continue;
#if LLVM_VERSION_MAJOR >= 17
    CB->removeRetAttr(Attribute::NoFPClass);
    for (unsigned A = 0; A < CB->arg_size(); ++A)
      CB->removeParamAttr(A, Attribute::NoFPClass);
#endif
    if (isa<FPMathOperator>(CB) && !isa<IntrinsicInst>(CB)) {
      CB->setHasNoNaNs(false);
      CB->setHasNoInfs(false);
      CB->setHasNoSignedZeros(false);
    }
  }
}

void rewriteAttributes(Function &F, const TargetInfo &T, const TargetInfo &Had) {
  FnFeatures FF = parseFnFeatures(F);
  for (std::string &P : otherAlternatives(Had, T))
    FF.Pos.push_back(std::move(P));
  // The function may name +avx2 alone (rustc does) and mean ssse3 as well. The lowered code uses what the
  // target has of that; with a target given as a feature list no target-cpu brings it.
  if (OptDbgBaMut != 157)
    for (const std::string &P : T.Extra)
      if (Had.has(P))
        FF.Pos.push_back(P);
  F.addFnAttr("target-features", rewrittenFeatures(FF, T));
  F.addFnAttr("target-cpu", T.CPU);
}

// A 256 or 512-bit vector passed as a variable argument belongs in memory, aligned to its size: va_arg reads
// it there. clang leaves that to the backend, which does it only while the function has registers of that
// width; without them the vector is split into xmm arguments. So the memory copy is made here.
bool wideVarArgs(Function &F, const TargetInfo &T, function_ref<bool(StringRef)> Had) {
  if (OptDbgBaMut == 156)
    return false;
  const DataLayout &DL = F.getParent()->getDataLayout();
  SmallVector<std::pair<CallBase *, unsigned>, 4> Args;
  for (Instruction &I : instructions(F)) {
    auto *CB = dyn_cast<CallBase>(&I);
    if (!CB || !CB->getFunctionType()->isVarArg() || CB->isMustTailCall())
      continue;
    for (unsigned A = CB->getFunctionType()->getNumParams(); A < CB->arg_size(); ++A) {
      auto *VT = dyn_cast<FixedVectorType>(CB->getArgOperand(A)->getType());
      uint64_t Bits = VT ? DL.getTypeSizeInBits(VT).getFixedValue() : 0;
      if ((Bits == 256 && Had("avx") && !T.has("avx")) || (Bits == 512 && Had("avx512f") && !T.has("avx512f")))
        Args.push_back({CB, A});
    }
  }
  for (auto [CB, A] : Args) {
    Value *V = CB->getArgOperand(A);
    Type *Ty = V->getType();
    Align Al(DL.getTypeStoreSize(Ty).getFixedValue());
    IRBuilder<> EB(&*F.getEntryBlock().getFirstInsertionPt());
    AllocaInst *Slot = EB.CreateAlloca(Ty, nullptr, "swarog.vararg");
    Slot->setAlignment(Al);
    IRBuilder<> B(CB);
    B.CreateAlignedStore(V, Slot, Al);
    CB->setArgOperand(A, Slot);
#if LLVM_VERSION_MAJOR >= 17
    CB->removeParamAttr(A, Attribute::NoFPClass);
#endif
    CB->addParamAttr(A, Attribute::getWithByValType(F.getContext(), Ty));
    CB->addParamAttr(A, Attribute::getWithAlignment(F.getContext(), Al));
    if (auto *CI = dyn_cast<CallInst>(CB))
      CI->setTailCallKind(CallInst::TCK_None); // the callee reads this frame's memory
  }
  return !Args.empty();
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

#include "lower/inline.inc"

// ---------------------------------------------------------------------------
// Report (-swarog-report=<dir> / $SWAROG_REPORT=<dir>): one JSON file per
// module, so that parallel compilations never write the same file. Written
// with plain POSIX calls (no llvm::json, no llvm::sys::fs): the statically
// linked release tools do not export every LLVM symbol a plugin could use.
// ---------------------------------------------------------------------------
struct X87Report {
  std::string Mode = "fast";
  bool WarnFloat = false;
  bool WarnDouble = false;
  bool FloatExact = false;
};

struct Report {
  bool On = false; // only collect when a report was asked for
  // user function -> (intrinsic, action) -> count
  std::map<std::string, std::map<std::pair<std::string, std::string>, unsigned>> Calls;
  // function -> ISA features removed from its target-features
  std::map<std::string, std::vector<std::string>> Dropped;
  InlineReport Inline;
  X87Report X87;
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
  O += "]";
  if (R.Inline.Kept || !R.Inline.Sites.empty()) {
    O += ",\"inline_assembly\":{\"kept\":" + std::to_string(R.Inline.Kept) +
         ",\"sites_total\":" + std::to_string(R.Inline.Sites.size()) + ",\"sites\":[";
    for (size_t I = 0; I < std::min<size_t>(R.Inline.Sites.size(), 2000); ++I) {
      const InlineSite &S = R.Inline.Sites[I];
      O += (I ? ",{" : "{") + ("\"function\":" + jsonStr(S.Function)) + ",\"file\":" + jsonStr(S.File) +
           ",\"line\":" + std::to_string(S.Line) + ",\"text\":" + jsonStr(S.Text) +
           ",\"instruction\":" + jsonStr(S.Instruction);
      if (S.Reason.empty())
        O += ",\"action\":\"replaced\",\"rule\":" + jsonStr("inline." + S.Instruction) +
             ",\"test\":\"inline/equal\",\"constant_time\":" + (S.ConstantTime ? "true" : "false") + "}";
      else
        O += ",\"action\":\"refused\",\"reason\":" + jsonStr(S.Reason) + "}";
    }
    O += "]}";
  }
  if (R.X87.WarnFloat || R.X87.WarnDouble || R.X87.FloatExact || R.X87.Mode == "exact") {
    O += ",\"x87\":{\"mode\":" + jsonStr(R.X87.Mode) + ",\"types\":[";
    bool FirstT = true;
    if (R.X87.WarnFloat) {
      O += jsonStr("float");
      FirstT = false;
    }
    if (R.X87.WarnDouble)
      O += (FirstT ? "" : ",") + jsonStr("double");
    O += "],\"float_exact\":";
    O += R.X87.FloatExact ? "true" : "false";
    O += ",\"double_exact\":false}";
  }
  return O + "}\n";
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

enum class X87Mode { Fast, Exact };

X87Mode parseX87Mode() {
  std::string V = OptX87;
  if (V.empty())
    if (const char *E = std::getenv("SWAROG_X87"))
      V = E;
  if (V.empty() || V == "fast")
    return X87Mode::Fast;
  if (V == "exact")
    return X87Mode::Exact;
  report_fatal_error(Twine("swarog: unknown SWAROG_X87 mode '") + V +
                         "' (expected 'fast' or 'exact')",
                     /*gen_crash_diag=*/false);
}

// Returns the result type if I computes a float or double that x87 may keep with
// more bits (+, -, *, /, sqrt, a*b+c, sums over a vector, an integer that does not
// fit; including constrained forms), else nullptr.
Type *x87ArithType(const Instruction &I) {
  unsigned Op = I.getOpcode();
  bool Match = (Op == Instruction::FAdd || Op == Instruction::FSub ||
                Op == Instruction::FMul || Op == Instruction::FDiv);
  // fild takes every integer as it is.
  auto Inexact = [&](const Value *From, bool Signed) {
    unsigned Bits = From->getType()->getScalarSizeInBits() - Signed;
    return OptDbgX87Mut != 12 && Bits > (I.getType()->getScalarType()->isFloatTy() ? 24u : 53u);
  };
  if (isa<SIToFPInst, UIToFPInst>(I))
    Match = Inexact(I.getOperand(0), isa<SIToFPInst>(I));
  if (!Match) {
    if (auto *CI = dyn_cast<CallInst>(&I)) {
      if (Function *Callee = CI->getCalledFunction()) {
        switch (Callee->getIntrinsicID()) {
        case Intrinsic::sqrt:
        case Intrinsic::fmuladd:
        case Intrinsic::vector_reduce_fadd:
        case Intrinsic::vector_reduce_fmul:
        case Intrinsic::experimental_constrained_fmuladd:
        case Intrinsic::experimental_constrained_fadd:
        case Intrinsic::experimental_constrained_fsub:
        case Intrinsic::experimental_constrained_fmul:
        case Intrinsic::experimental_constrained_fdiv:
        case Intrinsic::experimental_constrained_sqrt:
          Match = true;
          break;
        case Intrinsic::experimental_constrained_sitofp:
        case Intrinsic::experimental_constrained_uitofp:
          Match = Inexact(CI->getArgOperand(0), Callee->getIntrinsicID() == Intrinsic::experimental_constrained_sitofp);
          break;
        default:
          break;
        }
      }
    }
  }
  if (!Match)
    return nullptr;
  Type *Ty = I.getType();
  if (isa<ScalableVectorType>(Ty))
    return nullptr;
  Type *El = Ty->getScalarType();
  return (El->isFloatTy() || El->isDoubleTy()) ? Ty : nullptr;
}

bool x87MutSkipOp(const Instruction &I) {
  if (OptDbgX87Mut == 1)
    return true;
  unsigned Op = I.getOpcode();
  if (auto *CI = dyn_cast<CallInst>(&I)) {
    if (Function *Callee = CI->getCalledFunction()) {
      switch (Callee->getIntrinsicID()) {
      case Intrinsic::experimental_constrained_fadd: return OptDbgX87Mut == 3;
      case Intrinsic::experimental_constrained_fsub: return OptDbgX87Mut == 4;
      case Intrinsic::experimental_constrained_fmul: return OptDbgX87Mut == 5;
      case Intrinsic::experimental_constrained_fdiv: return OptDbgX87Mut == 6;
      case Intrinsic::sqrt:
      case Intrinsic::experimental_constrained_sqrt: return OptDbgX87Mut == 7;
      default: break;
      }
    }
  }
  switch (Op) {
  case Instruction::FAdd: return OptDbgX87Mut == 3;
  case Instruction::FSub: return OptDbgX87Mut == 4;
  case Instruction::FMul: return OptDbgX87Mut == 5;
  case Instruction::FDiv: return OptDbgX87Mut == 6;
  default: return false;
  }
}

std::string formatX87Warning(X87Mode Mode, bool WarnFloat, bool WarnDouble) {
  std::string Types;
  if (WarnFloat && WarnDouble)
    Types = "float and double";
  else if (WarnFloat)
    Types = "float";
  else
    Types = "double";
  std::string Tail;
  if (Mode == X87Mode::Exact)
    Tail = " (double is not exact yet)";
  else if (WarnFloat)
    Tail = "; use -swarog-x87=exact (SWAROG_X87=exact) for exact float rounding" +
           std::string(WarnDouble ? " (double is not exact yet)" : "");
  else
    Tail = "; use -swarog-x87=exact (SWAROG_X87=exact) once double is supported "
           "(double is not exact yet)";
  return "swarog: warning: this module runs " + Types +
         " arithmetic on x87 (80-bit intermediates); low bits may differ from SSE/AVX" + Tail;
}

// clang -fpass-plugin does not verify the module after a pass: without this, a mistake in a
// lowering could become a program that computes something else, without a message.
void verifyLowered(const Module &M) {
  std::string Why;
  raw_string_ostream OS(Why);
  bool BrokenDebugInfo = false; // not a reason to stop: LLVM drops such debug info itself
  if (!verifyModule(M, &OS, &BrokenDebugInfo))
    return;
  errs() << "swarog: internal error: the lowered module is not valid IR: " << OS.str()
         << "\nswarog: please report this; aborting\n";
  exit(1);
}

// Runs after the inliner has made masks visible as constants (see bitHelper).
struct SWARogConstMasksPass : PassInfoMixin<SWARogConstMasksPass> {
  PreservedAnalyses run(Module &M, ModuleAnalysisManager &) {
    if (!swarogConstMasks(M))
      return PreservedAnalyses::all();
    verifyLowered(M);
    return PreservedAnalyses::none();
  }
  static bool isRequired() { return true; }
};

// Sign operations on half, after the last InstCombine (lower/fp16b.inc).
struct SWARogHalfSignPass : PassInfoMixin<SWARogHalfSignPass> {
  PreservedAnalyses run(Module &M, ModuleAnalysisManager &) {
#if LLVM_VERSION_MAJOR < 21
    if (f16bSignBits(M)) {
      verifyLowered(M);
      return PreservedAnalyses::none();
    }
#endif
    return PreservedAnalyses::all();
  }
  static bool isRequired() { return true; }
};

#include "lower/x87.inc"

struct SWARogX87Pass : PassInfoMixin<SWARogX87Pass> {
  PreservedAnalyses run(Module &M, ModuleAnalysisManager &) {
    if (!swarogX87Round(M))
      return PreservedAnalyses::all();
    verifyLowered(M);
    return PreservedAnalyses::none();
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
  // One line per intrinsic of this LLVM: every llvm.x86.*, the generic intrinsics that have
  // a rule, and the overloads that a rule names separately (mask.compress.v16i8 needs
  // VBMI2, mask.compress AVX512F). Decisions as in run(), for a function compiled with the
  // needed feature: native, operand (native or lowered, depending on an immediate), lower,
  // opt-in, error (a rule forbids a lowering), none (no lowering exists, or no rule).
  // For a 32-bit module, each lowered intrinsic that is not overloaded also gets two
  // 'swarog-probe: <name> <imm> <IR>' lines (newlines as \n): a function calling it, with every
  // immediate operand 0 or 4, for llc to tell whether a 32-bit program can call it at all.
  void listCells(const TargetInfo &T, Module &M) {
    StringMap<Intrinsic::ID> IDs;
    std::set<std::string> Names;
    StringSet<> Overloaded;
    for (unsigned ID = 1; ID < Intrinsic::num_intrinsics; ++ID) {
      StringRef N = Intrinsic::getBaseName((Intrinsic::ID)ID);
      if (N.starts_with("llvm.x86.") || classify(N))
        Names.insert(N.str());
      IDs[N] = (Intrinsic::ID)ID;
      if (Intrinsic::isOverloaded((Intrinsic::ID)ID))
        Overloaded.insert(N);
    }
    auto AddOverload = [&](const Rule &R) {
      for (StringRef N = R.Match; N.contains('.');) {
        N = N.rsplit('.').first;
        if (Overloaded.count(N))
          Names.insert(R.Match);
      }
    };
    llvm::for_each(ExactRules, AddOverload);
    llvm::for_each(PrefixRules, AddOverload);
    // rules for instructions (llvm.fpext.half, llvm.fptrunc.half; docs/rules.md)
    for (const Rule &R : ExactRules)
      if (StringRef(R.Match).ends_with(".half"))
        Names.insert(R.Match);
    errs() << "swarog-target: " << T.CPU << " " << join(T.Sorted, ",") << "\n";
    for (const std::string &N : Names) {
      const Rule *R = classify(N);
      std::string Spec = featureOf(N, R);
      const char *D = "none";
      if (R && featuresOK(T, Spec))
        D = R->OperandFeature && !featuresOK(T, R->OperandFeature(nullptr)) ? "operand" : "native";
      else if (R && R->A != Action::Native)
        D = R->A == Action::Lower ? "lower" : R->A == Action::OptIn ? "opt-in" : "error";
      errs() << "swarog-cell: " << N << " " << (R ? R->Id : "-") << " " << (Spec.empty() ? "-" : Spec)
             << " " << D << "\n";
      auto It = IDs.find(N);
      if (!Triple(M.getTargetTriple()).isArch32Bit() || (StringRef(D) != "lower" && StringRef(D) != "operand") ||
          It == IDs.end() || Intrinsic::isOverloaded(It->second))
        continue;
      for (unsigned Imm : {0, 4})
        errs() << "swarog-probe: " << N << " " << Imm << " " << probeIR(M, It->second, Imm) << "\n";
    }
  }

  static std::string probeIR(const Module &Src, Intrinsic::ID IID, unsigned Imm) {
    LLVMContext C;
    Module PM("probe", C);
    PM.setTargetTriple(Src.getTargetTriple());
    FunctionType *FT = Intrinsic::getType(C, IID);
    Function *Decl = swarog_compat::intrinsicDecl(&PM, IID);
    SmallVector<Type *, 8> PT;
    for (unsigned I = 0; I < FT->getNumParams(); ++I)
      if (!Decl->hasParamAttribute(I, Attribute::ImmArg))
        PT.push_back(FT->getParamType(I));
    Function *F = Function::Create(FunctionType::get(FT->getReturnType(), PT, false),
                                   GlobalValue::ExternalLinkage, "f", &PM);
    IRBuilder<> B(BasicBlock::Create(C, "e", F));
    SmallVector<Value *, 8> A;
    unsigned K = 0;
    for (unsigned I = 0; I < FT->getNumParams(); ++I)
      A.push_back(Decl->hasParamAttribute(I, Attribute::ImmArg) ? (Value *)ConstantInt::get(FT->getParamType(I), Imm)
                                                                : (Value *)F->getArg(K++));
    Value *R = B.CreateCall(Decl, A);
    if (FT->getReturnType()->isVoidTy())
      B.CreateRetVoid();
    else
      B.CreateRet(R);
    std::string Out;
    raw_string_ostream OS(Out);
    PM.print(OS, nullptr);
    OS.flush();
    std::string Esc;
    for (char Ch : Out)
      Esc += Ch == '\n' ? std::string("\\n") : std::string(1, Ch);
    return Esc;
  }

  // Print the class of every LLVM x86 intrinsic and check the table itself.
  void listClasses(const TargetInfo &T, const StringSet<> &Known) {
    std::map<std::string, unsigned> Count;
    std::vector<std::string> Unclassified, BadFeature;
    std::set<const Rule *> Used;
    auto CheckSpec = [&](const Rule &R, StringRef Spec) {
      for (StringRef F : llvm::split(Spec, '|'))
        for (StringRef Fe : llvm::split(F, '+'))
          if (!Fe.empty() && !Known.count(Fe))
            BadFeature.push_back(std::string(R.Match) + " -> " + Spec.str());
    };
    auto CheckRule = [&](const Rule &R) {
      CheckSpec(R, R.Feature);
      if (R.NarrowFeature)
        CheckSpec(R, R.NarrowFeature);
    };
    llvm::for_each(ExactRules, CheckRule);
    llvm::for_each(PrefixRules, CheckRule);
    for (unsigned ID = 1; ID < Intrinsic::num_intrinsics; ++ID) {
      StringRef N = Intrinsic::getBaseName((Intrinsic::ID)ID);
      if (!N.starts_with("llvm.x86."))
        continue;
      const Rule *R = classify(N);
      Used.insert(R);
      N = N.drop_front(9);
      const char *C;
      if (!R) { C = "Unclassified(hard error)"; Unclassified.push_back(N.str()); }
      else if (R->A == Action::OptIn) C = "OptIn";
      else if (R->A == Action::Error) C = "HardError";
      else if (R->A == Action::Lower) C = "Lower";
      else C = "NativeOnTarget";
      Count[C]++;
    }
    for (auto &KV : Count)
      errs() << "swarog-classes: " << KV.first << " " << KV.second << "\n";
    for (auto &S : Unclassified)
      errs() << "swarog-classes: unclassified " << S << "\n";
    for (auto &S : BadFeature)
      errs() << "swarog-classes: rule feature unknown to LLVM: " << S << "\n";
    errs() << "swarog-classes: lowering-table entries "
           << llvm::count_if(ExactRules, [](const Rule &R) {
                return R.Fn && StringRef(R.Match).starts_with("llvm.x86.");
              }) << "\n";
    // Every rule must decide at least one intrinsic of this LLVM (rules for intrinsics
    // a version lacks carry an "llvm" range). Base names only: an overloaded name
    // (llvm.x86.avx512.mask.compress.v16i8) counts if its base name exists.
    StringSet<> Generic;
    for (unsigned ID = 1; ID < Intrinsic::num_intrinsics; ++ID) {
      StringRef N = Intrinsic::getBaseName((Intrinsic::ID)ID);
      if (Intrinsic::isOverloaded((Intrinsic::ID)ID))
        Generic.insert(N);
    }
    auto Overload = [&](StringRef N) {
      for (size_t P = N.rfind('.'); P != StringRef::npos && P > 0; P = N.rfind('.', P))
        if (Generic.count(N.take_front(P)))
          return true;
      return false;
    };
    for (const Rule &R : ExactRules)
      if (!Used.count(&R) && !Generic.count(R.Match) && !Overload(R.Match) && !StringRef(R.Match).ends_with(".half"))
        errs() << "swarog-classes: table key matches no LLVM intrinsic: " << R.Match << "\n";
    for (const Rule &R : PrefixRules)
      if (!Used.count(&R) && !Overload(R.Match))
        errs() << "swarog-classes: rule prefix decides no LLVM intrinsic: " << R.Match << "\n";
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
        const Rule *R = classify(N);
        N = N.drop_front(9);
        const char *C = !R ? "Unclassified" : R->A == Action::OptIn ? "OptIn"
                      : R->A == Action::Error ? "Hard" : "Native";
        std::string Spec = featureOf(N, R);
        errs() << "swarog-feature: " << N << " " << C << " " << (Spec.empty() ? "-" : Spec) << "\n";
      }
      return PreservedAnalyses::all();
    }
    if (OptListTable) {
      for (bool X86 : {true, false})
        for (const Rule &R : ExactRules) {
          StringRef N = R.Match;
          if (R.Fn && N.consume_front(X86 ? "llvm.x86." : "llvm.") && (X86 || !N.starts_with("x86.")))
            errs() << (X86 ? "swarog-table: " : "swarog-generic: ") << N << "\n";
        }
      return PreservedAnalyses::all();
    }
    if (OptListCells) {
      listCells(T, M);
      return PreservedAnalyses::all();
    }
    bool Changed = false;
    X87Mode X87 = parseX87Mode();
    std::string ReportDir = OptReport;
    if (ReportDir.empty())
      if (const char *E = std::getenv("SWAROG_REPORT"))
        ReportDir = E;
    Report Rep;
    Rep.On = !ReportDir.empty();
    Rep.X87.Mode = (X87 == X87Mode::Exact) ? "exact" : "fast";
    std::map<std::string, TargetInfo> EffCache, HadCache;
    // What the function was compiled for: its target-cpu and target-features.
    auto CompiledFor = [&](const Function &F, const FnFeatures &FF) -> const TargetInfo & {
      StringRef Cpu = F.getFnAttribute("target-cpu").getValueAsString();
      std::string Fs;
      for (bool Neg : {false, true})
        for (const std::string &N : Neg ? FF.Neg : FF.Pos)
          if (Known.count(N) && N != "rdtscp")
            Fs += (Fs.empty() ? "" : ",") + std::string(Neg ? "-" : "+") + N;
      auto [It, New] = HadCache.try_emplace(Cpu.str() + "|" + Fs);
      if (New) {
        Triple TT(M.getTargetTriple());
        if (TT.getArch() != Triple::x86 && TT.getArch() != Triple::x86_64)
          TT = Triple("x86_64-unknown-linux-gnu");
        targetFromMC(It->second, x86CpuKnown(Cpu, TT) ? Cpu : "generic", Fs, TT, nullptr);
      }
      return It->second;
    };
    std::vector<std::string> Errors;
    std::vector<std::string> Warnings;
    bool LoweredFP = false;

    auto Fail = [&](StringRef Intr, const Function &F, const Twine &Why) {
      std::vector<Site> Sites;
      collectSites(&F, nullptr, Sites, 0);
      std::string W = Why.str();
      for (const Site &S : Sites)
        Errors.push_back("swarog: cannot lower " + Intr.str() + " in function " +
                         siteName(S) + ": " + W + " (target " + T.CPU + ")");
    };

    for (Function &F : M) {
      if (F.isDeclaration() || F.getName().starts_with("swarog.rt.amx."))
        continue;
      FnFeatures FF = parseFnFeatures(F);
      // compiled for FMA3 (AVX512F implies it) or FMA4: llvm.fma there would be vfmadd*
      bool HadFMA = llvm::is_contained(FF.Pos, "fma") || llvm::is_contained(FF.Pos, "avx512f") ||
                    llvm::is_contained(FF.Pos, "fma4");
      bool LowerAllNow = lowerAll();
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
      auto Had = [&](StringRef Fe) { return CompiledFor(F, FF).has(Fe); };
      Changed |= wideVarArgs(F, TF, Had);
      // casts of user code stay as they are (the fix costs vectorization): only vector casts, which
      // at this point of the pipeline come from intrinsics, and the intrinsics' own wrappers
      bool Wrapper = F.hasFnAttribute(Attribute::AlwaysInline) &&
                     (F.hasLocalLinkage() || F.hasLinkOnceODRLinkage());
      // Without SSE2 there is no lowering of AVX512-FP16 (its contract requires MXCSR): refused,
      // also where clang writes no intrinsic (finding 5.4).
      if (!TF.has("sse2") && Had("avx512fp16"))
        if (const Instruction *I = f16bComputes(F)) {
          auto *II = dyn_cast<IntrinsicInst>(I);
          Fail(II ? II->getCalledFunction()->getName() : StringRef(I->getOpcodeName()), F,
               "code for AVX512-FP16 on half values needs SSE2 on the target");
          continue;
        }
      if (!TF.has("sse2") && !F.getName().starts_with("swarog.")) {
        std::string Why;
        if (!Had("avx512fp16")) {
          if (const Instruction *I = lowerHalfNoSSE2(F, TF, Changed, Why)) {
            auto *II = dyn_cast<IntrinsicInst>(I);
            Fail(II ? II->getCalledFunction()->getName() : StringRef(I->getOpcodeName()), F, Why);
            continue;
          }
        }
        if (const Instruction *I = lowerBf16NoSSE2(F, TF, Changed, Why)) {
          auto *II = dyn_cast<IntrinsicInst>(I);
          Fail(II ? II->getCalledFunction()->getName() : StringRef(I->getOpcodeName()), F, Why);
          continue;
        }
      }
      if (TF.has("sse2") && !TF.has("avx512f") && Had("avx512f"))
        f512FixIntToFP(F, Triple(M.getTargetTriple()).isArch32Bit(), Wrapper);
#if LLVM_VERSION_MAJOR < 21
      if (!TF.has("avx512fp16") && Had("avx512fp16"))
        M.getOrInsertNamedMetadata(F16bSignMark);
#endif
      if (TF.has("sse2") && !TF.has("avx512fp16") && Had("avx512fp16") && f16bFixFunction(F, TF))
        Changed = true, keepFPSemantics(F), LoweredFP = true;
      if (TF.has("sse2") && (!TF.has("f16c") || LowerAllNow) &&
          llvm::any_of(instructions(F), [](const Instruction &I) {
            return I.getType()->getScalarType()->isHalfTy() ||
                   (I.getNumOperands() && I.getOperand(0)->getType()->getScalarType()->isHalfTy());
          }) && (Had("f16c") || Had("avx512fp16")))
        if (Changed = true; expandHalfOps(F, TF))
          keepFPSemantics(F), LoweredFP = true;
      // Tile values (x86_amx) are lowered for a whole function at once, before the calls one by one.
      if (!TF.has("amx-tile") || LowerAllNow) {
        SmallVector<CallInst *, 16> Ops;
        for (Instruction &I : instructions(F))
          if (auto *CI = dyn_cast<CallInst>(&I))
            if (Function *Callee = CI->getCalledFunction(); Callee && isAmxValueName(Callee->getName()))
              if (const Rule *R = classify(Callee->getName()); R && R->Fn)
                Ops.push_back(CI);
        if (!Ops.empty()) {
          SmallVector<std::string, 16> Names;
          for (CallInst *CI : Ops)
            Names.push_back(CI->getCalledFunction()->getName().str());
          std::string Why;
          if (amxLowerValues(F, TF, Ops, Why)) {
            for (const std::string &N : Names)
              Rep.add(F, N, "lowered");
            Changed = true;
          } else {
            for (const std::string &N : Names)
              Fail(N, F, Why);
            continue;
          }
        }
      }
      // before the calls are collected: a replaced block can leave an intrinsic to lower
      Changed |= inlineAssembly(F, TF, LowerAllNow, Rep.Inline, Rep.On);
      SmallVector<Instruction *, 16> Calls;
      for (BasicBlock &BB : F)
        for (Instruction &I : BB) {
          auto *CI = dyn_cast<CallInst>(&I);
          Function *Callee = CI ? CI->getCalledFunction() : nullptr;
          if ((Callee && Callee->getName().starts_with("llvm.x86.")) ||
              genericRule(I, TF, HadFMA, LowerAllNow, Had))
            Calls.push_back(&I);
        }
      for (Instruction *CI : Calls) {
        auto *Call = dyn_cast<CallInst>(CI);
        Function *Callee = Call ? Call->getCalledFunction() : nullptr;
        IRBuilder<> B(CI);
        StringRef Full = Callee && !isa<ConstrainedFPIntrinsic>(CI) ? Callee->getName() : StringRef(halfKey(*CI));
        // A name this LLVM no longer defines and does not auto-upgrade (3DNow!,
        // AVX512ER/PF since 19) parses as a plain external function: never keep it.
        if (Callee && Callee->getIntrinsicID() == Intrinsic::not_intrinsic) {
          Fail(Full, F, "not an intrinsic of LLVM " LLVM_VERSION_STRING
                        " (removed from this LLVM and not auto-upgraded)");
          continue;
        }
        const Rule *G = genericRule(*CI, TF, HadFMA, LowerAllNow, Had);
        const Rule *R = G ? G : classify(Full);
        if (!R) {
          Fail(Full, F, "unclassified x86 intrinsic (not in the SWARog classification table)");
          continue;
        }
        std::string Need = featureOf(Full, R);
        if (R->OperandFeature)
          if (const char *Extra = R->OperandFeature(Call); *Extra)
            Need = Need.empty() ? Extra : Need + "+" + Extra;
        bool No32 = Triple(M.getTargetTriple()).isArch32Bit() && f512Only64(Full);
        if (No32 && !(R->Fn && (R->A == Action::Lower || (R->A == Action::OptIn && allowedKey(R->Key))))) {
          Fail(Full, F, "requires a 64-bit target");
          continue;
        }
        if (featuresOK(TF, Need) && !(R->Fn && LowerAllNow) && !No32) {
          Rep.add(F, Full, "native");
          continue; // legal on the target: stays a native instruction
        }
        auto WarnOptIn = [&] {
          std::vector<Site> Sites;
          collectSites(&F, nullptr, Sites, 0);
          for (const Site &S : Sites)
            Warnings.push_back(std::string("swarog: warning: opt-in '") + R->Key +
                               "': lowering " + Full.str() + " in function " +
                               siteName(S) + ": " + R->Reason + " (target " + T.CPU + ")");
        };
        switch (R->A) {
        case Action::Error:
          Fail(Full, F, Twine(R->Reason) + "; never lowered, target lacks " + Need);
          continue;
        case Action::Native:
          Fail(Full, F, Twine("target lacks ") + Need + " and no lowering exists");
          continue;
        case Action::OptIn:
          if (!allowedKey(R->Key)) {
            Fail(Full, F, Twine("target lacks ") + Need + "; opt-in '" + R->Key +
                              "' (-swarog-allow=" + R->Key + "): " + R->Reason);
            continue;
          }
          WarnOptIn();
          break;
        case Action::Lower:
          break;
        }
        if (OptVerbose)
          errs() << "swarog: lowering " << Full << " in " << F.getName() << "\n";
        auto IsFP = [](Type *Ty) { return Ty->getScalarType()->isFloatingPointTy(); };
        if (IsFP(CI->getType()) || llvm::any_of(CI->operands(), [&](const Use &U) { return IsFP(U->getType()); }))
          keepFPSemantics(F), LoweredFP = true;
        Ctx X{B, *CI, TF, M, *R};
        Value *Res = R->Fn(X);
        if (!X.Err.empty()) {
          Fail(Full, F, X.Err);
          continue;
        }
        if (X.Variant)
          WarnOptIn();
        Rep.add(F, Full, R->A == Action::OptIn || X.Variant
                             ? std::string("lowered-optin:") + R->Key : "lowered");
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
    if (LoweredFP && OptDbgBaMut != 153)
      for (Function &F : M)
        if (F.hasFnAttribute(Attribute::AlwaysInline) && (F.hasLocalLinkage() || F.hasLinkOnceODRLinkage()))
          dropNoFPClass(F);
    // bfloat values become half where the backend would not keep their bits (lower/bf16.inc)
    if (bf16AsHalf(M, T, [&](const Function &F) {
          FnFeatures FF = parseFnFeatures(F);
          const TargetInfo &Had = CompiledFor(F, FF);
          return Had.has("avx512bf16") || Had.has("avxneconvert");
        }, Errors))
      Changed = true;
    amxSignalWarnings(M, Warnings);
    if (OptDbgAmxEmit) {
      amxEmitForTest(M, T);
      Changed = true;
    }
    // Arithmetic on x87: the warning and the report. After the lowerings, whose
    // arithmetic counts too, and before the attributes are rewritten. In fast
    // mode code that was not compiled for SSE does what every compiler makes of
    // it; who asks for exact results gets them there as well. The rounding
    // itself: lower/x87.inc, at the end of the optimizer.
    {
      Triple TT(M.getTargetTriple());
      bool WarnFloat = false, WarnDouble = false, FloatExact = false;
      for (Function &F : M) {
        if (F.isDeclaration() || F.getName().starts_with("swarog."))
          continue;
        bool Wrapper = F.hasFnAttribute(Attribute::AlwaysInline) &&
                       (F.hasLocalLinkage() || F.hasLinkOnceODRLinkage());
        if (Wrapper && F.use_empty())
          continue;
        FnFeatures FF = parseFnFeatures(F);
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
        const TargetInfo &HadInfo = CompiledFor(F, FF);
        bool SoftFP = llvm::is_contained(FF.Pos, "soft-float") ||
                      F.getFnAttribute("use-soft-float").getValueAsString() == "true";
        bool HasX87 = TT.getArch() == Triple::x86 && !SoftFP &&
                      !llvm::is_contained(FF.Neg, "x87") &&
                      (TF.has("x87") || !Known.count("x87"));
        bool Exact = X87 == X87Mode::Exact;
        bool X87Float = HasX87 && !TF.has("sse") && (Exact || HadInfo.has("sse"));
        bool X87Double = HasX87 && !TF.has("sse2") && (Exact || HadInfo.has("sse2"));
        if (!X87Float && !X87Double)
          continue;
        bool FnWarnFloat = false, FnWarnDouble = false;
        for (Instruction &I : instructions(F)) {
          Type *Ty = x87ArithType(I);
          if (!Ty)
            continue;
          Type *El = Ty->getScalarType();
          if (El->isFloatTy() && X87Float) {
            if (X87 == X87Mode::Exact) {
              FloatExact = true;
            } else {
              WarnFloat = true;
              FnWarnFloat = true;
            }
          } else if (El->isDoubleTy() && X87Double) {
            if (!(X87 == X87Mode::Exact && OptDbgX87Mut == 11)) {
              WarnDouble = true;
              FnWarnDouble = true;
            }
          }
        }
        if (OptDbgX87Mut == 10 && (FnWarnFloat || FnWarnDouble))
          Warnings.push_back(formatX87Warning(X87, FnWarnFloat, FnWarnDouble));
      }
      if (OptDbgX87Mut == 9)
        WarnFloat = true;
      if (OptDbgX87Mut == 8) {
        WarnFloat = false;
        WarnDouble = false;
      }
      Rep.X87.WarnFloat = WarnFloat;
      Rep.X87.WarnDouble = WarnDouble;
      Rep.X87.FloatExact = FloatExact;
      if (OptDbgX87Mut != 10 && (WarnFloat || WarnDouble))
        Warnings.push_back(formatX87Warning(X87, WarnFloat, WarnDouble));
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
        rewriteAttributes(F, T, CompiledFor(F, parseFnFeatures(F)));
        Changed = true;
      }
    }
    if (swarogConstMasks(M))
      Changed = true;
    if (Changed)
      verifyLowered(M);
    if (OptCtCheck || std::getenv("SWAROG_CT_CHECK")) {
      if (swarogCtCheck(M, errs())) {
        errs() << "swarog: constant-time check FAILED; aborting\n";
        exit(1);
      }
    }
    if (Rep.On)
      moduleAssembly(M, T, Rep.Inline);
    if (!ReportDir.empty())
      writeReport(ReportDir, reportJson(M, T, Feats, Rep));
    // Drop unused declarations of lowered intrinsics.
    SmallVector<Function *, 8> Dead;
    for (Function &F : M)
      if (F.isDeclaration() && F.use_empty() && F.getName().starts_with("llvm.x86."))
        if (const Rule *R = classify(F.getName()); R && R->Fn)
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
                  if (Name == "swarog-half-sign") {
                    MPM.addPass(SWARogHalfSignPass());
                    return true;
                  }
                  if (Name == "swarog-x87") {
                    MPM.addPass(SWARogX87Pass());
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
            PB.registerOptimizerLastEPCallback(
                [](ModulePassManager &MPM, OptimizationLevel SWAROG_EP_PHASE_PARAM) {
                  MPM.addPass(SWARogHalfSignPass());
                  MPM.addPass(SWARogX87Pass());
                });
          }};
}
