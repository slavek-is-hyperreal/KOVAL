# SWARog stage 2: SSE4.2 / SSE4.1 lowering, and the stage 1 gaps

Source: semantics cross-checked against [SDM] (CRC32 Vol. 2A 3-205; PCMPxSTRx Vol. 2B 4-1..4-4, Tables 4-2..4-8; DPPS Vol. 2A 3-279; ROUNDPS Vol. 2B 4-586; RDTSCP Vol. 2B 4-559) and [IIG] (`_mm_dp_ps`, `_mm_crc32_u8`, `_mm_maddubs_epi16`). References: `references.md`; verdicts: `doccheck-report.md`.

Written at the end of stage 2 (2026-12-18). Later changes that touch this stage:

- The feature rule `sse42.crc32` -> `crc32` (LLVM 18 selects the CRC32 instruction only with the separate `crc32` feature), so a hand-written `-mattr=+sse4.2` without `+crc32` now lowers instead of aborting the backend; test `table/crc32` ([fixes-2026-12.md](../2026-12-18-fixes-2026-12/fixes-2026-12.md), row 5; [doccheck-report.md](../2026-12-18-doccheck-report/doccheck-report.md), item 11).
- `mpsadbw` with a non-constant immediate and the `vcvtps2ph` immediates are per-function diagnostics, no longer fatal errors; `vcvtps2ph` honours MXCSR.RC (row 4).
- `round` is now lowered inline, without a libm call, and its compares honour MXCSR.DAZ
  ([fast-lowerings.md](../../plugins/swarog/docs/fast-lowerings.md), section 1).
- The doc cross-check counts are in [doccheck-report.md](../2026-12-18-doccheck-report/doccheck-report.md) (a dated snapshot with a status table); the lowering table had 190 entries then (stage 5B added
  several hundred, see [support-matrix.md](../../plugins/swarog/docs/support-matrix.md)).

Everything below is lowered mechanically from a fixed semantics table and is
checked bit for bit against the native instruction (Intel SDE `-nhm` as the
oracle) on core2 (SDE `-mrm` and native), x86-64 (SDE `-p4p`) and pentium-m
(`-m32`, SDE `-p4` and native), at `-O2` and `-O0`.

## What is lowered

Targets without SSE4.2 (core2, pentium-m, x86-64 baseline) get these; targets
that have the feature keep the native instruction.

| Intrinsic (`llvm.x86.`) | Lowering | Notes |
|---|---|---|
| `sse42.crc32.32.8/.32.16/.32.32/.64.64` | table-driven CRC32C, one table step per byte, low byte first | Castagnoli, reflected polynomial `0x82F63B78`. Not zlib CRC-32. 64-bit form: the 32-bit result is zero-extended to 64 bits. Private 256-entry constant table: the index depends on the data, which is fine for CRC but is not constant time. |
| `sse42.pcmpistri128`, `pcmpistrm128`, `pcmpistri{a,c,o,s,z}128` | internal helper function per imm8 | Implicit lengths (first NUL element). All modes, see below. |
| `sse42.pcmpestri128`, `pcmpestrm128`, `pcmpestri{a,c,o,s,z}128` | same helper, explicit lengths | Length = min(abs(EAX), n) in 64 bit, so `INT_MIN`, negative and > n lengths follow the SDM. |
| `sse41.pblendvb`, `blendvps`, `blendvpd` | sign bit select | |
| `sse41.dpps`, `dppd` | multiplies, then `((p0+p1)+(p2+p3))` | Intel order; masked products are +0.0; masked results are +0.0. NaN payloads of the sums are not part of the exactness claim (the test canonicalizes NaNs). |
| `sse41.insertps` | extract, insert, zero mask | |
| `sse41.mpsadbw` | shared with `avx2.mpsadbw` | all 8 control values |
| `sse41.packusdw` | shared with `avx2.packusdw` | |
| `sse41.phminposuw` | `umin` reduction + index of the first minimum | |
| `sse41.ptestz/ptestc/ptestnzc` | 128-bit and/andn compare | |
| `sse41.round.ps/pd/ss/sd` | `roundeven`/`floor`/`ceil`/`trunc` per imm[1:0] | imm bit 2 (current direction, `_MM_FROUND_CUR_DIRECTION`): follows MXCSR.RC. With SSE2 this is the add/sub magic-number sequence (not libm, because i386 libm `rint` follows the x87 control word, not MXCSR); it may raise "inexact" even when imm bit 3 asks to suppress it. Modes 0-3 call libm (or SSE4.1 when the target has it). Exception flags in general are not reproduced. |
| `rdtscp` (opt-in `rdtscp-lfence`) | `lfence; rdtsc`, processor id = 0 | Warning per use. Without the opt-in: [SWARog Runtime](../../plugins/swarog/docs/runtime.md) since 2026-12-22 (before: hard error). No SSE2 (no `lfence`): hard error. |

`pcmpgtq` and the rest of `smmintrin.h` (blend_epi16/ps/pd, cvtepi*/cvtepu*,
extract/insert, min/max, mul_epi32, mullo_epi32, cmpeq_epi64, ceil/floor,
stream_load, test_all_*) are generic IR in LLVM 18 and compile for core2 as is;
they are in the equivalence test.

Inventory method: a file calling every `smmintrin.h`/`nmmintrin.h` intrinsic
was compiled with `-msse4.2 -O0/-O2 -emit-llvm`; what remains as
`llvm.x86.sse41.*` / `llvm.x86.sse42.*` is the table above (16 + 4 + 14 names).

## pcmpstr coverage

All 128 values of imm8 (bit 7 is reserved and gives a hard error that names the
mode):

