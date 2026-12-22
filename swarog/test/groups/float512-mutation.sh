# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations of group float512. Sourced by run-mutation.sh; a mutation that is not detected sets fail=1.
# 130-139 (-swarog-debug-f512-mutation): per algorithm one deliberate bug; the program of its
# equivalence test, lowered for core2, must then differ from the SDE oracle.
f512_mutate() { # number name flags chip
  local n=$1 name=float512_$2 flags=$3 chip=$4
  echo "== mutation $n: $5"
  if [ -z "${SDE:-}" ] || [ ! -x "$SDE" ]; then echo "SKIP (SDE unset)"; return; fi
  if ! { $CLANG -O2 $flags "$HERE/$name.c" -o "m$n.oracle" &&
         prlimit --core=0 "$SDE" "$chip" -- "./m$n.oracle" > "m$n.oracle.out" &&
         $CLANG -O2 $flags -Xclang -disable-llvm-passes -emit-llvm -c "$HERE/$name.c" -o "m$n.bc"; }; then
    echo "control FAILED (build)"; fail=1; return; fi
  local which
  for which in 0 $n; do
    SWAROG_TARGET_CPU=core2 $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower -swarog-debug-f512-mutation=$which \
      "m$n.bc" -o "m$n.$which.bc" 2> "m$n.err" && $CLANG -O2 "m$n.$which.bc" -o "m$n.$which.bin" 2>> "m$n.err" &&
      prlimit --core=0 "$SDE" -mrm -- "./m$n.$which.bin" > "m$n.$which.out" || { echo "control FAILED (lowered)"; fail=1; return; }
    if [ $which = 0 ]; then
      cmp -s "m$n.oracle.out" "m$n.0.out" && echo "control: equals the oracle (ok)" || { echo "control FAILED"; fail=1; return; }
    fi
  done
  # every listed operation family must have a differing line
  local pre miss=0
  diff "m$n.oracle.out" "m$n.$n.out" | grep '^>' > "m$n.diff"
  for pre in $6; do grep -q "^> $pre" "m$n.diff" || { echo "MUTATION NOT DETECTED ($pre)"; fail=1; miss=1; }; done
  [ $miss = 1 ] || echo "detected: $(wc -l < "m$n.diff") lines differ"
}
F512="-mavx512f -mavx512vl -mavx512dq"
f512_mutate 130 ps2ph "-mf16c" -ivb "vcvtps2ph ignores DAZ with a directed immediate" "imm"
f512_mutate 131 u2f "$F512 -mavx512fp16" -spr "unsigned conversions keep -0" "u32 u64"
f512_mutate 132 fmahalf "-mavx512fp16 -mavx512vl -mavx512bw" -spr "half fma ignores MXCSR.RC" "fm"
f512_mutate 133 arith "$F512" -skx "embedded rounding not set" "add_ sqrt_"
f512_mutate 134 arith "$F512" -skx "MXCSR not restored" "add_"
f512_mutate 135 cvt "$F512" -skx "float to integer range one bit too narrow" "cvt"
f512_mutate 135 arith "$F512" -skx "compare predicate reduced to imm[2:0]" "cmp_ comi_"
f512_mutate 136 special "$F512" -skx "rndscale ignores the scale" "rndscale reduce"
f512_mutate 137 special "$F512" -skx "scalef ignores FTZ" "scalef"
f512_mutate 138 special "$F512" -skx "range does not order -0 below +0" "range fpclass fixupimm"
f512_mutate 139 special "$F512" -skx "getmant interval [1/2,2) with the wrong exponent parity" "getmant getexp"
f512_mutate 131 cvt "$F512" -skx "int to float ignores the embedded rounding" "cvtepi cvtepu"
f512_mutate 139 rcp14 "$F512" -skx "rcp14/rsqrt14 use the neighbouring table entry" "rcp14 rsqrt14"
