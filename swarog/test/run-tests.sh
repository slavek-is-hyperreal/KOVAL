#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Equivalence test matrix: native AVX2 under Intel SDE (oracle) versus the same
# source lowered by the SWARog pass for lower CPUs. Prints PASS/FAIL per test
# per rung.
#
# Env: PLUGIN (default ../build/SWARogLower.so), SDE, WORK (scratch dir),
#      CLANG (default clang-18)
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
PLUGIN=${PLUGIN:-/vectorlegis_ssd_pool/KOVAL-scratch/swarog-proto/build/SWARogLower.so}
SDE=${SDE:-/vectorlegis_ssd_pool/toolchains/sde/sde-external-10.17.0-2026-12-02-lin/sde64}
WORK=${WORK:-/vectorlegis_ssd_pool/KOVAL-scratch/swarog-proto/t}
CLANG=${CLANG:-clang-18}
export TMPDIR=${TMPDIR:-/vectorlegis_ssd_pool/KOVAL-scratch/tmp}
mkdir -p "$WORK"; cd "$WORK" || exit 2
SRC=$HERE/swarog_equiv.c
FE="-mavx2 -mfma -mf16c -Wall -Wno-unused-function"

SDE32=${SDE32:-${SDE%64}}
sde() { local chip=$1; shift; prlimit --core=0 "$SDE" "$chip" -- "$@"; }
sde32() { local chip=$1; shift; prlimit --core=0 "$SDE32" "$chip" -- "$@"; }

echo "== oracle: native AVX2 (-O2) under sde -hsw"
$CLANG -O2 $FE "$SRC" -o oracle -lm || exit 2
sde -hsw ./oracle > oracle.out 2> oracle.err || { echo "oracle failed"; cat oracle.err; exit 2; }
wc -l < oracle.out

# rung name | cpu | clang extra flags | run mode (sde chip or "native")
RUNGS=(
 "ivb-O2|ivybridge|-O2|-ivb"
 "ivb-O0|ivybridge|-O0|-ivb"
 "ivb-native|ivybridge|-O2|native"
 "x86-64-O2|x86-64|-O2|-p4p"
 "x86-64-O0|x86-64|-O0|-p4p"
 "pentium-m-m32|pentium-m|-O2 -m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H|-p4"
 "pentium-m-m32-nat|pentium-m|-O2 -m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H|native"
)
declare -A RES
rungs_used=()
for R in "${RUNGS[@]}"; do
  IFS='|' read -r name cpu flags mode <<<"$R"
  rungs_used+=("$name")
  if [[ "$flags" == *-m32* ]]; then
    # 32-bit: no 32-bit libc development files on the host; compile, then link
    # by hand against the 32-bit runtime libraries with our own _start.
    if ! SWAROG_TARGET_CPU=$cpu $CLANG $flags $FE -fpass-plugin=$PLUGIN -c "$SRC" -o "$name.o" 2> "$name.err" ||
       ! $CLANG -m32 -c "$HERE/start32.s" -o start32.o 2>> "$name.err" ||
       ! ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 "$name.o" start32.o \
            /usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o "$name.bin" 2>> "$name.err"; then
      echo "$name: BUILD FAIL"; head -5 "$name.err"; continue
    fi
  elif ! SWAROG_TARGET_CPU=$cpu $CLANG $flags $FE -fpass-plugin=$PLUGIN "$SRC" -o "$name.bin" -lm 2> "$name.err"; then
    echo "$name: COMPILE FAIL"; head -5 "$name.err"; continue
  fi
  if [ "$mode" = native ]; then prlimit --core=0 ./"$name.bin" > "$name.out" 2> "$name.rerr"
  elif [[ "$flags" == *-m32* ]]; then sde32 "$mode" ./"$name.bin" > "$name.out" 2> "$name.rerr"
  else sde "$mode" ./"$name.bin" > "$name.out" 2> "$name.rerr"; fi
  echo "$name: exit=$? lines=$(wc -l < "$name.out")"
done

echo
printf '%-26s' test; for n in "${rungs_used[@]}"; do printf ' %-12s' "$n"; done; echo
fails=0; total=0
while read -r t h; do
  printf '%-26s' "$t"
  for n in "${rungs_used[@]}"; do
    if [ ! -s "$n.out" ]; then printf ' %-12s' "-"; continue; fi
    total=$((total+1))
    got=$(grep "^$t " "$n.out" | cut -d' ' -f2)
    if [ "$got" = "$h" ]; then printf ' %-12s' PASS; else printf ' %-12s' FAIL; fails=$((fails+1)); fi
  done; echo
done < oracle.out
echo; echo "checks: $total, failures: $fails"
[ $fails -eq 0 ]
