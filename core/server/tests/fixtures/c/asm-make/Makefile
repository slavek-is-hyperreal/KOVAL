# SPDX-License-Identifier: 0BSD
# Three ways to an assembler: the compiler variable, gcc by name, and as itself.
all: asm_make
asm_make: main.c by_cc.o by_gcc.o by_as.o
	$(CC) -O2 -o $@ main.c by_cc.o by_gcc.o by_as.o
by_cc.o: bits.S
	$(CC) $(CFLAGS) -DNAME=by_cc -c bits.S -o $@
by_gcc.o: bits.S
	gcc -DNAME=by_gcc -c bits.S -o $@
by_as.s: bits.S
	$(CC) -E -P -DNAME=by_as bits.S -o $@
by_as.o: by_as.s
	as $< -o $@
