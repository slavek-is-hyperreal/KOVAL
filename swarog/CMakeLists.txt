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

# ---- tests ----------------------------------------------------------------
# ctest runs the matrix. Set -DSDE=/path/to/sde64 (or env SDE) to enable the
# Intel SDE based parts (equivalence oracle, XED binary scan); without it they
# are skipped.
enable_testing()
set(SDE "$ENV{SDE}" CACHE FILEPATH "Intel SDE sde64 (optional; enables oracle tests)")
set(SWAROG_TEST_ENV "PLUGIN=$<TARGET_FILE:SWARogLower>" "SDE=${SDE}")
foreach(g equiv strip neg optin scan sse4 bmi feat tzcnt table crypto ct fp)
  add_test(NAME swarog-${g}
           COMMAND ${CMAKE_COMMAND} -E env ${SWAROG_TEST_ENV} GROUPS_RUN=${g}
                   ${CMAKE_CURRENT_SOURCE_DIR}/test/run-tests.sh)
endforeach()
add_test(NAME swarog-mutation
         COMMAND ${CMAKE_COMMAND} -E env ${SWAROG_TEST_ENV}
                 ${CMAKE_CURRENT_SOURCE_DIR}/test/run-mutation.sh)
