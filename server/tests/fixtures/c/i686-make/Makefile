# SPDX-License-Identifier: 0BSD
# What plain Makefiles do: the compiler and the flags are assigned here, over
# the environment, and a tool is built and run during the build.
CC = gcc
CXX = g++
HOSTCC = cc
# A default that only an unset CFLAGS leaves in place.
CFLAGS ?= -O2 -Wall
CXXFLAGS = -O2 -Wall -std=c++17
prefix ?= /usr/local

all: numbers words words-gcc

gen: gen.c
	$(HOSTCC) -o $@ gen.c

table.h: gen
	./gen > $@

answer.o: answer.s
	$(AS) -o $@ answer.s

numbers: main.c table.h answer.o
	$(CC) $(CFLAGS) $(LDFLAGS) -o $@ main.c answer.o -lm

words: words.cpp
	$(CXX) $(CXXFLAGS) $(LDFLAGS) -pthread -o $@ words.cpp

# C++ compiled through "gcc", beside a C file in the same call, as some Makefiles do.
words-gcc: words.cpp
	$(CC) -std=gnu17 $(LDFLAGS) -c -o answer-c.o gen.c
	$(CC) -O2 -pthread $(LDFLAGS) -o $@ words.cpp -lstdc++

install: all
	install -d $(DESTDIR)$(prefix)/bin
	install -m 0755 numbers words words-gcc $(DESTDIR)$(prefix)/bin/

clean:
	rm -f gen table.h answer.o answer-c.o numbers words words-gcc

.PHONY: all install clean
