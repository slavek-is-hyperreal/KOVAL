# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations of group fp16a (-swarog-debug-fp16a-mutation=210..239). Sourced by run-mutation.sh;
# a mutation that is not detected sets fail=1. The program of an equivalence test, lowered with
# the mutation for the given CPU, must differ from Intel SDE Sapphire Rapids in every listed line.
fp16a_mutate() { # number test cpu description "line prefixes that must differ" [opt options] [option name]
  local n=$1 name=fp16a_$2 cpu=$3
  local flags="-mavx512fp16 -mavx512vl -mavx512bw -mavx512dq"
  echo "== mutation $n: $4"
  if ! { [ -n "${SDE:-}" ] && [ -x "${SDE:-}" ]; }; then echo "SKIP (SDE unset)"; return; fi
  if ! { [ -f "$name.oracle.out" ] ||
         { $CLANG -O2 $flags "$HERE/$name.c" -o "$name.oracle" && "$SDE" -spr -- "./$name.oracle" > "$name.oracle.out"; }; } ||
     ! $CLANG -O2 $flags -Xclang -disable-llvm-passes -emit-llvm -c "$HERE/$name.c" -o "m$n.bc"; then
    echo "control FAILED (build)"; rm -f "$name.oracle.out"; fail=1; return; fi
  local which rc
  for which in 0 $n; do
    SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "-swarog-debug-${7:-fp16a}-mutation=$which" ${6:-} \
      "m$n.bc" -o "m$n.$which.bc" 2> "m$n.err" && $CLANG -O2 -march=$cpu "m$n.$which.bc" -o "m$n.$which.bin" 2>> "m$n.err" ||
      { echo "control FAILED (lowered)"; fail=1; return; }
    if [ $cpu = haswell ] && ! grep -qw avx2 /proc/cpuinfo; then "$SDE" -hsw -- "./m$n.$which.bin" > "m$n.$which.out" 2> /dev/null
    else "./m$n.$which.bin" > "m$n.$which.out" 2> /dev/null; fi; rc=$?
    if [ $which = 0 ]; then
      [ $rc = 0 ] && cmp -s "$name.oracle.out" "m$n.0.out" && echo "control: equals the oracle (ok)" || { echo "control FAILED"; fail=1; return; }
    fi
  done
  local pre miss=0
  diff "$name.oracle.out" "m$n.$n.out" | grep '^>' > "m$n.diff"
  for pre in $5; do grep -q "^> $pre" "m$n.diff" || { echo "MUTATION NOT DETECTED ($pre)"; fail=1; miss=1; }; done
  [ $miss = 1 ] || echo "detected: $(wc -l < "m$n.diff") lines differ"
}
fp16a_mutate 210 base core2 "half rounding ignores MXCSR.RC" "add512-rd sub128-ru div512-rz sqrt512-ru"
fp16a_mutate 211 base core2 "half rounding: ties go up, not to even" "add512-rn sub512-rn"
fp16a_mutate 212 base core2 "half rounding: a subnormal result forgets the sticky bits" "div512-ru div512-rd"
fp16a_mutate 213 base core2 "multiply in 16-bit lanes loses bits of a subnormal result" "mul512-rn mul512-ru" -swarog-fp16-mul=int
fp16a_mutate 217 base core2 "reassociable reductions in element order" "radd512-rn rmul512-rn"
fp16a_mutate 210 arith haswell "half rounding ignores MXCSR.RC (vcvtps2ph)" "add512_cur-rd mulsh_cur-ru div512_cur-rz"
fp16a_mutate 214 arith core2 "add without the tiny-operand step" "add512_ru-rn sub512_rd-rn"
fp16a_mutate 215 arith core2 "sign of an exact zero sum taken from the float operation" "add512_rd-rn sub512_rd-rn"
fp16a_mutate 216 arith core2 "the second NaN operand wins" "add512_rn-rn mul512_rz-rn div512_ru-rn"
fp16a_mutate 218 arith core2 "min and max give the first operand for a NaN" "min512-rn maxsh-rn"
fp16a_mutate 219 arith core2 "embedded rounding replaced by MXCSR.RC" "add512_ru-rn divsh_rz-rn sqrt512_rd-rn"
fp16a_mutate 220 arith core2 "a square root rounded up onto a midpoint stays" "allsqrt512_rn-ru"
fp16a_mutate 219 fma core2 "fma: embedded rounding replaced by MXCSR.RC" "fmadd512_ru-rn fmaddsub512_rz-rn fnmsubsh_rd-rn"
fp16a_mutate 221 fma core2 "fmaddsub subtracts in the odd lanes" "fmaddsub512_cur-rn fmsubadd128-ru"
fp16a_mutate 222 rcp core2 "rcp and rsqrt round ties down" "allrcp512-rn allrsqrt512-rz"
fp16a_mutate 223 special core2 "half special functions obey DAZ" "allexp512_0000-ftzdaz"
# the code shared with the float forms (lower/float512.inc), by its own mutations
fp16a_mutate 136 special core2 "rndscale ignores the scale" "rnd2_512-rn red1_512-rn" "" f512
fp16a_mutate 139 special core2 "getmant exponent parity, getexp of zero" "man11_512-rn exp512-rn" "" f512
echo "== mutation 224: half 0/0 is left to the float division"
for n in 0 224; do
  SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-fp16a-mutation=$n \
    -O2 -w -mavx512fp16 -mavx512vl "$HERE/badactor4_zerodiv.c" -o m224.bin 2> m224.err || { echo "control FAILED (build)"; fail=1; break; }
  ./m224.bin > m224.out; rc=$?
  if [ $n = 0 ]; then [ $rc = 0 ] && echo "control: 0/0 is a NaN (ok)" || { echo "control FAILED"; fail=1; }
  elif [ $rc != 0 ] && grep -q '^_mm512_div_ph' m224.out; then echo "detected: $(head -1 m224.out)"
  else echo "MUTATION NOT DETECTED"; fail=1; fi
done
echo "== mutation 225: reductions of an odd length forget the last element"
for n in 0 225; do
  SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -swarog-debug-fp16a-mutation=$n "$HERE/badactor5_reduce.ll" -o m225.bc &&
    $LLC -O2 -mcpu=core2 -filetype=obj -relocation-model=pic m225.bc -o m225.o && $CLANG "$HERE/badactor5_reduce.c" m225.o -o m225.bin || { echo "control FAILED (build)"; fail=1; break; }
  ./m225.bin > m225.out; rc=$?
  if [ $n = 0 ]; then [ $rc = 0 ] && echo "control: every element counts (ok)" || { echo "control FAILED"; fail=1; }
  elif [ $rc != 0 ]; then echo "detected: $(cat m225.out)"; else echo "MUTATION NOT DETECTED"; fail=1; fi
done
