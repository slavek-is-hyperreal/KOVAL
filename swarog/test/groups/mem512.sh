# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group mem512: AVX-512 gather and scatter, the masked half conversions, fused multiply-add
# with embedded rounding, the int64 conversions reached by name. Sourced by run-tests.sh.
run_mem512() {
  echo "== mem512"
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  local W="-Wall -Wno-unused-function"
  local AFE="-mavx512f -mavx512vl -mavx512dq $W"
  # real hardware as the oracle where this processor has the instructions (else SDE Skylake-X)
  local SKX=-skx; grep -qw avx512dq /proc/cpuinfo && grep -qw avx512vl /proc/cpuinfo && SKX=native
  local R=("core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" "x86-64-O2|x86-64|-O2|-p4p"
    "ivb-O2|ivybridge|-O2|-ivb" "hsw-O2|haswell|-O2|-hsw" "hsw-O0|haswell|-O0|-hsw"
    "pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-O0|pentium-m|-O0 $M32|native")
  group_equiv gs "$HERE/mem512_gs.c" "$AFE" "$SKX" "${R[@]}"
  group_equiv half "$HERE/mem512_half.c" "$AFE" "$SKX" "${R[@]}"
  ORACLE_FE="-DFMA_ASM_ORACLE" group_equiv fmarc "$HERE/mem512_fmarc.c" "$AFE" "$SKX" "${R[@]}"
  group_equiv const "$HERE/mem512_const.c" "$AFE" "$SKX" "${R[@]}" # constant operands
  ORACLE_FE="-DCVT_ASM_ORACLE" group_equiv cvt64 "$HERE/mem512_cvt64.c" "$AFE" "$SKX" "${R[@]}"
}
