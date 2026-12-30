# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group fp16b: AVX512-FP16 conversions, compares, classification and complex numbers,
# against Intel SDE (Sapphire Rapids: no processor at hand has FP16). Sourced by run-tests.sh.
# FP16B_ONLY limits a run to the programs named there.
fp16b_want() { case " ${FP16B_ONLY:-$1} " in *" $1 "*) return 0 ;; esac; return 1; }
# The llvm names that only Rust's core::arch calls (clang writes generic IR for them): from IR.
fp16b_rust() {
  if [ $HAVE_SDE = 0 ]; then skip "fp16b/rust" "SDE unset"; return; fi
  $CLANG -O2 -c "$HERE/fp16b_rust.c" -o rust_main.o && $LLC -O2 -mcpu=sapphirerapids -filetype=obj -relocation-model=pic "$HERE/fp16b_rust.ll" -o rust.native.o &&
    $CLANG rust_main.o rust.native.o -o rust.oracle && sde -spr ./rust.oracle > rust.oracle.out || { bad "fp16b/rust oracle"; return; }
  local cpu chip
  for cpu in core2 haswell skylake-avx512; do
    case $cpu in core2) chip=-mrm ;; haswell) chip=-hsw ;; *) chip=-skx ;; esac
    if ! SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$HERE/fp16b_rust.ll" -o "rust.$cpu.bc" 2> "rust.$cpu.err" ||
       ! $LLC -O2 -mcpu=$cpu -filetype=obj -relocation-model=pic "rust.$cpu.bc" -o "rust.$cpu.o" || ! $CLANG rust_main.o "rust.$cpu.o" -o "rust.$cpu.bin"; then
      bad "fp16b/rust $cpu build" "$(head -c 200 rust.$cpu.err)"; continue; fi
    sde $chip "./rust.$cpu.bin" > "rust.$cpu.out" 2> /dev/null
    check "fp16b/rust on $cpu: $(wc -l < rust.oracle.out) lines equal the emulator" cmp rust.oracle.out "rust.$cpu.out"
  done
}
run_fp16b() {
  echo "== fp16b"
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  local FE="-mavx512fp16 -mavx512vl -mavx512bw -mavx512dq -Wall -Wno-unused-function"
  local R=("core2-O2|core2|-O2|-mrm" "hsw-O2|haswell|-O2|-hsw" "skx-O2|skylake-avx512|-O2|-skx"
    "pentium-m-m32|pentium-m|-O2 $M32|-p4" "x86-64-O0|x86-64|-O0|-p4p" "ivb-O2|ivybridge|-O2|-ivb")
  if fp16b_want cvtint; then
    group_equiv cvtint "$HERE/fp16b_cvtint.c" "$FE" -spr "${R[@]}"
    # the scalar 64-bit forms exist in 64-bit mode only
    group_equiv cvtint64 "$HERE/fp16b_cvtint.c" "$FE -DSCALAR64" -spr "${R[0]}" "${R[1]}" "${R[2]}" "${R[4]}" "${R[5]}"
  fi
  if fp16b_want cvtfp; then
    group_equiv cvtfp "$HERE/fp16b_cvtfp.c" "$FE" -spr "${R[@]}"
  fi
  if fp16b_want cast; then
    # plain C on _Float16; -frounding-math makes clang write constrained intrinsics for the same source
    local C="$FE -fno-math-errno -ffp-contract=off"
    group_equiv cast "$HERE/fp16b_cast.c" "$C" -spr "${R[@]}" "ivb-O3|ivybridge|-O3|-ivb" "hsw-m32|haswell|-O2 $M32|-hsw"
    group_equiv caststrict "$HERE/fp16b_cast.c" "$C -frounding-math" -spr "${R[@]}" "hsw-m32|haswell|-O2 $M32|-hsw"
  fi
  if fp16b_want cmp; then
    group_equiv cmp "$HERE/fp16b_cmp.c" "$FE" -spr "${R[@]}"
  fi
  if fp16b_want complex; then
    group_equiv complex "$HERE/fp16b_complex.c" "$FE" -spr "${R[@]}"
  fi
  if fp16b_want rust; then
    fp16b_rust
  fi
  local sc
  for sc in "core2 -O2" "core2 -O0" "haswell -O2" "skylake-avx512 -O2"; do
    local n=complexnan.${sc// /}
    if swarog_cc ${sc% *} "" ${sc#* } -mavx512fp16 -mavx512vl "$HERE/fp16b_complexnan.c" -o $n 2> $n.err; then
      if [ "${sc% *}" = skylake-avx512 ] && ! grep -qw avx512bw /proc/cpuinfo; then
        [ $HAVE_SDE = 0 ] && { skip "fp16b/complexnan $sc" "SDE unset"; continue; }
        check "fp16b/complexnan $sc: 0 * infinity with a NaN addend as the SDM says" sde -skx ./$n
      elif [ "${sc% *}" = haswell ] && ! grep -qw avx2 /proc/cpuinfo; then
        [ $HAVE_SDE = 0 ] && { skip "fp16b/complexnan $sc" "SDE unset"; continue; }
        check "fp16b/complexnan $sc: 0 * infinity with a NaN addend as the SDM says" sde -hsw ./$n
      else check "fp16b/complexnan $sc: 0 * infinity with a NaN addend as the SDM says" ./$n; fi
    else bad "fp16b/complexnan $sc build" "$(head -c 200 $n.err)"; fi
  done
}
