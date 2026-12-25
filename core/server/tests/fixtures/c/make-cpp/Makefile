# SPDX-License-Identifier: 0BSD
CXX ?= g++
CXXFLAGS ?= -O2
prefix ?= /usr/local

all: wordcount

wordcount: main.cpp
	$(CXX) $(CXXFLAGS) -std=c++17 $(LDFLAGS) -o $@ main.cpp

install: wordcount
	install -d $(DESTDIR)$(prefix)/bin
	install -m 0755 wordcount $(DESTDIR)$(prefix)/bin/wordcount

clean:
	rm -f wordcount

.PHONY: all install clean
