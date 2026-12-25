#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
# build-plugin.sh <llvm-major> <out-dir>   builds plugins/swarog/lib/SWARogLower.cpp against that LLVM.
# Env: LLVM_DIR (cmake dir, default /usr/lib/llvm-<major>/lib/cmake/llvm)
set -eu
M=${1:?llvm major}; OUT=${2:?out dir}
HERE=$(cd "$(dirname "$0")" && pwd)
LLVM_DIR=${LLVM_DIR:-/usr/lib/llvm-$M/lib/cmake/llvm}
cmake -S "$HERE/.." -B "$OUT" -G Ninja -DCMAKE_BUILD_TYPE=Release -DLLVM_DIR="$LLVM_DIR" >/dev/null
cmake --build "$OUT" --target SWARogLower
echo "plugin: $OUT/SWARogLower.so"
