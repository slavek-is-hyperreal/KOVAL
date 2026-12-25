# SPDX-License-Identifier: 0BSD
# A project that, like many SIMD projects, compiles its kernel with -mavx2 and
# has no fallback: built for an AVX-only CPU without SWARog it either fails or
# contains AVX2 instructions (SIGILL there).
cmake_minimum_required(VERSION 3.16)
project(avx2_demo C)
add_executable(avx2_demo src/main.c src/kernel.c)
set_source_files_properties(src/kernel.c PROPERTIES COMPILE_OPTIONS "-mavx2")
install(TARGETS avx2_demo RUNTIME DESTINATION bin)
