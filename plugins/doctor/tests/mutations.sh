#!/bin/bash
# SPDX-License-Identifier: MIT
# Mutation checks of guard detection level 2: each change below breaks one
# rule the proofs rest on, so the tests must fail. Works on a copy of the
# repository; the unchanged copy is tested first and must pass.
# Env: WORK (a directory for the copy and its target, default under TMPDIR),
# ONLY (a name: run that mutation alone), GROUP=origin (only the mutations of
# the second proof, with its tests alone).
set -u
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
WORK=${WORK:-${TMPDIR:-/tmp}/swarog-doctor-mutations}
mkdir -p "$WORK/repo" || exit 2
tar -C "$ROOT" --exclude=./target --exclude=.git -cf - . | tar -C "$WORK/repo" -xf - || exit 2
export CARGO_TARGET_DIR=$WORK/target
cd "$WORK/repo" || exit 2
fail=0

TESTS="--lib --test guards --test elf --test origin"
[ "${GROUP:-}" = origin ] && TESTS="--test origin"
# shellcheck disable=SC2086 # a list of options
check() { cargo test -p swarog-doctor $TESTS --no-fail-fast -- --skip damaged_files > "$WORK/$1.log" 2>&1; }

# mutate <name> <file> <text> <replacement>: the text must occur exactly once
mutate() {
  local name=$1 file=plugins/doctor/src/$2
  [ -n "${ONLY:-}" ] && [ "$ONLY" != "$name" ] && return
  [ "${GROUP:-}" = origin ] && [ "${name#origin-}" = "$name" ] && return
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
mutate origin-runs-into $O 'facts: self.facts_at(g, from.ip()), way: Way::Direct }' 'facts: !0 >> 1, way: Way::Direct }'
mutate origin-padding $O 'Mnemonic::Nop if !start => before,' 'Mnemonic::Nop if !start => None,'
mutate origin-inside-before $O 'self.runs.push((f.start, *x, NO_FN));' ''
mutate origin-after-call $O 'if self.stops(from) {' 'if self.stops(from) || from.flow_control() == FlowControl::Call {'
mutate origin-pads $O 'Some(g) => edges.push(Edge { from: g, ip: *pad, facts: 0, way: Way::Direct }),' 'Some(_) => {}'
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
mutate origin-computed $O $'                    if foreign {\n                        return Err(Incomplete::Computed(x.ip()));' $'                    if foreign && x.len() == 0 {\n                        return Err(Incomplete::Computed(x.ip()));'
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
mutate origin-mixed-out $O 'find(|h| h.1 == MIXED).map(|h| h.0)' 'find(|h| h.1 == 98).map(|h| h.0)'
mutate origin-half $O 'size == 32 && fixed;' 'size == 31;'
mutate origin-number-memory $O '_ if memory => return' '_ if memory && x.len() == 0 => return'
mutate origin-mixed-call $O 'FlowControl::Call | FlowControl::IndirectCall => &[RDI, RSI, RDX, RCX, R8, R9],' ''
mutate origin-mixed $O '            Xor if explicit(0) && explicit(1) => mixed = Some(a),' '            Xor if explicit(0) && explicit(1) => {}'
mutate origin-moved $O '                    None => kept = Some(a),' '                    None => {}'
mutate origin-bit-xor $O 'Xor => a ^ k,' 'Xor => a,'
mutate origin-bit-or $O 'Or => a | k,' 'Or => a,'
mutate origin-flag-name $O 'if flags.iter().any(|(lo, hi)| s.value < *hi' 'if s.size > 0 && flags.iter().any(|(lo, hi)| s.value < *hi'
mutate origin-flag-slot $O 'if !(self.in_got(w.at) && self.plain_slot(w.at, words, computed)) {' 'if !self.in_got(w.at) {'
mutate origin-text-inner $O 'if fixed && code && d.get(i + 4..i + 8) == Some(&[0; 4])' 'if fixed && code && d.get(i + 4..i + 8) == Some(&[1; 4])'
mutate origin-tested-units $O '        used.extend(tested);' '        drop(tested);'
mutate origin-over-start $O 'if from.next_ip() > lo {' 'if from.next_ip() > lo && lo == 0 {'
mutate origin-word-beside $O 'if !other && !self.called_as_it_stands(w.at, w.to) {' 'if !other && w.at == 0 {'
mutate origin-pad-base $O '*enc == 0xff || enc & 0x70 == 0' '*enc == 0xff || *enc != 0'
mutate origin-flags $O '        self.flags_are_private(&words, &computed)?;' ''
mutate origin-flag-word $O 'if e.etype == 2 && of(u64::from(v)).is_some() && !(code && noted(u64::from(v))) {' 'if e.etype == 2 && at == 0 {'
mutate origin-flag-operand $O 'if of(to).is_some() && !seen && !noted(to) {' 'if of(to).is_some() && !seen && !noted(to) && at == 0 {'
mutate origin-flag-setter $O $'                if no.inside {\n' $'                if no.inside && u == usize::MAX {\n'
mutate origin-kinds-apart analyze.rs '(GuardState::Guarded, "address_origin"),' '(GuardState::Guarded, ""),'
exit $fail
