#!/bin/bash
# SPDX-License-Identifier: MIT
# Mutation checks of guard detection level 2: each change below breaks one
# rule the proofs rest on, so the tests must fail. Works on a copy of the
# repository; the unchanged copy is tested first and must pass.
# Env: WORK (a directory for the copy and its target, default under TMPDIR),
# ONLY (a name: run that mutation alone).
set -u
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
WORK=${WORK:-${TMPDIR:-/tmp}/swarog-doctor-mutations}
mkdir -p "$WORK/repo" || exit 2
tar -C "$ROOT" --exclude=./target --exclude=.git -cf - . | tar -C "$WORK/repo" -xf - || exit 2
export CARGO_TARGET_DIR=$WORK/target
cd "$WORK/repo" || exit 2
fail=0

check() { cargo test -p swarog-doctor --lib --test guards --test elf --no-fail-fast -- --skip damaged_files > "$WORK/$1.log" 2>&1; }

# mutate <name> <file> <text> <replacement>: the text must occur exactly once
mutate() {
  local name=$1 file=plugins/doctor/src/$2
  [ -n "${ONLY:-}" ] && [ "$ONLY" != "$name" ] && return
  cp "$ROOT/$file" "$file"
  python3 - "$file" "$3" "$4" <<'P' || { echo "$name: the mutation does not apply"; fail=1; return; }
import sys
p, a, b = sys.argv[1:]
s = open(p).read()
if s.count(a) != 1: sys.exit(1)
open(p, "w").write(s.replace(a, b))
P
  if check "$name"; then
    echo "$name: NOT DETECTED"; fail=1
  elif ! grep -q '^test result: FAILED' "$WORK/$name.log"; then
    echo "$name: does not build"; fail=1
  else
    echo "$name: detected by $(grep -c '^test .* FAILED$' "$WORK/$name.log") tests: $(sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' "$WORK/$name.log" | tr '\n' ' ')"
  fi
  cp "$ROOT/$file" "$file"
}

if [ -z "${ONLY:-}" ]; then
  check control && echo "control: passes" || { echo "control FAILS"; tail -20 "$WORK/control.log"; exit 1; }
fi
mutate meet-over-paths flow.rs 'p: pa & pb,' 'p: pa | pb,'
mutate value-join value.rs '(x[i].0 & y[i].0, x[i].1 & y[i].1)' '(x[i].0 | y[i].0, x[i].1 | y[i].1)'
mutate wrong-side flow.rs 'a.p |= yes;' 'a.p |= yes | no;'
mutate bit-mapping cpu.rs 'b("avx2", Some(C::AVX2), 7, 0, Ebx, 5)' 'b("avx2", Some(C::AVX2), 7, 0, Ecx, 5)'
mutate generous-implication cpu.rs '("avx", &["sse4_2", "xsave"])' '("avx", &["sse4_2", "xsave"]), ("sse4_2", &["avx2"])'
mutate first-caller-only level2.rs 'incoming.get(&u).unwrap_or(&none).iter().fold(' 'incoming.get(&u).unwrap_or(&none).iter().take(1).fold('
mutate address-taken level2.rs 'if taken.starts.contains(&f.start)' 'if taken.starts.contains(&f.start) && f.start == 0'
mutate initial-value level2.rs '*size, self.file.image.value(*a, *size)' '*size, V::c(0)'
mutate escaped-pointer level2.rs '(!private)' '(!private && o.lo == 0)'
mutate exported-flag level2.rs '*lo < hi && a < *h && !n.starts_with("__cpu_")' '*lo < hi && a < *h && n.starts_with("__cpu_")'
# Without the pad list a pad is still entered with nothing proven (as code
# nothing visible leads to), so dropping the list is no error; giving pads
# every fact is.
mutate landing-pads flow.rs $'for a in &u.pads {\n            ins.insert(*a, unknown());' $'for a in &u.pads {\n            ins.insert(*a, State { p: !0 >> 1, ..unknown() });'
mutate os-check level2.rs '.then_some(p & n.os == n.os)' '.then_some(p & n.os == n.os || n.os != 0)'
mutate stack-escape flow.rs 'if s.leaked || top.is_none() {' 'if top.is_none() {'
mutate unknown-subleaf cpu.rs '(!has_subleaves || sub == Some(x.sub))' '(!has_subleaves || sub != Some(99))'
# Ifunc resolvers.
mutate selection-facts level2.rs '.push((u, ip, Some(*p)));' '.push((u, ip, Some(*p | !0 >> 1)));'
mutate selection-meet flow.rs '.map(|(a, f)| (a, f | x.p))' '.map(|(a, f)| (a, f | !0 >> 1))'
mutate no-selection level2.rs '.push((u, ip, Some(*p)));' ';'
mutate unfollowed-resolver level2.rs '                    if !selected {' '                    if !selected && r.to == 0 {'
mutate loader-entry level2.rs '|| loader.contains(&a)' '|| loader.contains(&0)'
mutate overlap level2.rs 'if n.overlap || f.unit(u).index(n.ip).is_none() {' 'if f.unit(u).index(n.ip).is_none() && n.ip == 0 {'
mutate scratch-rdx flow.rs 'self.one_result = u.ranges.len() == 1 && self.world.resolver(u);' 'self.one_result = false;'
mutate stray-branch analyze.rs 'if aligned && fi.is_some() {' 'if aligned && fi.is_none() {'
mutate section-limit code.rs 'v.problem("too many segments or sections".into());' ''
# What cannot be read.
mutate wide-store-wraps flow.rs 'o.wrapping_add(8 * k)' 'o + 8 * k'
mutate entry-not-decoded flow.rs 'if u.index(a).is_none() {' 'if u.index(a).is_none() && a == 0 {'
mutate stray-only-branches code.rs 'let a = near(x).then(|| x.near_branch_target())?;' 'let a = x.near_branch_target();'
mutate loaded-bytes-win code.rs 'if size > 0 && !replaced {' 'if size > 0 {'
mutate section-mapping code.rs '!loaded_as_said(&loads, s) {' '!loaded_as_said(&loads, s) && len == 0 {'
mutate uncovered-bytes code.rs 'if !e.sections.is_empty() {' 'if e.sections.is_empty() {'
mutate data-as-code code.rs 'if a != 0 && exec_load(a) && !v.contains(a) {' 'if a == 1 && exec_load(a) && !v.contains(a) {'
mutate problems-prove-nothing analyze.rs '} else if !view.problems.is_empty() {' '} else if view.problems.len() > 99 {'
mutate object-proofs analyze.rs '= if view.relocatable {' '= if view.relocatable && b.is_empty() {'
mutate truncated-symbols elf.rs 'e.problem("a symbol table is truncated or too large to read");' ''
mutate truncated-relocs elf.rs 'e.problem("a relocation table is truncated or too large to read");' ''
exit $fail
