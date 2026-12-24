#!/usr/bin/env bash
# Tests check.sh with a stand-in doctor, one fault per case, and resolve.sh with
# a local repository. Needs jq and git, and a user that file modes apply to.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
command -v jq >/dev/null && command -v git >/dev/null || { echo "jq and git are required"; exit 2; }
T=$(mktemp -d) || exit 2
trap 'chmod -R u+rwX "$T"; rm -r "$T"' EXIT
cd "$T" || exit 2

# The stand-in answers what the second line of the file asks for.
cat > doctor <<'STUB'
#!/usr/bin/env bash
mode=$(sed -n 2p "$2")
g=0 u=0 k=0 rc=0 findings='[]' reasons='[]' libs='[]' tz=0 tzf=null tzt=null
finding() { printf '[{"code":"%s","function":"f","count":3,"target_passes":true,"text":"%s"}]' "$1" "$2"; }
case "$mode" in
  clean) ;;
  guarded) g=1 ;;
  unguarded) u=1 rc=1 ;;
  unknown) k=1 rc=1 ;;
  no-os) g=3 findings=$(finding missing_os_check "no test of the operating system") ;;
  wrong-test) k=1 rc=1 findings=$(finding wrong_feature_test "a test of sse4.2") ;;
  tzcnt) tz=3 tzf='[{"name":"_Zx","demangled":"low|bit()","address":"0x10","count":3}]' tzt=1 ;;
  tzcnt-no-list) tz=2 ;;
  tzcnt-unguarded) tz=1 u=1 rc=1 ;;
  partial) reasons='["no section headers"]' rc=3 ;;
  partial-silent) rc=3 ;;
  no-library) libs='[{"name":"libx.so"}]' rc=1 ;;
  exit1-empty) rc=1 ;;
  exit2) echo '{"type":"error","message":"usage"}'; exit 2 ;;
  exit4) rc=4 ;;
  exit101) rc=101 ;;
  garbage) echo 'not json'; exit 0 ;;
  no-files) echo '{"type":"doctor","files":[],"closure":{"unresolved":[]}}'; exit 0 ;;
  no-counts) echo '{"type":"doctor","files":[{"name":"f","counts":{}}],"closure":{"unresolved":[]}}'; exit 0 ;;
  *) echo "stand-in: unknown mode '$mode'" >&2; exit 99 ;;
esac
jq -cn --argjson g $g --argjson u $u --argjson k $k --argjson f "$findings" --argjson r "$reasons" --argjson l "$libs" \
  --argjson tz $tz --argjson tzf "$tzf" --argjson tzt "$tzt" \
  '{type:"doctor", files:[({name:"d/f", error:null, not_analysed:$r, findings:$f, functions:[], counts:{guarded:$g, unguarded:$u, unknown:$k}, tzcnt_on_non_bmi:$tz}
    + if $tzf then {tzcnt_functions:$tzf, tzcnt_functions_total:$tzt} else {} end)], closure:{unresolved:$l}}'
exit $rc
STUB
chmod +x doctor

elf() { printf '\177ELF\n%s\n' "$2" > "$1"; }
for m in clean guarded unguarded unknown no-os wrong-test tzcnt tzcnt-no-list tzcnt-unguarded partial partial-silent no-library exit1-empty exit2 exit4 exit101 garbage no-files no-counts; do elf "$m" "$m"; done
mkdir blank mixed secret links nosearch brackets adir
elf 'blank/my app' unguarded
elf mixed/app clean
printf '#!/bin/sh\n' > mixed/script
elf 'brackets/a[1]' unguarded
elf secret/open clean
elf secret/closed unguarded
chmod 000 secret/closed
elf links/app clean
ln -s gone links/dangling
elf nosearch/app unguarded
chmod 600 nosearch
mkdir -p star tree/open tree/closed pass711/dir deep/a/shut plain/sub
elf 'star/*' clean
elf star/app unguarded
elf tree/open/app clean
elf tree/closed/app unguarded
chmod 000 tree/closed
elf pass711/dir/app clean
chmod 111 pass711/dir
elf deep/top clean
elf deep/a/shut/app unguarded
chmod 000 deep/a/shut
elf plain/app clean
chmod 000 plain/sub
[ ! -r secret/closed ] || { echo "FAIL: a file of mode 000 is readable here (root?): the unreadable cases cannot be tested"; exit 1; }

