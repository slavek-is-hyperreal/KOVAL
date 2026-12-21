#!/usr/bin/env bash
# Runs `swarog doctor` on every file matching $BINARIES and summarises.
# Env: SWAROG BINARIES MIN_CPU FAIL_ON CLOSURE; optional GITHUB_STEP_SUMMARY, GITHUB_OUTPUT.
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
tg=0 tu=0 tk=0 checked=0 bad=0
detail=""
rows=""
for f in "${files[@]}"; do
  if [ "$(head -c4 "$f" | od -An -tx1 | tr -d ' ')" != "7f454c46" ]; then
    echo "skipping $f (not an ELF file)"; continue
  fi
  json=$("$SWAROG" doctor "$f" "${args[@]}"); rc=$?
  if [ $rc -gt 1 ] || ! jq -e '.type == "doctor"' >/dev/null 2>&1 <<<"$json"; then
    echo "::error file=$f::swarog doctor failed: $(jq -r '.message // empty' <<<"$json" 2>/dev/null)"; bad=1; continue
  fi
  checked=$((checked+1))
  # Counts of every analysed file (the binary, plus libraries when closure is on).
  read -r g u k < <(jq -r '[.files[].counts] | "\(map(.guarded)|add) \(map(.unguarded)|add) \(map(.unknown)|add)"' <<<"$json")
  tg=$((tg+g)); tu=$((tu+u)); tk=$((tk+k))
  rows+="| \`$f\` | $g | $u | $k |"$'\n'
  if [ $((u+k)) -gt 0 ]; then
    detail+=$'\n'"### \`$f\`"$'\n\n'
    detail+=$(jq -r '
      [.files[] | .functions[] | . as $fn
       | .sites[] | select(.guard != "guarded")
       | {fn: ($fn.demangled // $fn.name // "(no function)"), m: .mnemonic,
          feat: (.features | join("+")), g: .guard, why: (.reason.code // "-")}]
      | sort_by(.g != "unguarded") | .[:5][]
      | "- **\(.g)** `\(.m)` needs `\(.feat)` in `\(.fn)`; reason: \(.why)"' <<<"$json")
    detail+=$'\n'
    echo "::group::$f"; echo "unguarded=$u unknown=$k guarded=$g"; echo "::endgroup::"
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
{
  echo "## KOVAL doctor: instructions above \`$MIN_CPU\`"
  echo
  echo "Result: **$result** (fail-on: $FAIL_ON). A site is *unguarded* when its file has no CPU-dispatch mechanism at all, *unknown* when a guard may exist but is not proven, *guarded* when it is proven."
  echo
  echo "| file | guarded | unguarded | unknown |"
  echo "|---|---:|---:|---:|"
  printf '%s' "$rows"
  [ -z "$detail" ] || { echo; echo "First sites (at most 5 per file):"; printf '%s\n' "$detail"; }
} >> "$SUMMARY"
{ echo "result=$result"; echo "checked=$checked"; echo "unguarded=$tu"; echo "unknown=$tk"; echo "guarded=$tg"; } >> "$OUT"
[ $tu -gt 0 ] && echo "::$([ "$result" = fail ] && echo error || echo warning)::$tu instruction site(s) above $MIN_CPU have no CPUID guard"
[ $tk -gt 0 ] && echo "::$([ "$FAIL_ON" = unknown ] && echo error || echo warning)::$tk instruction site(s) above $MIN_CPU have a guard that could not be proven"
[ "$result" = fail ] && exit 1
exit 0
