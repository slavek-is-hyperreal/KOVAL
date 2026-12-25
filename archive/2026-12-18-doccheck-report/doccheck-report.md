# SWARog doc cross-check report (2026-12-18)

**Status: dated snapshot, partly superseded.** The body below is the report of 2026-12-18, written
against the plugin before the 2026-12 fixes ([fixes-2026-12.md](../2026-12-18-fixes-2026-12/fixes-2026-12.md)). Current numbers
(same Intrinsics Guide file, sha256 in [references.md](../../plugins/swarog/docs/references.md), plugin of `dev` after the fixes,
`doccheck.py --check`):

| Category | Snapshot below | After the fixes |
|---|---|---|
| Guide intrinsics / reaching an `llvm.x86.*` name | 7126 / 2737 | 7126 / 2737 (unchanged: same guide file) |
| Table entries (`-swarog-list-table`) | 150 | 190 (OK 166, OK-JUSTIFIED 12, NO-DOC 12) |
| FEATURE-MISMATCH in the table | 0 | 0 |
| NO-DOC in the table | 2 (`tbm.bextri.*`) | 12 (`tbm.bextri.*`, `sse.cmp.ps`, `sse2.cmp.pd`, `avx.cmp.ps/pd.256`, 6 `avx512.vfmadd*`/`vfmaddsub*` names: no guide intrinsic maps to them) |
| Reachable names whose rule feature differs from Intel CPUID | 314 (290 weaker, 21 different, 2 stronger, 1 unmapped) | 40, all in the `JUSTIFIED` list of `doccheck.py`, 0 unjustified |
| UNLISTED-IN-SWAROG | 2452 | 2394 (sum of the groups printed by the tool) |

Items 1 to 7, 9 and 11 of the FEATURE-MISMATCH list and D1 of the DIFFERS table are fixed (marked
"Status" where they appear). D2 (MXCSR.DAZ) and D3 (`rdtscp`) are unchanged. The verdict rows and the
work list are still the 2026-12-18 reading. To reproduce the current numbers run
`python3 -I swarog/tools/doccheck/doccheck.py --check` (needs `SWAROG_DOC_CACHE` and `SWAROG_PLUGIN`).

---

Tool: `python3 -I swarog/tools/doccheck/doccheck.py` (needs `SWAROG_DOC_CACHE`,
`SWAROG_PLUGIN`; see its `--help`). Sources and hashes: `references.md`.
Method: Intel Intrinsics Guide [IIG] name -> clang 18 header -> `__builtin_ia32_*`
-> `llvm.x86.*` (IntrinsicsX86.td), joined with the plugin's `-swarog-list-table`
and the `Rules[]` feature classification parsed from `lib/SWARogLower.cpp` (since
2026-12-19: `rules/*.automagicon`).
Nothing from the documents is stored; semantic verdicts below were made by
reading the [SDM], [APM] and [IIG] text and the pass source.

## Counts

| Category | Count |
|---|---|
| Guide intrinsics | 7126 (4389 have no `llvm.x86.*` name: generic IR or non-LLVM) |
| Guide intrinsics that reach an `llvm.x86.*` name | 2737 |
| Table entries (`-swarog-list-table`) | 150 |
| table entry, feature OK (rule feature = Intel CPUID) | 148 |
| FEATURE-MISMATCH in the table | 0 |
| NO-DOC in the table | 2 (`tbm.bextri.u32/.u64`; AMD-only, checked in [APM]) |
| UNLISTED-IN-SWAROG (Intel documents it, no table entry) | 2452 intrinsics (see below) |
| Non-table `llvm.x86.*` names whose `Rules[]` feature differs from Intel CPUID | 314 (290 rule weaker, 21 different, 2 stronger, 1 unmapped; below) |