cases=0 failed=0
# run name "binaries" [fail-on [closure]]
run() {
  : > out; : > summary
  SWAROG="$T/doctor" BINARIES="$2" FAIL_ON="${3:-unguarded}" CLOSURE="${4:-false}" GITHUB_OUTPUT="$T/out" GITHUB_STEP_SUMMARY="$T/summary" \
    bash "$here/check.sh" > log 2>&1
  rc=$?
  name=$1 cases=$((cases+1)) ok=1
}
bad() { echo "FAIL $name: $1"; ok=0 failed=$((failed+1)); sed 's/^/    | /' log; }
# expect exit result [key=value ...]
expect() {
  local result kv
  [ "$rc" = "$1" ] || { bad "exit $rc, expected $1"; return; }
  result=$(sed -n 's/^result=//p' out)
  [ "$result" = "$2" ] || { bad "result '$result', expected '$2'"; return; }
  shift 2
  for kv in "$@"; do grep -qx -- "$kv" out || { bad "no output $kv"; return; }; done
}
says() { [ $ok = 0 ] || grep -qF -- "$2" "$1" || bad "$1 does not say: $2"; }

run "a clean file" clean;                           expect 0 pass checked=1
run "a guarded file" guarded;                       expect 0 pass checked=1 guarded=1
run "a mistyped name beside a good one" "clean no-such"; expect 2 fail; says log "no-such"
run "two mistyped names" "no-one clean no-two";     expect 2 fail; says log no-one; says log no-two
run "a mistyped name alone" no-such;                expect 2 fail
run "a glob without a match" "clean nothing-*";     expect 2 fail; says log 'nothing-*'
run "a blank input" " ";                            expect 2 fail
run "a directory" "clean adir";                     expect 2 fail
run "names on several lines" $'clean\nguarded\n';   expect 0 pass checked=2
run "a glob that finds a name with a blank" "clean blank/*"; expect 1 fail unguarded=1 checked=2
run "a name with a blank, written as it is" "clean blank/my app"; expect 2 fail; says log "my?app"
run "a name with a blank, written with ?" 'blank/my?app'; expect 1 fail unguarded=1
run "a name with brackets, written as it is" 'brackets/a[1]'; expect 1 fail unguarded=1
run "a glob that finds a name with brackets" 'brackets/*'; expect 1 fail unguarded=1
run "a name that is no ELF file" "clean mixed/script"; expect 2 fail; says log "mixed/script"
run "a script beside an ELF file under one glob" 'mixed/*'; expect 0 pass checked=1
run "a file that may not be read, beside a good one" 'secret/*'; expect 3 incomplete checked=1 not-analysed=1; says summary secret/closed
run "a file that may not be read, alone" secret/closed; expect 3 incomplete checked=0 not-analysed=1
run "a link that leads nowhere" 'links/*';          expect 3 incomplete checked=1 not-analysed=1
run "a directory that may not be searched" 'clean nosearch/*'; expect 3 incomplete not-analysed=1

run "a file really named * does not replace the glob" 'star/*'; expect 1 fail checked=2 unguarded=1
run "a directory that may not be listed, under */" 'tree/*/app'; expect 3 incomplete checked=1 not-analysed=1; says summary tree/closed
run "a directory that may not be listed, under **" 'deep/**';    expect 3 incomplete checked=1 not-analysed=1; says summary deep/a/shut
run "a directory that may not be listed, under **/name" 'deep/**/top'; expect 3 incomplete not-analysed=1
run "such a directory and no other match" 'tree/clos*/app';      expect 3 incomplete checked=0
run "a directory to pass through, not to list" 'pass711/*/app';  expect 0 pass checked=1
run "the same, written in full" pass711/dir/app;                 expect 0 pass checked=1
run "a directory the pattern does not enter" 'plain/*';          expect 0 pass checked=1
run "empty binaries" "";                                         expect 2 fail
run "closure, a clean file" clean unguarded true;                expect 0 pass checked=1
run "closure, a library not found" no-library unguarded true;    expect 3 incomplete

