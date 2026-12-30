# SWARog on several LLVM majors (18, 19, 23)

Dated 2026-12-18. (Since 2026-12-19 the per-version table entries below are `llvm` ranges in the
rule files, [rules.md](rules.md); `-swarog-list-table` also prints `swarog-generic: fma` and `fmuladd`.
The counts and classes per version are those of the port; stage 5B lowers many of these names since then:
[support-matrix.md](support-matrix.md).)

One source (`lib/SWARogLower.cpp`) with `LLVM_VERSION_MAJOR` guards,
one plugin build per LLVM major (`SWARogLower-llvm<major>.so`). The tests always use
clang, opt, llc and llvm-tblgen of the same LLVM as the plugin (`test/llvm-env.sh`
refuses a mixed set). Tested: LLVM 18.1.3 (Debian/Ubuntu `llvm-18` packages, shared
libLLVM), 19.1.7 and 23.1.8 (official release binaries, statically linked tools).
20, 21 and 22 build (2026-12-23) but are not tested. 16 and 17 do not build: `MCSubtargetInfo` does not list
the processors and features there.

## Build

```bash
cmake -S swarog -B build-llvm19 -DLLVM_DIR=$LLVM19/lib/cmake/llvm -DSDE=$SDE_DIR/sde64
cmake --build build-llvm19          # -> build-llvm19/SWARogLower-llvm19.so
ctest --test-dir build-llvm19       # uses $LLVM19/bin/{clang,opt,llc,llvm-tblgen}
```

`LLVM_DIR` decides everything: the headers, the plugin name and the tool directory the
tests use (`LLVM_TOOLS_BINARY_DIR`, cache variable `SWAROG_LLVM_BIN`). By hand:
`LLVM_BIN=$LLVM19/bin PLUGIN=build-llvm19/SWARogLower-llvm19.so test/run-tests.sh`.
Without `LLVM_BIN` the scripts fall back to the Debian names `clang-18`, `opt-18`, ...

## API differences handled in the source

| Change | Major | Where |
|---|---|---|
| `llvm/Passes/PassPlugin.h` moved to `llvm/Plugins/PassPlugin.h` | 22 | `__has_include` |
| `Intrinsic::getDeclaration` renamed `getOrInsertDeclaration` (old name removed in 22) | 20 | `swarog_compat::intrinsicDecl` |
| `TargetRegistry::lookupTarget` takes a `Triple` (string overload removed in 23) | 21 | `swarog_compat::lookupTarget` |
| `Target::createMCSubtargetInfo` takes a `Triple` (string overload removed in 23) | 22 | `swarog_compat::createSTI` |
| `SubtargetFeatureKV::Key` / `SubtargetSubTypeKV::Key` became `key()` | 23 | `swarog_compat::featureKey` |
| `registerOptimizerEarlyEPCallback` callback gains a `ThinOrFullLTOPhase` argument | 20 | `SWAROG_EP_PHASE_PARAM` |
| `BranchInst` split into `CondBrInst` / `UncondBrInst` (`BranchInst` deprecated) | 23 | constant-time checker |
| `Module::getTargetTriple()` returns a `Triple` | 21 | source-compatible (`Triple TT(...)`) |

Not affected: the pass inserts instructions only through `IRBuilder` positioned at the
call it replaces, so the iterator-based insertion APIs and debug records (RemoveDIs,
the default since 19) need no change. A `-g` check was added (`feat/debug info`): a
lowered `-g -O2` module must pass the verifier and keep its `!dbg` locations.

**Symbols of statically linked tools.** The official release binaries (19, 23) link
LLVM statically and export only the symbols the tool itself uses. `opt` and `llc` do
not export `llvm::X86::parseArchX86` / `getFeaturesForCPU`, and the 19 tools do not
export `LLVMInitializeX86TargetInfo` / `LLVMInitializeX86TargetMC`; a plugin that
calls them fails with "symbol lookup error" (with `ctest` this showed up only as
listing checks that passed on an empty file, so `table/plugin listing ran` now guards
that). Changes:

