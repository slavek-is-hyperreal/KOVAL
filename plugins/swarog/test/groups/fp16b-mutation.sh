# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations of group fp16b (-swarog-debug-fp16b-mutation=240..257, and 138 of float512). Sourced by run-mutation.sh and
# scripts that run one group's mutations; a mutation that is not detected sets fail=1. The program
# of the equivalence test, lowered for the given CPU, must differ from the emulator's output.
f16b_oracle() { # program: build once, run once
  [ -s "f16b.$1.out" ] && return 0
  local flags="-mavx512fp16 -mavx512vl -mavx512bw -mavx512dq" src=$1
  case $1 in cast*) src=cast; flags="$flags -fno-math-errno -ffp-contract=off" ;; esac
  [ "$1" = caststrict ] && flags="$flags -frounding-math"
  $CLANG -O2 $flags "$HERE/fp16b_$src.c" -o "f16b.$1.oracle" && "$SDE" -spr -- "./f16b.$1.oracle" > "f16b.$1.out" &&
    $CLANG -O2 $flags -Xclang -disable-llvm-passes -emit-llvm -c "$HERE/fp16b_$src.c" -o "f16b.$1.bc"
}
f16b_mutate() { # number program cpu description "line prefixes that must differ"
  local n=$1 p=$2 cpu=$3
  echo "== mutation $n: $4"
  if ! { [ -n "${SDE:-}" ] && [ -x "${SDE:-}" ]; }; then echo "SKIP (SDE unset)"; return; fi
  f16b_oracle "$p" || { echo "control FAILED (oracle)"; fail=1; return; }
  local which
  for which in 0 $n; do
    # one control per program and CPU
    [ $which = 0 ] && [ -f "f16b.$p.$cpu.ok" ] && continue
    SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "-swarog-debug-${opt:-fp16b}-mutation=$which" \
      "f16b.$p.bc" -o "m$n.$which.bc" 2> "m$n.err" && $CLANG -O2 "m$n.$which.bc" -o "m$n.$which.bin" 2>> "m$n.err" ||
      { echo "control FAILED (lowered)"; fail=1; return; }
    case $cpu in # a CPU above this processor runs under SDE
      haswell) "$SDE" -hsw -- "./m$n.$which.bin" > "m$n.$which.out" ;;
      *) "./m$n.$which.bin" > "m$n.$which.out" ;;
    esac
    if [ $which = 0 ]; then
      cmp -s "f16b.$p.out" "m$n.0.out" && { echo "control: equals the oracle (ok)"; : > "f16b.$p.$cpu.ok"; } ||
        { echo "control FAILED"; fail=1; return; }
    fi
  done
  local pre miss=0
  diff "f16b.$p.out" "m$n.$n.out" | grep '^>' > "m$n.diff"
  for pre in $5; do grep -q "^> $pre" "m$n.diff" || { echo "MUTATION NOT DETECTED ($pre)"; fail=1; miss=1; }; done
  [ $miss = 1 ] || echo "detected: $(wc -l < "m$n.diff") lines differ"
}
rm -f f16b.*.out f16b.*.ok
f16b_mutate 240 cvtint core2 "half to unsigned saturates negative values to 0" "cvt_512_epu16 cvt_128_epu32 cvtt_512_epu64 sc_u32"
f16b_mutate 241 cvtint core2 "embedded rounding of half to int is nearest" "r1_epi16 r2_epu32 r3_epi64 sc2_i32"
f16b_mutate 242 cvtint core2 "integer to half without the clamp" "h128_epi64 h512r1_epi64"
f16b_mutate 243 cvtint core2 "integer to half ignores the rounding mode" "h512r1_epi16 h128_epu32-ru h512r3_epi64 s1_i32"
f16b_mutate 244 cvtfp core2 "double to half through float" "hpd512-rn hpds-rn hpd128-ru"
f16b_mutate 245 cvtfp core2 "double to half ignores MXCSR.DAZ" "hpd512-ru-daz"
f16b_mutate 246 cvtfp core2 "float to half ignores embedded rounding" "hps512r1 hpss2"
f16b_mutate 247 cmp core2 "scalar compare predicate reduced to 3 bits" "sh_8 shm_12 comi_13"
opt=f512 f16b_mutate 138 cmp core2 "fpclass misses denormals (lowerF512Special)" "c512_0x20 csh_0x20"
f16b_mutate 250 complex core2 "conjugate forms swapped" "mul128 cmul512 adds"
f16b_mutate 251 complex core2 "complex product adds +0" "mul512-rn muls"
f16b_mutate 252 complex core2 "masked complex pairs come from a" "mulm256 add3512"
f16b_mutate 253 caststrict haswell "strict integer casts and arithmetic on half are left to LLVM" "v_u32-rd"
echo "== mutation 254: integer casts to half are left to LLVM"
if [ "$LLVM_MAJOR" -gt 19 ]; then echo "SKIP (only LLVM 18 and 19 compile these casts wrongly)"
elif ! { [ -n "${SDE:-}" ] && [ -x "${SDE:-}" ]; }; then echo "SKIP (SDE unset)"
else
  for n in 0 254; do
    SWAROG_TARGET_CPU=ivybridge $CLANG -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-fp16b-mutation=$n \
      -O2 -w -mavx512fp16 -mavx512vl "$HERE/badactor4_unsigned.c" -o m254.bin -lm 2> m254.err || { echo "control FAILED (build)"; fail=1; break; }
    "$SDE" -ivb -- ./m254.bin > m254.out; rc=$?
    if [ $n = 0 ]; then [ $rc = 0 ] && echo "control: every value right (ok)" || { echo "control FAILED"; fail=1; }
    elif [ $rc != 0 ] && grep -q '^loop of' m254.out; then echo "detected: $(head -1 m254.out)"
    else echo "MUTATION NOT DETECTED"; fail=1; fi
  done
