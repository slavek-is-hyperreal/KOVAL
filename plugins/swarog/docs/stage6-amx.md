# Stage R6: AMX tiles in software

Programs that use the AMX intrinsics run on x86-64 processors without AMX: the pass builds the tile
registers in thread-local memory and computes the products with SSE2, AVX2 or AVX-512
(`lib/lower/amx.inc`). This page says what exists, where it differs from the hardware and how it was
checked. Rules: `rules/amx.automagicon`.

## What is lowered

| Intrinsics | Forms |
|---|---|
| `_tile_loadconfig`, `_tile_storeconfig`, `_tile_release`, `_tile_zero` | tile numbers |
| `_tile_loadd`, `_tile_stream_loadd`, `_tile_stored` | tile numbers |
| `_tile_dpbssd`, `_tile_dpbsud`, `_tile_dpbusd`, `_tile_dpbuud` | tile numbers |
| `_tile_dpbf16ps`, `_tile_dpfp16ps`, `_tile_cmmrlfp16ps`, `_tile_cmmimfp16ps` | tile numbers |
| `_tile_dpbf8ps`, `_tile_dpbhf8ps`, `_tile_dphbf8ps`, `_tile_dphf8ps` (LLVM 23) | tile numbers and `__tile_*` |
| `_tile_loaddrs`, `_tile_stream_loaddrs` (LLVM 23) | tile numbers and the tile type |
| `_tile_movrow[i]`, `_tile_cvtrowd2ps[i]`, `_tile_cvtrowps2bf16h/l[i]`, `_tile_cvtrowps2phh/l[i]` (LLVM 23) | tile numbers and `__tile_*` |
| `__tile_loadd`, `__tile_stream_loadd`, `__tile_stored`, `__tile_zero`, the four `__tile_dpb*`, `__tile_dpbf16ps`, `__tile_dpfp16ps`, `__tile_cmmrlfp16ps`, `__tile_cmmimfp16ps` | the tile type of clang |
| the same from Rust (`core::arch`, unstable feature `x86_amx_intrinsics`) | both families |

`amx-permission` (below) is not implemented.

Refused for good reasons: freestanding and kernel code (the tiles live in thread-local memory),
functions without SSE2, systems other than x86-64 Linux, and every 32-bit program: AMX instructions
exist only in 64-bit mode and no 32-bit front end accepts the intrinsics. A target that has
`amx-tile` but not the feature of a product (for example `amx-int8`) is refused too: a software
product cannot reach hardware tiles. A target with AMX keeps the native instructions, and programs
without AMX get no symbol of the runtime.

## How it works

**State** (`__tile` intrinsics need none): one thread-local block `swarog.rt.amx.state.v1` of 25,216
bytes, 64-byte aligned, `linkonce_odr` with a COMDAT, so the objects of a program and its shared
libraries share one. It holds the 8 tiles of 1 KB (bytes beyond rows and `colsb` are always zero),
the `STTILECFG` image with `start_row`, one byte per tile saying which split form is valid, and
2,112 bytes per tile for that form. The layout does not depend on the word size.

The TLS model is the default one, as for a `thread_local` of the program: in an executable the
linker reaches it without a call, in position-independent code through `__tls_get_addr`. Libraries
built with hidden visibility, or loaded with `dlopen(RTLD_LOCAL)` side by side, get separate states,
and so does a library that a position-independent executable loads with `dlopen` at all, also with
`RTLD_GLOBAL`: the executable does not export its state. Such a program links with
`-Wl,--export-dynamic-symbol=swarog.rt.amx.state.v1` (or `-rdynamic`) when tiles configured on one
side are used on the other;
the x86-64 ABI makes tiles caller-saved, so a conforming program does not notice.

**INT8 products.** The second operand is split once from bytes into two sets of 16-bit values (bytes
0 and 2, bytes 1 and 3 of each dword) and kept with the tile; each dword of the first operand, split
the same way, is multiplied with it by `pmaddwd` and added by `paddd`. Neither can saturate or
overflow where the instruction would not. The split form is dropped before the first byte of its tile
changes, so a load that faults half-way does not leave a stale one. Vectors are 512 bits with
AVX-512BW, 256 with AVX2, else 128; the split form is the same for all three.

**Zero skipping.** Before a `pmaddwd` product the zero dwords of the first operand are counted; with
more than a third of them zero, a second kernel is used that does not multiply those. A zero dword
adds nothing whatever the signs, so the result is the same.

