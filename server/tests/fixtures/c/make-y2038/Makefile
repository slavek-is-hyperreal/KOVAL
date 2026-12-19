# SPDX-License-Identifier: 0BSD
CC ?= cc
CFLAGS ?= -O2
prefix ?= /usr/local

all: y2038check

y2038check: y2038check.c
	$(CC) $(CFLAGS) $(LDFLAGS) -o $@ y2038check.c

install: y2038check
	install -d $(DESTDIR)$(prefix)/bin
	install -m 0755 y2038check $(DESTDIR)$(prefix)/bin/y2038check

clean:
	rm -f y2038check

.PHONY: all install clean