- element format imm[1:0]: unsigned byte, unsigned word, signed byte, signed
  word (signedness matters for ranges only);
- aggregation imm[3:2]: equal any, ranges, equal each, equal ordered;
- polarity imm[5:4]: positive, negative, masked positive, masked negative;
- output select imm[6]: least/most significant index, bit mask / byte-word mask.

Each of the 14 intrinsics (index, mask, a/c/o/s/z, implicit and explicit) is
tested for every imm8 with random strings, small alphabets, embedded NULs,
substrings, empty and full strings, and explicit lengths 0, 1..20, > 16,
negative, `INT_MIN`, `INT_MAX`. No `_mm_cmpistr*` use exists in llama.cpp or
other local trees (only SIMDe), so no subset was chosen.

## CRC32C is not zlib CRC-32

| | CRC32C (this) | zlib / gzip CRC-32 |
|---|---|---|
| polynomial (reflected) | `0x82F63B78` (Castagnoli) | `0xEDB88320` |
| check value of "123456789" | `0xE3069283` | `0xCBF43926` |

The `crc32` instruction has no pre/post inversion; callers that want the
standard value start with `~0` and invert the result. The lowering does the raw
step only, so it is identical for every such usage. The tests check the
published CRC-32C values (RFC 3720 appendix B.4) in the oracle and in every
rung.

## Target feature handling

The rewrite of `target-cpu`/`target-features` per function is now

    (function's ISA features that the target has)
    + (function's mode features: retpoline*, harden-sls*, lvi-*, soft-float, prefer-*)
    + (function's negations, last)

and `target-cpu` becomes the target CPU. An ISA feature the target lacks is
never added or kept; a negation is never dropped (`-sse`, `-x87`, ...). The
lowering decisions of a function use the target CPU with that function's
negations applied, so a function built with `-mno-sse` never gets a lowering
that needs SSE. A feature the target has but the function does not list is not
added to the attribute; the target CPU supplies it as before. One exception (added later): where a
rule accepts either of two features and the function has only the one the target lacks, the other
one is added.

## tzcnt on targets without BMI1 (finding and decision)

LLVM 18 emits `rep bsf` (bytes F3 0F BC, which objdump and XED print as
`tzcnt`) for every `cttz` on a target without BMI1, on purpose: pre-BMI CPUs
execute it as `bsf`, BMI CPUs as `tzcnt`. For `cttz` with
`is_zero_poison=false` LLVM first tests the input for zero (or ORs a sentinel
bit for narrow types) and takes the width from a constant; the `rep bsf` only
runs on non-zero input. So **LLVM never relies on `tzcnt(0) == width` on a
pre-BMI target** (checked for i8/i16/i32/i64 on core2, x86-64 and i686, and
by a run under SDE Merom). A control proves SDE Merom does execute F3 0F BC as
`bsf`: a hand-written `tzcnt` of 0 returns 32 on SDE Haswell and garbage on
SDE Merom.

The encoding is identical to a hand-written `tzcnt`, which would be wrong on
that CPU. Decision:

- Compiled code is safe by construction (above); a test runs `cttz(0)` on SDE
  Merom.
- `scan-asm bin` and `check-isa.sh` detect F3 0F BC when the chip lacks BMI1
  (probed with ANDN): by default they print a NOTE with the count (never
  silent) and do not fail, because every LLVM `cttz` would otherwise fail;
  `--strict` (check-isa: third argument) counts them as findings. Use `--strict`
  for any binary that `scan-asm src` shows to contain hand-written assembly.
- Hand-written inline asm is found by `scan-asm src` in any case.

## rdtscp

LLVM has no RDTSCP feature bit. The pass derives "has RDTSCP" from the target:
SSE4.2 or SSE4a (Nehalem and later, AMD Family 10h and later) or an explicit
`+rdtscp` in `SWAROG_TARGET_FEATURES`. K8 is treated as lacking it (an error is
the safe direction). On other targets `llvm.x86.rdtscp` is an error unless
`-swarog-allow=rdtscp-lfence` (or `$SWAROG_ALLOW`) is given. `scan-asm bin`
flags `rdtscp` on chips that predate it (XED rejects 0F 01 F9 on MEROM and
PENTIUM4 by itself; an explicit chip list adds a second, XED-independent
check), and `check-isa.sh` lists `rdtscp` for core2/x86-64/pentium-m.

## Dead table keys

19 keys matched no LLVM 18 intrinsic and were removed (`fma.vfmadd.*` and the
other packed FMA names, `vcvtph2ps.*`, `avx2.vperm2i128`; clang emits
`llvm.fma`, `fpext` and `shufflevector` for these). The `table` test group
fails if any key is not an intrinsic (`-swarog-list-classes` against the
`Intrinsic::` enum, and `-swarog-list-table` against
`llvm-tblgen -gen-intrinsic-enums -intrinsic-prefix=x86` of `IntrinsicsX86.td`).

## Open items at the end of stage 2 (status: the BMI items were done in stage 3, see [stage3-bmi.md](../2026-12-18-stage3-bmi/stage3-bmi.md))

- `tzcnt`/`lzcnt` and `andn`/`bextr`/`blsi`/`blsr`/`blsmsk`/`bzhi`/`rorx`/
  `sarx`/`shlx`/`shrx`/`mulx` are mostly generic IR. `_tzcnt_u32` already
  becomes `llvm.cttz(x, false)`, which LLVM guards on pre-BMI targets (see the
  tzcnt section), so only the `bmi.*` intrinsics need table entries.
- `pdep`/`pext` have no cheap software form; a table-free loop is exact but slow.
- `pcmpstr` is a helper function per imm8; for hot loops with a constant string
  length a specialised unrolled form would be faster.
