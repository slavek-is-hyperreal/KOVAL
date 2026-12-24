#!/usr/bin/env bash
# CPC-1 conformance: the same matrix for C, C++ (gcc, clang) and Rust. Needs gcc/g++, clang/clang++, cargo.
# Set SKIP_CLANG=1 or SKIP_RUST=1 to leave a language out. Exit 0 = all passed.
set -u
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/cpc.XXXXXX")
trap 'rm -r "$work"' EXIT
P=CACHEPARAMS_
DEF="cacheparams/1;line=64;pad=64;l1d=32768;l2=262144;l3=2097152;l1d_ways=8;l2_ways=8;l3_ways=16;l1d_sharers=1;l2_sharers=1;l3_sharers=1;measured=0"
FULL_IN="LINE_BYTES=64 PAD_BYTES=128 L1D_BYTES=49152 L2_BYTES=1310720 L3_BYTES=33554432 L1D_WAYS=12 L2_WAYS=10 L3_WAYS=12 L1D_SHARERS=2 L2_SHARERS=1 L3_SHARERS=16 VERSION=1"
FULL="cacheparams/1;line=64;pad=128;l1d=49152;l2=1310720;l3=33554432;l1d_ways=12;l2_ways=10;l3_ways=12;l1d_sharers=2;l2_sharers=1;l3_sharers=16;measured=1"
# case: name | inputs (NAME=value, may be empty value) | expected summary or ERR
CASES=(
  "no values||$DEF"
  "full set|$FULL_IN|$FULL"
  "L1D=0 is unknown|L1D_BYTES=0|$DEF"
  "0 for every name|LINE_BYTES=0 PAD_BYTES=0 L1D_BYTES=0 L2_BYTES=0 L3_BYTES=0 L1D_WAYS=0 L2_WAYS=0 L3_WAYS=0 L1D_SHARERS=0 L2_SHARERS=0 L3_SHARERS=0 VERSION=0|$DEF"
  "only L2 given: not measured|L2_BYTES=524288|${DEF/l2=262144/l2=524288}"
  "32K is an error|L1D_BYTES=32K|ERR"
  "empty is an error|L1D_BYTES=|ERR"
  "empty line is an error|LINE_BYTES=|ERR"
  "garbage word is an error|L2_BYTES=abc|ERR"
  "negative is an error|L3_BYTES=-1|ERR"
  "line not a power of two|LINE_BYTES=48|ERR"
  "line below 16|LINE_BYTES=8|ERR"
  "pad not a multiple of line|PAD_BYTES=96|ERR"
  "pad below line|LINE_BYTES=128 PAD_BYTES=64|ERR"
  "VERSION=2 is a warning only|VERSION=2|$DEF"
  "VERSION garbage is an error|VERSION=x|ERR"
)
fail=0; total=0
check() { # label expected got
  total=$((total+1))
  if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: expected [$2] got [$3]"; fail=$((fail+1)); fi
}
dflags() { local o="" kv; for kv in $1; do o="$o -D$P$kv"; done; echo "$o"; }
envs() { local o="" kv; for kv in $1; do o="$o $P$kv"; done; echo "$o"; }

# C and C++: $1 compiler, $2 source, $3 std flag
run_cc() {
  local cc=$1 src=$2 std=$3 name inputs want out got log
  for c in "${CASES[@]}"; do
    IFS='|' read -r name inputs want <<<"$c"
    log="$work/log"; rm -f "$work/p"
    # shellcheck disable=SC2046
    $cc $std -Wall -Wextra -I"$here/c" $(dflags "$inputs") "$here/tests/$src" -o "$work/p" 2>"$log"
    if [ -x "$work/p" ]; then got=$("$work/p") || got="ERR: exit status $?"; else got=ERR; fi
    check "$cc $std $name" "$want" "$got"
    case $name in
      "VERSION=2"*) total=$((total+1)); if grep -q 'newer convention' "$log"; then echo "ok   $cc $std VERSION=2 warns"; else echo "FAIL $cc $std VERSION=2 gave no warning"; fail=$((fail+1)); fi ;;
    esac
  done
}
compilers="gcc:g++"; [ "${SKIP_CLANG:-0}" = 1 ] || compilers="$compilers clang:clang++"
for pair in $compilers; do
  run_cc "${pair%%:*}" probe.c -std=c11
  run_cc "${pair#*:}" probe.c -std=c++17     # the C source as C++
  run_cc "${pair#*:}" probe.cpp -std=c++17   # constexpr helpers
done

# Rust: same matrix; one target dir, so every change of env must trigger a rebuild.
if [ "${SKIP_RUST:-0}" != 1 ]; then
  rdir="$here/rust"
  rust_run() { # inputs
    # shellcheck disable=SC2046
    (cd "$rdir" && env $(envs "$1") cargo run -q --example probe 2>/dev/null) || echo ERR
  }
  for c in "${CASES[@]}"; do
    IFS='|' read -r name inputs want <<<"$c"
    got=$(rust_run "$inputs" | tail -n1)
    check "rust $name" "$want" "$got"
  done
  check "rust rebuild after env change (full again)" "$FULL" "$(rust_run "$FULL_IN" | tail -n1)"
  check "rust rebuild after env change (default again)" "$DEF" "$(rust_run "" | tail -n1)"
  unit() { # label inputs; the exit status of cargo decides, not a line of its output
    if (cd "$rdir" && env $(envs "$2") cargo test -q >"$work/unit.log" 2>&1); then check "$1" ok ok
    else tail -n30 "$work/unit.log"; check "$1" ok FAIL; fi
  }
  unit "rust unit tests" ""
  unit "rust unit tests with L1D set" L1D_BYTES=65536
fi

# Plain builds of the examples: no values, no special options.
ex="$work/ex"; cp -r "$here/examples" "$here/c" "$work/" 2>/dev/null; mkdir -p "$work/cm"
out=$( cd "$work/examples" && sed -i 's|\.\./c|../c|' Makefile && make -s >/dev/null 2>&1 && ./hello_c ) && grep -q "^$DEF" <<<"$out" && check "example make" ok ok || check "example make" ok FAIL
out=$( cd "$work/cm" && cmake -S ../examples -B . >/dev/null 2>&1 && cmake --build . >/dev/null 2>&1 && ./hello_cpp ) && grep -q "^$DEF" <<<"$out" && check "example cmake" ok ok || check "example cmake" ok FAIL
if [ "${SKIP_RUST:-0}" != 1 ]; then
  (cd "$rdir" && cargo build -q --examples 2>/dev/null) && check "example cargo" ok ok || check "example cargo" ok FAIL
fi

echo "$((total-fail))/$total passed"
[ "$fail" = 0 ]
