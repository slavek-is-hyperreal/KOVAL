# SWARog Rust intrinsic matrix

Exercises every `core::arch::x86_64` / `x86` SIMD intrinsic of a Rust toolchain through SWARog and
reports, per intrinsic and per target CPU, whether it lowered, ran and matched a native oracle.

STATUS: run end to end for LLVM 18, last on 2026-12-18 after stage 4 and the 2026-12 fixes (RESULTS.md says which tables are that run and which the older stage-3 measurement); not run since stage 5B, and no other LLVM major has been run. What the current plugin does with every Rust function on LLVM 23, without comparing results: `plugins/swarog/matrix/x86/states-rust-llvm23.json` (`tools/x86matrix/rust_states.py`).

The results of today's Rust come from another program: `tools/x86matrix/rust_gentest.py` ([stage5-generator.md](../docs/stage5-generator.md), "The same tests in Rust").

## Pipeline (one LLVM major at a time)

1. `gen.py` parses the stdarch sources shipped in the toolchain (`rust-src`) and writes one
   `no_std` Rust unit per (family, oracle chip, chunk of at most 300 intrinsics). Each intrinsic gets
   `#[target_feature(enable = ...)] #[no_mangle] extern "C" fn t_<name>() -> u64`, which calls it on
   three deterministic input sets (random, edge values, random bits; immediates from the
   `static_assert_*` bounds in the stdarch body; gathers/scatters use small valid indices into a
   1 KiB buffer) and returns an FNV hash of results, `&mut` outputs and the buffer.
2. `rustc --emit=llvm-bc -C opt-level=2` (the Rust LLVM major must equal the plugin's).
3. `opt -passes=swarog-lower` with `SWAROG_TARGET_CPU=<target>`: the pass lists every refused
   intrinsic with its function; those `t_` functions are deleted (`llvm-extract --delete`) and
   recorded as HARDERR (message "never lowered" or opt-in) or UNSUPPORTED (no lowering yet).
4. `llc -mcpu=<target>` (bisected to isolate LLC-ERROR), link with the generated C driver
   (libc, `-lm`; i686: hand link against `/usr/lib32` like `plugins/swarog/test/run-tests.sh`), run under Intel
   SDE as the target chip (core2 -mrm, x86-64 -p4p, ivybridge -ivb, haswell -hsw, pentium-m -p4 32 bit).
   A crash restarts the driver after the culprit (CRASH / SIGILL cells).
5. Oracle: the same bitcode, not lowered, `llc -mcpu=<chip cpu>`, run under SDE on a chip that has
   the feature (-skx, -icx, -cpx, -tgl, -spr, -adl, -srf, -hsw, -ivb, -wsm, -nhm, ...).
6. `tools/check-isa.sh` and `tools/scan-asm.sh bin` on every lowered binary; any out-of-target
   instruction turns the cells of the offending `t_` function into ISA-BAD.
7. `report.py` writes `results.csv` (columns include `llvm_major`) and `RESULTS.md`.

Statuses: OK (lowered, hash == oracle), NATIVE (target has the feature, hash == oracle), HARDERR,
UNSUPPORTED, MISMATCH, CRASH, SIGILL, LLC-ERROR, ISA-BAD, PLUGIN-CRASH, RUSTC-REJECT (stdarch
rejected the immediate the generator chose), RAN / RAN-NATIVE (machine- or state-dependent
intrinsics such as RDRAND, RTM, CPUID: run, hash not compared), COMPILED (no oracle chip, AMD-only
SSE4a/TBM), SKIP (not generated, reason in RESULTS.md).

## Running

```
export SDE=/path/to/sde64
export WORK=/path/to/scratch
export LLVM_MAJOR=18                         # must match the Rust toolchain's LLVM
export RUST_LLVM_HOME=/path/to/rustup-home   # private RUSTUP_HOME with the matching toolchain
export RUST_TOOLCHAIN=1.81.0-x86_64-unknown-linux-gnu
plugins/swarog/rust-matrix/build-plugin.sh $LLVM_MAJOR $WORK/plugin-$LLVM_MAJOR
export SWAROG_PLUGIN=$WORK/plugin-$LLVM_MAJOR/SWARogLower.so
export GATE_CMD=/path/to/gate.sh             # optional, polled before each heavy step
plugins/swarog/rust-matrix/run.sh
```

Other variables: `LLVM_BIN` (dir with opt, llc, clang, llvm-extract, llvm-nm), `TARGETS`, `UNITS`
(regex), `JOBS` (max 2), `STEPS`, `FRESH=1`, `SKIP_I686=1`, `GATE_SLEEP` (seconds between polls of `GATE_CMD`, default 60), `LIB32` (32-bit libraries, default `/usr/lib32`), `SDE32` (32-bit SDE binary, default: `SDE` without the `64` suffix), `OUT` (per-run results directory, default `plugins/swarog/rust-matrix/results`, not committed; the committed `results.csv` is the merge written by `report.py`). Results are kept per LLVM major
(`results/results-llvm<N>.csv`), so running again with another `LLVM_MAJOR`, plugin and matching
Rust adds a new section to RESULTS.md. Rust toolchain per LLVM major: 1.81.0 has LLVM 18.1.7
(Rust 1.82 moved to 19); the stable 1.100.1 here has LLVM 23. rustc cannot load pass plugins on
stable, so the bitcode goes through `opt-<N>` and `llc-<N>`; the toolchain must use the same major.
