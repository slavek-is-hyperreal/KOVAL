# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group float512: floating point: FP16 and half fixes, AVX-512 arithmetic, conversions and special functions. Sourced by run-tests.sh.
run_float512() {
  echo "== float512"
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  local R=("core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" "x86-64-O2|x86-64|-O2|-p4p"
    "ivb-O2|ivybridge|-O2|-ivb" "ivb-O0|ivybridge|-O0|native" "hsw-O2|haswell|-O2|-hsw"
    "pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-O0|pentium-m|-O0 $M32|native")
  local W="-Wall -Wno-unused-function"
  group_equiv fmahalf "$HERE/float512_fmahalf.c" "-mavx512fp16 -mavx512vl -mavx512bw $W" -spr "${R[@]}"
  group_equiv u2f "$HERE/float512_u2f.c" "-mavx512fp16 -mavx512vl -mavx512dq $W" -spr "${R[@]}"
  group_equiv ps2ph "$HERE/float512_ps2ph.c" "-mf16c $W" -ivb "core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" \
    "x86-64-O2|x86-64|-O2|-p4p" "pentium-m-m32|pentium-m|-O2 $M32|-p4"
  ORACLE_FE="-DORACLE_FMA3 -mfma -mno-fma4" group_equiv fma4 "$HERE/float512_fma4.c" "-mfma4 $W" -hsw \
    "core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" "x86-64-O2|x86-64|-O2|-p4p" \
    "ivb-O2|ivybridge|-O2|-ivb" "pentium-m-m32|pentium-m|-O2 $M32|-p4"

  # femms: only LLVM up to 18 has the intrinsic
  if [ "$LLVM_MAJOR" -le 18 ]; then
    printf '#include <mm3dnow.h>\nvoid f(void) { _m_femms(); }\n' > f3dn.c
    check "float512/femms lowered to emms for core2" bash -c "SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin=$PLUGIN -m3dnow -O2 -c f3dn.c -o f3dn.o && objdump -d f3dn.o | grep -q -w emms && ! objdump -d f3dn.o | grep -q -w femms"
  fi
}
