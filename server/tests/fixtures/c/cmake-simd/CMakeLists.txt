# SPDX-License-Identifier: 0BSD
cmake_minimum_required(VERSION 3.16)
project(simd_demo C)
add_executable(simd_demo src/main.c)
# Test hooks for Koval's cmake_args and SOURCE_DATE_EPOCH channels: the values
# are compiled in, so the program output shows what cmake saw.
option(KOVAL_TEST_OPT "Koval test: set through cmake_args" OFF)
if(KOVAL_TEST_OPT)
  target_compile_definitions(simd_demo PRIVATE KOVAL_TEST_OPT=1)
endif()
if(DEFINED ENV{SOURCE_DATE_EPOCH})
  message(STATUS "SOURCE_DATE_EPOCH=$ENV{SOURCE_DATE_EPOCH}")
  target_compile_definitions(simd_demo PRIVATE "KOVAL_SDE=\"$ENV{SOURCE_DATE_EPOCH}\"")
endif()
install(TARGETS simd_demo RUNTIME DESTINATION bin)
