# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations 330-341 of group inline (-swarog-debug-inline-mutation in lib/lower/inline.inc): those of
# the computations must change the checksum of the results, the others must fail test_inline.py.
# Sourced by run-mutation.sh.
echo "== mutations 330-341: inline assembly"
eval "$(sed -n '/^inline_build()/,/^}/p' "$HERE/groups/inline.sh")"
inline_sum() { # <directory> [number]: the checksum with a mutation of the pass
  ( [ -z "${2:-}" ] || CLANG="$CLANG -Xclang -load -Xclang $PLUGIN -mllvm -swarog-debug-inline-mutation=$2"
    inline_build "$1" 64 att x86-64 -O2 ) > "$1.log" 2>&1 || { echo "build failed"; return; }
  "$1/run" x | sed 's/.*checksum //'
}
inline_behaves() { # [number]
  local o=$OPT
  if [ -n "${1:-}" ]; then
    o=$WORK/inline-opt$1
    printf '#!/bin/sh\nexec %s -load %s -swarog-debug-inline-mutation=%s "$@"\n' "$OPT" "$PLUGIN" "$1" > "$o"; chmod +x "$o"
  fi
  PLUGIN=$PLUGIN CLANG=$CLANG OPT=$o TMPDIR=$WORK python3 -I "$HERE/inline/test_inline.py" > "$WORK/inline-py.log" 2>&1
}
inline_want=$(sed -n 's/^64 att //p' "$HERE/inline/checksum.txt")
if [ "$(inline_sum "$WORK/inlinectl")" = "$inline_want" ] && inline_behaves; then echo "control: known results, behaviour (ok)"; else echo "control FAILED"; fail=1; fi
inline_mutant() { # <number> <sum|behaves> <what>
  local got
  if [ "$2" = sum ]; then
    got=$(inline_sum "$WORK/inline$1" "$1")
    [ "$got" != "$inline_want" ] && [ "$got" != "build failed" ] && [ -n "$got" ]
  else ! inline_behaves "$1" && grep -q '^FAILED (failures=' "$WORK/inline-py.log"; fi &&
    echo "detected ($1, $3)" || { echo "MUTATION NOT DETECTED ($1, $3): ${got:-}"; fail=1; }
}
inline_mutant 330 behaves "a result written in part"
inline_mutant 331 behaves "a register with more bits than the operand"
inline_mutant 332 behaves "the memory clobber is lost"
inline_mutant 333 behaves "the side effect is lost"
inline_mutant 334 sum "lzcnt and tzcnt of 0"
inline_mutant 335 sum "andn with the other operand inverted"
inline_mutant 336 sum "shift counts are not cut"
inline_mutant 337 sum "movbe of 16 bits does not swap"
inline_mutant 338 sum "pmovsx and pmovzx exchanged"
inline_mutant 339 sum "pmaxu signed"
inline_mutant 340 behaves "a name counts as known when one of its forms runs"
inline_mutant 341 behaves "raw bytes are not said"
