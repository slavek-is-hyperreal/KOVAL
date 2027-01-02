#!/bin/bash
# SPDX-License-Identifier: MIT
# Mutation checks of guard detection level 2: each change below breaks one
# rule the proofs rest on, so the tests must fail. Works on a copy of the
# repository; the unchanged copy is tested first and must pass.
# Env: WORK (a directory for the copy and its target, default under TMPDIR),
# ONLY (a name: run that mutation alone), GROUP=origin or ways (only the
# mutations of the second proof, or of the ways in, with their tests alone) or
# base (the others).
set -u
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
WORK=${WORK:-${TMPDIR:-/tmp}/swarog-doctor-mutations}
mkdir -p "$WORK/repo" || exit 2
tar -C "$ROOT" --exclude=./target --exclude=.git -cf - . | tar -C "$WORK/repo" -xf - || exit 2
export CARGO_TARGET_DIR=$WORK/target
cd "$WORK/repo" || exit 2
fail=0

TESTS="--lib --test guards --test elf --test origin --test ways"
case "${GROUP:-}" in "") ;; base) TESTS="--lib --test guards --test elf" ;; *) TESTS="--test $GROUP" ;; esac
# shellcheck disable=SC2086 # a list of options
check() { cargo test -p swarog-doctor $TESTS --no-fail-fast -- --skip damaged_files > "$WORK/$1.log" 2>&1; }

