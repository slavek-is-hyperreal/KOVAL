# SPDX-License-Identifier: 0BSD
# The configure step of a 32-bit build: it must run its test programs, and it
# must not find libraries that exist for 64 bits only.
cmake_minimum_required(VERSION 3.16)
project(i686check C CXX ASM)

include(CheckCSourceRuns)
include(CheckTypeSize)
# The configure step runs its test programs, for the machine of the build.
check_c_source_runs("int main(void) { return sizeof(void *) == ${CMAKE_SIZEOF_VOID_P} ? 0 : 1; }" RUNS)
check_type_size(long LONG_SIZE)
if(NOT RUNS OR NOT LONG_SIZE EQUAL CMAKE_SIZEOF_VOID_P)
  message(FATAL_ERROR "the configure step does not see the machine of the build (long is ${LONG_SIZE})")
endif()
message(STATUS "pointer ${CMAKE_SIZEOF_VOID_P}, processor ${CMAKE_SYSTEM_PROCESSOR}, crosscompiling ${CMAKE_CROSSCOMPILING}")

find_library(MATH_LIB m REQUIRED)
# libffi-dev is in the build image for x86-64 only: a 32-bit build must see neither the library nor its
# pkg-config file, and a 64-bit build (the control) both.
find_library(FFI_LIB ffi)
find_package(PkgConfig REQUIRED)
execute_process(COMMAND ${PKG_CONFIG_EXECUTABLE} --exists libffi RESULT_VARIABLE FFI_PC)
message(STATUS "libm ${MATH_LIB}; libffi: ${FFI_LIB}; pkg-config exit ${FFI_PC}")
if(CMAKE_SIZEOF_VOID_P EQUAL 4 AND (FFI_LIB OR FFI_PC EQUAL 0))
  message(FATAL_ERROR "a 64-bit library was found: ${FFI_LIB}, pkg-config exit ${FFI_PC}")
elseif(CMAKE_SIZEOF_VOID_P EQUAL 8 AND (NOT FFI_LIB OR NOT FFI_PC EQUAL 0))
  message(FATAL_ERROR "the control does not work: libffi is not found by a 64-bit build")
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
