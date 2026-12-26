# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group asm: swarog-as, the replacement of single instructions in assembly files
# (docs/assembly.md). Sourced by run-tests.sh.

# asm_build <swarog-as> <directory> <64|32> [xmm]: the equivalence program, with every case replaced.
asm_build() {
  local as=$1 d=$2 b=$3 m=elf_x86_64 g=gen.py x=
  [ "${4:-}" = xmm ] && g=gen_xmm.py x=-DXMM
  [ "$b" = 32 ] && m=elf_i386
  mkdir -p "$d" && ( set -e; cd "$d"
    python3 -I "$HERE/asm/$g" "$b" . > count
    sed 's/@P@/N_/g' cases.s > n.s; sed 's/@P@/R_/g' cases.s > r.s
    $CLANG -m"$b" -c n.s -o n.o
    rm -f mark
    SWAROG_LOWER_ALL=1 SWAROG_TARGET_CPU=x86-64 SWAROG_AS_MARK=mark SWAROG_AS=/bin/false "$as" --"$b" -o r.o r.s
    [ -e mark ]
    $CLANG -m"$b" -O1 -ffreestanding -fno-stack-protector -fno-pic -fcf-protection=none -mno-sse -w -DROUNDS=8 $x -I. -c "$HERE/asm/run.c" -o run.o
    $CLANG -m"$b" $x -c "$HERE/asm/run.S" -o tr.o
    ld -m $m -z noexecstack --section-start=.asmdata=0x0c000000 -o run run.o tr.o n.o r.o )
}

run_asm() {
  echo "== asm: swarog-as, instructions in assembly files"
  local as=${SWAROG_AS_BIN:-$(dirname "$PLUGIN")/swarog-as} b d want sde
  if [ ! -x "$as" ]; then bad "asm/swarog-as was not built"; return; fi
  as=$(realpath "$as")
  asm_test gpr "$as" -bdw "bmi1 bmi2 abm movbe adx popcnt"
  asm_test xmm "$as" -nhm "pni ssse3 sse4_1 sse4_2"
  local t
  for t in gpr xmm; do for b in 64 32; do
    d=$WORK/asm-$t-$b
    check "asm/$t $b: machine code: straight, one access to the operand" \
      bash -c "objdump -d --no-show-raw-insn '$d/r.o' > '$d/r.dis' && python3 -I '$HERE/asm/check_code.py' '$d/r.dis' '$d/cases.s'"
  done; done
  check "asm/what is replaced, refused and reported" env SWAROG_AS_BIN="$as" CLANG="$CLANG" TMPDIR="$WORK" python3 -I "$HERE/asm/test_asm.py"
  # check keeps the first 300 characters only: here they are dots
  tail -1 "$WORK/last.out" | grep -q '^OK' || cat "$WORK/last.out"
  # the replacements run on this processor whatever it has: every step has unwind information
  check "asm/unwind: a caller is found after every step" bash -c "cd '$WORK' &&
    SWAROG_LOWER_ALL=1 SWAROG_AS=/bin/false '$as' -o unwind.o '$HERE/asm/unwind.S' &&
    $CLANG -O1 -c '$HERE/asm/unwind.c' -o unwindc.o && $CLANG -o unwind unwindc.o unwind.o && ./unwind"
}

# asm_test <name> <swarog-as> <SDE chip> <flags of a processor that has all of them>: checksum.txt holds the results of the replacements that were equal to
# the real instructions; without them (no such processor, no SDE) the checksum still has to agree.
asm_test() {
  local b d want out rc
  for b in 64 32; do
    d=$WORK/asm-$1-$b
    if ! asm_build "$2" "$d" $b $1 > "$WORK/asm.log" 2>&1; then bad "asm/$1 $b: build" "$(tail -c 300 "$WORK/asm.log")"; continue; fi
    want=$(sed -n "s/^$1 $b //p" "$HERE/asm/checksum.txt")
    out=$("$d/run" x); rc=$?; echo "    $out"
    if [ $rc = 0 ] && [ "${out##*checksum }" = "$want" ]; then ok "asm/$1 $b: replacements alone give the known results"
    else bad "asm/$1 $b: replacements alone" "checksum ${out##*checksum }, expected $want"; fi
    if [ $HAVE_SDE = 1 ]; then
      check "asm/$1 $b: $(cat "$d/count") forms equal the instructions of SDE $3" asm_same "$want" "$([ $b = 64 ] && echo "$SDE" || echo "$SDE32")" $3 -- "$d/run" sde
    else skip "asm/$1 $b: SDE" "SDE unset"; fi
    if (for f in $4; do grep -qw $f /proc/cpuinfo || exit 1; done); then
      check "asm/$1 $b: equal to the instructions of this processor" asm_same "$want" "$d/run"
    else skip "asm/$1 $b: real processor" "it lacks one of $4"; fi
  done
}
# asm_same <checksum> <command...>: every case equal, and the known results
asm_same() {
  local want=$1 out rc; shift
  out=$(timeout 900 "$@" 2>&1); rc=$?
  echo "$out" | tail -5
  [ $rc = 0 ] && [[ $out == *" 0 cases differ"* ]] && [ "${out##*checksum }" = "$want" ]
}
