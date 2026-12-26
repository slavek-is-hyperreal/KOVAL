# SPDX-License-Identifier: 0BSD
all: asm_sse
asm_sse: main.c mix.S
	$(CC) $(CFLAGS) -O2 -o $@ main.c mix.S
