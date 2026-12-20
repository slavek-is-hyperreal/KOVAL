# SWARog on real hardware

The equivalence tests run the lowered programs under Intel SDE. This page records runs of the same
programs on physical CPUs that lack the instructions.

## Pentium M class netbook, 2026-12-20

- CPU: Intel Celeron M 900 MHz (Dothan core, family 6 model 13): SSE and SSE2, no SSE3, SSSE3,
  SSE4, POPCNT or AVX. 32-bit Debian 12.
- Programs: the 28 test programs of the `pentium-m-m32` and `pentium-m-m32-nat` rungs (both are
  lowered for `pentium-m`; they differ only in how the test suite runs them), built by the full
  ctest of LLVM 18, 19 and 23 at commit 3712bfc: 84 binaries. Families: AES, AES tables, AVX2,
  BMI, CRC32, FP (FMA, compares, conversions), PCLMUL, PCMPxSTRx, rounding, SHA, SSE4.1, TBM.
- Result: all 84 exit with 0, and the output of every one is byte-identical to the output of the
  native instructions recorded under SDE (Haswell).
- Control: a program with one SSE3 instruction (`haddps`) built without SWARog stops on this CPU
  with SIGILL and runs on the build host, so the CPU really lacks what SWARog replaces.

Not covered: speed on this CPU, and the 64-bit rungs (the netbook is 32-bit).
