# Stage 5B: integer extensions (`intext`)

Code: `lib/lower/intext.inc`; rules: `rules/intext.automagicon`; tests: `test/groups/intext.sh`,
`test/groups/intext-mutation.sh`, `test/intext_*.c`.

## Operations

| Feature | Instructions | Widths |
|---|---|---|
| AVX512-VNNI, AVX-VNNI | `vpdpbusd`, `vpdpbusds`, `vpdpwssd`, `vpdpwssds` | 128, 256, 512 |
| AVX-VNNI-INT8, AVX10.2 | `vpdpb{ss,su,uu}d`, `...ds` | 128, 256; 512 from LLVM 20 |
| AVX-VNNI-INT16, AVX10.2 | `vpdpw{su,us,uu}d`, `...ds` (LLVM 17 and later) | 128, 256; 512 from LLVM 20 |
| AVX512-IFMA, AVX-IFMA | `vpmadd52luq`, `vpmadd52huq` | 128, 256, 512 |
| GFNI | `gf2p8mulb`, `gf2p8affineqb`, `gf2p8affineinvqb`, all immediates | 128, 256, 512 |
| AVX512-VBMI | `vpermb`, `vpermi2b` / `vpermt2b`, `vpmultishiftqb` | 128, 256, 512 |
| AVX512-BITALG | `vpshufbitqmb` | 128, 256, 512 |
| AVX512-VP2INTERSECT | `vp2intersectd`, `vp2intersectq` | 128, 256, 512 |
| SHA512, SM3 | the three instructions of each (LLVM 17 and later) | 256, 128 |
| SM4 | `vsm4key4`, `vsm4rnds4` (LLVM 17 and later) | 128, 256; 512 from LLVM 20 |

Masked forms are the unmasked intrinsic and a `select`, which LLVM lowers itself. The remaining
parts of VBMI2 (`vpshld`, `vpshrd`) and of BITALG (`vpopcntb`, `vpopcntw`) are generic IR in LLVM
and need no rule; compress and expand belong to another package.

## How

- **Dot products.** `vpdpbusd` must not saturate its 16-bit sums, so one `pmaddubsw` is wrong: the
  unsigned operand is split into its low seven bits and bit 7, and both partial sums are exact
  (`pmaddubsw` twice, `pmaddwd` with ones). The other byte forms split into even and odd words (two
  `pmaddwd`). The saturating forms saturate only the last addition. `vpdpwssds` needs one special
  case: `pmaddwd` of four `0x8000` words is `0x80000000` although the sum is +2^31. A sum of two
  signed x unsigned word products does not fit 32 bits; products of opposite signs are added
  first, else two saturating additions are exact.
- **IFMA.** The factors are split into 32-bit halves: up to four `pmuludq` (three for the low half), adds and shifts.
- **GFNI.** Multiplication is Horner over the bits of one factor. The affine transform transposes
  the matrix (a constant matrix folds away) and adds the columns selected by the bits of the input.
  With SSSE3 it is also emitted as two `pshufb` lookups per quadword, whose tables are computed
  from the matrix; `llvm.is.constant` of the matrix selects that form after inlining, when the
  tables fold to constants.
- **Inverse in GF(2^8)** (`gf2p8affineinvqb` and the SM4 S-box). With SSSE3: the field as a
  quadratic extension of GF(2^4) and seven `pshufb` on 16-byte tables, after the method of
  M. Hamburg, "Accelerating AES with Vector Permute Instructions" (CHES 2009). The pass computes
  the basis and the tables itself; none is copied. Without SSSE3: the Boyar-Peralta circuit of the
  AES lowering with the affine maps applied to its bit planes. `aesenclast` is not used: on
  Ivy Bridge it gave at most 7% more throughput and 9 to 15% more latency than `pshufb` (not measured
  on newer processors).
- **SM4.** Affine map, inverse in the AES field, affine map: SM4's field is isomorphic to the AES
  field, and the matrices follow from the published S-box and one such isomorphism. The one, two
  or four blocks of a 128, 256 or 512-bit operand run side by side, so one S-box evaluation serves
  them all; the byte rotates of the linear layer are shuffles.
- **Byte permutes.** 16-byte pieces of the table through `pshufb`; `index ^ piece` plus `0x70` with
  unsigned saturation has bit 7 set unless the byte is in that piece. Without SSSE3 the existing
  SSE2 `pshufb` of the pass is used.

No lowering has a data-dependent address or branch: the `pshufb` tables are constants loaded from
fixed addresses and indexed inside a register. GFNI, IFMA, SHA-512, SM3 and SM4 are checked by the
constant-time checker and in machine code (group `ct`, `test/intext_ct.c`).

## Cost

Instructions of a function that holds one intrinsic (LLVM 18, `-O2`, without `ret`; constant loads
and register moves included, so a loop with hoisted constants needs fewer).