- CPU names are validated from the MC processor table (`x86CpuKnown`), minus the
  `cpu_dispatch` spellings with `_` and `generic`. That set was checked to be exactly
  the `parseArchX86` set on 18, 19 and 23 (99, 100 and 108 names).
- The fallback to `X86::getFeaturesForCPU` (host without an X86 target) is gone; such a
  host is now a fatal error. opt, clang and llc always have the X86 target.
- The two `LLVMInitializeX86Target*` calls are weak references, called only if present
  (opt and clang initialize all targets before a plugin pass runs).
- Linking LLVM's static `TargetParser` into the plugin was tried and rejected: the 19
  archive members are LLVM IR bitcode (`file` on `X86TargetParser.cpp.o`; the 23 ones are
  ELF), which the system linker cannot read, and the transitive `Support` library would
  duplicate global state (`cl::opt` registry) inside the plugin.

## Intrinsic set per version

| | 18 | 19 | 23 |
|---|---|---|---|
| `llvm.x86.*` intrinsics (tblgen) | 1446 | 1403 | 1685 |
| lowered (table entry) | 183 | 183 | 179 |
| native-or-error | 1129 | 1086 | 1342 |
| hard error | 127 | 127 | 157 |
| opt-in | 7 | 7 | 7 |
| lowering-table keys | 190 | 190 | 186 + 2 generic |

**Removed in 19 (43 names):** 3DNow! (`3dnow.*` 19, `3dnowa.*` 5, and the
`3dnow`/`3dnowa` features), AVX512ER (`avx512.exp2.*` 2, `rcp28.*` 4, `rsqrt28.*` 4),
AVX512PF (`gatherpf.*` 4, `scatterpf.*` 4), `mmx.femms`. Their rules
(`3dnow`, `3dnowa`) and feature families (`exp2`, `rcp28`, `rsqrt28`, `gatherpf`,
`scatterpf`) are compiled only for LLVM < 19. LLVM 19 and 23 do not auto-upgrade these
names: IR that still calls one (checked with `llvm.x86.avx512.rcp28.ps` and
`llvm.x86.3dnow.pfadd`) parses as a call to a plain external function named
`llvm.x86.*`. Before the port the pass then classified it by prefix (`rcp28` became
"avx512f", so on an AVX512F target it was kept and would have reached llc as an unknown
function; `3dnow.*` was "unclassified"). Now any `llvm.x86.*` callee that is not an
intrinsic of the running LLVM is refused: `cannot lower llvm.x86.avx512.rcp28.ps in
function g: not an intrinsic of LLVM 19.1.7 (removed from this LLVM and not
auto-upgraded)`. Check `removed intrinsic: avx512.rcp28.ps on skylake-avx512 refused`
(on 18, where the intrinsic exists, it expects `target lacks avx512er`).

**Removed in 23 (4 names):** `bmi.pdep.32/64`, `bmi.pext.32/64`. LLVM 23 has generic
`llvm.pdep` / `llvm.pext` (any integer type); clang 23 emits them and AutoUpgrade turns
old IR (for example LLVM 18 bitcode from an older rustc) into them. SWARog keeps its own
lowering: on a target without BMI2 (or with `SWAROG_LOWER_ALL`), generic
`llvm.pdep/pext` on i32/i64 go to the same `swarog.pdep/pext` helper and constant-mask
unrolling as before; with BMI2 they stay native (llc 23 selects `pdep`/`pext`). The four
table keys are compiled only for LLVM < 23; `-swarog-list-table` prints
`swarog-generic: pdep` / `pext` instead, and the `table` group checks that
`int_pdep`/`int_pext` exist in that LLVM's `Intrinsics.td`. AutoUpgrade was checked:
`opt` 23 rewrites a call of `llvm.x86.bmi.pdep.64` / `llvm.x86.bmi.pext.32` in old IR to
`llvm.pdep.i64` / `llvm.pext.i32` while parsing, and the pass then lowers it to
`swarog.pdep.i64` / `swarog.pext.i32` on core2, as 18 and 19 do with the x86 names
directly (check `pdep/pext: old-style llvm.x86.bmi.pdep/pext IR lowered to the helper`,
same input on every version). Note: LLVM 23's own expansion
of `llvm.pdep` for a target without BMI2 is straight-line (no branch, so constant time
in the mask), while SWARog's runtime-mask helper loops over the set bits. Switching to
LLVM's expansion on 23 would be a deliberate later change (it would bypass the BMI
mutation checks); it is not part of the port.

