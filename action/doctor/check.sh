#!/usr/bin/env bash
# Runs `swarog doctor` on every file matching $BINARIES and summarises.
# Env: SWAROG BINARIES MIN_CPU FAIL_ON CLOSURE; optional GITHUB_STEP_SUMMARY, GITHUB_OUTPUT.
# Exit: 0 pass or warn, 1 fail, 2 the check itself failed, 3 incomplete: a file
# was not analysed or could not be read (whatever fail-on says; never a clean
# result).
# BINARIES is split at blanks; every part must name something that gets checked.
set -uo pipefail
: "${SWAROG:?}" "${BINARIES=}" "${MIN_CPU:=x86-64-v2}" "${FAIL_ON:=unguarded}" "${CLOSURE:=false}"
SUMMARY=${GITHUB_STEP_SUMMARY:-/dev/null}
OUT=${GITHUB_OUTPUT:-/dev/null}
# The check itself failed: say so in the output too.
die() { echo "result=fail" >> "$OUT"; exit 2; }
case "$FAIL_ON" in unguarded|unknown|never) ;; *) echo "::error::fail-on must be unguarded, unknown or never"; die;; esac
case "$CLOSURE" in true|false) ;; *) echo "::error::closure must be true or false"; die;; esac
command -v jq >/dev/null || { echo "::error::jq is required"; die; }
# Names come from the build: no control characters (they would start workflow
# commands) and nothing Markdown or HTML reads in the summary.
safe() { printf '%s' "$1" | tr '\000-\037\177`|<>%' '?' | head -c 300; }

