#!/usr/bin/env bash
# Runs `swarog doctor` on every file matching $BINARIES and summarises.
# Env: SWAROG BINARIES MIN_CPU FAIL_ON CLOSURE; optional GITHUB_STEP_SUMMARY, GITHUB_OUTPUT.
# Exit: 0 pass or warn, 1 fail, 2 the check itself failed, 3 incomplete: a file
# was not analysed (whatever fail-on says; that is never a clean result).
set -uo pipefail
: "${SWAROG:?}" "${BINARIES:?}" "${MIN_CPU:=x86-64-v2}" "${FAIL_ON:=unguarded}" "${CLOSURE:=false}"
SUMMARY=${GITHUB_STEP_SUMMARY:-/dev/null}
OUT=${GITHUB_OUTPUT:-/dev/null}
case "$FAIL_ON" in unguarded|unknown|never) ;; *) echo "::error::fail-on must be unguarded, unknown or never"; exit 2;; esac
case "$CLOSURE" in true|false) ;; *) echo "::error::closure must be true or false"; exit 2;; esac
command -v jq >/dev/null || { echo "::error::jq is required"; exit 2; }

shopt -s globstar nullglob
files=()
for pat in $BINARIES; do
  for f in $pat; do [ -f "$f" ] && files+=("$f"); done
done
[ ${#files[@]} -gt 0 ] || { echo "::error::no file matches: $BINARIES"; exit 2; }

args=(--target "$MIN_CPU" --json)
[ "$CLOSURE" = true ] || args+=(--no-closure)
# Names come from the build: no control characters (they would start workflow
# commands) and nothing Markdown or HTML reads in the summary.
safe() { printf '%s' "$1" | tr '\000-\037\177`|<>%' '?' | head -c 300; }
tg=0 tu=0 tk=0 tw=0 checked=0 bad=0 partial=0
wrong=""
skipped=""
detail=""
rows=""
for f in "${files[@]}"; do
  name=$(safe "$f")
  magic=$(head -c8 "$f" | od -An -tx1 | tr -d ' \n')
  case "$magic" in
    7f454c46*|213c617263683e0a|213c7468696e3e0a) ;;  # ELF, ar, thin ar
    *) echo "skipping $name (not an ELF file or static library)"; continue ;;
  esac
  json=$("$SWAROG" doctor "$f" "${args[@]}"); rc=$?
  if { [ $rc -ne 0 ] && [ $rc -ne 1 ] && [ $rc -ne 3 ]; } || ! jq -e '.type == "doctor"' >/dev/null 2>&1 <<<"$json"; then
    echo "::error::swarog doctor failed on $name: $(safe "$(jq -r '.message // empty' <<<"$json" 2>/dev/null)")"; bad=1; continue
  fi
  # What could not be read: per file, and libraries that were not found.
  why=$(jq -r '
    [(.files[] | . as $f | ([.error] + (.not_analysed // []) | map(select(. != null)) | .[]) | "\($f.name | split("/") | last): \(.)"),
     (.closure.unresolved[] | "\(.name): library not found")]
    | .[:8][] | gsub("[^ -~]|[`|<>%]"; "?") | .[:300]' <<<"$json") || { bad=1; continue; }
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
[ $checked -gt 0 ] || { echo "::error::no ELF file among the matches"; bad=1; }
[ $bad -eq 0 ] || { echo "result=fail" >> "$OUT"; exit 2; }

result=pass
[ $tk -gt 0 ] && result=warn
[ $tu -gt 0 ] && result=warn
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
  [ -z "$detail" ] || { echo; echo "First sites (at most 5 per file):"; printf '%s\n' "$detail"; }
} >> "$SUMMARY"
{ echo "result=$result"; echo "not-analysed=$partial"; echo "checked=$checked"; echo "unguarded=$tu"; echo "unknown=$tk"; echo "wrong-test=$tw"; echo "guarded=$tg"; } >> "$OUT"
[ $tu -gt 0 ] && echo "::$([ "$FAIL_ON" != never ] && echo error || echo warning)::$tu instruction site(s) above $MIN_CPU have no CPUID guard"
[ $tk -gt 0 ] && echo "::$([ "$FAIL_ON" = unknown ] && echo error || echo warning)::$tk instruction site(s) above $MIN_CPU have a guard that could not be proven"
[ "$result" = incomplete ] && exit 3
[ "$result" = fail ] && exit 1
exit 0
