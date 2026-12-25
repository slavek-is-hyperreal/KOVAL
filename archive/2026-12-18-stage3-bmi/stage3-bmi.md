# SWARog stage 3: the BMI branch (BMI1, BMI2, TBM, LZCNT, ADX, MOVBE, POPCNT)

Source: [SDM] Vol. 2A 3-77 "BEXTR", "BZHI" ([IIG] `_bzhi_u32`); [APM] "BEXTR (register form)" and "BEXTR (immediate form)" (TBM). References: `references.md`; verdicts: `doccheck-report.md`.

Written at the end of stage 3 (2026-12-18). The numbers in "Test numbers" are the stage-3 snapshot;
the current counts per group are in the [README](../../plugins/swarog/README.md#verification). Later changes that touch this
stage: none to the BMI/TBM lowerings themselves (the bmi mutation checks 8 to 12 are unchanged). The
fixes of 2026-12 ([fixes-2026-12.md](../2026-12-18-fixes-2026-12/fixes-2026-12.md)) changed the feature rules by name (the `bmi.*`
and `tbm.*` keys were already exact: `doccheck.py --check` lists no mismatch for them) and added the
`fp` test group, so the full run is now 14 `ctest` tests.

Everything below is lowered mechanically from a fixed semantics table and checked
bit for bit against the native instruction (Intel SDE `-hsw` as the oracle; TBM:
reference implementation, see below) on core2 (SDE `-mrm` and native), x86-64
(SDE `-p4p`), ivybridge (SDE `-ivb` and native; the host has no BMI), pentium-m
`-m32` (SDE `-p4` and native), at `-O2` and `-O0`, plus a "lower everything on a
Haswell target" rung that runs the lowered code on SDE Haswell.

## Inventory

A file (`swarog/test/bmi_inventory.c`) calls every intrinsic of `bmiintrin.h`,
`bmi2intrin.h`, `lzcntintrin.h`, `popcntintrin.h`, `tbmintrin.h`, `adxintrin.h`
and the BSWAP / MOVBE (`_loadbe_i*`, `_storebe_i*`) / `__bsfd` / `__bsrd` /
rotate ones of `immintrin.h` / `ia32intrin.h`. Compiled with
`-mbmi -mbmi2 -mlzcnt -mpopcnt -mtbm -madx -mmovbe -msse4.2` at `-O0` and `-O2`,
exactly these 14 names remain `llvm.x86.*` (the `run-tests.sh` `bmi` group
compares the set, so a different LLVM that changes it fails the test):

| `llvm.x86.` | Class on a target lacking the feature | Entry |
|---|---|---|
| `bmi.bextr.32/.64` | needs `bmi` | table: lowered |
| `bmi.bzhi.32/.64` | needs `bmi2` | table: lowered |
| `bmi.pdep.32/.64`, `bmi.pext.32/.64` | needs `bmi2` | table: lowered (helper function) |
| `tbm.bextri.u32/.u64` | needs `tbm` | table: lowered |
| `addcarry.32/.64`, `subborrow.32/.64` | no feature (`adc`/`sbb` exist on every x86) | NativeOnTarget: no entry needed |

Everything else is generic IR and LLVM legalizes it itself for any `-mcpu`
(nothing to lower, only tested): `tzcnt` (`cttz`), `lzcnt` (`ctlz`), `popcnt`
(`ctpop`), `andn` (`and(x, not y)`), `blsi`/`blsr`/`blsmsk`, the 9 other TBM
instructions (`blcfill blci blcic blcmsk blcs blsfill blsic t1mskc tzmsk`),
`bswap`, MOVBE loads/stores (`bswap` of a load/store), `bsf`/`bsr`, rotates,
and `_mulx_u32/_mulx_u64` (a widening `mul`; LLVM selects `mulx` only with BMI2).
`_addcarryx_u32/64` is the same intrinsic as `_addcarry_u32/64` in clang 18, and
LLVM never emits `adcx`/`adox` (the test counts 0), so ADC/SBB need no ADX
oracle: SDE `-hsw` is enough. Every one of the 14 lowers on core2, x86-64,
ivybridge and pentium-m (`-m32`, the 32-bit subset), `-O0` and `-O2`: no
`llvm.x86.*` left except `addcarry`/`subborrow`, which `llc` selects as
`adc`/`sbb` (checked), `check-isa` and `scan-asm` clean. On haswell the
instructions stay native; on bdver2 (Piledriver, has TBM) `bextr $imm` stays
native; on znver1 (no TBM) it is lowered.

LLVM 18 has no generic `llvm.pdep` / `llvm.pext` (only trunk has them): the
table has its own (a test greps `Intrinsics.td`). When the pass moves to an
LLVM that has them, the helper below should be replaced by them.

## Lowering table (exact semantics)

| Intrinsic | Lowering | Cost (instructions on x86-64 `-O2`, core2) |
|---|---|---|
| `bmi.bextr.32/64` (ctl) | start = ctl[7:0], len = ctl[15:8]; `(start < W ? src >> start : 0) & (len < W ? (1<<len)-1 : ~0)`. Start >= W gives 0, len 0 gives 0, len >= W is unbounded, ctl[31:16] ignored (checked: all 65536 start/len values, several sources, garbage in the upper control bits). SDM pseudocode. | 18 for the 64-bit form |
| `tbm.bextri.u32/64` (imm) | the same function with a constant control word (the control must be an immediate, else error); LLVM folds it. | constant folded |
| `bmi.bzhi.32/64` | index = ctl[7:0] (the upper bits are ignored); `index < W ? src & ((1<<index)-1) : src` (index >= W leaves the source unchanged). All 256 indices tested. | 13 |
| `bmi.pdep.N` / `bmi.pext.N`, runtime mask | call of an internal `linkonce_odr` hidden helper `swarog.pdep.iN` / `swarog.pext.iN`: loop over the set bits of the mask (`low = m & -m; m &= m-1`), popcount(mask) iterations. pdep: `res |= low & -(src & 1); src >>= 1`. pext: `res |= (src & low) != 0 << k; k++`. Exact for every mask (0 and ~0 included). | 12 (pdep) / about 13 (pext) instructions per set mask bit (17 / 20 in the helper), against 1 native. Not constant time (data-dependent trip count): do not use with secret masks. |
| `bmi.pdep.N` / `bmi.pext.N`, constant mask | after inlining, if the mask is a constant, the call is replaced by straight-line code: one `shift, and, or` per run of consecutive 1 bits in the mask. The pass `swarog-const-masks` runs at the optimizer-early extension point (and at the end of `swarog-lower`). Mask 0 is 0; mask ~0 is the identity. At `-O0` masks are not constants, so the loop is used. | 3 per run: mask `0x00FF00FF00FF00FF` 14, `0x5555...` (32 runs) 124, `0xFF<<40` 4, ~0 3. |
| `lzcnt`, `tzcnt`, `popcnt`, `andn`, `bls*`, `bswap`, MOVBE, rotates, `mulx`, TBM bit ops | generic IR, nothing to do | |

The helper is `linkonce_odr` (not `internal`) on purpose: IPSCCP and
DeadArgElim rewrite the arguments of internal functions, which silently folded
the constant mask into the helper and changed its signature (found by a crash
of `swarog-const-masks` in the first test of a constant mask under `-O2`).

## TBM oracle decision

Intel SDE does not emulate TBM. The XOP-encoded `bextr $imm32` (bytes `8f ea`)
is not decoded on any SDE chip (`-hsw -bdw -skx -spr -future -glm -mrm`: "Instruction bytes are: 8f ea ...", the
process dies); the `bmi` test group keeps this as a control test. Intel's XED
knows AMD chips (AMD_PILEDRIVER, ...), but SDE is an emulator for Intel chips
only, and the host has no TBM. So the TBM oracle is a **reference
implementation** (`swarog/test/tbm_equiv.c`, built with `-DTBM_ORACLE`, no
`-mtbm`), written bit by bit from the AMD64 APM vol. 3 definitions, and it is
anchored three ways:

1. hand-computed published values (`bextri(0xDEADBEEF, 0x0804) = 0xEE`, start 32
   gives 0, length 0 gives 0, length >= width is unbounded, ...), checked in the
   oracle build and in every rung;
2. the reference BEXTR field rule is compared with the **real BMI1 `bextr`
   instruction** on SDE Haswell, which extracts the same field from the same
   control layout: all 65536 controls x 10 sources, both widths (`ref_matches_bmi1_bextr`);
3. the other nine TBM instructions are plain bit arithmetic (`x & (x+1)`, ...),
   defined in the reference from the APM formulas.

Each rung runs the lowered `__bextri_u32/64` (and the nine others) and must print
the same hash as the oracle. A caveat: a flag difference (BMI1 `bextr` sets ZF,
TBM `bextr` sets flags differently) is not observable through the intrinsics.
The one real risk left is that the APM and the silicon of Piledriver/Steamroller
differ somewhere; no such errata is known and no TBM hardware was available.

## tzcnt / lzcnt policy (stage 3 revision)

Question: with BMI1 lowered, is there any path that emits a real `tzcnt` or
`lzcnt` whose zero semantics matter?

* **tzcnt:** unchanged from stage 2. LLVM emits `rep bsf` (F3 0F BC) for `cttz`
  on pre-BMI targets and guards the zero input itself. The bytes cannot be told
  from a hand-written `tzcnt`, so `check-isa` and `scan-asm` print a NOTE with
  the count and fail only with `--strict`. The `bmi` group counts the NOTEs over
  every rung binary (see the test numbers).
* **lzcnt:** evidence says there is **no `rep bsr` idiom**. `llc` over
  `ctlz(x, false)` / `ctlz(x, true)` for i8/i16/i32/i64, `-O0/-O2/-Os`, cpus
  core2, x86-64, ivybridge, pentium-m, i586: **0 `lzcnt`**, `bsr` + zero fixup
  (it uses `lzcnt` only where the CPU has it, e.g. amdfam10/btver1). Every
  lowered rung binary and the inventory file contain 0 lzcnt-encoded
  instructions (the test fails if one appears). On a CPU without LZCNT the bytes
  F3 0F BD execute as BSR: hand-written `lzcnt(8)` gives 28 on SDE Haswell and 3
  on SDE Merom, P4P and Ivy Bridge (and `lzcnt(0)` is 32 vs undefined).
  So a `lzcnt` on a target without LZCNT is always hand-written code and
  **always a finding, with no NOTE tier and no `--strict` needed**: `check-isa`
  already counted it (objdump prints `lzcnt`); `scan-asm` did NOT: XED decodes
  F3 0F BD as `BSR` on chips without LZCNT (which is what the CPU does), so the
  chip check passed it silently. That blind spot is fixed (the chip is probed
  with `f30fbdc0`) and has tests on core2, ivybridge and pentium-m, and a
  haswell control.
* POPCNT (F3 0F B8) and MOVBE (0F 38 F0/F1) raise `#UD` on CPUs without them:
  not silent, no policy needed.

## Test numbers

Full matrix (`run-tests.sh`, SDE): 2977 checks, 0 failures, 1 skipped (ggml
object check, needs an external directory); 2839 equivalence checks, of which
690 are new (bmi32 228, bmi64 171, tbm32 156, tbm64 135), against SDE `-hsw`
(TBM: reference). Rungs: core2 -O2/-O0 on SDE Merom, core2 native, x86-64
-O2/-O0 on SDE P4P, ivybridge -O2/-O0 on SDE Ivy Bridge, ivybridge native,
haswell lower-everything on SDE Haswell, pentium-m `-m32` -O2/-O0 on SDE P4 and
native. `scan-asm` over 70 lowered binaries and `check-isa` over 66: 0
out-of-target instructions. tzcnt NOTEs (the LLVM `rep bsf` idiom) over the
check-isa rung binaries: 1548; lzcnt-encoded instructions on rungs without
LZCNT: 0. `ctest` passed 11/11 with and without SDE at that time (now 14 tests). Mutation checks 8-12
(bextr length clamp, bzhi index >= width, pdep bit order, unrolled
constant-mask shift, pext position, each at 32 and 64 bits, plus bextri) are
all detected, and only the expected test lines differ.

## Open items at the end of stage 3

PCLMUL, AES-NI and SHA were open here and were done in stage 4 ([stage4-crypto.md](../2026-12-18-stage4-crypto/stage4-crypto.md); see also [ideas/swarog.md](../../ideas/swarog.md)). Still true: the `pdep`/`pext` loops are not constant time (documented above).