| Operation | x86-64 | core2 | ivybridge | haswell |
|---|---|---|---|---|
| `vpdpbusd` 128 | 11 | 10 | 9 | 9 |
| `vpdpbusd` 256 | 22 | 20 | 23 | 9 |
| `vpdpbusd` 512 | 48 | 42 | 43 | 19 |
| `vpdpbusds` 128 | 21 | 20 | 14 | 15 |
| `vpdpwssd` 128 / 256 | 2 / 4 | 2 / 4 | 2 / 8 | 2 / 2 |
| `vpdpwssds` 128 | 25 | 25 | 13 | 13 |
| `vpmadd52luq` / `huq` 128 | 12 / 19 | 12 / 19 | 10 / 16 | 10 / 16 |
| `gf2p8mulb` 128 | 86 | 86 | 66 | 66 |
| `vpermb` 128 / 512 | 85 / 1452 | 4 / 91 | 3 / 71 | 3 / 39 |
| `vpermi2b` 128 | 192 | 9 | 8 | 8 |
| `vpmultishiftqb` 128 | 171 | 32 | 27 | 27 |

The 256 and 512-bit forms of the other operations work in pieces of the widest integer vector of
the target (128 bits, or 256 with AVX2). LLVM 23 did not form `vpdpbusd` from a plain C
dot-product loop after the pass.

### SM4 and the GF(2^8) operations

Measured with the TSC on an Intel Core i5-3450 (Ivy Bridge), LLVM 18, `-O2`; TSC cycles, not core
cycles. "Before" is the first version (Boyar-Peralta circuit or `aesenclast`, one block at a time).

| `vsm4rnds4`, cycles per block, one chain | x86-64 | core2 | ivybridge | ivybridge `-maes` |
|---|---|---|---|---|
| 128-bit, before | 3892 | 4005 | 3752 | 2275 |
| 128-bit, now | 2883 | 758 | 738 | 738 |
| 256-bit, before | 3840 | 3952 | 3753 | 2204 |
| 256-bit, now | 1470 | 386 | 403 | 402 |

Instructions of a function that holds one `vsm4rnds4` (4 rounds):

| before / now | x86-64 | core2 | ivybridge | ivybridge `-maes` |
|---|---|---|---|---|
| 128-bit (one lane) | 1697 / 1323 | 1697 / 235 | 1307 / 187 | 590 / 187 |
| 256-bit (two lanes) | 3443 / 1318 | 3443 / 246 | 2635 / 196 | 1219 / 196 |

| cycles per 128-bit operation, `-mgfni` lowered | core2 | ivybridge | ivybridge `-maes` |
|---|---|---|---|
| `gf2p8affineinvqb`, latency, before / now | 101 / 30 | 93 / 31 | 43 / 31 |
| `gf2p8affineqb`, constant matrix, before / now | 16.1 / 4.6 | 16.3 / 4.1 | 16.0 / 3.9 |
| `gf2p8affineqb`, variable matrix | 17.5 | 16.8 | 16.8 |

`gf2p8mulb` takes 86 (x86-64, core2) and 66 (ivybridge, haswell) instructions.

## Timing test

`test/timing/run.sh` is a statistical timing test after O. Reparaz, J. Balasch and
I. Verbauwhede, "Dude, is my code constant time?" (DATE 2017): fixed against random data and,
separately, fixed against random key, in random order, Welch's t-test with outliers cut off,
|t| > 10 in most of the repetitions. A control that looks bytes up in flushed tables must be
detected, else the run says nothing. It needs a quiet machine and is not part of the test suite.
**"No difference found" is not a proof of constant time.**

Result for SM4 on an Intel Core i5-3450 (LLVM 18; 1 000 000 samples per repetition, 5 repetitions,
run as a `measure` job of the
work queue, which runs alone and checks for idle processors before it starts):

| Build | control, data / key | SM4 fixed data, largest abs(t) | SM4 fixed key, largest abs(t) |
|---|---|---|---|
| x86-64 (SSE2, bit planes) | detected / detected | 1.7 | 2.6 |
| core2 (SSSE3, `pshufb`) | detected / detected | 1.8 | 2.8 |
| ivybridge (`pshufb`, AVX encoding) | detected / detected | 2.5 | 3.5 |

No difference was found. The five values of the ivybridge row with a fixed key (3.0, 3.5, 2.6,
3.1, 2.5) are slightly raised against the other rows, far below the threshold; the cause is not
known (the harness itself is compiled for the same target). The result holds for this processor, these inputs and this number of samples
only. GFNI, IFMA, SHA-512 and SM3 have no timing target yet; `ct_timing.h` takes more targets.

## Limits

- VP2INTERSECT, VNNI-INT8, VNNI-INT16, SHA-512, SM3, SM4 and the AVX10.2 forms are compared with
  SDE only: no real processor was available.

## Tests

Every rule's intrinsics are called by one equivalence program, compared with the instructions on
Intel SDE (`-icl`, `-tgl`, `-lnl`, `-dmr`) on the rungs core2, x86-64, Ivy Bridge, Haswell and
Pentium M (32-bit), and, where the machine that runs the tests has an instruction, with the real
processor. Inputs are random lanes mixed with edge patterns; `gf2p8mulb` runs all 65536 byte
pairs, the affine instructions all 256 immediates, SM3 rounds all 256 immediates, the SM4 S-box
all 256 inputs and the example of GB/T 32907.
