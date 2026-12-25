# SWARog references (official documents, cited only)

The repository cites these documents and does not store them (no PDFs, no XML,
no copied pseudocode). `plugins/swarog/tools/doccheck/doccheck.py` downloads them at run
time into `$SWAROG_DOC_CACHE` and prints their sha256. The sha256 values below
are those of the files read for the cross-check (2026-12-18); a different value
on a later download means the publisher updated the file.

Cite as `[SDM]`, `[APM]`, `[IIG]`, `[XED]` in the other SWARog docs.

| Tag | Title | Number / revision | Date | URL | sha256 of the file read |
|---|---|---|---|---|---|
| SDM | Intel 64 and IA-32 Architectures Software Developer's Manual, combined volumes 1, 2A-2D, 3A-3D, 4 | Order number 325462-093US | September 2026 | https://cdrdv2.intel.com/v1/dl/getContent/671200 (redirects to the 325462-093 PDF on cdrdv2-public.intel.com) | `a4a62e6a7ba11a76c7753a195b825087306812aac39b930973f9168ee599f321` |
| IIG | Intel Intrinsics Guide, data file `data-latest.xml` (the data behind https://www.intel.com/content/www/us/en/docs/intrinsics-guide/) | file header: version 3.6.9, date 07/12/2024 | 2024-12-07 (file) | https://www.intel.com/content/dam/develop/public/us/en/include/intrinsics-guide/data-latest.xml | `6762a50652a35ef663fd532ed83b789d19bbc2ac7e94b1771f19d666d96c2c30` |
| APM | AMD64 Architecture Programmer's Manual, Volumes 1-5 (contains Vol. 3 General-Purpose and System Instructions, formerly 24594, and Vol. 4 Media Instructions, formerly 26568) | Publication 40332, revision 4.11 | 2026-10-29 | https://docs.amd.com/api/khub/documents/SLs_hsYJwsu9rrIjE0rGxA/content (landing page: https://docs.amd.com/v/u/en-US/40332_4.11_APM_Vol1-5) | `8512b8fd936fe2908658d29b5519b5bf489294359e28b177cbd114bbf30c0ea0` |
| XED | Intel X Encoder Decoder, datafiles (Apache-2.0, may be cloned) | release v2026.11.29, commit 65b44abb914477fa25fbe78f0dcc6abd4d6586f1 | 2026-11 | https://github.com/intelxed/xed | n/a (git tag) |
| LLVM | `IntrinsicsX86.td` and clang resource headers (`*intrin.h`) of each tested LLVM | 18.1.x (Debian/Ubuntu package), 19.1.7, 23.1.8 (official release binaries) | - | https://llvm.org, https://github.com/llvm/llvm-project/releases | n/a (installed) |

Stage 5 ([stage5-generator.md](stage5-generator.md)) reads no Intel or AMD document. It derives facts from
the XED data files (the instruction inventory), from the clang headers of each LLVM by compiling against
them, and from the names in Rust's `core::arch`; see `THIRD_PARTY_NOTICES`.

Notes on the sources:

- The Intrinsics Guide data file is what Intel serves as "latest" but it is
  older (2024-12) than the SDM (2026-09). It covers no instruction added after
  that date, so a newer instruction can be missing without being an error.
  The Rust
  stdarch copy (`intrinsics_data/x86-intel.xml`) has the same sha256.
- AMD no longer serves the per-volume PDFs from amd.com (404); the combined
  APM on docs.amd.com is the current official source. Section numbers below
  refer to it by instruction name, not page (the page numbering of the
  combined file differs from the old Vol. 3 numbering).
- Sections are cited as "SDM Vol. 2A, <INSTRUCTION> page" using the running
  page footer of the SDM (for example `BEXTR` is Vol. 2A 3-77).

## Citation index used by the SWARog docs

| Topic | Source |
|---|---|
| BEXTR field rule | [SDM] Vol. 2A 3-77 "BEXTR"; [APM] "BEXTR (register form)" |
| TBM BEXTR (imm32) | [APM] "BEXTR (immediate form)", CPUID Fn8000_0001_ECX[TBM] |
| BZHI | [SDM] "BZHI"; [IIG] `_bzhi_u32` |
| CRC32 polynomial and bit order | [SDM] Vol. 2A 3-205..3-206 "CRC32"; [IIG] `_mm_crc32_u8` |
| PCMPxSTRx | [SDM] Vol. 2B 4-1..4-4 section 4.1 (Tables 4-2..4-8); "PCMPESTRI" 4-254; "PCMPISTRI" 4-267 |
| DPPS / DPPD | [SDM] Vol. 2A 3-279..3-281 "DPPS"; [IIG] `_mm_dp_ps` |
| ROUNDPS/PD/SS/SD | [SDM] Vol. 2B 4-586..4-587 "ROUNDPS" |
| VCVTPS2PH | [SDM] Vol. 2C 5-68..5-69 "VCVTPS2PH" |
| CMPPS predicates 0..31 | [SDM] Vol. 2A 3-175 "CMPPS" (comparison-predicate table); used in [fixes-2026-12.md](../../../archive/2026-12-18-fixes-2026-12/fixes-2026-12.md) |
| FMA numeric behaviour (NaN priority, default NaN) | [SDM] Vol. 1 sections 14.5.1 and 14.5.2, Table 14-17 |
| VAES / VPCLMULQDQ / AVX-512 feature requirements | [IIG] CPUID flags per intrinsic, read by `doccheck.py` |
| RDTSCP | [SDM] Vol. 2B 4-559..4-560 "RDTSCP"; [IIG] `__rdtscp` |
| Saturating / shift / pack semantics | [IIG] `_mm_maddubs_epi16`, `_mm_packs_epi16`, `_mm_packus_epi16`, `_mm_packus_epi32`, `_mm_slli_epi32`, `_mm_sll_epi32`, `_mm_srai_epi32`, `_mm_sra_epi16`, `_mm_sllv_epi32`, `_mm_srav_epi32`, `_mm_hadds_epi16`, `_mm_mulhrs_epi16`, `_mm_sign_epi8`, `_mm_avg_epu8` |