shopt -s globstar nullglob
# What one pattern names, in $matches: what the glob finds, and the file of
# exactly that name (a[1]). The empty IFS keeps a name with a blank in one piece.
expand() {
  local IFS= m
  matches=($1)
  if [ -e "$1" ] || [ -L "$1" ]; then
    for m in ${matches[@]+"${matches[@]}"}; do [ "$m" = "$1" ] && return; done
    matches+=("$1")
  fi
}
# Directories the glob $1 had to list or to pass and may not, in $blocked: the
# shell leaves them out without a word.
declare -A shut=()
shut_out() {
  local IFS=/ parts i d before=""
  blocked=()
  [[ $1 == *[*?[]* ]] || return 0
  read -r -d '' -a parts < <(printf '%s\0' "$1")
  for ((i = 0; i <= ${#parts[@]}; i++)); do
    local part=${parts[i]-} prefix="${parts[*]:0:i}" list=0
    [ $i -lt ${#parts[@]} ] || [ "$before" = '**' ] || break
    if [ $i -eq 0 ]; then prefix=.; elif [ -z "$prefix" ]; then prefix=/; fi
    [[ $part == *[*?[]* || $before == '**' ]] && list=1
    before=$part
    expand "$prefix"
    for d in ${matches[@]+"${matches[@]}"}; do
      d=${d%/}; d=${d:-/}
      [ -d "$d" ] && [ -z "${shut[$d]-}" ] || continue
      if [ ! -x "$d" ] || { [ $list = 1 ] && [ ! -r "$d" ]; }; then shut[$d]=1; blocked+=("$d"); fi
    done
  done
}
set -f; patterns=($BINARIES); set +f
[ ${#patterns[@]} -gt 0 ] || { echo "::error::binaries names nothing"; die; }
files=()      # to give to the doctor
unreadable=() # named, but the file cannot be opened
unmatched=0
for pat in "${patterns[@]}"; do
  found=0
  shut_out "$pat"
  for d in ${blocked[@]+"${blocked[@]}"}; do unreadable+=("$d"); found=1; done
  expand "$pat"
  for f in ${matches[@]+"${matches[@]}"}; do
    [ -d "$f" ] && continue
    if [ ! -e "$f" ]; then
      # A link that leads nowhere, or a glob's find that cannot be looked at;
      # anything else is a plain word that names nothing.
      [ -L "$f" ] || [[ $pat == *[*?[]* ]] || continue
      found=1
      d=.; [[ $f != */* ]] || d=${f%/*}
      [ -n "${shut[$d]-}" ] || unreadable+=("$f")  # else the directory is listed
      continue
    fi
    [ -f "$f" ] || continue
    if ! magic=$(head -c8 -- "$f" 2>/dev/null | od -An -tx1 | tr -d ' \n'); then
      unreadable+=("$f"); found=1; continue
    fi
    case "$magic" in
      7f454c46*|213c617263683e0a|213c7468696e3e0a) files+=("$f"); found=1 ;;  # ELF, ar, thin ar
      *) echo "skipping $(safe "$f") (not an ELF file or static library)" ;;
    esac
  done
  if [ $found -eq 0 ]; then
    unmatched=1
    echo "::error::binaries: '$(safe "$pat")' matches no ELF file or static library. Blanks separate names: write a blank inside a name as ?, for example my?app."
  fi
done
[ $unmatched -eq 0 ] || die

args=(--target "$MIN_CPU" --json)
[ "$CLOSURE" = true ] || args+=(--no-closure)
tg=0 tu=0 tk=0 tw=0 tz=0 checked=0 bad=0 partial=0
wrong=""
noos=""
skipped=""
asbsf=""
detail=""
rows=""
for f in ${unreadable[@]+"${unreadable[@]}"}; do
  name=$(safe "$f")
  partial=$((partial+1))
  skipped+="- \`$name\`: cannot be read"$'\n'
  echo "::error::$name was not analysed: it cannot be read"
done
for f in ${files[@]+"${files[@]}"}; do
  name=$(safe "$f")
  json=$("$SWAROG" doctor "$f" "${args[@]}"); rc=$?
  # 0: nothing to do; 1: findings or a library not found; 3: not fully
  # analysed. Any other status, or a report that does not fit, is a failure.
  case $rc in
    0|1|3) jq -e --argjson rc $rc '
      .type == "doctor" and (.files | length > 0) and (.closure.unresolved | type == "array")
      and ([.files[].counts | .guarded, .unguarded, .unknown] | all(type == "number"))
      and ($rc != 1 or ([.files[].counts | .unguarded, .unknown] | add) > 0 or (.closure.unresolved | length) > 0)
      ' >/dev/null 2>&1 <<<"$json"; fits=$? ;;
    *) fits=1 ;;
  esac
  if [ $fits -ne 0 ]; then
    echo "::error::swarog doctor failed on $name (exit status $rc): $(safe "$(jq -r '.message // empty' <<<"$json" 2>/dev/null)")"; bad=1; continue
  fi
  # What could not be read: per file, and libraries that were not found.
  why=$(jq -r '
    [(.files[] | . as $f | ([.error] + (.not_analysed // []) | map(select(. != null)) | .[]) | "\($f.name | split("/") | last): \(.)"),
     (.closure.unresolved[] | "\(.name): library not found")]
    | .[:8][] | gsub("[^ -~]|[`|<>%]"; "?") | .[:300]' <<<"$json") || { bad=1; continue; }
  [ $rc -ne 3 ] || why=${why:-the doctor did not analyse all of it (exit status 3) and named no reason}
  if [ -n "$why" ] || [ $rc -eq 3 ]; then
    partial=$((partial+1))
    skipped+="- \`$name\`: ${why//$'\n'/; }"$'\n'
    echo "::error::$name was not fully analysed: ${why//$'\n'/; }"
  fi
  checked=$((checked+1))
  # A CPU test of another feature than the code uses, which min-cpu passes:
  # the instructions can run there. Not only "not proven".
  read -r w < <(jq -r '[.files[].findings[]? | select(.code=="wrong_feature_test" and .target_passes) | .count] | add // 0' <<<"$json")
  if [ "$w" -gt 0 ]; then
    tw=$((tw+w))
    what=$(jq -r '[.files[].findings[]? | select(.code=="wrong_feature_test" and .target_passes)
      | "\(.function // "(no function)"): \(.text)"] | .[:3][] | gsub("[^ -~]|[`|<>%]"; "?") | .[:300]' <<<"$json")
    wrong+="- \`$name\`: ${what//$'\n'/; }"$'\n'
    echo "::$([ "$FAIL_ON" = never ] && echo warning || echo error)::$name: a CPU test of the wrong feature: ${what//$'\n'/; }"
  fi
  # A guard that asks the CPU but not the operating system: the sites are
  # guarded and the doctor's exit status does not change, so only this says it.
  os=$(jq -r '[.files[] | (.name | split("/") | last) as $n | .findings[]? | select(.code=="missing_os_check")
    | "\($n): \(.function // "(no function)"): \(.text)"] | .[:3][] | gsub("[^ -~]|[`|<>%]"; "?") | .[:300]' <<<"$json") || { bad=1; continue; }
  if [ -n "$os" ]; then
    noos+="- \`$name\`: ${os//$'\n'/; }"$'\n'
    echo "::warning::$name: a guard without the operating system check: ${os//$'\n'/; }"
  fi
  # tzcnt without BMI1 runs as bsf: accepted, but said. An older doctor gives
  # the count only.
  z=$(jq -r '[.files[].tzcnt_on_non_bmi // 0] | add // 0' <<<"$json") || { bad=1; continue; }
  if [ "$z" -gt 0 ]; then
    tz=$((tz+z))
    what=$(jq -r '[.files[] | (.name | split("/") | last) as $n | (.tzcnt_on_non_bmi // 0) as $c | select($c > 0)
      | ([(.tzcnt_functions // [])[:3][]
          | ((.demangled // .name // (if .address then "(function without a name)" else "(code outside known functions)" end)) | .[:80])
            + (if .address then " (\(.address))" else "" end)] | join(", ")) as $f
      | "\($n): \($c)" + (if $f == "" then "" else ", first in \($f)" end)]
      | .[:8][] | gsub("[^ -~]|[`|<>%]"; "?") | .[:300]' <<<"$json") || { bad=1; continue; }
    asbsf+="- \`$name\`: ${what//$'\n'/; }"$'\n'
  fi
  # Counts of every analysed file (the binary, plus libraries when closure is on).
  read -r g u k < <(jq -r '[.files[].counts] | "\(map(.guarded)|add) \(map(.unguarded)|add) \(map(.unknown)|add)"' <<<"$json")
  tg=$((tg+g)); tu=$((tu+u)); tk=$((tk+k))
  rows+="| \`$name\` | $g | $u | $k |"$'\n'
  if [ $((u+k)) -gt 0 ]; then
    detail+=$'\n'"### \`$name\`"$'\n\n'
    detail+=$(jq -r '
      [.files[] | .functions[] | . as $fn
       | .sites[] | select(.guard != "guarded")
       | {fn: ($fn.demangled // $fn.name // "(no function)"), m: .mnemonic,
          feat: (.features | join("+")), g: .guard, why: (.reason.code // "-")}
          | .fn |= (gsub("[^ -~]|[`|<>]"; "?") | .[:200])]
      | sort_by(.g != "unguarded") | .[:5][]
      | "- **\(.g)** `\(.m)` needs `\(.feat)` in `\(.fn)`; reason: \(.why)"' <<<"$json")
    detail+=$'\n'
    echo "::group::$name"; echo "unguarded=$u unknown=$k guarded=$g"; echo "::endgroup::"
  fi
done
[ $bad -eq 0 ] || die

result=pass
[ $tk -gt 0 ] && result=warn
[ $tu -gt 0 ] && result=warn
[ -n "$noos" ] && result=warn
case "$FAIL_ON" in
  unguarded) [ $tu -gt 0 ] && result=fail ;;
  unknown) [ $((tu+tk)) -gt 0 ] && result=fail ;;
esac
[ $tw -gt 0 ] && [ "$FAIL_ON" != never ] && result=fail
[ $tw -gt 0 ] && [ "$result" = pass ] && result=warn
[ $partial -gt 0 ] && result=incomplete
{
  echo "## KOVAL doctor: instructions above \`$MIN_CPU\`"
  echo
  echo "Result: **$result** (fail-on: $FAIL_ON). A site is *unguarded* when its file has no CPU-dispatch mechanism at all, *unknown* when a guard may exist but is not proven, *guarded* when it is proven."
  echo
  echo "| file | guarded | unguarded | unknown |"
  echo "|---|---:|---:|---:|"
  printf '%s' "$rows"
  [ -z "$skipped" ] || { echo; echo "**Not fully analysed** (missing findings here do not mean there are none):"; echo; printf '%s' "$skipped"; }
  [ -z "$wrong" ] || { echo; echo "**Wrong CPU test** (\`$MIN_CPU\` passes the test, then meets an instruction it cannot run):"; echo; printf '%s' "$wrong"; }
  [ -z "$noos" ] || { echo; echo "**Warning: no operating system check** (the CPU feature is tested, but not that the system saves its registers; on a system that does not, the program stops with an illegal instruction):"; echo; printf '%s' "$noos"; }
  [ -z "$asbsf" ] || { echo; echo "**For information: \`tzcnt\` would run as \`bsf\` on \`$MIN_CPU\`** (no BMI1: the F3 prefix is ignored and the program goes on; this does not change the result of the check). CPUID tests are not looked at here: a \`tzcnt\` behind a test for BMI1 is counted too, and is harmless. For input 0 \`tzcnt\` gives the operand size and \`bsf\` leaves the destination undefined; for other inputs the value is the same but the flags ZF and CF are not. LLVM and GCC emit these bytes on purpose (\`rep bsf\`), which cannot be told from a \`tzcnt\` somebody meant: it is harmless where 0 is handled apart and the flags are not read. In code built for a processor with BMI1, or written by hand, check both, or raise \`min-cpu\`. See TZCNT and BSF in volume 2 of the [Intel Software Developer's Manual](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html)."; echo; printf '%s' "$asbsf"; }
  [ -z "$detail" ] || { echo; echo "First sites (at most 5 per file):"; printf '%s\n' "$detail"; }
} >> "$SUMMARY"
{ echo "result=$result"; echo "not-analysed=$partial"; echo "checked=$checked"; echo "unguarded=$tu"; echo "unknown=$tk"; echo "wrong-test=$tw"; echo "guarded=$tg"; echo "tzcnt-as-bsf=$tz"; } >> "$OUT"
[ $tu -gt 0 ] && echo "::$([ "$FAIL_ON" != never ] && echo error || echo warning)::$tu instruction site(s) above $MIN_CPU have no CPUID guard"
[ $tk -gt 0 ] && echo "::$([ "$FAIL_ON" = unknown ] && echo error || echo warning)::$tk instruction site(s) above $MIN_CPU have a guard that could not be proven"
[ $tz -gt 0 ] && echo "::notice::$tz tzcnt instruction(s) would run as bsf on $MIN_CPU (no BMI1): another value for input 0, other ZF and CF flags; see the job summary"
[ "$result" = incomplete ] && exit 3
[ "$result" = fail ] && exit 1
exit 0
