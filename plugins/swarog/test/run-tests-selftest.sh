#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Deliberate errors for the comparison loop of run-tests.sh: each case breaks mem512/const through a
# clang wrapper, and the group must report it. Same environment as run-tests.sh (LLVM_BIN, PLUGIN,
# SDE). Without the SDE it skips: the rungs run under it. Run by run-mutation.sh.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
. "$HERE/llvm-env.sh"
llvm_env_check || exit 2
if ! { [ -n "${SDE:-}" ] && [ -x "${SDE:-}" ]; }; then echo "run-tests-selftest: SKIP (SDE unset)"; exit 0; fi
D=${WORK:-${TMPDIR:-$ROOT/build/tmp}/swarog-selftest}
mkdir -p "$D"

# The wrapper compiles only mem512_const.c (the other tests of the group fail at once). A build for a
# rung has SWAROG_TARGET_CPU set, the oracle build has not; CASE says what is broken.
cat > "$D/clang" <<'EOS'
#!/bin/bash
extra=()
case " $* " in
  *mem512_gs.c*|*mem512_half.c*|*mem512_fmarc.c*|*mem512_cvt64.c*) exit 1 ;;
  *mem512_const.c*)
    if [ "${SWAROG_TARGET_CPU:-}" = haswell ]; then
      case $CASE in
        constant) extra=(-DSWAROG_WRONG_CONSTANT) ;;
        build) echo "selftest: refused build" >&2; exit 1 ;;
        line) extra=(-include "$SELFTEST/line.h") ;;
        status) extra=(-include "$SELFTEST/status.h") ;;
      esac
    elif [ "$CASE" = silent ] && [[ " $* " == *".oracle "* ]]; then extra=(-include "$SELFTEST/silent.h"); fi ;;
esac
exec "$REAL_CLANG" "${extra[@]}" "$@"
EOS
chmod +x "$D/clang"
printf '#include <stdio.h>\n__attribute__((constructor)) static void st_(void) { puts("one line more"); }\n' > "$D/line.h"
printf '#include <stdio.h>\n#include <unistd.h>\n__attribute__((destructor)) static void st_(void) { fflush(0); _exit(3); }\n' > "$D/status.h"
printf '#include <unistd.h>\n__attribute__((constructor)) static void st_(void) { _exit(0); }\n' > "$D/silent.h"

fail=0
run() { # case work
  CASE=$1 SELFTEST=$D REAL_CLANG=$CLANG CLANG=$D/clang WORK=$D/$2 GROUPS_RUN=mem512 "$HERE/run-tests.sh" > "$D/$1.log" 2>&1
}
expect() { # case what regex file
  if grep -q -E -- "$3" "$4"; then echo "selftest $1: $2 (ok)"; else echo "selftest $1: NOT DETECTED, no '$2'"; fail=1; fi
}
rung_fails() { # case work
  expect "$1" "hsw-O2 is recorded as failed" $'^result\thsw-O2\tfail$' "$D/$2/evidence/mem512.const"
  expect "$1" "core2-O2 still passes" $'^result\tcore2-O2\tpass$' "$D/$2/evidence/mem512.const"
  expect "$1" "the group counts a failure" '(^  equiv/const\.hsw-O2 (build|differs) +FAIL|^equiv/const checks: [0-9]+, failures: [1-9])' "$D/$1.log"
}

run none same
expect none "all eight rungs of const pass" '^equiv/const checks: 8, failures: 0$' "$D/none.log"
# the same WORK again, so the output of the run above is there to be taken for a new one
run build same; rung_fails build same
for c in constant line status; do run $c $c; rung_fails $c $c; done
run silent silent
expect silent "an oracle without output is a failure" 'equiv/const.*FAIL' "$D/silent.log"
[ $fail = 0 ] && echo "run-tests-selftest: every deliberate error detected"
exit $fail