**VNNI.** With AVX512-VNNI (or AVX-VNNI for 256-bit targets) `vpdpbusd` reads the second operand as
it is, without a split form: `sud` swaps the operands; `ssd` uses `a ^ 0x80` and subtracts 128 times
the column sums of `b`; `uud` uses `b ^ 0x80` and adds 128 times the sum of each row of `a`. The
saturating `vpdpbusds` must not be used.

**`__tile_*`.** Each tile value becomes 1 KB of stack. Clang keeps such a value inside one basic
block; a value that crosses blocks or functions (possible in hand-written or already optimized IR) is
refused. The second operand is split for every product.

**BF16 and FP16 products.** Per element two running sums (the even and the odd halves) from +0, one
fused step per k; then even + odd; then destination + that; round to nearest, denormal results
flushed; BF16 denormals count as zero, FP16 denormals do not. The sum of `VDPBF16PS` accumulates in
another order, so its lowering is not used. A step is `mulps` + `addps` where that equals the fused
operation: no Inf or NaN in either operand and, for BF16, the lowest biased exponents of the two
tiles summing to 128 or more and the highest to 380 or less (every product is then a normal float).
Every other tile goes through `double`, which is exact here. The second operand is turned into floats
once and kept with the tile. MXCSR is saved, set and restored around the arithmetic, which also
drops the flags it raised; the instruction raises none.

**FP8 products.** Per element all 4 K products are summed exactly, rounded to float once and added
to the destination; a denormal destination counts as zero, a zero sum is `+0`, and every NaN is the
default NaN. A product is exact in float; the sum is exact as two doubles (products below 64, and
the others), joined with rounding to odd. MXCSR is saved, set and restored. Not written in the manual
read for this pass: the arithmetic was established against SDE 10.17 `-dmr` (all four forms: 0 of
51,200 elements differ for the "exact sum, then the destination" model; every other candidate differs
on about half). SDE departs from IEEE in one corner: with `+Inf`, `-Inf` and a further `-Inf` among the
products of one element it returns `-Inf`; the software returns NaN. Which a processor does is not
known, and the comparison with SDE stays away from it.

**Complex products** are the FP16 kernel with other terms: elements are (real, imaginary) pairs; the
imaginary part adds `a.re * b.im` to the first sum and `a.im * b.re` to the second, the real part
adds `a.re * b.re` to the first and subtracts `a.im * b.im` from the second (a NaN keeps its sign).

**Row forms** (`AMX-AVX512`). A row index of `rows` or more, or any of bits 16 to 31 set, is #GP. The
conversions round to nearest even whatever MXCSR says and raise no flag; float to BF16 treats a
denormal as zero, float to half does not. int32 to float runs under a saved and restored MXCSR, the
rest is integer arithmetic. MOVRS loads are ordinary loads.

## The operating system and CPUID

The program is told the truth: CPUID, XGETBV and `arch_prctl` are not changed, so a program that
checks for AMX before using it takes its other path, which is usually the faster one. Code that does
not check, or is built to require AMX, runs on the software tiles.

Designed, not implemented: an opt-in `amx-permission` that makes a `syscall(SYS_arch_prctl,
ARCH_REQ_XCOMP_PERM, 18)` the pass can see return 0.

## Where it differs from the hardware

