# Stage 5A: how the full x86 matrix and the generated tests are made

The results are in [stage5-matrix.md](stage5-matrix.md) (generated). This file is the method and its
limits. Stage 5A adds no lowering.

## Sources

| Data | Comes from | File |
|---|---|---|
| Instructions, ISA sets, chips | Intel XED data files, tag v2026.11.29 (Apache-2.0), read by `tools/x86matrix/xed_inventory.py`; XED itself is not stored | `matrix/x86/inventory.json` |
| C intrinsics, parameters, features, immediates | the clang headers of one LLVM major, by compiling (`catalog.py`) | `matrix/x86/intrinsics-llvm<N>.json` |
| Instruction an intrinsic becomes | clang -O2 of a one-call function, decoded by `xed64` of the Intel SDE kit | same file, `instructions` |
| State on every rung | the pass and llc run on every intrinsic (`states.py`) | `matrix/x86/states-llvm<N>.json` |
| Instruction rows | the two above joined (`fullmatrix.py`) | `matrix/x86/instructions-llvm<N>.json` |
| Same-named Rust functions | names in `core::arch` of the toolchain named in the file (`rust_names.py`) | `matrix/x86/rust-names.json` |
| Test results | `gentest.py` | `matrix/x86/tested-llvm<N>.json` |

No Intel document or pseudocode is read or stored.

"Instruction an intrinsic becomes" is what LLVM selects for a lone call with operands in registers. It
may differ from the instruction Intel's guide names (a shuffle may become a blend), and an instruction
that only other contexts produce is not listed. So "no intrinsic selects it" is a statement about this
method with this LLVM.

XED has no Pentium M chip; `PENTIUM4` (SSE2, no SSE3) stands for it in the instruction rows.

AMD: XED does know XOP, FMA4, TBM, SSE4a and 3DNow! (its `datafiles/amd`), so the inventory has
them. Intel SDE does not emulate the AMD-only ones: the generator has no reference for them on a host
without them ("no-oracle").

## The generated tests

One wrapper function per intrinsic and immediate: operands read from memory, the result written to
memory (no values pass in registers, nothing is constant). `gen_runtime.h` produces the operands by
type: integer edges at every element width, floating point specials (signed zeros, denormals, limits,
ties, conversion limits, infinities, quiet and signalling NaNs with payloads), moderate values, and
random bits. Without immediates (or with few), the first two data operands meet in every pair of
special values in every lane; further operands, and intrinsics with many immediates (down to 24 cases
per immediate, each a different part of the case list), only sample the pairs. Mask operands cycle
through all, none, single bits, alternating and random. All immediates are used where there are at most
256 combinations; above that a spread of 256 (`imm_sampled` in the catalogue). Pointer operands point
into a 768 byte block (256 bytes apart) that is part of the compared result. Gather and scatter index
operands are small non-negative numbers, so the accesses stay in the block. Intrinsics with floating point data run
also under round-down, round-up, round-toward-zero and FTZ+DAZ: a difference only there is reported
as `mismatch-mxcsr`.

The reference is the same source compiled without the pass, on the host when it has the features,
else under SDE (`-dmr`), at -O2 and -O0. If the two references disagree the intrinsic is
`oracle-unstable` on those inputs, and the lowered result counts as wrong only if it equals neither.

Masks (the only places where result bits are not compared):

| What | Why |
|---|---|
| upper part of `_mm256_cast*128_*256`, `_mm512_cast*128_*512`, `_mm512_cast*256_*512` | undefined by the definition of the intrinsic (the register's upper lanes are whatever was there) |
| results of `_bit_scan_*`, `__bsf*`, `__bsr*` for a zero operand | BSF and BSR leave the destination undefined for zero |

Nothing else is masked: not approximate reciprocals, not NaN payloads.

## Not tested, by class

`gentest.py`, table `UNSUPPORTED`: prefetching gather and scatter, AMX tiles (state
from tile configuration), Key Locker, MXCSR access, system / random / time intrinsics, cache hints and
fences (no observable result), bit-test with an address-forming index, memory management,
`_undefined*`. A constant operand is never exercised, so code paths of the pass that need a constant
(the straight-line `pdep`/`pext` for constant masks) are not covered. 64-bit-only intrinsics are n/a on
the 32-bit rung.

## Running

```bash
python3 -I tools/x86matrix/gentest.py run --llvm 18 --plugin <so> --work <dir> \
    --rung core2,pentium-m-m32,ivybridge --sde $SDE/sde64 [--only REGEX] [-- -swarog-debug-...]
python3 -I tools/x86matrix/fullmatrix.py render    # after regenerating any data file
ctest -R swarog-x86                                # fast subset; SWAROG_X86_FULL=1 for all
```

SDE runs in its own process group and is killed above 3 GB resident memory or after 10 minutes. A
compiler crash is narrowed to the intrinsic by halving. A mismatch row records its origin (a SWARog
rule, or LLVM's legalisation of generic IR) and whether every differing element is a NaN on both
sides (`nan_only`).

A mismatch prints the first differing case (operands, lowered and native result). Known ones are listed
with their reason in `matrix/x86/known-mismatches-llvm<N>.json`; a run fails on any other, and on a
listed one that no longer mismatches.

## Regenerating

```bash
python3 -I tools/x86matrix/xed_inventory.py --xed <clean XED checkout> -o matrix/x86/inventory.json
python3 -I tools/x86matrix/catalog.py --llvm 18 --work <dir> --xed64 $SDE/xed64 -o matrix/x86/intrinsics-llvm18.json
python3 -I tools/x86matrix/states.py --llvm 18 --plugin <so> --work <dir> -o matrix/x86/states-llvm18.json
```