`rdtscp` is found by the tool (clang's `__rdtscp` -> `llvm.x86.rdtscp`); its
rule feature is a synthetic `rdtscp` and Intel's CPUID is RDTSCP: OK.

## FEATURE-MISMATCH (rule feature vs Intel CPUID), outside the table

Status 2026-12: items 1 to 7, 9 and 11 are fixed (`avx512Feature()` per name, per-width VAES/VPCLMULQDQ/GFNI rules, MMX extension features, `sse42.crc32` -> `crc32`, AMX sub-features); item 8 is a mapping artifact and stays in the justified list; item 10 is cosmetic and stays. The text below is the original finding.

These matter when the pass is extended to lower the family, or when `Rules[]`
decides "target has the feature, keep native".

1. `avx512` prefix -> `avx512f` (stage 1 admitted it is approximate). Of 399
   reachable names, 149 match; 246 need more than AVX512F: AVX512VL (x120
   alone), AVX512BW (28, plus 19 with VL), AVX512DQ (18, plus 26 with VL),
   AVX512CD (6), AVX512_VBMI (3, plus 6 with VL), AVX512_VNNI (4 plus 8 with
   VL/AVX_VNNI), AVX512IFMA52 (2); 4 `avx512.vpmadd52*` names are `DIFFERENT`:
   Intel lists `AVX_IFMA` or `AVX512IFMA52+AVX512VL`. Effect: on a target with
   AVX512F but without BW/VL/DQ the table says "native, keep" and the backend
   then fails or the code traps. Fix: classify by suffix (`.128/.256` need VL,
   `mask.*cvt*qq` DQ, `dbpsadbw`/`pmov.wb` BW, `conflict` CD).
2. `aesni.*.256/.512` (8 names): rule `aes`, Intel VAES(+AVX512VL / +AVX512F).
3. `pclmulqdq.256/.512`: rule `pclmul`, Intel VPCLMULQDQ(+AVX512VL).
4. `vgf2p8*` 128/256/512 (9): rule `gfni`; Intel GFNI+AVX512VL or GFNI+AVX512F for
   the masked forms (LLVM uses the same builtin for masked and unmasked; the
   unmasked form needs only GFNI, plus AVX for 256).
5. `avx512bf16.*` 128/256 (4): need AVX512VL as well.
6. `mmx.*` (17): `mmx.pavg.*`, `pmaxs/pmaxu/pmins/pminu`, `pmovmskb`, `pmulhu.w`,
   `psad.bw`, `pextr/pinsr.w`, `maskmovq`, `movnt.dq` need SSE (the MMX
   extensions); `mmx.padd.q`/`psub.q`/`pmulu.dq` need SSE2; `mmx.palignr.b` needs
   SSSE3. Rule `mmx.` -> `mmx` is too weak.
7. `sse.cvtpd2pi`, `sse.cvtpi2pd`, `sse.cvttpd2pi`: need SSE2 (rule `sse`).
8. `sse.cmp.ss` / `sse2.cmp.sd`: the tool reports Intel `AVX` because the guide
   maps `_mm_cmp_ss` here; the same LLVM intrinsic also backs the SSE
   `_mm_cmpeq_ss`, so this is a mapping artifact, not a bug.
9. `tdp*`, `tcmm*` (AMX): rule `amx-tile`; Intel also needs AMX-INT8/BF16/FP16/COMPLEX
   (Hard class, so the effect is only the wording of the error).
10. `invpcid`: Intel flag INVPCID is not in the tool's flag map (cosmetic);
    `ptwrite*`: the guide gives no CPUID (cosmetic).
11. **CRC32 (important, found while checking):** Intel [IIG] gives the CRC32
    intrinsics CPUID `SSE4.2`, and the table rule is `sse42.` -> `sse4.2`.
    In LLVM 18 the backend selects `llvm.x86.sse42.crc32.*` only with the
    separate subtarget feature `crc32` (clang's `_mm_crc32_u8` is
    `target("crc32")`): `llc -mattr=+sse4.2` fails with "Cannot select", and
    `-mattr=+crc32` works. If a target has `sse4.2` without `crc32` (a hand
    written `-mattr`), the pass keeps the native call and the backend aborts;
    `-mcpu=nehalem` and later include both, so the CPU-based path is fine.
    Rule needed: `sse42.crc32` -> `crc32`.

## DIFFERS / risk items in the semantics (by reading the docs)

| # | Intrinsic | Doc | Verdict | Detail |
|---|---|---|---|---|
| D1 | `vcvtps2ph` with imm bit 2 set | [SDM] Vol. 2C 5-68..5-69 (Table 1-1: Imm[2]=1 uses MXCSR.RC) | DIFFERS (risk); **fixed 2026-12**: MXCSR.RC is read with `stmxcsr`, every immediate is lowered, imm[1:0] != 0 is no longer an error | The lowering accepts imm bit 2 and emits `fptrunc` (round to nearest even) regardless of MXCSR.RC. Correct only while MXCSR.RC is nearest. imm[1:0] != 0 with bit 2 clear is a hard error (good). Imm[7:3] ignored: matches. |
| D2 | `round{ps,pd,ss,sd}` | [SDM] Vol. 2B 4-586: "If DAZ is set ... denormals converted to zero before rounding" | DIFFERS (corner) | DAZ is not modelled. Only visible for ceil/floor of denormals with MXCSR.DAZ=1 (hardware gives 0, lowering gives +-1 or 0). SNaN->QNaN: handled by the lowering, not separately tested here. |
| D3 | `rdtscp` (opt-in) | [SDM] Vol. 2B 4-559: ECX := IA32_TSC_AUX | DIFFERS (documented) | processor id is 0, `lfence; rdtsc` not atomic. Already behind `rdtscp-lfence` with a warning. |
| D4 | CRC32 feature name | see item 11 above | DIFFERS (feature table) | semantics are CONSISTENT. |

## Verdicts (reading the docs against the pass source)

| Family | Doc | Verdict |
|---|---|---|
| `pmaddubsw` (`lowerPmaddUbSw`): a unsigned x b signed, sum of adjacent pairs, saturate to signed 16 | [IIG] `_mm_maddubs_epi16` (Saturate16 of the pair sum) | CONSISTENT |
| `packss*`/`packus*` (`lowerPack`): signed-source saturation, unsigned destination clamps at 0 and max, per 128-bit lane, `a` then `b` | [IIG] `_mm_packs_epi16`, `_mm_packus_epi16`, `_mm_packus_epi32` | CONSISTENT |
| Scalar-count shifts `psll/psrl/psra` (count from low 64 bits of xmm, > width-1 gives 0 or sign fill) and immediate forms | [IIG] `_mm_sll_epi32`, `_mm_slli_epi32`, `_mm_sra_epi16`, `_mm_srai_epi32` | CONSISTENT |
| Variable shifts `psllv/psrlv/psrav` (count unsigned, >= width gives 0 / sign fill) | [IIG] `_mm_sllv_epi32`, `_mm_srav_epi32` | CONSISTENT |
| `pavg`, `phadd/phsub(.sw)`, `psign`, `pmulhrsw` | [IIG] `_mm_avg_epu8`, `_mm_hadds_epi16`, `_mm_sign_epi8`, `_mm_mulhrs_epi16` | CONSISTENT for pavg, hadd/hsub, psign (read side by side); `pmulhrsw`/`pmulh`/`psad` not read line by line (covered by SDE oracle only) |
| `bextr` (START = ctl[7:0], LEN = ctl[15:8], zero-extended to 512 bits, ctl[31:16] ignored) | [SDM] Vol. 2A 3-77; [APM] "BEXTR (register form)" | CONSISTENT. The SDM text for START >= operand size ("will not extract any bits"), LEN = 0, and LEN beyond the top (zeros) agree with the lowering. The 512-bit model makes start+len up to 510 well defined. |
| `bzhi` (index = ctl[7:0], index >= width leaves source) | [SDM] "BZHI"; [IIG] `_bzhi_u32` (n := index[7:0]; IF n < 32 clear) | CONSISTENT |
| TBM `bextri` | [APM] "BEXTR (immediate form)": lsb_index bits 7:0, length bits 15:8, zeros beyond the MSB, length 0 gives 0 | CONSISTENT. DOC-SILENT on immediate bits 31:16 (the APM text describes only 7:0 and 15:8); the lowering ignores them as for BMI1. Flags differ between BEXTR forms, not observable through intrinsics. |
| `pdep`/`pext` | not re-read ([SDM] "PDEP"/"PEXT") | not checked in this pass |
| `crc32` (polynomial 0x1EDC6F41 reflected = 0x82F63B78, reflected data and CRC, no inversion, 64-bit form zero-extends) | [SDM] Vol. 2A 3-205..3-206; [IIG] `_mm_crc32_u8` | CONSISTENT |
| `pcmpistr*` / `pcmpestr*`: aggregation (Tables 4-2/4-3), validity override (Table 4-7: equal-each invalid/invalid true, equal-ordered A invalid true, ranges needs both of the pair valid), polarity incl. masked negative (Table 4-4), output select (Table 4-5/4-6), ECX = 16 (8) when empty | [SDM] Vol. 2B 4-1..4-4 | CONSISTENT (every row compared with the helper `pcmpstrHelper`) |
| `pcmpestr*` length = abs(EAX/EDX) saturated to 16 (8); ZF/SF from `abs(len) < n` | [SDM] Vol. 2B 4-254 | CONSISTENT (the lowering widens to 64 bits first, so INT_MIN works) |
| pcmpistr flags A/O | [SDM] "PCMPISTRI": CF = IntRes2 != 0, ZF/SF by null, OF = IntRes2[0], AF/PF reset | CONSISTENT for C/O/S/Z. The `a` intrinsic (CF = 0 and ZF = 0) is defined by [IIG] `_mm_cmpistra`; the SDM only says AF is reset: DOC-SILENT, SDE is the reference. |
| `dpps`/`dppd`: masked products are +0.0, sum order `(p0+p1)+(p2+p3)`, broadcast mask imm[3:0], other lanes +0.0 | [SDM] Vol. 2A 3-279..3-280 "DPPS" (Temp2 = T0+T1, Temp3 = T2+T3, Temp4 = Temp2+Temp3); [IIG] `_mm_dp_ps` | CONSISTENT. NaN position/payload across the sum is "implementation dependent" in the SDM: DOC-SILENT (the tests canonicalize NaNs, as stated). |
| `round` modes 0-3 and MXCSR (imm bit 2) | [SDM] Vol. 2B 4-586 | CONSISTENT for the modes; see D2 for DAZ; imm bit 3 (suppress precision exception) is not reproduced (flags are out of scope, as documented). |
| `vcvtps2ph` rounding | see D1 | was DIFFERS when MXCSR.RC is not nearest; fixed 2026-12 (MXCSR.DAZ still not modelled then; it is now) |
| `rdtscp` | see D3 | DIFFERS (documented) |
| AES / PCLMUL / SHA | written before stage 4 reached `dev` | semantics not re-read against the docs in this report (stage 4 checks them by FIPS-197, NIST and GCM known answers and by the SDE oracle, see [stage4-crypto.md](../2026-12-18-stage4-crypto/stage4-crypto.md)); the `aesni.*` classification issues listed above are fixed |

## UNLISTED-IN-SWAROG, by Intel CPUID (intrinsics with an `llvm.x86.*` name and no table entry)

Snapshot of 2026-12-18 (2452). With the 190-entry table of today the total is 2394; the largest groups are the same.

Total 2452. Largest groups: AVX512F 516, AVX512F+VL 358, AVX512_FP16 338,
AVX512_FP16+VL 240, MMX 106, AVX512DQ 98, AVX512BW+VL 86, AVX512BW 83,
AVX512DQ+VL 78, SSE 67, SSE2 60, AVX 49, AVX512_VBMI+VL 20, GFNI+AVX512VL 18,
AVX_NE_CONVERT 16, AVX_VNNI 16, AVX512_VNNI+VL 16, SSSE3 16, AVX512_BF16+VL 15,
CET_SS 14 (Hard), AVX512CD+VL 12, AVX_VNNI_INT8 12, AVX_VNNI_INT16 12,
AVX512_VNNI 12, AMX-TILE 11 (Hard), AVX512_VBMI 10, AMX-INT8 8 (Hard),
RAO_INT 8 (Hard), FMA 8, AVX_IFMA 8, AES 6 (opt-in), SHA 7, SSE3 7,
FSGSBASE 8 (Hard); the remainder are groups of 1-6. Full list:
`doccheck.py --json`. Of the non-Hard, non-opt-in groups the ones relevant to
the roadmap are SSE/SSE2/MMX/SSE3/SSSE3/AVX (about 280), FMA, SHA, AES and
PCLMUL (stage 4), and the AVX512 families (about 1700).

## Work list for later stages (packages: simple ~25, medium 10-15, hard 2-5)

Simple (one intrinsic family each, exact doc pseudocode, table-driven, test
against SDE):
`pcmpgt/pcmpeq` leftovers (none), `sse.*` scalar/packed families listed
UNLISTED (cmp.ss, rcp/rsqrt, cvt*, comi/ucomi flags, movmsk, sfence/lfence
as needed), `sse2.*` (cvt*, pmulu.dq, psad, movmsk.pd, clflush), `sse3.*`
(addsub, hadd/hsub ps/pd, ldu.dq, monitor/mwait Hard), `ssse3` 16 remaining
(pabs, palignr), `avx.*` 49 (vpermilvar, vtestz/c, rcp/rsqrt.ps.256, hadd/hsub,
addsub, blendv, cmp, dp, round, maskload/store); `fma.*`; `mmx.*` 106 (all
simple lane-wise after the SSE feature fix above); `avxvnni` (vpdpbusd, vpdpwssd and `s`
variants, saturation edge: the `s` forms saturate the final sum, not the
product); `avx_ne_convert`; `sha1/sha256` (bit-exact to FIPS rounds);
`vpclmulqdq/pclmulqdq` (carry-less multiply, imm select).
Medium (10-15 items, several edge cases each): AVX512 integer BW/DQ/VL
families by mask pattern (masking, zeroing, k-registers as i1 vectors, `pmov*`
saturating down-converts, `dbpsadbw` shuffles, `conflict` CD, `popcnt`/`bitalg`,
`vbmi` permutes, `vbmi2` compress/expand/shifts `vpshld/vpshrd`); AVX512 FP
convert families with rounding control and exceptions (`cvt*2qq/uqq`, `getexp`,
`getmant`, `fixupimm`, `reduce`, `range`, `scalef`); AES-NI (aesenc/dec(last),
aesimc, aeskeygenassist; constant-time bitsliced version; VAES 256/512 as lane
repeats); GFNI (`gf2p8mul`, `affine`, `affineinv`; field polynomial 0x11B;
`affineinv` inverts first, 0 maps to 0); bf16 (`cvtne2ps2bf16` rounding RNE,
`dpbf16ps` ordering and denormal flush as the SDM says); AVX512 FP16 (338+240
names, IEEE half rounding, FTZ/DAZ behaviour documented per instruction).
Hard (2-5, need policy decisions): (1) gather/scatter on AVX512 with mask and
fault semantics; (2) pdep/pext constant-time (secret masks) and the AVX512
`vpcompress/vpexpand` memory-fault behaviour; (3) rounding / MXCSR / exception
flag exactness (D1, D2): needs MXCSR-aware lowering or a hard error when MXCSR
is not default; (4) AMX tile state (Hard now), `rdtscp`-like system state
(IA32_TSC_AUX), CET and key-locker remain hard errors; (5) the AVX512
classification refactor (item 1 above) which touches every `avx512.*` key.
