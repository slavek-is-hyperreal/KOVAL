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
- **IFMA.** The factors are split into 32-bit halves: four `pmuludq`, adds and shifts.
- **GFNI.** Multiplication is Horner over the bits of one factor. The affine transform transposes
  the matrix (a constant matrix folds away) and adds the columns selected by the bits of the input.
  The inverse is the inverse AES affine map of the AES S-box, which is `aesenclast` (after undoing
  ShiftRows) where the function has AES-NI, else the Boyar-Peralta circuit of the AES lowering.
- **SM4 S-box.** Affine map, inverse in the AES field, affine map: SM4's field is isomorphic to the
  AES field. The matrices follow from the published S-box and one such isomorphism.
- **Byte permutes.** 16-byte pieces of the table through `pshufb`; `index ^ piece` plus `0x70` with
  unsigned saturation has bit 7 set unless the byte is in that piece. Without SSSE3 the existing
  SSE2 `pshufb` of the pass is used.

No lowering reads a table from memory or branches on data. GFNI, IFMA, SHA-512, SM3 and SM4 are
checked by the constant-time checker and in machine code (group `ct`, `test/intext_ct.c`).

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
| `gf2p8affineqb` 128, variable / constant matrix | 117 / 56 | 103 / 56 | 78 / 38 | 78 / 38 |
| `gf2p8affineinvqb` 128, constant matrix | 352 | 352 | 86 | 86 |
| `vpermb` 128 / 512 | 85 / 1452 | 4 / 91 | 3 / 71 | 3 / 39 |
| `vpermi2b` 128 | 192 | 9 | 8 | 8 |
| `vpmultishiftqb` 128 | 171 | 32 | 27 | 27 |

The 256 and 512-bit forms of the other operations work in pieces of the widest integer vector of
the target (128 bits, or 256 with AVX2). `vsm4rnds4` / `vsm4key4` are expensive: about 1250 to
1700 instructions per 128-bit lane, about 530 to 590 where the function has AES-NI (Ivy Bridge,
Haswell). LLVM 23 did not form `vpdpbusd` from a plain C dot-product loop after the pass.

## Limits

- The matrix files are not regenerated on this branch (`swarog-matrix`, the matrix test of
  `swarog-rules` and the control of mutation 33 fail until then).
- VP2INTERSECT, VNNI-INT8, VNNI-INT16, SHA-512, SM3, SM4 and the AVX10.2 forms are compared with
  SDE only: no real processor was available.

## Tests

Every rule's intrinsics are called by one equivalence program, compared with the instructions on
Intel SDE (`-icl`, `-tgl`, `-lnl`, `-dmr`) on the rungs core2, x86-64, Ivy Bridge, Haswell and
Pentium M (32-bit), and, where the machine that runs the tests has an instruction, with the real
processor. Inputs are random lanes mixed with edge patterns; `gf2p8mulb` runs all 65536 byte
pairs, the affine instructions all 256 immediates, SM3 rounds all 256 immediates, the SM4 S-box
all 256 inputs.
