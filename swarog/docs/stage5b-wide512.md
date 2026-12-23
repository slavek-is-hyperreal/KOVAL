# Stage 5B, package wide512: AVX-512 integer and mask-register operations

Code: [lib/lower/wide512.inc](../lib/lower/wide512.inc), rules:
[rules/wide512.automagicon](../rules/wide512.automagicon), group `wide512`
(`test/groups/wide512.sh`), mutations 110 to 119, 140 and 141.

## What is lowered

216 `llvm.x86.avx512.*` names (504 C functions on LLVM 19, 510 on LLVM 23, that were
refused below AVX-512), for targets without the feature:

| Operations | Widths | Feature |
|---|---|---|
| packssdw/wb, packusdw/wb, pavgb/w, pmaddubsw, pmaddwd, pmulhw, pmulhuw, pmulhrsw, psadbw, pshufb | 512 | BW |
| shifts by the count in an xmm register (`sll/srl/sra` w, d, q) | 512; `psraq` also 128, 256 | F, BW (words), VL |
| shifts by a vector of counts (`sllv/srlv/srav`) | d, q: 512 (`sravq` also 128, 256); words: 128, 256, 512 | F, BW, VL |
| dbpsadbw | 128, 256, 512 | BW (+VL) |
| permutexvar (16, 32, 64-bit, float, double), permutex2var (the same) | all that need AVX-512 | F, BW, VL |
| permutevar_ps/pd | 512 | F |
| vpmov, vpmovs, vpmovus, all six size pairs, register and masked store | 128, 256, 512 | F, BW (words to bytes), VL |
| compress and expand of 32 and 64-bit elements, float, double (register forms) | 128, 256, 512 | F (+VL) |
| compress and expand of bytes and words (register forms) | 128, 256, 512 | VBMI2 (+VL) |
| kadd, ktestz, ktestc | 8 to 64 bits | DQ (8, 16), BW (32, 64) |
| conflict (vpconflictd/q) | 128, 256, 512 | CD (+VL) |

Not here: byte permutes and `vpmultishiftqb` (VBMI, [stage5b-intext.md](stage5b-intext.md)). `llvm.x86.avx512.broadcastm*` stays native-only: clang does not emit it
(the C functions are generic IR). Compress stores and expand loads do not reach the pass as `llvm.x86.*`.

Rust (stdarch of rustc 1.100.1, LLVM 23): the only integer `llvm.x86.avx512.*` link
names of F, BW, VL, DQ, CD still refused on core2 are the VBMI ones above. The old
compress and expand names are upgraded by LLVM; compress stores and expand loads become
`llvm.masked.compressstore` / `expandload`, which LLVM expands itself.

## How

- **Per-lane operations** are split into the widest native pieces: AVX2, else SSE2,
  SSSE3 or SSE4.1; without them the generic 128/256-bit lowerings are reused
  (`lowerPack`, `lowerPmaddWd`, ...). `pshufb` without SSSE3 is the constant-time
  `pshufb128`.
- **Shifts by an xmm count**: SSE2 or AVX2 `psll/psrl/psra` on each piece with the count
  passed whole; `psraq` is generic.
- **Variable shifts**: `vpsllvd` and relatives on AVX2 (words are widened to dwords,
  which keeps the out-of-range results), else generic shifts with the out-of-range
  cases selected.
- **Table shuffles** (`permutexvar`, `permutex2var`, expand) use one routine that reads
  every table element for every index: `vpermd` and selects on AVX2 (32 and 64 bit),
  `pshufb` with saturating index arithmetic on SSSE3 and AVX2 (16 bit), else compares
  and AND/OR as in `pshufb128`. Constant indices become a plain shuffle.
- **Compress** moves each element down by the number of clear mask bits below it, in
  steps of 1, 2, 4, ... (up to 32 for 64 bytes); **expand** looks up element "number of
  set bits below", bytes with the routine of `vpermb`.
- **Narrowing stores** are LLVM's masked store: masked-out elements are not written.
  Without AVX-512 it may branch on the mask bits (the hardware instruction does not).

## Constant time

No address and no branch depends on an index, a mask or a data value in the variable
shuffles, compress and expand (the other operations were not checked): `test/ct_wide512.c` is checked with `swarog-ct-check` (before and
after `-O2`) and as machine code on pentium-m, x86-64, core2 and haswell. The masked
narrowing store is the exception named above.

## Verification

`wide512_lanes.c`, `wide512_shift.c`, `wide512_perm.c`, `wide512_narrow.c` against
Intel SDE Skylake-X, `wide512_vbmi2.c` against SDE Ice Lake, on pentium-m (32-bit), x86-64, core2 (-O2, -O0), ivybridge and
haswell; on a CPU with AVX-512 the group also compares the oracle programs with the
real hardware. Every index value appears in every position of the shuffles, every
mask of up to 16 bits in compress and expand (32 and 64 bits: runs, single bits, random), every `dbpsadbw` immediate. The stores
end at an inaccessible page.

## Cost

Instructions of one function with one 512-bit operation (LLVM 18, `-O2`, including
loads of constants and the return):

| Operation | x86-64 | core2 | ivybridge | haswell |
|---|---|---|---|---|
| packsswb, pavgb, pmaddwd, psadbw | 5 | 5 | 11 | 3 |
| packusdw | 87 | 87 | 11 | 3 |
| pmaddubsw / pmulhrsw / pshufb | 83 / 62 / 375 | 5 | 11 | 3 |
| sll by xmm (dword) | 5 | 5 | 9 | 3 |
| sllv dword / word | 62 / 80 | 62 / 80 | 37 / 61 | 3 / 28 |
| permutexvar w / d / q | 671 / 327 / 247 | 117 | 90 | 49 / 13 / 21 |
| permutex2var w / d | 1370 / 652 | 219 | 177 | 89 / 30 |
| cvtusepi32_epi8 | 33 | 33 | 12 | 9 |
| compress / expand (dword) | 516 / 389 | 496 / 181 | 342 / 148 | 253 / 49 |
| conflict (dword) | 181 | 170 | 146 | 100 |

`packusdw` is long below SSE4.1, which has the instruction. The variable shuffles,
compress and expand are expensive below AVX2: a scalar loop over extracted elements
would be shorter, but it addresses memory by the index.
