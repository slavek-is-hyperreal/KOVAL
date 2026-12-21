# Plain make, no values needed. With values: make CPPFLAGS=-DCACHEPARAMS_L1D_BYTES=49152 (use a clean tree).
CPPFLAGS += -I../c
all: hello_c hello_cpp
hello_c: hello.c ; $(CC) $(CPPFLAGS) $(CFLAGS) $< -o $@
hello_cpp: hello.cpp ; $(CXX) $(CPPFLAGS) $(CXXFLAGS) -std=c++17 $< -o $@
