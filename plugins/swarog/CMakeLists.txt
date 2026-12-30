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

# Helpers: helpers/src compiled to LLVM bitcode and embedded (docs/helpers.md). rustc's LLVM must
# be the plugin's major (one Rust release line per major) or older, never newer.
find_program(SWAROG_HELPER_RUSTC rustc DOC "rustc for the bitcode helpers, with LLVM ${LLVM_VERSION_MAJOR} or older")
if(NOT SWAROG_HELPER_RUSTC)
  message(FATAL_ERROR "SWARog: no rustc for the bitcode helpers; set SWAROG_HELPER_RUSTC (docs/helpers.md)")
endif()
execute_process(COMMAND "${SWAROG_HELPER_RUSTC}" -vV OUTPUT_VARIABLE rustc_version)
if(NOT rustc_version MATCHES "LLVM version: ${LLVM_VERSION_MAJOR}\\.")
  string(REGEX MATCH "release: [^\n]*\nLLVM version: [^\n]*" rustc_version "${rustc_version}")
  string(REPLACE "\n" ", " rustc_version "${rustc_version}")
  message(WARNING "SWARog: the helpers are not built by a Rust release on LLVM ${LLVM_VERSION_MAJOR} (${rustc_version})")
endif()
set(SWAROG_HELPERS_DIR "${CMAKE_CURRENT_SOURCE_DIR}/helpers/src" CACHE PATH
    "directory of the helper sources (other than the default: mutation tests only)")
file(GLOB SWAROG_HELPERS CONFIGURE_DEPENDS "${SWAROG_HELPERS_DIR}/*.rs")
set(SWAROG_HELPERS_PY "${CMAKE_CURRENT_SOURCE_DIR}/tools/automagicon/helpers.py")
add_custom_command(
  OUTPUT "${SWAROG_GEN}/SWARogHelpers.inc"
  COMMAND Python3::Interpreter -I "${SWAROG_HELPERS_PY}" --rustc "${SWAROG_HELPER_RUSTC}"
          --llvm ${LLVM_VERSION_MAJOR} --source "${SWAROG_HELPERS_DIR}/lib.rs" -o "${SWAROG_GEN}/SWARogHelpers.inc"
  DEPENDS ${SWAROG_HELPERS} "${SWAROG_HELPERS_PY}"
  COMMENT "Compiling the helpers to bitcode for LLVM ${LLVM_VERSION_MAJOR}"
  VERBATIM)

# The rules of layer asm and the features of the other instructions: for inline assembly in the
# plugin and for swarog-as.
add_custom_command(
  OUTPUT "${SWAROG_GEN}/SWARogAsmRules.inc"
  COMMAND Python3::Interpreter -I "${SWAROG_AUTOMAGICON}" asm -o "${SWAROG_GEN}/SWARogAsmRules.inc" ${SWAROG_RULES}
  DEPENDS ${SWAROG_RULES} "${SWAROG_AUTOMAGICON}" "${CMAKE_CURRENT_SOURCE_DIR}/rules/automagicon.v0.schema.json"
  COMMENT "Compiling the rules for assembly"
  VERBATIM)
set(SWAROG_INVENTORY "${CMAKE_CURRENT_SOURCE_DIR}/matrix/x86/inventory.json")
add_custom_command(
  OUTPUT "${SWAROG_GEN}/SWARogAsmNeeds.inc"
  COMMAND Python3::Interpreter -I "${SWAROG_AUTOMAGICON}" needs -o "${SWAROG_GEN}/SWARogAsmNeeds.inc" "${SWAROG_INVENTORY}"
  DEPENDS "${SWAROG_INVENTORY}" "${SWAROG_AUTOMAGICON}"
  VERBATIM)

add_custom_target(SWARogAsmTables DEPENDS "${SWAROG_GEN}/SWARogAsmRules.inc" "${SWAROG_GEN}/SWARogAsmNeeds.inc")
add_library(SWARogLower MODULE lib/SWARogLower.cpp "${SWAROG_GEN}/SWARogRules.inc" "${SWAROG_GEN}/SWARogHelpers.inc"
  "${SWAROG_GEN}/SWARogAsmRules.inc" "${SWAROG_GEN}/SWARogAsmNeeds.inc")
target_include_directories(SWARogLower PRIVATE "${SWAROG_GEN}")
add_dependencies(SWARogLower SWARogAsmTables)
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

# swarog-as: the same for assembly files (docs/assembly.md). It needs LLVM itself, not only the
# headers: the Rust guest image has only those and builds the plugin alone.
option(SWAROG_AS "build swarog-as, the assembler that replaces missing instructions" ON)
if(SWAROG_AS AND NOT TARGET LLVMX86AsmParser AND NOT TARGET LLVM)
  message(STATUS "SWARog: no LLVM libraries here, swarog-as is not built")
  set(SWAROG_AS OFF)
