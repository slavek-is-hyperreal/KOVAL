#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Builds test/amx_hw.c: one program with the AMX tests both native and lowered, for a real processor with AMX.
#   amx-hardware.sh <plugin> <output directory> [clang]
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
PLUGIN=$1 OUT=$2 CLANG=${3:-clang-18}
mkdir -p "$OUT"
FE="-O2 -mamx-tile -mamx-int8 -Wall -Wno-unused-function"
$CLANG $FE -mamx-bf16 -mamx-fp16 -c "$HERE/amx_hw.c" -o "$OUT/hw.o"
for v in native:- x86_64:x86-64 haswell:haswell avx512:skylake-avx512; do
  name=${v%:*} cpu=${v#*:} pass=""
  [ "$cpu" = - ] || pass="-fpass-plugin=$PLUGIN"
  SWAROG_TARGET_CPU=${cpu#-} $CLANG $FE $pass -Dmain=tiles_$name -c "$HERE/amx_tiles.c" -o "$OUT/tiles-$name.o"
  SWAROG_TARGET_CPU=${cpu#-} $CLANG $FE -mamx-bf16 -mamx-fp16 $pass -Dmain=fp_$name -c "$HERE/amx_fp.c" -o "$OUT/fp-$name.o"
  SWAROG_TARGET_CPU=${cpu#-} $CLANG $FE -mamx-bf16 -mamx-fp16 $pass -DNANBITS -Dmain=bits_$name -c "$HERE/amx_fp.c" -o "$OUT/bits-$name.o"
  SWAROG_TARGET_CPU=${cpu#-} $CLANG $FE $pass -Dmain=fault_$name -c "$HERE/amx_fault.c" -o "$OUT/fault-$name.o"
done
$CLANG "$OUT"/hw.o "$OUT"/tiles-*.o "$OUT"/fp-*.o "$OUT"/bits-*.o "$OUT"/fault-*.o -o "$OUT/amx-hw"
