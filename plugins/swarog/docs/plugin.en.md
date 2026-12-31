# SWARog

Replaces x86 instructions that the target processor lacks while a program is
compiled: vector instructions of newer processors by those that it has, and
some others by a small function that does the same.

It is loaded into the compilers of the plugins C and C++ (LLVM 19) and Rust
(LLVM 23), only in builds that KOVAL makes with SWARog: when the project asks
for it, or when a finished program has instructions that the target cannot run.
It reads and changes the source while it is compiled. Its files lie on a disk
of their own that a build can only read.

What it says of its work is a claim: KOVAL examines the finished program anyway.
`data/instructions.json` lists what happens to each instruction on five
processors.
