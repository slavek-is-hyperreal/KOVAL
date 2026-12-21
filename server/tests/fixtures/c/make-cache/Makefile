# SPDX-License-Identifier: 0BSD
CC ?= gcc
CFLAGS ?= -O2
prefix ?= /usr/local

all: cachedemo

cachedemo: main.c
	$(CC) $(CFLAGS) $(LDFLAGS) -o $@ main.c

install: cachedemo
	install -d $(DESTDIR)$(prefix)/bin
	install -m 0755 cachedemo $(DESTDIR)$(prefix)/bin/cachedemo

clean:
	rm -f cachedemo

.PHONY: all install clean