**Added in 23 (286 names):** AVX10.2 (`avx10.*`, 245), AMX-AVX512 (`tcvtrow*`,
`tilemovrow*`, 18 incl. `.internal`), AMX-FP8 (`tdp{bf8,bhf8,hbf8,hf8}ps`, 8), AMX-MOVRS
(`tileloaddrs*`, 4), MOVRS (`movrs{qi,hi,si,di}`, `prefetchrs`, 5), AVX512-BMM
(`avx512.vbmac{or,xor}.*`, 4), SM4 EVEX (`vsm4{key4,rnds4}512`, 2). They are classified
(no lowering; a hard error naming the call on a target without the feature):

| Names | Class | Feature spec |
|---|---|---|
| `avx10.vmovrs*` | native-or-error | `movrs+avx10.2` |
| other `avx10.*` | native-or-error | `avx10.2` |
| `movrs*`, `prefetchrs` | native-or-error | `movrs` |
| `avx512.vbmac*` | native-or-error | `avx512bmm` |
| `vsm4key4512`, `vsm4rnds4512` | native-or-error | `sm4+avx10.2` |
| `tcvtrow*`, `tilemovrow*` | lowered since stage R6 | `amx-avx512+avx10.2` |
| `tileloaddrs*` | lowered since stage R6 | `amx-movrs` |
| `tdp*f8ps` | lowered since stage R6 | `amx-fp8` |

The specs were checked against llc 23 itself with `tools/llvm-port/`
(`gen-intrinsic-ir.cpp` writes one IR function per intrinsic, operands from arguments so
nothing folds; `verify-features.sh` requires llc to select it with the spec and to fail
when any one feature of the spec is removed). Of the 274 new names without `.internal`
(those 12 AMX forms have `x86_amx` operands and are not generated), 218 are exact: none
is needlessly strong and none too weak. The other 56 cannot be selected by llc 23 with
any feature set and are not used by the clang 23 headers: the bf16 arithmetic and FMA forms
(`avx10.v{add,sub,mul,div}bf16*`, `avx10.vf{,n}m{add,sub}{132,213,231}bf16*`), the
256-bit rounding forms `avx10.vadd{pd,ph,ps}256`, and the unmasked
`avx10.vminmax{pd,ph,ps}{128,256}`. They keep the `avx10.2` spec, so they are refused on
any target without AVX10.2 and behave as without SWARog on a target with it.

**Dead rules removed (all versions):** `enclu`, `encls`, `enclv` (SGX: clang uses inline
asm, no intrinsic), `vcvtph2ps` (generic `fpext` IR), `avx2.vpdpbusd`, `avx2.vpdpwssd`
(AVX-VNNI shares `avx512.vpdp*.128/256`). The new check `table/every classification rule
prefix matches an intrinsic of LLVM <major>` keeps the table free of names the IR
cannot contain.

## Front-end differences that reach the tests

- **TBM `bextri` with constant operands** is folded by the clang 23 front end
  (`__builtin_ia32_bextri_*` is evaluated as a constant expression), so `tbm_equiv.c`,
  whose sources were literals, reached the pass with 0 `bextri` calls (18: 1304 / 2607)
  and tested nothing of SWARog; mutation 8 (TBM) went undetected on 23. The test now
  passes the source through a volatile copy (all versions), and `group_equiv` checks that
  the front end leaves intrinsic calls for the pass (one check per equivalence group).
