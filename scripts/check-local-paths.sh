#!/usr/bin/env bash
# Fail when a tracked file, text or binary, contains a machine-specific path.
# Patterns are generic on purpose, so this file does not name any person.
# Documented placeholders (e.g. /home/developer/) are allowed.
# Every match is judged on its own. Tests: scripts/test-check-local-paths.py
set -u
die() { echo "error: $*" >&2; exit 2; }
top=$(git rev-parse --show-toplevel) || die "not in a git work tree; nothing was checked"
cd "$top" || die "cannot enter the work tree; nothing was checked"

# git grep reads regular files only, so only those are counted.
files=0
while IFS= read -r -d '' entry; do
  file=${entry#*$'\t'}
  if [[ $entry == 100* && -r $file ]]; then files=$((files + 1)); fi
done < <(git ls-files -s -z)
[ "$files" -gt 0 ] || die "no files to check"

# Prints file:line:match, one line per match. -a: binary files too.
search() {
  LC_ALL=C git grep --no-color -naoE -e "$1" -- .
  [ $? -le 1 ] || die "git grep failed; the check is incomplete"
}

allowed='developer|user|username|example|koval|runner'
fail=0

hits=$(search '/vectorlegis_''ssd_pool') || exit 2
if [ -n "$hits" ]; then
  echo "$hits"
  echo "error: tracked files contain a machine-specific storage path (above)" >&2
  fail=1
fi

# /home/<name> or /Users/<name> where <name> is not a documented placeholder.
# The filter is anchored at the end: only the match itself can be allowed.
hits=$(search '/(home|Users)/[A-Za-z0-9_.-]+') || exit 2
hits=$(printf '%s' "$hits" | grep -avE ":/(home|Users)/(${allowed})\$")
if [ -n "$hits" ]; then
  echo "$hits"
  echo "error: tracked files contain a home-directory path (above); use a placeholder such as /home/developer" >&2
  fail=1
fi
echo "checked $files files"
exit $fail
