# SPDX-License-Identifier: 0BSD
# The configure step of a 32-bit build: it must run its test programs, and it
# must not find libraries that exist for 64 bits only.
cmake_minimum_required(VERSION 3.16)
project(i686check C CXX ASM)

include(CheckCSourceRuns)
include(CheckTypeSize)
check_c_source_runs("int main(void) { return sizeof(void *) == 4 ? 0 : 1; }" RUNS_AS_32_BIT)
check_type_size(long LONG_SIZE)
if(NOT RUNS_AS_32_BIT OR NOT LONG_SIZE EQUAL 4)
  message(FATAL_ERROR "the configure step does not see a 32-bit machine (long is ${LONG_SIZE})")
endif()
message(STATUS "processor ${CMAKE_SYSTEM_PROCESSOR}, crosscompiling ${CMAKE_CROSSCOMPILING}")

find_library(MATH_LIB m REQUIRED)
# llvm-19-dev is in the build image for x86-64 only.
find_library(ONLY_64_BIT NAMES LLVM-19 LLVM)
message(STATUS "libm ${MATH_LIB}; 64-bit-only library: ${ONLY_64_BIT}")
if(ONLY_64_BIT)
  message(FATAL_ERROR "found a 64-bit library: ${ONLY_64_BIT}")
endif()
find_package(Threads REQUIRED)

add_executable(gen gen.c)
add_custom_command(OUTPUT table.h COMMAND gen > table.h DEPENDS gen)
add_executable(numbers main.c answer.s ${CMAKE_CURRENT_BINARY_DIR}/table.h)
target_include_directories(numbers PRIVATE ${CMAKE_CURRENT_BINARY_DIR})
target_link_libraries(numbers PRIVATE ${MATH_LIB})
add_executable(words words.cpp)
set_target_properties(words PROPERTIES CXX_STANDARD 17)
target_link_libraries(words PRIVATE Threads::Threads)
install(TARGETS numbers words DESTINATION bin)
