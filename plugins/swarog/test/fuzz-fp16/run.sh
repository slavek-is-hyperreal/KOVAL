#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# run.sh <first seed> <last seed> [iterations, default 96]: random AVX512-FP16 programs, the lowered builds against a native one.
# Env: LLVM_BIN, LLVM_MAJOR, PLUGIN   the clang and plugin under test, as in run-tests.sh
#      ORACLE_CLANG   clang for the native build (default: $LLVM_BIN/clang); LLVM 23 is the one tried
#      SDE            Intel SDE: runs the native build where this processor lacks AVX512-FP16, and a lowered build
#                     for a CPU this processor cannot run
#      M32=1   i386 builds too (pentium-m), compared with the same native x86-64 results; needs the 32-bit
#              runtime libraries of the other -m32 tests
#      JOBS (2)  WORK (scratch directory)  RUNGS ("cpu:-O2 cpu:-O3 ...")
#      NATOPT  optimization of the native build (default -O2); -O0 for seeds on which LLVM stops ("Cannot select")
#      FUZZ_SKIP="4.2"   leaves out operations with an open finding (see gen.py)
# Even seeds hold constants, which compilers fold in round to nearest: they run in the default MXCSR only.
# Prints the problems and a tally. Exit 1: a difference, a crash, a hang or a failed build.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); export ROOT=$(cd "$HERE/../.." && pwd); . "$HERE/../llvm-env.sh"; llvm_env_check || exit 2
export HERE CLANG PLUGIN ORACLE_CLANG=${ORACLE_CLANG:-$CLANG} IT=${3:-96} NK=12 SDE=${SDE:-}
export WORK=${WORK:-${TMPDIR:-/tmp}/swarog-fuzz16}; mkdir -p "$WORK"; ulimit -c 0
export F="-mavx512fp16 -mavx512bw -mavx512dq -mavx512vl -mavx512f -mavx512bf16 -mfma -mf16c -ffp-contract=off -fno-math-errno -w"
export RUNGS=${RUNGS:-"core2:-O2 haswell:-O2 ivybridge:-O3 x86-64:-O1 skylake-avx512:-O2"}
has() { grep -qw "$1" /proc/cpuinfo; }
export NATRUN=""; has avx512_fp16 || { [ -x "$SDE" ] || { echo "no AVX512-FP16 on this processor and no SDE"; exit 2; }; NATRUN="$SDE -spr --"; }
export RUN2=""; has avx2 || RUN2="$SDE -hsw --"
export RUN5=""; has avx512vl || RUN5="$SDE -skx --"
"$ORACLE_CLANG" -O2 -DRUN -c "$HERE/main.c" -o "$WORK/run.o" && "$ORACLE_CLANG" -O2 "$HERE/main.c" -o "$WORK/cmp" || exit 2
export NATOPT=${NATOPT:--O2}
export M32=${M32:-0} L32=/usr/lib32; M="-m32 -ffreestanding"
if [ "$M32" = 1 ]; then "$ORACLE_CLANG" -O2 $M -msse2 -DRUN -c "$HERE/main.c" -o "$WORK/run32.o" && "$ORACLE_CLANG" -m32 -c "$HERE/../start32.s" -o "$WORK/start32.o" || exit 2; RUNGS="$RUNGS pentium-m:-O2 pentium-m:-O0"; fi
low() { local cpu=$1; shift; SWAROG_TARGET_CPU=$cpu timeout 600 "$CLANG" -fpass-plugin="$PLUGIN" $F -DPFX=cur_ "$@"; }
one() {
  local seed=$1 d="$WORK/$1" r cpu o md q run; mkdir -p "$d"; cd "$d" || return
  rm -f ./*.x ./*.o ./*.out
  python3 -I "$HERE/gen.py" "$seed" "$NK" k.c || { echo "seed $seed: PROBLEM generator"; return; }
  timeout 600 "$ORACLE_CLANG" $NATOPT $F -DPFX=cur_ -c k.c -o n.o 2> n.err && "$ORACLE_CLANG" ../run.o n.o -o n.x -lm || { echo "seed $seed: SKIPPED, the native compiler fails: $(grep -m1 error n.err)"; return; }
  low core2 -O0 -c k.c -o r.o 2> r.err && "$ORACLE_CLANG" ../run.o r.o -o r.x -lm || { echo "seed $seed: PROBLEM reference build: $(grep -m1 -E 'error|swarog' r.err)"; return; }
  for md in 0 1; do
    [ $md = 1 ] && [ $((seed % 2)) = 0 ] && continue
    timeout 600 $NATRUN ./n.x "$NK" "$IT" $md n.out && timeout 600 ./r.x "$NK" "$IT" $md r.out || { echo "seed $seed mode $md: PROBLEM native or reference run"; return; }
    for r in $RUNGS; do
      cpu=${r%%:*} o=${r#*:} run=""
      case $cpu in haswell|broadwell|skylake) run=$RUN2;; *avx512|icelake*|cascadelake) run=$RUN5;; esac
      [ -f "l.$cpu$o.x" ] || { low $cpu $o $([ $cpu = pentium-m ] && echo -m32 -ffreestanding) -c k.c -o l.o 2> l.err && link $cpu "l.$cpu$o.x"; } || { echo "seed $seed $r: PROBLEM build: $(grep -m1 -E 'error|swarog' l.err)"; continue; }
      timeout 600 $run "./l.$cpu$o.x" "$NK" "$IT" $md l.out || { echo "seed $seed $r mode $md: PROBLEM exit $?"; continue; }
      if ../cmp n.out r.out l.out > cmp.out; then echo ok; else echo "seed $seed $r mode $md: PROBLEM difference"; head -8 cmp.out; fi
    done
  done
  rm -f ./*.out ./*.x ./*.o
}
link() {
  if [ "$1" = pentium-m ]; then ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 ../run32.o l.o ../start32.o $L32/libc.so.6 $L32/libm.so.6 $L32/libgcc_s.so.1 -o "$2"
  else "$ORACLE_CLANG" ../run.o l.o -o "$2" -lm; fi
}
export -f low link one
seq "$1" "$2" | xargs -P "${JOBS:-2}" -I{} bash -c 'one {}' > "$WORK/result"
grep -v '^ok$' "$WORK/result"
ok=$(grep -c '^ok$' "$WORK/result"); bad=$(grep -c PROBLEM "$WORK/result"); echo "fuzz-fp16: $ok runs without a difference, $bad problems"
[ "$bad" = 0 ] && [ "$ok" -gt 0 ]
