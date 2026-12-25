#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# bf16-loops.sh <clang and options...>: prints how many of the three loops of bf16_loops.c end up
# vectorized (a vectorizer remark, or the copy turned into one memcpy). Used by group bf16.
HERE=$(dirname "$0"); O="-O2 -ffast-math -fno-unroll-loops"
v=$("$@" $O -Rpass=loop-vectorize -c "$HERE/bf16_loops.c" -o bf16_loops.o 2>&1 | grep -c 'remark: vectorized loop')
m=$("$@" $O -S -emit-llvm "$HERE/bf16_loops.c" -o - | grep -c 'call void @llvm\.memcpy')
echo $((v + m))
