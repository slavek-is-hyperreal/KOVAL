# SPDX-License-Identifier: 0BSD
all: dispatch
dispatch: dispatch.c
	$(CC) -O2 $(EXTRA) $(LDFLAGS) -o $@ dispatch.c
install: all
	install -d $(DESTDIR)$(prefix)/bin
	install -m 0755 dispatch $(DESTDIR)$(prefix)/bin/