| Case | Hardware | Software |
|---|---|---|
| invalid tile operation (#UD) | SIGILL | SIGILL (`ud2`) |
| invalid configuration (#GP) | SIGSEGV | SIGSEGV (`hlt`); the old configuration stays |
| a handler repairs the `ldtilecfg` operand and returns | the instruction reads it again | the `hlt` runs again, forever |
| fault inside a load, handler returns | the load goes on at the row that faulted | the same |
| fault inside a load or store, left with `siglongjmp` | `start_row` says where it stopped | the same; rows before the fault are new, and the same instruction goes on at that row |
| signal handler that uses tiles | gets fresh tiles; the interrupted ones are restored | shares the tiles of the interrupted code and can corrupt them |
| `__tile_dpbssd(&c, a, a)` and other aliases | may fault: the compiler can put both operands in one tile, which is #UD | computes the sum |
| child of `fork` | tile data is not copied | copied |
| `tileloaddt1` | a cache hint | ignored |

The pass warns when a function that the same module passes to `signal` or `sigaction` reaches the
tile state ("signal handler ... uses AMX tiles"). A handler installed from another module is not seen.
`__tile_*` code uses only its own stack and is safe in handlers.

## Speed

Measured values are in the table below; nothing else is claimed. A software product costs thousands
of ticks where the hardware needs a few dozen.

### Ivy Bridge (measured 2026-12-23)

TSC ticks per operation on an idle Intel Core i5-3450 (Ivy Bridge, TSC 3.1 GHz, turbo to 3.5 GHz,
so core cycles are up to 13 % more than ticks), one pinned core, medians of three runs that agree
within a few percent. Full tiles (16 rows, 64 bytes), second operand already split.

| Operation | x86-64 build | core2 build | ivybridge build |
|---|---|---|---|
| `TDPBSSD`, dense, without skipping | 3600 | - | 3640 |
| `TDPBSSD`, dense, as built | 3690 | 3700 | 3710 |
| 50 % of the dwords of the first operand zero | 2200 | 2240 | 2210 |
| 75 % zero | 1430 | 1380 | 1410 |
| all zero | 900 | 660 | 670 |
| `TDPBUSD`, `TDPBUUD` | 3090 | 3110 | 3050 |
| `tileloadd`, `tilestored` | 110, 95 | 110, 95 | 100, 105 |
| `tilezero`, `ldtilecfg` | 63, 600 | 61, 600 | 65, 590 |

**The default stays.** On dense tiles the count of zeros costs about 2 % (x86-64 2.3 %, ivybridge
1.9 %), inside the design's limit of 5 %, and it gains 1.6x at half zeros.

**Against the design's prototype** (kernel K1: 2720 core cycles for the x86-64 code and 2440 for the
Ivy Bridge code on an Ivy Bridge) the lowering is about 1.4 to 1.5x slower in ticks, more in cycles.
The likely cause, read from the machine code but not proven by an experiment: the prototype splits a
whole row of the first operand once and only broadcasts in the inner loop, the lowering broadcasts
each dword and splits it there with three vector shifts, for every row and every k. On Ivy Bridge the
shifts use the port of `pmaddwd`: 768 more operations beside the 2048 that bound the loop. That is
only part of it: `TDPBUSD`, with one shift per dword, still takes about 3050 ticks. The loop also
computes its offsets in 32 bits and extends them for every vector (`movslq`, `sar`), a second
candidate. Neither has been tried.

Floating-point products, same machine:

| Operation | x86-64 build | ivybridge build |
|---|---|---|
| `TDPBF16PS`, fast path / exact path | 4150 / 40400 | 3950 / 16400 |
| `TDPFP16PS`, fast / exact | 9050 / 41900 | 8230 / 20400 |
| `TCMMRLFP16PS`, fast / exact | 9180 / 42000 | 8190 / 19800 |
| `TDPBF8PS` | 89900 | 63600 |

The design measured 2340 (x86-64) and 1730 (Ivy Bridge) for the BF16 fast path and 21150 and 13850
for an exact path without the NaN selects; the lowering converts the elements of the first operand
inside the loop in the same way as above, and checks the range and switches MXCSR for every product.
FP16 pays for the conversion from half on every step. FP8 converts four bytes per step and sums in
`double`: no attempt was made to make it fast.

### Other targets

TSC ticks per full `TDPBSSD` on a shared EPYC Genoa (AMD Zen 4) virtual machine, medians of three
noisy runs (single runs are sometimes 2 to 3 times the median); each target's code run on it.

| Target of the build | Vectors | Without skipping | As built, no zeros | As built, all zeros |
|---|---|---|---|---|
| haswell (AVX2) | 256 | 535 | 555 | 280 |
| skylake-avx512 | 512 | 720 | 715 | 400 |
| icelake-server (VNNI) | 512 | - | 345 | 345 |

VNNI is about 1.9 times faster than the `pmaddwd` kernel built for the same target (640). Not measured
on the processors these targets are named after; the row forms were not timed.

## Tests

Group `amx` (`test/groups/amx.sh`); oracle Intel SDE `-spr`.

| Test | What |
|---|---|
| `amx_tiles.c` | configuration images; loads and stores of every tile with random shapes, positive, negative and zero strides, unaligned addresses, the exact bytes written; `start_row`; the four products for every K and N from 1 to 16 with random M and M = 16; one second operand reused while it is loaded, zeroed, written and reconfigured; the `__tile_*` family. x86-64, core2, ivybridge, haswell, skylake-avx512, `-O0` and `-O2` |
| the same with `-DAMX_RT` | the runtime called from C, built for x86-64 and for a 32-bit Pentium M: equal results, no instruction outside that CPU |
| `amx_fp.c` | the BF16 and FP16 products: every K and N, numbers at both bounds of the exponent sum, denormals, signed zeros, cancellation, Inf and NaN, a second operand kept and reused across INT8, BF16 and FP16, `__tile_*`, another MXCSR; also the runtime built for a 32-bit Pentium M. Every NaN counts as the same NaN, except in the next row |
| the same with `-DNANBITS` | which NaN comes out, only on a host where SDE agrees with the order the kernels are written for (below) |
| `amx_cx.c` | the complex products on the same data, state and `__tile_*`, against SDE `-gnr` |
| `amx_fp8.c` | the four FP8 products, state and `__tile_*`, exact sums with ties, Inf and NaN, other MXCSR; SDE `-dmr`, LLVM 23; also the runtime built for a 32-bit Pentium M |
| `amx_rows.c` | the row forms and MOVRS loads, both families, at the ties and limits of the conversions, under other MXCSR values; five fault cases; SDE `-dmr`, LLVM 23 |
| `amx_fault.c` | 39 fault and no-fault cases, one process each, as under SDE |
| `amx_state.c`, `amx_alias.c` | faults left with `siglongjmp` or returned from; aliased `__tile` operands (checked against the software itself: SDE cannot) |
| `amx_threads.c`, `amx_multi.c` | four threads and a fork; one state across objects and shared libraries |
| `amx_hw.c` | the tests native and lowered in one program against a real processor with AMX, plus a scalar model of which NaN `TDPBF16PS` and `TDPFP16PS` return. Skips with the reason where `/proc/cpuinfo` has no `amx_tile`; `.github/workflows/swarog-amx-hw.yml` runs it on sixteen runners by hand |
| `amx_rust.rs` | both families of `core::arch` on x86-64 and haswell (rustc on LLVM 23; skipped otherwise; BF16, FP16 and the new forms are not used from Rust) |
| warnings, refusals | signal handlers, freestanding, 32-bit IR, no runtime symbol without AMX code |

Mutations 160 to 198 (`test/groups/amx-mutation.sh`, without 169, 181, 188 and 189) need SDE. No
mutation covers the mask of the columns beyond `colsb` in the floating-point kernels: no instruction
can observe them.

**Which NaN comes out.** The manual does not say. The kernels take operand A, then B, then the
running sum; the even sum before the odd one; the destination before both, each quieted. Real
processors do the same: five Xeon machines with AMX (GitHub, 2026-12-24, `amx_hw.c`), 0 of 51,200
elements differ for `TDPBF16PS` and for `TDPFP16PS`. So does SDE 10.17 `-gnr` on an Ivy Bridge host.
On an EPYC Genoa host the same SDE returns other NaNs, because it computes with the host's
instructions there: it is no oracle for payloads. The rule is in one place (`amxFirstNaN` and its
callers). Whether a result is a NaN at all, and every number, do not depend on this.

**SDE and the last addition of TDPFP16PS and the complex forms.** The manual gives the addition to
the destination DAZ and FTZ. SDE 10.17 on an Ivy Bridge host does that for TDPBF16PS, but for
TDPFP16PS and the complex forms it keeps a negative denormal destination and returns `-0` where the
sums are `+0`. The software follows the manual; the comparisons with SDE leave such destinations out
for these instructions. The five real processors agree with the manual for TDPFP16PS.

**On real AMX** (the same run): tiles, INT8, BF16 and FP16 products and 39 fault cases equal the processor. **Not checked** on
one: the complex and FP8 products, the row forms, MOVRS (emulator only); Core 2, Haswell and Pentium M
processors (their code runs here on SDE or on an Ivy Bridge); Rust below LLVM 23.

## What Emu64 will still need

Emu64 is to run lowered 64-bit programs as 32-bit processes, first on a Pentium M with SSE2 only. The
runtime and the 128-bit INT8, BF16, FP16 and FP8 kernels already compile for i686 and give the same
results (tests above; the complex forms and the row forms were not run there): the
block's layout does not depend on the word size, counters are 32 bits and no 64-bit register or
8-byte pointer is assumed. Missing:

- a way in: 32-bit code has no AMX intrinsics, so Emu64 must call the runtime functions for the
  64-bit instructions it translates (today only the test hook `-swarog-debug-amx-emit-runtime` gives
  them external names);
- translation of the 64-bit base address and stride to the windows, once per row, in loads, stores
  and both configuration instructions;
- faults as the 64-bit program must see them (`ud2` and `hlt` raise 32-bit signals), and `start_row`;
- the TLS block of a program that Emu64 itself sets up;
- tuning: the kernel keeps about eight vector registers live but was neither measured nor inspected
  for spills on a 32-bit CPU.
