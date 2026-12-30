# SPDX-License-Identifier: 0BSD
# Kernels for AVX512-FP16 and AMX without a fallback: on an older CPU they run only when SWARog replaces them.
all: fp16_amx
fp16_amx: main.c half.o tiles.o
	$(CC) $(CFLAGS) -o $@ main.c half.o tiles.o
half.o: half.c
	$(CC) $(CFLAGS) -mavx512fp16 -mavx512vl -c half.c -o $@
tiles.o: tiles.c
	$(CC) $(CFLAGS) -mamx-tile -mamx-int8 -mamx-bf16 -c tiles.c -o $@
