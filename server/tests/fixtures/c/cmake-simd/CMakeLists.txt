# SPDX-License-Identifier: 0BSD
cmake_minimum_required(VERSION 3.16)
project(simd_demo C)
add_executable(simd_demo src/main.c)
install(TARGETS simd_demo RUNTIME DESTINATION bin)
