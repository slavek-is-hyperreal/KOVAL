#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# image-smoke.sh <swarog directory> [report directory]: swarog-as as it is installed in the build
# image. A function in a .S file with BMI2 and MOVBE goes through every way a project has to an
# assembler; the result must hold neither. Run inside the image by plugins/c/build-c-image.sh and
# plugins/rust/swarog-rust-in-image.sh. In the Rust image the settings come from /run/ctl/env and the
# report directory is given; there is no compiler wrapper for C.
set -euo pipefail
D=$1; T=$(mktemp -d); R=${2:-$T}; cd "$T"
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
[ -n "${2:-}" ] || export SWAROG_TARGET_CPU=x86-64 SWAROG_REPORT=$T
ordinary=$PATH
try() { # <name> <command...>: the command makes f.o
  rm -f f.o; "${@:2}"
  if objdump -d f.o | grep -qE 'shlx|movbe'; then echo "swarog-as: $1: not replaced" >&2; exit 1; fi
  gcc -o t main.c f.o && ./t || { echo "swarog-as: $1: wrong result" >&2; exit 1; }
  echo "swarog-as: $1: ok"
}
[ -n "${2:-}" ] || try "compiler wrapper" "$D/bin/cc" -c f.S -o f.o
PATH=$D/as:$ordinary
try "as" as --64 f.s -o f.o
try "gcc" gcc -c f.S -o f.o
try "gcc -pipe" gcc -pipe -c f.s -o f.o
# 32-bit: no C library for it in the Rust image, so nothing is linked
for w in "as --32 g.s" "gcc -m32 -c g.S"; do
  printf '\t.globl g\ng:\tshlx %%edx, %%ecx, %%eax\n\tmovbe %%eax, 4(%%esp)\n\tret\n' | tee g.s > g.S
  rm -f g.o
  # shellcheck disable=SC2086
  $w -o g.o
  objdump -d g.o | grep -q "file format elf32-i386" && objdump -d g.o | grep -q bswap || { echo "swarog-as: $w: not replaced" >&2; exit 1; }
  if objdump -d g.o | grep -qE 'shlx|movbe'; then echo "swarog-as: $w: not replaced" >&2; exit 1; fi
  echo "swarog-as: $w: ok"
done
ls "$R"/asm-*.json > /dev/null
rm -r "$T"