# mutate <name> <file> <text> <replacement>: the text must occur exactly once
mutate() {
  local name=$1 file=plugins/doctor/src/$2
  [ -n "${ONLY:-}" ] && [ "$ONLY" != "$name" ] && return
  local group=base
  case "$name" in origin-*) group=origin ;; ways-*) group=ways ;; esac
  [ "${GROUP:-$group}" = "$group" ] || return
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
mutate first-caller-only level2/entries.rs 'incoming.get(&u).unwrap_or(&none).iter().fold(' 'incoming.get(&u).unwrap_or(&none).iter().take(1).fold('
mutate address-taken level2.rs 'if taken.starts.contains(&f.start)' 'if taken.starts.contains(&f.start) && f.start == 0'
mutate initial-value level2.rs '*size, self.file.image.value(*a, *size)' '*size, V::c(0)'
mutate escaped-pointer level2.rs '(!private)' '(!private && o.lo == 0)'
mutate exported-flag level2.rs '*lo < o.hi && o.lo < *h && !own(n)' '*lo < o.hi && o.lo < *h && own(n)'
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
# That the loader enters a function is asked in two places (Solver::new and
# origin.rs, outside): without the first one the second still refuses it
# (origin-loader).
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
# The second proof: every condition of it.
O=level2/origin.rs
mutate origin-meet $O 'edges.iter().fold(old, |a, e| a & self.at(e));' 'edges.iter().fold(0, |a, e| a | self.at(e));'
mutate origin-ring $O 'for p in self.entry.values_mut().filter(|p| cpu::impossible(**p)) {' 'for p in self.entry.values_mut().filter(|p| **p == 1 << 126) {'
mutate origin-named $O 'facts: self.facts_at(g, r.ip), way: Way::Named }' 'facts: self.facts_at(g, r.ip) | !0 >> 1, way: Way::Named }'
mutate origin-direct $O 'let facts = facts.filter(|p| !cpu::impossible(*p)).unwrap_or(0);' 'let facts = facts.unwrap_or(0) | !0 >> 1;'
mutate origin-unknown-code $O $'let Some(g) = self.unit_of_ref(r) else {\n                    refuse(No::UnknownCode, r.to, r.ip);' $'let Some(g) = self.unit_of_ref(r) else {'
mutate origin-inner $O '_ if !start => refuse(No::Inner, r.to, r.ip),' '_ if !start => {}'
mutate origin-own-tests $O 'self.refused.get(&u).is_none_or(|r| !r.inside)' 'self.refused.get(&u).is_none_or(|r| !r.inside || u == u)'
mutate origin-beside $O 'if r.kind == Use::Take && !other {' 'if r.kind == Use::Take && !other && r.to == 0 {'
mutate origin-runs-into $O 'facts: self.facts_at(g, from.ip()), way: Way::Runs }' 'facts: !0 >> 1, way: Way::Runs }'
mutate origin-padding $O 'Mnemonic::Nop if !start => before,' 'Mnemonic::Nop if !start => None,'
mutate origin-inside-before $O 'self.runs.push((f.start, *x, NO_FN));' ''
mutate origin-after-call $O 'if self.stops(from) {' 'if self.stops(from) || from.flow_control() == FlowControl::Call {'
mutate origin-pads $O 'Some(g) => edges.push(Edge { from: g, ip: *pad, facts: 0, way: Way::Pad }),' 'Some(_) => {}'
mutate origin-words $O $'                if !fine {\n' $'                if !fine && w.at == 0 {\n'
mutate origin-got-slot $O 'let fine = if self.in_got(w.at) { self.plain_slot(w.at, words, computed) }' 'let fine = if self.in_got(w.at) { true }'
mutate origin-got-width $O 'r.to == at && r.size == 8 ||' 'r.to == at ||'
mutate origin-got-named $O '_ => r.to < lo || computed.thread.contains(&r.to),' '_ => true,'
mutate origin-relr $O 'v.extend((0..63).filter(|i| x >> (i + 1) & 1 == 1).map(|i| next.wrapping_add(i * 8)));' ''
mutate origin-relr-place $O '                    v.push(x);
' ''
mutate origin-half-word $O 'if fixed && is(v) && !(code && self.explained(v, at)) {' 'if fixed && is(v) && at == 0 {'
mutate origin-symbols $O $'e.dynsym\n            .iter()\n            .filter(|s| s.exported())' $'e.dynsym\n            .iter()\n            .filter(|s| s.exported() && s.typ == elf::STT_FUNC && s.size > 0)'
mutate origin-loader $O '            .chain([e.entry])
' ''
mutate origin-neighbour $O 'refuse(No::Hidden, *to, *ip);' ''
mutate origin-computed $O 'c.lost.get_or_insert(x.ip());' ''
mutate origin-own-label $O 'c.bases.extend(result.from.into_iter().chain([r.to]));' ''
mutate origin-got-computed $O '            && computed.named.range(lo..hi).next().is_none()' ''
mutate origin-where $O 'self.here.get_or_insert(x.ip());' ''
mutate origin-self-relative $O 'if !code && is(high) {' 'if !code && is(high) && at == 0 {'
mutate origin-table-relative $O 'if bases.contains(&base) && !far(m) {' 'if bases.contains(&base) && !far(m) && at == 0 {'
mutate origin-table-inside $O 'if other.is_some_and(|u| f.unit(u).index(to).is_some()) {' 'if other.is_some() && at == 0 {'
mutate origin-file-start $O 'filter(|a| *a >= image && *a - image < headers)' 'filter(|a| *a == 1)'
mutate origin-got-offset $O 's.name.starts_with(".got") || s.name == ".text")' 's.name == ".text")'
mutate origin-hidden-bytes $O $'if is(to) && !self.explained(to, at) {\n                        refuse(to, No::Hidden, at);' 'if is(to) && !self.explained(to, at) {'
mutate origin-mask $O 'And if explicit(0) && explicit(1) && one => kept = Some(a),' ''
mutate origin-number $O '            return Step { unknown: true, from: Some(to), ..Step::default() };' '            return Step::default();'
mutate origin-any-other-use $O $'                if (register || memory) && !jumps {\n                    unknown = Some(a);' $'                if (register || memory) && !jumps {\n'
mutate origin-in-memory $O 'if (register || memory) && !jumps {' 'if register && !jumps {'
mutate origin-part-read $O '1.. if all => part = Some(a),' '1.. if all => {}'
mutate origin-mixed-out $O 'filter(|h| h.1 == MIXED).map(|h| h.0)' 'filter(|h| h.1 == 98).map(|h| h.0)'
mutate origin-half $O 'size == 32 && fixed;' 'size == 31;'
mutate origin-number-memory $O '_ if memory => return' '_ if memory && x.len() == 0 => return'
mutate origin-mixed $O '            Xor if explicit(0) && explicit(1) => mixed = Some(a),' '            Xor if explicit(0) && explicit(1) => {}'
mutate origin-moved $O '                    None => kept = Some(a),' '                    None => {}'
mutate origin-bit-xor $O 'Xor => a ^ k,' 'Xor => a,'
mutate origin-bit-or $O 'Or => a | k,' 'Or => a,'
mutate origin-flag-slot $O 'if w.at != w.to && !(self.in_got(w.at) && self.plain_slot(w.at, words, computed)) {' 'if w.at != w.to && !self.in_got(w.at) {'
mutate origin-text-inner $O 'if fixed && (code || at & 3 != 0) && d.get(i + 4..i + 8) == Some(&[0; 4])' 'if fixed && code && d.get(i + 4..i + 8) == Some(&[1; 4])'
mutate origin-tested-units $O '        used.extend(tested);' '        drop(tested);'
mutate origin-over-start $O 'if from.next_ip() > lo {' 'if from.next_ip() > lo && lo == 0 {'
mutate origin-word-beside $O 'if !other && !self.called_as_it_stands(w.at, w.to) {' 'if !other && w.at == 0 {'
mutate origin-pad-base $O '*enc == 0xff || enc & 0x70 == 0' '*enc == 0xff || *enc != 0'
mutate origin-flag-word $O 'if e.etype == 2 && of(u64::from(v)).is_some() && !(code && noted(u64::from(v))) {' 'if e.etype == 2 && at == 0 {'
mutate origin-flag-operand $O 'if of(to).is_some() && !seen && !noted(to) {' 'if of(to).is_some() && !seen && !noted(to) && at == 0 {'
mutate origin-flag-setter $O $'                if no.inside {\n' $'                if no.inside && u == usize::MAX {\n'
mutate origin-kinds-apart analyze.rs '.entry((s.mnemonic, s.key, state, code, second))' '.entry((s.mnemonic, s.key, state, code, false))'
mutate origin-not-counted level2.rs 'Ok(v) if counts(ORIGIN) =>' 'Ok(v) if !counts(ORIGIN) =>'
mutate origin-own-table $O $'o.fail.is_some() || o.tables.contains(&to)' 'o.fail.is_some() || o.tables.len() < 99999'
# The first proof: every way in, every write of a flag, every address that
# leaves what the analysis models.
N=level2/entries.rs
mutate ways-refused $N 'if let Some(no) = no {' 'if let Some(no) = no.filter(|_| u == usize::MAX) {'
mutate ways-edges $N 'matches!(e.way, Way::Runs | Way::Pad)' 'matches!(e.way, Way::Pad)'
mutate ways-pads $N 'matches!(e.way, Way::Runs | Way::Pad)' 'matches!(e.way, Way::Runs)'
mutate ways-hidden $N 'self.hidden(&used, words, computed, &mut refused, false)?;' ''
mutate ways-unknown-arithmetic $N 'self.seen.here.or(computed.lost)' 'self.seen.here'
mutate ways-where $N 'self.seen.here.or(computed.lost)' 'computed.lost'
mutate ways-middles $N 'self.middles();' 'HashMap::new();'
mutate ways-inside $N 'any |= self.inside.insert(*u, text).is_none();' ''
mutate ways-setters $N 'self.setters().into_iter().chain(f.resolvers.iter().copied()).collect()' 'f.resolvers.iter().copied().collect()'
mutate ways-flags $N 'for (lo, at) in &e.flags {' 'for (lo, at) in e.flags.iter().filter(|x| x.0 == 1) {'
mutate ways-flag-word $O 'if w.at != w.to && !(self.in_got(w.at)' 'if w.at == 1 && !(self.in_got(w.at)'
mutate ways-flag-half $O 'if e.etype == 2 && of(u64::from(v)).is_some() && !(code && noted(u64::from(v))) {' 'if e.etype == 1 {'
mutate ways-flag-operand $O 'if of(to).is_some() && !seen && !noted(to) {' 'if of(to).is_some() && !seen && !noted(to) && at == 0 {'
mutate ways-flag-symbol level2.rs '.filter(|s| s.exported() && s.value != 0)' '.filter(|s| s.exported() && s.value != 0 && s.typ == 1 && s.size > 0)'
mutate ways-flag-symbol-name level2.rs 'matches!(n, "__cpu_model" | "__cpu_features2")' 'n.starts_with("__cpu_")'
mutate ways-compared level2.rs '(pie || fixed) && skips(&x, w[2].ip())' '(pie || fixed)'
mutate ways-symbols $O $'e.dynsym\n            .iter()\n            .filter(|s| s.exported())' $'e.dynsym\n            .iter()\n            .filter(|s| s.exported() && s.typ == elf::STT_FUNC)'
mutate ways-personality $O '.chain(entered.iter().copied())' ''
mutate ways-thread-relocations $O 'for at in self.packed() {' 'for at in self.packed().into_iter().take(0) {'
mutate ways-last-call flow.rs 'if !(call && moved && self.world.for_others(n)) {' 'if !call {'
mutate ways-moved flow.rs 'if !(call && moved && self.world.for_others(n)) {' 'if !(call && self.world.for_others(n)) {'
mutate ways-behind level2.rs 'behind(self.elf, self.bytes, self.fs, a).is_none_or(|f| self.called.contains(&f))' 'a != 0'
mutate ways-never-returns level2.rs 'FlowControl::Call => stops(&x.near_branch_target()) || stuck(&x),' 'FlowControl::Call => x.next_ip() >= f.end,'
mutate ways-flag-table $O 'found(t.wrapping_add(far));' ''
mutate ways-inner-packed $O 'if fixed && (code || at & 3 != 0)' 'if fixed && code'
mutate ways-err image.rs '    "exit",' '    "exit", "err",'
mutate ways-relro image.rs '|| relro.iter().any(|(lo, hi)| *lo <= s.addr && end <= *hi);' '|| s.name.starts_with(".data.rel.ro") || relro.iter().any(|(lo, hi)| *lo <= s.addr && end <= *hi);'
mutate ways-own-call flow.rs 'FlowControl::Call if own_call(u, starts, &x) => {' 'FlowControl::Call if own_call(u, starts, &x) && ip == 0 => {'
mutate ways-forget flow.rs $'        for v in held {\n            self.escape(&v);' $'        for v in held.iter().take(0) {\n            self.escape(v);'
mutate ways-return-address flow.rs 'for v in top.iter().chain(s.x[..2].iter().flatten()) {' 'for v in s.x[..2].iter().flatten() {'
mutate ways-vector-result flow.rs 'for v in top.iter().chain(s.x[..2].iter().flatten()) {' 'for v in top.iter() {'
mutate ways-vector-argument flow.rs 'for v in s.x[..8].iter()' 'for v in s.x[..0].iter()'
mutate ways-stack-arguments flow.rs 'const ARGUMENTS: i64 = 64;' 'const ARGUMENTS: i64 = 0;'
mutate ways-thunk flow.rs 'let taken = self.world.takes(t);' 'let taken = 0u16;'
mutate ways-nameless-thunk level2.rs 'return !conventional();' 'return 0;'
mutate ways-thunk-saves flow.rs 'next.is_none_or(|y| y.flow_control() != FlowControl::Return);' 'next.is_none_or(|y| y.ip() != 0);'
mutate ways-kept-register flow.rs 'let (general, vector) = callee.map_or((!0, !0), |t| self.world.changes(t));' 'let (general, vector) = (!0u16, !0u16);'
mutate ways-turned flow.rs 'if to.is_empty() || to.iter().any(|x| !place(x.0)) {' 'if to.len() > 99 {'
mutate ways-derived flow.rs 'to.iter().filter(|x| place(x.0)).for_each(|x| self.world.derive(x.0));' ''
mutate ways-second-return image.rs 'TWICE.contains(&n)' 'TWICE.contains(&n) && n.len() > 99'
mutate ways-own-second-return level2.rs '|| reads_return_address(&self.unit(self.unit_of[f]), a)' ''
exit $fail
