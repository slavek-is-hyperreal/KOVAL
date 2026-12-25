#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# run.sh <first seed> <last seed> [iterations, default 150]: random programs, the lowered builds against a native one.
# Env: LLVM_BIN, LLVM_MAJOR, PLUGIN   the clang and plugin under test, as in run-tests.sh
#      ORACLE_CLANG   clang for the native build (default: $LLVM_BIN/clang). Must be LLVM 23: the native builds of
#                     18 and 19 crash on some of these programs or change values
#      SDE            Intel SDE; used where this processor lacks AVX512_BF16 (all three builds then run on it)
#      M32=1          i386 programs too (needs the 32-bit runtime libraries of the other -m32 tests)
#      JOBS           parallel seeds (default 2)   WORK   scratch directory   RUNGS   "cpu:-O2 cpu:-O3 ..."
# The sierraforest rung (AVX-NE-CONVERT) needs SDE on a processor without those instructions.
# Prints one line per problem and a tally. Exit 1: a difference, a crash, a hang or a failed build.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); export ROOT=$(cd "$HERE/../.." && pwd); . "$HERE/../llvm-env.sh"; llvm_env_check || exit 2
export HERE CLANG PLUGIN ORACLE_CLANG=${ORACLE_CLANG:-$CLANG} M32=${M32:-0} IT=${3:-150} NK=40 L32=/usr/lib32
export WORK=${WORK:-${TMPDIR:-/tmp}/swarog-fuzz}; mkdir -p "$WORK"; ulimit -c 0
export F="-mavx512f -mavx512bw -mavx512dq -mavx512vl -mavx512bf16 -mavx2 -mfma -mf16c -ffp-contract=off -w"
export RUNGS=${RUNGS:-"core2:-O2 haswell:-O2 ivybridge:-O3 skylake-avx512:-O2 x86-64:-O1 sierraforest:-O2"} RUN=""
if ! grep -qw avx512_bf16 /proc/cpuinfo; then
  [ -x "${SDE:-}" ] || { echo "no AVX512_BF16 on this processor and no SDE"; exit 2; }
  RUN="$SDE -future --"; [ "$M32" = 0 ] || { echo "M32=1 needs AVX512_BF16 hardware"; exit 2; }
fi
"$ORACLE_CLANG" -O2 -c "$HERE/main.c" -o "$WORK/main.o" || exit 2
if [ "$M32" = 1 ]; then
  "$ORACLE_CLANG" -O2 -m32 -msse2 -ffreestanding -c "$HERE/main.c" -o "$WORK/main32.o" &&
    "$ORACLE_CLANG" -m32 -c "$HERE/../start32.s" -o "$WORK/start32.o" || exit 2
fi
low() { local cpu=$1; shift; SWAROG_TARGET_CPU=$cpu timeout 300 "$CLANG" -fpass-plugin="$PLUGIN" $F "$@"; }
one() {
  local seed=$1 d="$WORK/$1" m M rungs r cpu o md q; mkdir -p "$d"; cd "$d" || return
  python3 -I "$HERE/gen.py" "$seed" "$NK" k.c || { echo "seed $seed: PROBLEM generator"; return; }
  for m in 64 32; do
    M=""; rungs=$RUNGS
    if [ $m = 32 ]; then [ "$M32" = 1 ] || continue; M="-m32 -ffreestanding"; rungs="pentium-m:-O2 haswell:-O3"; fi
    timeout 300 "$ORACLE_CLANG" -O2 $M $F -DPFX=nat_ -c k.c -o n.o 2> n.err || { echo "seed $seed m$m: PROBLEM native build: $(grep -m1 error n.err)"; continue; }
    low core2 -O0 $M -DPFX=ref_ -c k.c -o r.o 2> r.err || { echo "seed $seed m$m: PROBLEM reference build: $(grep -m1 -E 'error|swarog' r.err)"; continue; }
    for r in $rungs; do
      cpu=${r%%:*} o=${r#*:}
      low $cpu $o $M -DPFX=low_ -c k.c -o l.o 2> l.err || { echo "seed $seed m$m $r: PROBLEM build: $(grep -m1 -E 'error|swarog' l.err)"; continue; }
      if [ $m = 64 ]; then "$ORACLE_CLANG" ../main.o n.o r.o l.o -o x -lm
      else ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 ../main32.o n.o r.o l.o ../start32.o $L32/libc.so.6 $L32/libm.so.6 $L32/libgcc_s.so.1 -o x; fi ||
        { echo "seed $seed m$m $r: PROBLEM link"; continue; }
      for md in 0 1; do
        # even seeds hold constants, which a compiler may fold in round to nearest: default MXCSR only
        [ $md = 1 ] && [ $((seed % 2)) = 0 ] && continue
        # sierraforest code holds AVX-NE-CONVERT instructions: under SDE where the processor lacks them
        local R=$RUN
        if [ $cpu = sierraforest ] && [ -z "$R" ] && ! grep -qw avx_ne_convert /proc/cpuinfo; then
          [ -x "${SDE:-}" ] || continue
          R="$SDE -future --"
        fi
        timeout 300 $R ./x "$NK" "$IT" $md > out 2>&1; q=$?
        if [ $q = 0 ]; then echo "ok"; else echo "seed $seed m$m $r mode $md: PROBLEM exit $q"; grep -E "DIFF|CSR" out | head -5; fi
      done
    done
  done
}
export -f low one
seq "$1" "$2" | xargs -P "${JOBS:-2}" -I{} bash -c 'one {}' > "$WORK/result"
grep -v '^ok$' "$WORK/result"
ok=$(grep -c '^ok$' "$WORK/result"); bad=$(grep -c PROBLEM "$WORK/result"); echo "fuzz-bf16: $ok runs without a difference, $bad problems"
[ "$bad" = 0 ] && [ "$ok" -gt 0 ]
