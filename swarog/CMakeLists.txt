# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
cmake_minimum_required(VERSION 3.16)
project(SWARog CXX)

# One plugin build per LLVM major: point LLVM_DIR at <llvm>/lib/cmake/llvm of the
# LLVM to build against (default: the Debian/Ubuntu LLVM 18 package). The plugin
# is named SWARogLower-llvm<major>.so and the tests use clang/opt/llc/llvm-tblgen
# of that same LLVM (LLVM_TOOLS_BINARY_DIR), never a different major.
set(LLVM_DIR "/usr/lib/llvm-18/lib/cmake/llvm" CACHE PATH "LLVM CMake dir (<llvm>/lib/cmake/llvm)")
find_package(LLVM REQUIRED CONFIG)
message(STATUS "Using LLVM ${LLVM_PACKAGE_VERSION} from ${LLVM_DIR}")
set(SWAROG_TESTED_LLVM 18 19 23)
if(NOT LLVM_VERSION_MAJOR IN_LIST SWAROG_TESTED_LLVM)
  message(WARNING "SWARog: LLVM ${LLVM_VERSION_MAJOR} is not a tested major (${SWAROG_TESTED_LLVM})")
endif()
set(SWAROG_LLVM_BIN "${LLVM_TOOLS_BINARY_DIR}" CACHE PATH
    "bin directory with clang, opt, llc, llvm-tblgen, llvm-config of the same LLVM")
foreach(t clang opt llc llvm-config)
  if(NOT EXISTS "${SWAROG_LLVM_BIN}/${t}")
    message(WARNING "SWARog: ${SWAROG_LLVM_BIN}/${t} not found; the tests need it")
  endif()
endforeach()

include_directories(${LLVM_INCLUDE_DIRS})
add_definitions(${LLVM_DEFINITIONS})
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
# LLVM distribution packages are built without RTTI.
set(CMAKE_CXX_FLAGS "${CMAKE_CXX_FLAGS} -fno-rtti -fno-exceptions -Wall")

# Rules: rules/*.automagicon (docs/rules.md) compiled into C++ tables for this LLVM major.
# The plugin never reads a rule file at run time.
find_package(Python3 REQUIRED COMPONENTS Interpreter)
set(SWAROG_RULES_DIR "${CMAKE_CURRENT_SOURCE_DIR}/rules" CACHE PATH
    "directory of the .automagicon rule files (other than the default: mutation tests only)")
file(GLOB SWAROG_RULES CONFIGURE_DEPENDS "${SWAROG_RULES_DIR}/*.automagicon")
set(SWAROG_AUTOMAGICON "${CMAKE_CURRENT_SOURCE_DIR}/tools/automagicon/automagicon.py")
set(SWAROG_GEN "${CMAKE_CURRENT_BINARY_DIR}/generated")
file(MAKE_DIRECTORY "${SWAROG_GEN}")
add_custom_command(
  OUTPUT "${SWAROG_GEN}/SWARogRules.inc"
  COMMAND Python3::Interpreter -I "${SWAROG_AUTOMAGICON}" generate --llvm ${LLVM_VERSION_MAJOR}
          -o "${SWAROG_GEN}/SWARogRules.inc" ${SWAROG_RULES}
  DEPENDS ${SWAROG_RULES} "${SWAROG_AUTOMAGICON}"
          "${CMAKE_CURRENT_SOURCE_DIR}/rules/automagicon.v0.schema.json"
  COMMENT "Compiling the rule files for LLVM ${LLVM_VERSION_MAJOR}"
  VERBATIM)

add_library(SWARogLower MODULE lib/SWARogLower.cpp "${SWAROG_GEN}/SWARogRules.inc")
target_include_directories(SWARogLower PRIVATE "${SWAROG_GEN}")
set_target_properties(SWARogLower PROPERTIES PREFIX ""
                      OUTPUT_NAME "SWARogLower-llvm${LLVM_VERSION_MAJOR}")
# Source identity recorded in the report (-swarog-report); set by image builds.
set(SWAROG_COMMIT "" CACHE STRING "git commit of the SWARog source (recorded in reports)")
if(SWAROG_COMMIT)
  if(NOT SWAROG_COMMIT MATCHES "^[0-9a-f]+(-dirty)?$")
    message(FATAL_ERROR "SWAROG_COMMIT must be a hex commit id")
  endif()
  target_compile_definitions(SWARogLower PRIVATE SWAROG_COMMIT="${SWAROG_COMMIT}")
endif()

# ---- tests ----------------------------------------------------------------
# ctest runs the matrix. Set -DSDE=/path/to/sde64 (or env SDE) to enable the
# Intel SDE based parts (equivalence oracle, XED binary scan); without it they
# are skipped.
enable_testing()
set(SDE "$ENV{SDE}" CACHE FILEPATH "Intel SDE sde64 (optional; enables oracle tests)")
set(SWAROG_TEST_ENV "PLUGIN=$<TARGET_FILE:SWARogLower>" "SDE=${SDE}"
    "LLVM_BIN=${SWAROG_LLVM_BIN}" "LLVM_MAJOR=${LLVM_VERSION_MAJOR}")
foreach(g equiv strip neg optin scan sse4 bmi feat tzcnt table crypto ct fp matrix)
  add_test(NAME swarog-${g}
           COMMAND ${CMAKE_COMMAND} -E env ${SWAROG_TEST_ENV} GROUPS_RUN=${g}
                   ${CMAKE_CURRENT_SOURCE_DIR}/test/run-tests.sh)
endforeach()
# the support matrix is checked against the results of the equivalence groups
set_tests_properties(swarog-matrix PROPERTIES DEPENDS "swarog-equiv;swarog-sse4;swarog-bmi;swarog-crypto;swarog-fp")
add_test(NAME swarog-rules
         COMMAND Python3::Interpreter -I ${CMAKE_CURRENT_SOURCE_DIR}/test/test_rules.py)
add_test(NAME swarog-mutation
         COMMAND ${CMAKE_COMMAND} -E env ${SWAROG_TEST_ENV}
                 ${CMAKE_CURRENT_SOURCE_DIR}/test/run-mutation.sh)