endif()
if(SWAROG_AS)
  file(STRINGS lib/SWARogLower.cpp version_line REGEX "^#define SWAROG_VERSION ")
  string(REGEX MATCH "\"[^\"]+\"" version_text "${version_line}")
  set(SWAROG_ASM_DIR "${CMAKE_CURRENT_SOURCE_DIR}/asm" CACHE PATH
      "directory of the sources of swarog-as (other than the default: mutation tests only)")
  add_executable(swarog-as "${SWAROG_ASM_DIR}/swarog-as.cpp" "${SWAROG_GEN}/SWARogAsmRules.inc" "${SWAROG_GEN}/SWARogAsmNeeds.inc")
  add_dependencies(swarog-as SWARogAsmTables)
  target_include_directories(swarog-as PRIVATE "${SWAROG_GEN}")
  target_compile_definitions(swarog-as PRIVATE SWAROG_VERSION=${version_text})
  if(SWAROG_COMMIT)
    target_compile_definitions(swarog-as PRIVATE SWAROG_COMMIT="${SWAROG_COMMIT}")
  endif()
  if(LLVM_LINK_LLVM_DYLIB)
    target_link_libraries(swarog-as PRIVATE LLVM)
  else()
    llvm_map_components_to_libnames(as_libs X86AsmParser X86Disassembler X86Desc X86Info MC MCParser Support)
    target_link_libraries(swarog-as PRIVATE ${as_libs})
    # The archives of the official release binaries hold bitcode: only their own lld reads it.
    if(EXISTS "${SWAROG_LLVM_BIN}/ld.lld")
      target_link_options(swarog-as PRIVATE "-B${SWAROG_LLVM_BIN}" -fuse-ld=lld)
    endif()
  endif()
endif()

# ---- tests ----------------------------------------------------------------
# ctest runs the matrix. Set -DSDE=/path/to/sde64 (or env SDE) to enable the
# Intel SDE based parts (equivalence oracle, XED binary scan); without it they
# are skipped.
enable_testing()
set(SDE "$ENV{SDE}" CACHE FILEPATH "Intel SDE sde64 (optional; enables oracle tests)")
set(SWAROG_TEST_ENV "PLUGIN=$<TARGET_FILE:SWARogLower>" "SDE=${SDE}"
    "LLVM_BIN=${SWAROG_LLVM_BIN}" "LLVM_MAJOR=${LLVM_VERSION_MAJOR}")
foreach(g equiv strip neg optin scan sse4 bmi feat tzcnt table crypto ct fp helpers runtime sse3avx wide512 intext float512 mem512 bf16 fp16a fp16b amx asm inline badactor x87 matrix)
  add_test(NAME swarog-${g}
           COMMAND ${CMAKE_COMMAND} -E env ${SWAROG_TEST_ENV} GROUPS_RUN=${g}
                   ${CMAKE_CURRENT_SOURCE_DIR}/test/run-tests.sh)
endforeach()
# With SDE the groups build and run programs of the same names in one folder: one group at a time.
if(SDE)
  foreach(g equiv sse4 bmi crypto fp sse3avx wide512 intext float512 mem512 bf16 fp16a fp16b amx)
    set_tests_properties(swarog-${g} PROPERTIES RESOURCE_LOCK swarog-work)
  endforeach()
endif()
# the support matrix is checked against the results of the equivalence groups
set_tests_properties(swarog-matrix PROPERTIES DEPENDS "swarog-equiv;swarog-sse4;swarog-bmi;swarog-crypto;swarog-fp;swarog-sse3avx;swarog-wide512;swarog-intext;swarog-float512;swarog-mem512;swarog-bf16;swarog-fp16a;swarog-fp16b;swarog-amx")
# stage 5: the full x86 matrix and the generated intrinsic tests (docs/stage5-generator.md)
add_test(NAME swarog-x86
         COMMAND ${CMAKE_COMMAND} -E env ${SWAROG_TEST_ENV} ${CMAKE_CURRENT_SOURCE_DIR}/test/x86-tests.sh)
add_test(NAME swarog-rules
         COMMAND Python3::Interpreter -I ${CMAKE_CURRENT_SOURCE_DIR}/test/test_rules.py)
add_test(NAME swarog-isa-tools
         COMMAND ${CMAKE_COMMAND} -E env ${SWAROG_TEST_ENV}
                 $<TARGET_FILE:Python3::Interpreter> -I ${CMAKE_CURRENT_SOURCE_DIR}/test/test_isa_tools.py)
add_test(NAME swarog-mutation
         COMMAND ${CMAKE_COMMAND} -E env ${SWAROG_TEST_ENV} "RUSTC=${SWAROG_HELPER_RUSTC}"
                 ${CMAKE_CURRENT_SOURCE_DIR}/test/run-mutation.sh)
# the helpers as ordinary Rust code, against the fma of libm
add_test(NAME swarog-helpers-rust
         COMMAND sh -euc "\"$1\" --edition 2021 -O --test \"$2/lib.rs\" -o helpers-tests && ./helpers-tests -q" sh
                 ${SWAROG_HELPER_RUSTC} ${CMAKE_CURRENT_SOURCE_DIR}/helpers/src)
