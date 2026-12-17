# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
cmake_minimum_required(VERSION 3.16)
project(SWARog CXX)

set(LLVM_DIR "/usr/lib/llvm-18/lib/cmake/llvm" CACHE PATH "LLVM 18 CMake dir")
find_package(LLVM REQUIRED CONFIG)
message(STATUS "Using LLVM ${LLVM_PACKAGE_VERSION} from ${LLVM_DIR}")

include_directories(${LLVM_INCLUDE_DIRS})
add_definitions(${LLVM_DEFINITIONS})
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
# LLVM distribution packages are built without RTTI.
set(CMAKE_CXX_FLAGS "${CMAKE_CXX_FLAGS} -fno-rtti -fno-exceptions -Wall")

add_library(SWARogLower MODULE lib/SWARogLower.cpp)
set_target_properties(SWARogLower PROPERTIES PREFIX "" )
