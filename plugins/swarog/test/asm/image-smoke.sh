#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# image-smoke.sh <swarog directory>: swarog-as as it is installed in the build image. A function in
# a .S file with BMI2 and MOVBE goes through every way a project has to an assembler; the result
# must hold neither. Run by plugins/c/build-c-image.sh inside the image.
set -euo pipefail
D=$1; T=$(mktemp -d); cd "$T"
cat > f.S <<'S'
	.text
	.globl f
f:	shlx %esi, %edi, %eax
	movbe %eax, -4(%rsp)
	mov -4(%rsp), %eax
	ret
	.section .note.GNU-stack,"",@progbits
S
printf 'unsigned f(unsigned, unsigned);\nint main(void) { return f(0x01020304, 4) != 0x40302010; }\n' > main.c
gcc -E -P f.S > f.s
export SWAROG_TARGET_CPU=x86-64 SWAROG_REPORT=$T
ordinary=$PATH
try() { # <name> <command...>: the command makes f.o
  rm -f f.o; "${@:2}"
  if objdump -d f.o | grep -qE 'shlx|movbe'; then echo "swarog-as: $1: not replaced" >&2; exit 1; fi
  gcc -o t main.c f.o && ./t || { echo "swarog-as: $1: wrong result" >&2; exit 1; }
  echo "swarog-as: $1: ok"
}
try "compiler wrapper" "$D/bin/cc" -c f.S -o f.o
PATH=$D/as:$ordinary
try "as" as --64 f.s -o f.o
try "gcc" gcc -c f.S -o f.o
try "gcc -pipe" gcc -pipe -c f.s -o f.o
ls "$T"/asm-*.json > /dev/null
rm -r "$T"
