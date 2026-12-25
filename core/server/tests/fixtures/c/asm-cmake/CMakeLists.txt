# SPDX-License-Identifier: 0BSD
cmake_minimum_required(VERSION 3.13)
project(asm_cmake C ASM)
add_executable(asm_cmake main.c bits.S)
target_compile_definitions(asm_cmake PRIVATE "FUNCTIONS=F(by_cmake)" NAME=by_cmake)
install(TARGETS asm_cmake)
