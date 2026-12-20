# SPDX-License-Identifier: 0BSD
CC ?= cc
CFLAGS ?= -O2
prefix ?= /usr/local

all: xlcheck

xlcheck: main.c legacy.c
	$(CC) $(CFLAGS) $(LDFLAGS) -o $@ main.c legacy.c

install: xlcheck
	install -d $(DESTDIR)$(prefix)/bin
	install -m 0755 xlcheck $(DESTDIR)$(prefix)/bin/xlcheck

clean:
	rm -f xlcheck

.PHONY: all install clean