- **`round` with imm bit 3 set and a static mode (8 to 11)** is emitted by clang 23 as
  generic `llvm.roundeven/floor/ceil/trunc`; imm 0 to 7 and 12 to 15 stay
  `llvm.x86.sse41.round.*` / `avx.round.*`. SWARog's lowering ignores bit 3 (exceptions
  are not modelled), so imm 0 to 3 take the same code path. `sse41_equiv.c` already used
  such immediates (on 23 still 8 or 9 calls of each of `sse41.round.{ps,pd,ss,sd}`), but
  the four `_mm256_round_ps` tests of `swarog_equiv.c` all used imm 8 to 11, so on 23
  `avx.round.ps.256` had no equivalence coverage left. Five tests with imm 0 to 4 were
  added (all versions; 23 now has 5 such calls, 18 has 9).
- **`pdep`/`pext`**: generic on 23 (above). The `bmi` inventory expects 10 `llvm.x86.*`
  names plus the 4 generic ones on 23, 14 `llvm.x86.*` names on 18 and 19.
- **`_mm_clmulepi64_si128`** is still `llvm.x86.pclmulqdq` in clang 22 and 23, although
  LLVM 22 added a generic `llvm.clmul`. SWARog keeps its own constant-time clmul helper.

## CPU feature tables

The MC tables of 18, 19 and 23 all leave `aes` out of westmere, sandybridge, ivybridge,
haswell, broadwell, silvermont/slm and the aliases corei7-avx, core-avx-i, core-avx2
(`pclmul` is present), so the AES-NI correction (`hasAesNiCpu`) is needed on every tested
version. A sentinel check (`crypto/LLVM <major> still omits aes ...`) fails if a later
version adds it.

## Test results

Full `ctest` (14 tests) per version, Intel SDE 10.17, with the Intel guide in
`SWAROG_DOC_CACHE` (so `table/doccheck --check` runs); "checks" is the sum of the
per-group tallies of `run-tests.sh` (the mutation test is counted separately).

| | LLVM 18.1.3 | LLVM 19.1.7 | LLVM 23.1.8 |
|---|---|---|---|
| plugin build | OK | OK | OK |
| ctest with SDE | 14/14 | 14/14 | 14/14 |
| checks with SDE (failures, skipped) | 6546 (0, 1) | 6546 (0, 1) | 6556 (0, 1) |
| of them equivalence checks | 6258 | 6258 | 6258 |
| ctest without SDE | 14/14 | 14/14 | 14/14 |
| checks without SDE (failures, skipped) | 220 (0, 22) | 220 (0, 22) | 230 (0, 22) |
| mutations 1 to 27 (with SDE) | all detected | all detected | all detected |
| `doccheck --check`: FEATURE-MISMATCH | 0 | 0 | 0 |
| `doccheck`: guide intrinsics reaching an `llvm.x86` name | 2737 | 2737 | 2614 |
| `doccheck`: non-EXACT reachable names (all justified) | 40 | 40 | 20 |

The one skipped check is `scan` on a ggml object (none given). Per group the counts are
the same on all three versions except `bmi`: 732 on 18 and 19, 742 on 23 (2 checks that
the front end emits exactly the 4 generic `llvm.pdep/pext`, 8 checks that none is left
after lowering on the four rungs at -O0 and -O2). On 23 fewer guide intrinsics reach an
`llvm.x86` name because the clang 23 headers express more of them in generic IR; 6 more
table entries are therefore NO-DOC (still lowered, for IR from other front ends).

Compared with the earlier LLVM 18 snapshot (6486 + 1 doccheck), the port added 59 checks
that run on every version: 35 equivalence checks (5 new `_mm256_round_ps` tests on 7
rungs), one front-end check per equivalence group (15), the `-g` verifier checks (3), the
plugin-listing guard, the dead-rule check and the generic-key check of `table` (3), the
two old-IR checks of `bmi` (pdep/pext AutoUpgrade, removed `rcp28`) and the AES
sentinel (1).

Not done: the Rust intrinsic matrix (`rust-matrix/`) still defaults to LLVM 18 and was
not run on 19 or 23 (the states of Rust functions on LLVM 23 come from `tools/x86matrix/rust_states.py`, their results from `rust_gentest.py`); 20 to 22 build and are untested; 16 and 17 do not build. GCC 13 at
`-O2` (CMake `Release`) prints `-Wmaybe-uninitialized` for a few `Imm`/`Rc` locals of
existing lowerings (all paths set them before use; not changed by the port).
