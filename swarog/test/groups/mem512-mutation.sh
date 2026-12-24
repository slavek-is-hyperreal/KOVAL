# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations of group mem512 (-swarog-debug-mem512-mutation=180..189). Sourced by run-mutation.sh;
# a mutation that is not detected sets fail=1. The program of the equivalence test, lowered for the
# given CPU, must then differ from the oracle: this processor where it has AVX-512 F, DQ and VL,
# else Intel SDE.
m5_oracle() { # binary out
  if grep -qw avx512dq /proc/cpuinfo && grep -qw avx512vl /proc/cpuinfo; then "./$1" > "$2"
  else "$SDE" -skx -- "./$1" > "$2"; fi
}
m5_run() { # cpu binary out: a CPU above this processor runs under SDE
  case $1 in
    haswell) if grep -qw avx2 /proc/cpuinfo && grep -qw fma /proc/cpuinfo; then "./$2" > "$3"; else "$SDE" -hsw -- "./$2" > "$3"; fi ;;
    *) "./$2" > "$3" ;;
  esac
}
m5_mutate() { # number name defines (-DONLY_*: both builds; others: the oracle only) cpu description "line prefixes that must differ"
  local n=$1 name=mem512_$2 def=$3 cpu=$4
  local flags="-mavx512f -mavx512vl -mavx512dq"
  case $def in -DONLY_*) flags="$flags $def" ;; esac
  echo "== mutation $n: $5"
  if ! { grep -qw avx512dq /proc/cpuinfo || { [ -n "${SDE:-}" ] && [ -x "${SDE:-}" ]; }; }; then echo "SKIP (no AVX-512 and SDE unset)"; return; fi
  if ! { $CLANG -O2 $flags $def "$HERE/$name.c" -o "m$n.oracle" && m5_oracle "m$n.oracle" "m$n.oracle.out" &&
         $CLANG -O2 $flags -Xclang -disable-llvm-passes -emit-llvm -c "$HERE/$name.c" -o "m$n.bc"; }; then
    echo "control FAILED (build)"; fail=1; return; fi
  local which rc
  for which in 0 $n; do
    SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "-swarog-debug-${opt:-mem512}-mutation=$which" \
      "m$n.bc" -o "m$n.$which.bc" 2> "m$n.err" && $CLANG -O2 "m$n.$which.bc" -o "m$n.$which.bin" 2>> "m$n.err" ||
      { echo "control FAILED (lowered)"; fail=1; return; }
    m5_run $cpu "m$n.$which.bin" "m$n.$which.out" 2> /dev/null; rc=$?
    if [ $which = 0 ]; then
      [ $rc = 0 ] && cmp -s "m$n.oracle.out" "m$n.0.out" && echo "control: equals the oracle (ok)" || { echo "control FAILED"; fail=1; return; }
    fi
  done
  # a mutant may also die (an element that must not be touched); else every listed family differs
  if [ $rc -ge 128 ]; then echo "detected: the mutant was killed (status $rc)"; return; fi
  local pre miss=0
  diff "m$n.oracle.out" "m$n.$n.out" | grep '^>' > "m$n.diff"
  for pre in $6; do grep -q "^> $pre" "m$n.diff" || { echo "MUTATION NOT DETECTED ($pre)"; fail=1; miss=1; }; done
  [ $miss = 1 ] || echo "detected: $(wc -l < "m$n.diff") lines differ"
}
m5_mutate 180 gs "" core2 "gather ignores the mask" "g_"
m5_mutate 181 gs "" core2 "gather: dword indices zero extended" "g_dpd g_siv4sf"
m5_mutate 180 gs "-DONLY_SCATTER" core2 "scatter ignores the mask" "s_"
m5_mutate 181 gs "-DONLY_SCATTER" core2 "scatter: dword indices zero extended" "s_dps s_siv4sf"
m5_mutate 182 gs "" core2 "scatter from the highest element down" "s_dps s_raw_siv2di s_qpq"
m5_mutate 183 gs "" core2 "masked gather gives zero, not the source" "g_dpd g_raw_div4si"
m5_mutate 184 half "" core2 "masked half conversions ignore the source" "ph512m ph256m ph128m psrm"
m5_mutate 185 fmarc "-DFMA_ASM_ORACLE" core2 "integer fma: embedded rounding is nearest" "fmadd_ps_9 fmsub_pd_10 fmaddsub_ps_11 fnmadd_sd"
m5_mutate 186 fmarc "-DFMA_ASM_ORACLE" core2 "integer fma ignores FTZ" "fmadd_ps fmadd_pd"
m5_mutate 187 fmarc "-DFMA_ASM_ORACLE" core2 "integer fma ignores DAZ" "fmadd_ps fmadd_pd"
m5_mutate 188 fmarc "-DFMA_ASM_ORACLE" haswell "hardware fma: embedded rounding not set" "fmadd_ps_9 fmsub_pd_10 fnmsub_ss"
m5_mutate 189 fmarc "-DFMA_ASM_ORACLE" haswell "hardware fma: MXCSR not restored" "fmadd_ps_9"
# the int64 conversions by name share their code with float512: its mutation 131 (rounding nearest)
opt=f512 m5_mutate 131 cvt64 "-DCVT_ASM_ORACLE" core2 "int64 to float ignores MXCSR.RC" "s2d-rd u4d-ru s4f-rz"
# constant operands have no mutation in the pass: deliberate errors from outside, through run-tests.sh
echo "== deliberate errors for mem512/const and the comparison loop of run-tests.sh"
WORK=$WORK/selftest "$HERE/run-tests-selftest.sh" || fail=1
