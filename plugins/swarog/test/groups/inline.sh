# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group inline: blocks of inline assembly with one instruction, replaced by the pass
# (lib/lower/inline.inc, docs/assembly.md). Sourced by run-tests.sh.

# inline_build <directory> <64|32> <att|intel> <cpu> <-O...>: the real instructions beside their replacements
inline_build() {
  local d=$1 b=$2 i= m=elf_x86_64
  [ "$3" = intel ] && i=-masm=intel
  [ "$b" = 32 ] && m=elf_i386
  local f="-m$b -msse2 -ffreestanding -fno-stack-protector -fno-pic -fcf-protection=none -w -I."
  mkdir -p "$d/rep" && rm -f "$d"/rep/*.json && ( set -e; cd "$d"
    python3 -I "$HERE/inline/gen.py" "$b" "$3" . > count
    $CLANG $f $i -O2 -DPREFIX=N_ -c cases.c -o n.o
    SWAROG_LOWER_ALL=1 SWAROG_REPORT=$d/rep SWAROG_TARGET_CPU=$4 $CLANG $f $i $5 -DPREFIX=R_ -fpass-plugin="$PLUGIN" -c cases.c -o r.o
    $CLANG $f -O1 -c "$HERE/inline/run.c" -o run.o
    ld -m $m -z noexecstack -o run run.o n.o r.o )
}
# inline_all <directory>: every case is in the report as replaced, none of the instructions is left
inline_all() {
  python3 -I - "$1" <<'P'
import collections, glob, json, sys
d = sys.argv[1]
[r] = [json.load(open(f)) for f in glob.glob(d + "/rep/*.json")]
s = r["inline_assembly"]["sites"]
left = collections.Counter((x["instruction"], x["reason"]) for x in s if x["action"] != "replaced")
want = int(open(d + "/count").read())
print(len(s), "of", want, left.most_common(8))
sys.exit(len(s) != want or bool(left) or r["inline_assembly"]["kept"] != 0)
P
}
# inline_code <directory>: no instruction of the list is left; where the report says constant time, no
# conditional jump and no jump through a register
inline_code() {
  objdump -d --no-show-raw-insn "$1/r.o" > "$1/r.dis" && python3 -I - "$1" "$HERE/../lib/lower/inline.inc" <<'P'
import re, sys
d, source = sys.argv[1:]
ops = dict(re.findall(r'^    \{"(\w+)", Op::\w+, [\d |]+, (true|false)\}', open(source).read(), re.M))
names = re.findall(r"// (\w+)", open(d + "/cases.c").read())
cur, bad, seen = None, [], 0
for l in open(d + "/r.dis"):
    m = re.match(r"[0-9a-f]+ <(R_(\d+)|[^>]+)>:", l)
    if m:
        cur, seen = m[2] and names[int(m[2])], seen + bool(m[2])
    elif cur and "\t" in l:
        op = l.split("\t")[1].split()[0]
        # rep bsf (of a value that is not 0) prints as tzcnt; an Ivy Bridge has popcnt
        allowed = op == "tzcnt" or (op.startswith("popcnt") and "ivybridge" in d)
        if re.fullmatch("(" + "|".join(ops) + ")[bwlq]?", op) and not allowed:
            bad.append((cur, op))
        if ops[cur] == "true" and re.match(r"j(?!mp)|loop|call|div|jmp\s+\*", op):
            bad.append((cur, op, "not constant time"))
print(len(ops), "instructions,", seen, "cases;", sorted(set(bad))[:20])
sys.exit(bool(bad) or not seen or len(ops) < 50)
P
}
# inline_loops <directory> <64|32> <att|intel> <cpu> <-O...>: LLVM turns a cmov in a loop into a jump when it
# thinks that pays. A loop around a replacement said to be constant time has as many conditional jumps as
# the same loop around the real instruction, and no call.
inline_loops() {
  local d=$1 i=; [ "$3" = intel ] && i=-masm=intel
  local f="-m$2 -msse2 -ffreestanding -fno-stack-protector -fno-pic -fcf-protection=none -w -I. $i $5 -DLOOP -c cases.c"
  ( set -e; cd "$d"; $CLANG $f -DPREFIX=N_ -o ln.o
    SWAROG_LOWER_ALL=1 SWAROG_TARGET_CPU=$4 $CLANG $f -DPREFIX=R_ -fpass-plugin="$PLUGIN" -o lr.o
    for x in ln lr; do objdump -d --no-show-raw-insn $x.o > $x.dis; done ) && python3 -I - "$d" "$HERE/../lib/lower/inline.inc" <<'P'
import re, sys
d, source = sys.argv[1:]
ops = dict(re.findall(r'^    \{"(\w+)", Op::\w+, [\d |]+, (true|false)\}', open(source).read(), re.M))
names = re.findall(r"// (\w+)", open(d + "/cases.c").read())
def jumps(f, prefix):
    out, cur = {}, None
    for l in open(d + "/" + f):
        m = re.match(r"[0-9a-f]+ <([^>]+)>:", l)
        if m:
            k = re.fullmatch(prefix + r"(\d+)", m[1])
            cur = int(k[1]) if k else None
            if k: out[cur] = 0
        elif cur is not None and "\t" in l:
            out[cur] += bool(re.match(r"j(?!mp)|loop|call|div|jmp\s+\*", l.split("\t")[1]))
    return out
n, r = jumps("ln.dis", "N_"), jumps("lr.dis", "R_")
bad = [(names[k], n[k], r.get(k)) for k in n if ops[names[k]] == "true" and n[k] != r.get(k)]
print(len(n), "loops, at least one jump in", sum(v > 0 for v in n.values()), "; other jumps:", sorted(set(bad))[:20])
sys.exit(bool(bad) or not n or len(n) != len(r) or not all(n.values()))
P
}
run_inline() {
  echo "== inline: blocks of inline assembly"
  local b a r cpu opt d want out rc flags="bmi1 bmi2 abm movbe popcnt pni ssse3 sse4_1 sse4_2" f have=1
  for f in $flags; do grep -qw $f /proc/cpuinfo || have=0; done
  for b in 64 32; do for a in att intel; do
    want=$(sed -n "s/^$b $a //p" "$HERE/inline/checksum.txt")
    for r in "x86-64 -O2" "x86-64 -O0" "ivybridge -O2" "haswell -O1"; do
      cpu=${r% *} opt=${r#* }; [ "$b" = 32 ] && [ "$cpu" = x86-64 ] && cpu=pentium-m
      d=$WORK/inline-$b-$a-$cpu$opt
      if ! inline_build "$d" $b $a $cpu $opt > "$WORK/inline.log" 2>&1; then bad "inline/equal $b $a $cpu $opt: build" "$(head -c 400 "$WORK/inline.log")"; continue; fi
      check "inline/$b $a $cpu $opt: all $(cat "$d/count") cases are replaced and reported" inline_all "$d"
      # what LLVM makes for a Haswell needs one
      if [ $cpu = haswell ] && [ $have = 0 ]; then skip "inline/$b $a $cpu $opt: the known results" "it lacks one of $flags"; continue; fi
      out=$("$d/run" x); rc=$?; echo "    $out"
      if [ $rc = 0 ] && [ "${out##*checksum }" = "$want" ]; then ok "inline/$b $a $cpu $opt: the known results"
      else bad "inline/$b $a $cpu $opt: the known results" "checksum ${out##*checksum }, expected $want"; fi
      [ $cpu = haswell ] || check "inline/$b $a $cpu $opt: machine code" inline_code "$d"
      if [ $have = 1 ]; then check "inline/equal $b $a $cpu $opt: the instructions of this processor" inline_same "$want" "$d/run"
      elif [ $HAVE_SDE = 1 ] && [ "$cpu$opt" = "x86-64-O2" -o "$cpu$opt" = "pentium-m-O2" ]; then
        check "inline/equal $b $a $cpu $opt: the instructions of SDE -hsw" inline_same "$want" "$([ $b = 64 ] && echo "$SDE" || echo "$SDE32")" -hsw -- "$d/run"
      else skip "inline/equal $b $a $cpu $opt" "no processor and no SDE run for it"; fi
    done
  done; done
  for b in 64 32; do for r in "x86-64 -O2" "x86-64 -O3" "ivybridge -O3"; do
    cpu=${r% *}; [ $b = 32 ] && [ $cpu = x86-64 ] && cpu=pentium-m
    check "inline/$b att $cpu ${r#* }: constant time in loops, too" inline_loops "$WORK/inline-$b-att-$cpu-O2" $b att $cpu ${r#* }
  done; done
  check "inline/what is replaced, refused and reported" env PLUGIN="$PLUGIN" CLANG="$CLANG" OPT="$OPT" TMPDIR="$WORK" python3 -I "$HERE/inline/test_inline.py"
  [ ! -e "$WORK/last.out" ] || tail -1 "$WORK/last.out" | grep -q '^OK' || cat "$WORK/last.out"
}
inline_same() { # <checksum> <command...>
  local want=$1 out rc; shift
  out=$(timeout 900 "$@" 2>&1); rc=$?
  echo "$out" | tail -8
  [ $rc = 0 ] && [[ $out == *" compared, 0 cases differ"* ]] && [ "${out##*checksum }" = "$want" ]
}
