# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Sourced by run-tests.sh and run-mutation.sh: picks the LLVM tools of ONE
# LLVM major, the same one the plugin was built against (no mixing versions).
#
# Env (all optional):
#   LLVM_BIN    bin directory of the LLVM (clang, opt, llc, llvm-tblgen,
#               llvm-config). ctest sets it from the CMake LLVM_DIR. Unset:
#               the Debian/Ubuntu LLVM 18 names (clang-18, opt-18, ...).
#   CLANG OPT LLC TBLGEN LLVM_CONFIG   override single tools
#   LLVM_INC    LLVM include dir (default: llvm-config --includedir)
#   LLVM_MAJOR  LLVM major (default: from llvm-config --version)
#   PLUGIN      plugin path (default: <swarog>/build/SWARogLower-llvm<major>.so)
# Exports CLANG OPT LLC TBLGEN LLVM_CONFIG LLVM_INC LLVM_INCLUDE LLVM_MAJOR PLUGIN.
LLVM_BIN=${LLVM_BIN:-}
if [ -n "$LLVM_BIN" ]; then
  CLANG=${CLANG:-$LLVM_BIN/clang}; OPT=${OPT:-$LLVM_BIN/opt}; LLC=${LLC:-$LLVM_BIN/llc}
  TBLGEN=${TBLGEN:-$LLVM_BIN/llvm-tblgen}; LLVM_CONFIG=${LLVM_CONFIG:-$LLVM_BIN/llvm-config}
else
  CLANG=${CLANG:-clang-18}; OPT=${OPT:-opt-18}; LLC=${LLC:-llc-18}
  TBLGEN=${TBLGEN:-llvm-tblgen-18}; LLVM_CONFIG=${LLVM_CONFIG:-llvm-config-18}
fi
LLVM_INC=${LLVM_INC:-$("$LLVM_CONFIG" --includedir 2> /dev/null)}
LLVM_MAJOR=${LLVM_MAJOR:-$("$LLVM_CONFIG" --version 2> /dev/null | cut -d. -f1)}
LLVM_INCLUDE=${LLVM_INCLUDE:-$LLVM_INC}   # name used by tools/doccheck/doccheck.py
PLUGIN=${PLUGIN:-$ROOT/build/SWARogLower-llvm$LLVM_MAJOR.so}
export CLANG OPT LLC TBLGEN LLVM_CONFIG LLVM_INC LLVM_INCLUDE LLVM_MAJOR PLUGIN
# Refuse a mixed set: clang, opt and llc must all report the same major.
llvm_env_check() {
  local t v
  [ -n "$LLVM_MAJOR" ] || { echo "llvm-env: cannot determine the LLVM major ($LLVM_CONFIG)"; return 2; }
  for t in "$CLANG" "$OPT" "$LLC"; do
    v=$("$t" --version 2> /dev/null | grep -o -E 'version [0-9]+' | head -1 | cut -d' ' -f2)
    [ "$v" = "$LLVM_MAJOR" ] || { echo "llvm-env: $t is LLVM '${v:-?}', expected $LLVM_MAJOR"; return 2; }
  done
  case $(basename "$PLUGIN") in
    SWARogLower-llvm"$LLVM_MAJOR".so) ;;
    SWARogLower-llvm*) echo "llvm-env: plugin $PLUGIN is built for another LLVM major than $LLVM_MAJOR"; return 2;;
  esac
  echo "llvm-env: LLVM $LLVM_MAJOR ($CLANG, $OPT, $LLC), plugin $PLUGIN"
}
