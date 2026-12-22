#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Stage 5 tests (docs/stage5-generator.md):
#   1. the committed x86 matrix is consistent with itself and with the support matrix (Python only);
#   2. a subset of the generated intrinsic tests. Without SDE the references and the lowered code run
#      on the host, and what the host cannot run is skipped and counted. SWAROG_X86_FULL=1 runs every
#      intrinsic the pass claims to lower, on core2, pentium-m and Ivy Bridge (needs SDE; hours of CPU).
# Env: LLVM_BIN / PLUGIN / CLANG / OPT / LLC (llvm-env.sh), SDE, WORK, SWAROG_JOBS. Missing tools are
# SKIPs, never failures.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
. "$HERE/llvm-env.sh"
TOOLS=$ROOT/tools/x86matrix
export TMPDIR=${TMPDIR:-$ROOT/build/tmp}
WORK=${WORK:-$TMPDIR/swarog-x86-work}
mkdir -p "$TMPDIR" "$WORK"
export PYTHONDONTWRITEBYTECODE=1
fail=0
# No core dumps, inherited by everything below: 0 does not stop a piped core handler, 1 does. Where the
# hard limit is already 0 (a container) it cannot be raised, and that is fine.
prlimit --pid $$ --core=1:1 2> /dev/null || true
echo "== x86 matrix: committed files"
python3 -I "$TOOLS/fullmatrix.py" verify || fail=1

echo "== x86 matrix: generated intrinsic tests"
llvm_env_check || { echo "SKIP: no usable LLVM tools"; exit $fail; }
[ -f "$PLUGIN" ] || { echo "SKIP: no plugin ($PLUGIN)"; exit $fail; }
CAT=$ROOT/matrix/x86/intrinsics-llvm$LLVM_MAJOR.json
[ -f "$CAT" ] && [ -f "$ROOT/matrix/x86/states-llvm$LLVM_MAJOR.json" ] ||
  { echo "SKIP: no committed catalogue for LLVM $LLVM_MAJOR"; exit $fail; }
for t in "$CLANG" "$OPT" "$LLC"; do
  command -v "$t" > /dev/null || { echo "SKIP: $t not found"; exit $fail; }
done
SDE=${SDE:-}; [ -n "$SDE" ] && [ ! -x "$SDE" ] && SDE=
[ -n "$SDE" ] || echo "SKIP (partly): SDE unset; intrinsics the host CPU cannot run are not compared"
# the known differences were recorded with LLVM 18; another major without its own list uses it
KNOWN=$ROOT/matrix/x86/known-mismatches-llvm$LLVM_MAJOR.json
[ -f "$KNOWN" ] || KNOWN=$ROOT/matrix/x86/known-mismatches-llvm18.json
args=(--llvm "$LLVM_MAJOR" ${LLVM_BIN:+--llvm-bin "$LLVM_BIN"} --plugin "$PLUGIN" --work "$WORK"
      --native-rung --known "$KNOWN")
[ -n "$SDE" ] && args+=(--sde "$SDE")
if [ "${SWAROG_X86_FULL:-0}" = 1 ]; then
  [ -n "$SDE" ] || { echo "SKIP: the full run needs SDE"; exit $fail; }
  python3 -I "$TOOLS/gentest.py" run "${args[@]}" --rung core2,pentium-m-m32,ivybridge || fail=1
else
  # a spread over the lowered families; about a minute
  python3 -I "$TOOLS/gentest.py" run "${args[@]}" --rung core2,pentium-m-m32 \
    --only '^_mm(256)?_(shuffle_epi8|blendv_ps|floor_ps|cvtph_ps|fmadd_ps|sllv_epi32|cmp_ps|aesenc_si128|clmulepi64_si128|crc32_u32|cmpistri|mpsadbw_epu8|dp_ps|testz_si128|maskload_ps|permutevar_ps)$|^_(bextr_u32|bzhi_u32|pdep_u32)$' ||
    fail=1
fi
exit $fail
