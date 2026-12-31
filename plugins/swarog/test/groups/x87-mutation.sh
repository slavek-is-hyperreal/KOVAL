# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations for group x87 (Part 1 warnings and Part 2 exact float rounding).
# Sourced by run-mutation.sh; a mutation that is not detected sets fail=1.

echo "== mutations 230-240, 330-333: x87 warning and exact float rounding"
X87B="$WORK/x87mut"
mkdir -p "$X87B"

cat > "$X87B/mod_both.c" <<'EOS'
float f1(float a, float b) { return a + b * b; }
float f2(float a, float b) { return (a - b) / (a + b); }
double d1(double a, double b) { return a + b * b; }
EOS
cat > "$X87B/mod_float.c" <<'EOS'
float f1(float a, float b) { return a + b * b; }
float f2(float a, float b) { return (a - b) / (a + b); }
EOS
cat > "$X87B/mod_int.c" <<'EOS'
int i1(int a, int b) { return a + a * b; }
EOS

x87_run_equiv() { # <hook, 0 = none>; without the 32-bit development files, as groups/x87.sh
  SWAROG_TARGET_CPU=pentium2 SWAROG_X87=exact \
    $CLANG -m32 -msse -O2 -w -fno-math-errno -DSWAROG_NOLIBC -D__MM_MALLOC_H -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm "-swarog-debug-x87-mutation=$1" \
    -c "$HERE/x87_equiv.c" -o "$X87B/eq.$1.o" 2> "$X87B/eq.$1.err" &&
    ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 "$X87B/eq.$1.o" "$X87B/start32.o" /usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o "$X87B/eq.$1" 2>> "$X87B/eq.$1.err" || return 2
  timeout 120 "$X87B/eq.$1" > "$X87B/eq.$1.out" 2>&1
}

# Controls for warning mutations (no 32-bit libc required).
SWAROG_TARGET_CPU=pentium2 $CLANG -m32 -msse2 -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -c "$X87B/mod_both.c" -o /dev/null 2> "$X87B/ctrl_w.err"
if [ "$(grep -c 'on x87 (80-bit intermediates)' "$X87B/ctrl_w.err")" -eq 1 ]; then
  echo "x87 warning control: ok"
else
  echo "control FAILED: x87 warning"; fail=1
fi

# Mutation 230 (hook 8): suppress x87 warning
SWAROG_TARGET_CPU=pentium2 $CLANG -m32 -msse2 -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-x87-mutation=8 -c "$X87B/mod_both.c" -o /dev/null 2> "$X87B/m8.err"
if grep -q 'on x87 (80-bit intermediates)' "$X87B/m8.err"; then
  echo "MUTATION NOT DETECTED (230: warning suppressed)"; fail=1
else
  echo "detected (230): warning suppressed"
fi

# Mutation 231 (hook 9): warn even on SSE2 target
SWAROG_TARGET_CPU=x86-64 $CLANG -mavx2 -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-x87-mutation=9 -c "$X87B/mod_int.c" -o /dev/null 2> "$X87B/m9.err"
if grep -q 'on x87 (80-bit intermediates)' "$X87B/m9.err"; then
  echo "detected (231): spurious warning on SSE2/integer target"
else
  echo "MUTATION NOT DETECTED (231: spurious warning)"; fail=1
fi

# Mutation 232 (hook 10): emit warning per function instead of once per module
SWAROG_TARGET_CPU=pentium2 $CLANG -m32 -msse -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-x87-mutation=10 -c "$X87B/mod_float.c" -o /dev/null 2> "$X87B/m10.err"
if [ "$(grep -c 'on x87 (80-bit intermediates)' "$X87B/m10.err")" -gt 1 ]; then
  echo "detected (232): duplicate per-function warnings"
else
  echo "MUTATION NOT DETECTED (232: duplicate warnings)"; fail=1
fi

# Mutation 233 (hook 11): suppress double warning when SWAROG_X87=exact
SWAROG_TARGET_CPU=pentium2 SWAROG_X87=exact $CLANG -m32 -msse2 -O2 -ffp-contract=off -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-x87-mutation=11 -c "$X87B/mod_both.c" -o /dev/null 2> "$X87B/m11.err"
if grep -q 'double is not exact yet' "$X87B/m11.err"; then
  echo "MUTATION NOT DETECTED (233: double warning suppressed in exact mode)"; fail=1
else
  echo "detected (233): double warning suppressed in exact mode"
fi

# Equivalence mutations (234-240 -> hooks 1..7, 330-333 -> 12..15)
if ! { $CLANG -m32 -c "$HERE/start32.s" -o "$X87B/start32.o" 2> /dev/null && [ -f /usr/lib32/libc.so.6 ]; }; then
  echo "x87 equiv mutations 234-240, 330-333 SKIPPED (no 32-bit C library)"
elif ! x87_run_equiv 0; then
  echo "control FAILED: x87_equiv"; head -n 5 "$X87B/eq.0.out" "$X87B/eq.0.err"; fail=1
else
  echo "x87_equiv control: ok"
  for pair in "234 1 skip-all-rounding" \
              "235 2 non-volatile-store-load" \
              "236 3 skip-fadd" \
              "237 4 skip-fsub" \
              "238 5 skip-fmul" \
              "239 6 skip-fdiv" \
              "240 7 skip-sqrt" \
              "330 12 integer-to-float-not-rounded" \
              "331 13 multiply-add-left-to-the-backend" \
              "332 14 reductions-left-to-the-backend" \
              "333 15 results-of-calls-not-rounded"; do
    read -r mid hook label <<<"$pair"
    x87_run_equiv "$hook"
    case $? in # only a wrong result detects it, not a build that failed
      1) echo "detected ($mid): $label" ;;
      0) echo "MUTATION NOT DETECTED ($mid: $label)"; fail=1 ;;
      *) echo "mutation $mid FAILED to build or run: $(head -c 200 "$X87B/eq.$hook.err")"; fail=1 ;;
    esac
  done
fi