fi
echo "== mutation 255: vectors of half stay in inline asm"
for n in 0 255; do
  SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-fp16b-mutation=$n \
    -O2 -mavx512fp16 -mavx512vl -c "$HERE/badactor4_asm.c" -o m255.o 2> m255.err; rc=$?
  if [ $n = 0 ]; then [ $rc = 0 ] && echo "control: compiles (ok)" || { echo "control FAILED"; fail=1; }
  elif [ $rc != 0 ] && grep -qE "could(n.t| not) allocate" m255.err; then echo "detected: $(grep -m1 -oE "could(n.t| not) allocate.*" m255.err)"
  else echo "MUTATION NOT DETECTED"; fail=1; fi
done
echo "== mutation 256: strict rint of a half is a library call"
for n in 0 256; do
  SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-fp16b-mutation=$n \
    -O2 -w -frounding-math -fno-math-errno -DCASE=5 -mavx512fp16 -mavx512vl -c "$HERE/badactor5_half.c" -o m256.o || { echo "control FAILED (build)"; fail=1; break; }
  nm -u m256.o | grep -oE ' (rintf?|nearbyintf?)$' | sort -u | tr -d '\n' > m256.out
  if [ $n = 0 ]; then [ ! -s m256.out ] && echo "control: no call of rintf (ok)" || { echo "control FAILED"; fail=1; }
  elif [ -s m256.out ]; then echo "detected: calls$(cat m256.out)"; else echo "MUTATION NOT DETECTED"; fail=1; fi
done
echo "== mutation 257: sign operations on half are left to LLVM"
if [ "$LLVM_MAJOR" -gt 20 ]; then echo "SKIP (only LLVM 16 to 20 compute them through float)"
else
  for n in 0 257; do
    SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-fp16b-mutation=$n \
      -O2 -w -mavx512fp16 -mavx512vl -mavx512bw "$HERE/badactor6_moves.c" -o m257.bin -lm || { echo "control FAILED (build)"; fail=1; break; }
    ./m257.bin > m257.out; rc=$?
    if [ $n = 0 ]; then [ $rc = 0 ] && echo "control: every bit kept (ok)" || { echo "control FAILED"; fail=1; }
    elif [ $rc != 0 ] && grep -q '^neg: ' m257.out; then echo "detected: $(head -1 m257.out)"
    else echo "MUTATION NOT DETECTED"; fail=1; fi
  done
fi