run "exit 1: unguarded" unguarded;                  expect 1 fail unguarded=1
run "exit 1: unknown" unknown;                      expect 0 warn unknown=1
run "exit 1: unknown, fail-on unknown" unknown unknown; expect 1 fail
run "exit 1: unguarded, fail-on never" unguarded never; expect 0 warn
run "exit 1: a library not found" no-library;       expect 3 incomplete
run "exit 1 with nothing to explain it" exit1-empty; expect 2 fail
run "exit 3 with a reason" partial never;           expect 3 incomplete not-analysed=1; says summary "no section headers"
run "exit 3 without a reason" partial-silent never; expect 3 incomplete not-analysed=1; says summary "exit status 3"
run "exit 2" exit2;                                 expect 2 fail
run "exit 4" exit4;                                 expect 2 fail; says log "exit status 4"
run "exit 101" exit101;                             expect 2 fail; says log "exit status 101"
run "output that is not JSON" garbage;              expect 2 fail
run "a report without files" no-files;              expect 2 fail
run "a report without counts" no-counts;            expect 2 fail
run "a failed doctor beside a good file" "clean exit4"; expect 2 fail
for f in unguarded unknown never; do
  run "no test of the operating system, fail-on $f" no-os $f; expect 0 warn guarded=3
  says summary "operating system"; says summary "f: no test"; says log "::warning::no-os"
done
run "a test of the wrong feature" wrong-test;       expect 1 fail

# tzcnt on a target without BMI1: said in every case, never changes the result.
for f in unguarded unknown never; do
  run "tzcnt that runs as bsf, fail-on $f" tzcnt $f; expect 0 pass tzcnt-as-bsf=3
  says summary 'f: 3, first in low?bit() (0x10)'; says summary "Software Developer"; says log "::notice::3 tzcnt"
  [ $ok = 0 ] || ! grep -qE '::(warning|error)::' log || bad "warns"
done
run "tzcnt, an older doctor without the function list" tzcnt-no-list; expect 0 pass tzcnt-as-bsf=2; says summary "f: 2"
run "tzcnt beside an unguarded site" tzcnt-unguarded; expect 1 fail tzcnt-as-bsf=1 unguarded=1
run "no tzcnt, no word of it" clean;                expect 0 pass tzcnt-as-bsf=0
[ $ok = 0 ] || ! grep -q tzcnt summary log || bad "speaks of tzcnt"

# resolve.sh: the name of a tag or branch is not the program; its commit is.
git() { command git -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false -c tag.gpgsign=false -c init.defaultBranch=main "$@"; }
git init -q repo
commit() { git -C repo commit -q --allow-empty -m "$1"; git -C repo rev-parse HEAD; }
one=$(commit one)
git -C repo tag v0
git -C repo tag -a -m v1 v1
git -C repo branch side
git -C repo branch other/v0
# resolve name version expected-commit (empty: must fail and print nothing)
resolve() {
  local got rc
  got=$(bash "$here/resolve.sh" "$2" "file://$T/repo" 2>log); rc=$?
  name=$1 cases=$((cases+1))
  if [ -n "$3" ]; then [ $rc = 0 ] && [ "$got" = "$3" ] || bad "exit $rc, '$got', expected $3"
  else [ $rc != 0 ] && [ -z "$got" ] || bad "exit $rc, '$got', expected a failure"; fi
}
resolve "a light tag" v0 "$one"
resolve "an annotated tag gives its commit" v1 "$one"
two=$(commit two)
git -C repo tag -f v0 >/dev/null
git -C repo tag -f -a -m v1 v1 >/dev/null
resolve "the same tag, moved" v0 "$two"
resolve "the same annotated tag, moved" v1 "$two"
resolve "a branch" main "$two"
resolve "a branch behind" side "$one"
resolve "a full ref" refs/tags/v0 "$two"
resolve "a full commit hash" "$one" "$one"
resolve "a short hash" "${one:0:12}" ""
resolve "an unknown name" v9 ""
name="a repository that cannot be reached" cases=$((cases+1))
! bash "$here/resolve.sh" v0 "file://$T/nowhere" >log 2>&1 || bad "exit 0, expected a failure"

echo "$cases cases, $failed failed checks"
[ $cases -gt 0 ] && [ $failed -eq 0 ]
