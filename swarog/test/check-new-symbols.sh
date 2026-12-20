#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# check-new-symbols.sh <native.o> <lowered.o>
# The lowering must not make an object depend on a library function that the native build of
# the same source does not need (libm floorf / roundevenf / fmaf, compiler-rt __extendhfsf2,
# ...): prints every such undefined symbol, exit 1 if there is one. The memory functions that
# any compiler may call in freestanding code, and the GOT of 32-bit PIC code, are allowed.
set -u
und() { nm --undefined-only "$1" | awk '{print $NF}' | sort -u; }
for f in "$1" "$2"; do nm "$f" > /dev/null 2>&1 || { echo "cannot read $f"; exit 2; }; done
new=$(comm -13 <(und "$1") <(und "$2") | grep -v -x -E 'memcpy|memmove|memset|memcmp|bcmp|_GLOBAL_OFFSET_TABLE_')
[ -z "$new" ] && exit 0
echo "undefined symbols that the native build does not have:" $new
exit 1
