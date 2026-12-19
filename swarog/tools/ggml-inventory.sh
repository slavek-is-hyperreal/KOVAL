#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Compile the ggml CPU backend sources of a llama.cpp checkout with the AVX2
# front end flags and count the remaining llvm.x86.* intrinsic call sites.
# Usage: ggml-inventory.sh <llama.cpp dir> <out dir>
# Env: CLANG / CLANGXX (default clang-18 / clang++-18; use the LLVM the plugin is built for)
set -eu
R=$1; OUT=$2; mkdir -p "$OUT"
INC="-I$R/ggml/include -I$R/ggml/src -I$R/ggml/src/ggml-cpu -I$R/ggml/src/ggml-cpu/llamafile"
DEF="-DGGML_USE_CPU -D_GNU_SOURCE -DGGML_VERSION=\"0\" -DGGML_COMMIT=\"x\" -DGGML_AVX2 -DGGML_FMA -DGGML_F16C -DGGML_AVX -DGGML_SSE42"
FE="-O2 -mavx2 -mfma -mf16c -msse4.2 -mbmi2 -S -emit-llvm"
for f in ggml-cpu.c quants.c arch/x86/quants.c arch/x86/repack.cpp arch/x86/cpu-feats.cpp \
         ggml-cpu.cpp ops.cpp vec.cpp binary-ops.cpp unary-ops.cpp repack.cpp traits.cpp llamafile/sgemm.cpp; do
  o="$OUT/$(echo "$f" | tr / _).ll"
  case $f in *.cpp) cc=${CLANGXX:-clang++-18}; std=-std=c++17;; *) cc=${CLANG:-clang-18}; std=;; esac
  $cc $std $FE $INC $DEF "$R/ggml/src/ggml-cpu/$f" -o "$o" 2> "$o.err" || echo "FAILED $f"
done
for ll in "$OUT"/*.ll; do
  grep -o 'call [^@]*@llvm\.x86[a-z0-9._]*\|invoke [^@]*@llvm\.x86[a-z0-9._]*' "$ll" | sed 's/.*@//' | sed "s|^|$(basename "$ll") |"
done > "$OUT/calls.txt"
awk '{c[$2]++} END {for (k in c) print c[k], k}' "$OUT/calls.txt" | sort -k2 > "$OUT/summary.txt"
cat "$OUT/summary.txt"
