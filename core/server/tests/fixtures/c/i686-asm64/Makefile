# SPDX-License-Identifier: 0BSD
# x86-64 assembly: a 32-bit build must fail and say why.
all: prog
prog: main.c start.s
	$(CC) -o $@ main.c start.s
