# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group x87: warnings and SWAROG_REPORT field for x87 extended precision
# (Part 1), and SWAROG_X87=exact float rounding (Part 2). Sourced by run-tests.sh.

run_x87() {
  echo "== x87: warnings, report field, and SWAROG_X87=exact float rounding"
  local B="$WORK/x87"
  mkdir -p "$B"

  cat > "$B/mod_float_two.c" <<'EOS'
float f1(float a, float b) { return a + b * b; }
float f2(float a, float b) { return (a - b) / (a + b); }
EOS
  cat > "$B/mod_double.c" <<'EOS'
double d1(double a, double b) { return a + b * b; }
EOS
  cat > "$B/mod_both.c" <<'EOS'
float f1(float a, float b) { return a + b * b; }
double d1(double a, double b) { return a + b * b; }
EOS
  cat > "$B/mod_int.c" <<'EOS'
int i1(int a, int b) { return a + a * b; }
EOS

  # ---- Part 1: warnings and JSON report field ------------------------------
  # 1. float+double on pentium2 (no SSE): warns ONCE per module, names both types
  rm -rf "$B/rep_both"; mkdir -p "$B/rep_both"
  SWAROG_TARGET_CPU=pentium2 SWAROG_REPORT="$B/rep_both" \
    $CLANG -m32 -msse2 -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -c "$B/mod_both.c" -o "$B/mod_both.o" 2> "$B/both.err"
  check "x87/part1: pentium2 float+double warns once" bash -c \
    "[ \$(grep -c 'on x87 (80-bit intermediates)' '$B/both.err') -eq 1 ] && grep -q 'float and double' '$B/both.err' && grep -q 'SWAROG_X87=exact' '$B/both.err'"
  check "x87/part1: report json records fast mode and both types" python3 -I -c '
import glob, json, sys
d = json.load(open(glob.glob(sys.argv[1] + "/*.json")[0]))
assert d["x87"] == {"mode": "fast", "types": ["float", "double"], "float_exact": False, "double_exact": False}, d["x87"]
' "$B/rep_both"

  # 2. two float functions on i586: warns strictly ONCE per module
  rm -rf "$B/rep_f2"; mkdir -p "$B/rep_f2"
  SWAROG_TARGET_CPU=i586 SWAROG_REPORT="$B/rep_f2" \
    $CLANG -m32 -msse -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -c "$B/mod_float_two.c" -o "$B/mod_f2.o" 2> "$B/f2.err"
  check "x87/part1: i586 two float functions warn once" bash -c \
    "[ \$(grep -c 'on x87 (80-bit intermediates)' '$B/f2.err') -eq 1 ] && grep -q 'float arithmetic' '$B/f2.err'"

  # 3. pentium3 (has SSE, no SSE2): float does NOT warn, double DOES warn
  SWAROG_TARGET_CPU=pentium3 \
    $CLANG -m32 -msse2 -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -c "$B/mod_float_two.c" -o "$B/p3_f.o" 2> "$B/p3_f.err"
  check "x87/part1: pentium3 float only does not warn" bash -c \
    "! grep -q 'on x87' '$B/p3_f.err'"
  SWAROG_TARGET_CPU=pentium3 \
    $CLANG -m32 -msse2 -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -c "$B/mod_double.c" -o "$B/p3_d.o" 2> "$B/p3_d.err"
  check "x87/part1: pentium3 double warns" bash -c \
    "[ \$(grep -c 'on x87 (80-bit intermediates)' '$B/p3_d.err') -eq 1 ] && grep -q 'double arithmetic' '$B/p3_d.err'"

  # 4. integer-only module never warns on i386/i586/pentium2
  for cpu in i386 i486 i586 pentium2; do
    SWAROG_TARGET_CPU=$cpu \
      $CLANG -m32 -msse2 -O2 -fpass-plugin="$PLUGIN" -c "$B/mod_int.c" -o "$B/int_$cpu.o" 2> "$B/int_$cpu.err"
    check "x87/part1: $cpu integer-only never warns" bash -c "! grep -q 'on x87' '$B/int_$cpu.err'"
  done

  # 5. SSE2 target (pentium-m, x86-64) never warns
  SWAROG_TARGET_CPU=pentium-m \
    $CLANG -m32 -mavx2 -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -c "$B/mod_both.c" -o "$B/pm_both.o" 2> "$B/pm_both.err"
  check "x87/part1: pentium-m (SSE2) never warns" bash -c "! grep -q 'on x87' '$B/pm_both.err'"
  SWAROG_TARGET_CPU=x86-64 \
    $CLANG -mavx2 -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -c "$B/mod_both.c" -o "$B/x64_both.o" 2> "$B/x64_both.err"
  check "x87/part1: x86-64 (SSE2) never warns" bash -c "! grep -q 'on x87' '$B/x64_both.err'"

  # 6. exact mode on float-only module: NO warning, report marks float_exact=true
  rm -rf "$B/rep_exact_f"; mkdir -p "$B/rep_exact_f"
  SWAROG_TARGET_CPU=pentium2 SWAROG_X87=exact SWAROG_REPORT="$B/rep_exact_f" \
    $CLANG -m32 -msse2 -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -c "$B/mod_float_two.c" -o "$B/ex_f.o" 2> "$B/ex_f.err"
  check "x87/part2: exact mode float-only produces no warning" bash -c "! grep -q 'on x87' '$B/ex_f.err'"
  check "x87/part2: exact mode float-only report json" python3 -I -c '
import glob, json, sys
d = json.load(open(glob.glob(sys.argv[1] + "/*.json")[0]))
assert d["x87"] == {"mode": "exact", "types": [], "float_exact": True, "double_exact": False}, d["x87"]
' "$B/rep_exact_f"

  # 7. exact mode with double: still warns that double is not exact yet
  rm -rf "$B/rep_exact_d"; mkdir -p "$B/rep_exact_d"
  SWAROG_TARGET_CPU=pentium2 SWAROG_X87=exact SWAROG_REPORT="$B/rep_exact_d" \
    $CLANG -m32 -msse2 -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -c "$B/mod_both.c" -o "$B/ex_both.o" 2> "$B/ex_both.err"
  check "x87/part3: exact mode with double still warns" bash -c \
    "[ \$(grep -c 'double is not exact yet' '$B/ex_both.err') -eq 1 ]"
  check "x87/part3: exact mode with double report json" python3 -I -c '
import glob, json, sys
d = json.load(open(glob.glob(sys.argv[1] + "/*.json")[0]))
assert d["x87"] == {"mode": "exact", "types": ["double"], "float_exact": True, "double_exact": False}, d["x87"]
' "$B/rep_exact_d"

  # 8. invalid SWAROG_X87 value is a fatal error
  check "x87/part2: invalid SWAROG_X87 rejected" bash -c \
    "! SWAROG_TARGET_CPU=pentium2 SWAROG_X87=bogus $CLANG -m32 -msse -O2 -fpass-plugin='$PLUGIN' -c '$B/mod_float_two.c' -o /dev/null 2> '$B/bad.err' && grep -q 'unknown SWAROG_X87 mode' '$B/bad.err'"

  # 9. IR verification: SWAROG_X87=exact emits volatile store/load around fadd/fsub/fmul/fdiv/sqrt
  $CLANG -m32 -msse -O2 -ffp-contract=off -S -emit-llvm "$B/mod_float_two.c" -o "$B/mod_f2.ll"
  SWAROG_TARGET_CPU=pentium2 SWAROG_X87=exact \
    $OPT -load-pass-plugin="$PLUGIN" -passes='swarog-lower,default<O2>,verify' "$B/mod_f2.ll" -S -o "$B/mod_f2.exact.ll" 2> /dev/null
  check "x87/part2: volatile store/load survives -O2" bash -c \
    "grep -q 'store volatile float' '$B/mod_f2.exact.ll' && grep -q 'load volatile float' '$B/mod_f2.exact.ll'"

  # ---- Part 2: runtime equivalence against pure-integer IEEE reference -----
  # Without the 32-bit development files: no headers, start32.s in place of crt1.o.
  local o
  if ! { $CLANG -m32 -c "$HERE/start32.s" -o "$B/start32.o" 2> /dev/null && [ -f /usr/lib32/libc.so.6 ]; }; then
    skip "x87/part2: x87_equiv" "no 32-bit C library"
    return
  fi
  local cpu f how
  for how in "O0 pentium2 -msse" "O2 pentium2 -msse" "O3 pentium2 -msse" "O2 pentium2 -msse_-ffp-contract=off" "O2 i486 -msse2" "O2 i586 -march=i586_-mno-sse"; do
    read -r o cpu f <<< "$how"
    if SWAROG_TARGET_CPU=$cpu SWAROG_X87=exact \
      $CLANG -m32 ${f//_/ } -"$o" -w -fno-math-errno -DSWAROG_NOLIBC -D__MM_MALLOC_H -fpass-plugin="$PLUGIN" \
      -c "$HERE/x87_equiv.c" -o "$B/x87_equiv.$o.o" 2> "$B/eq.$o.err" &&
      ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 "$B/x87_equiv.$o.o" "$B/start32.o" /usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o "$B/x87_equiv.$o" 2>> "$B/eq.$o.err"; then
      check "x87/part2: $cpu -$o $f x87_equiv matches integer reference" timeout 60 "$B/x87_equiv.$o"
    else
      bad "x87/part2: $cpu -$o $f x87_equiv build" "$(head -c 300 "$B/eq.$o.err")"
    fi
  done
}
