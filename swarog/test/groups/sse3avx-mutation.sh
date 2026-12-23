# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations of group sse3avx. Sourced by run-mutation.sh; a mutation that is not detected sets fail=1.

echo "== mutations 100-119: SSE3, SSSE3 (MMX) and AVX lowerings"
# vdpps of two NaNs: AMD returns another payload than Intel, whose order the lowering follows
if grep -q GenuineIntel /proc/cpuinfo 2> /dev/null; then s3a_lines() { cat; }; else s3a_lines() { grep -v '^dp_ps256_nan '; }; fi
s3a_run() { # options of the pass...: 0 if the lowered x86-64 program equals the instructions
  local a args=()
  for a in "$@"; do args+=(-mllvm "$a"); done
  SWAROG_TARGET_CPU=x86-64 $CLANG -O2 -mavx -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" "${args[@]}" \
    "$HERE/sse3avx_equiv.c" -o s3a.bin 2> s3a.err || return 2
  { timeout 300 ./s3a.bin; } 2> /dev/null | s3a_lines > s3a.out
  cmp -s s3a.oracle.out s3a.out
}
if [ -n "${SDE:-}" ] && [ -x "$SDE" ]; then s3a_oracle() { "$SDE" -hsw -- ./s3a.oracle; }
elif grep -q -w avx /proc/cpuinfo 2> /dev/null; then s3a_oracle() { ./s3a.oracle; }
else s3a_oracle() { return 99; }; fi
if $CLANG -O2 -mavx "$HERE/sse3avx_equiv.c" -o s3a.oracle 2> s3a.err && s3a_oracle | s3a_lines > s3a.oracle.out && [ -s s3a.oracle.out ]; then
  if s3a_run; then echo "sse3avx control: x86-64 lowering equals the oracle (ok)"; else echo "control FAILED: sse3avx"; fail=1; fi
  # clang 20 and later write the MMX functions with SSE operations: the MMX lowerings are not called
  $CLANG -O1 -mavx -S -emit-llvm "$HERE/sse3avx_equiv.c" -o s3a.ll 2>> s3a.err
  s3a_mmx=0; grep -q 'call .*@llvm\.x86\.ssse3\.pshuf\.b(' s3a.ll && s3a_mmx=1
  for m in "100 hadd_ps" "101 addsub_ps" "102 maskmov_ps" "103 maskmov_ps" "104 permilvar_pd" "105 vtest_ps256" \
           "106 vtest_ps" "107 cvttpd2dq256" "108 shuffle_pi8" "109 dp_ps256_nan" \
           "110 blendv256" "111 movmsk_ps256" "112 lddqu128" "113 rcp256" "114 rsqrt256" "115 abs_pi8" \
           "116 sign_pi8" "117 maddubs_pi16" "118 mulhrs_pi16" "119 alignr_pi8"; do
    read -r n line <<<"$m"
    if [ $n = 109 ] && ! grep -q GenuineIntel /proc/cpuinfo 2> /dev/null; then
      echo "mutation 109 SKIPPED (changes NaN payloads only, and this CPU is not the Intel order)"; continue; fi
    case $line in *_pi8|*_pi16) if [ $s3a_mmx = 0 ]; then
      echo "mutation $n SKIPPED (this clang emits no MMX intrinsic for $line)"; continue; fi ;; esac
    s3a_run -swarog-debug-sse3avx-mutation=$n; rc=$?
    # the first line that differs or is missing (a mutated load or store may fault)
    first=$(diff s3a.oracle.out s3a.out | sed -n 's/^< \([^ ]*\).*/\1/p' | head -1)
    if [ $rc = 1 ] && [ "$first" = "$line" ]; then echo "detected ($n): $first differs"
    else echo "MUTATION NOT DETECTED ($n): rc=$rc, first difference '$first', expected '$line'"; fail=1; fi
  done
else echo "== mutations 100-119 SKIPPED (no AVX oracle)"; fi
