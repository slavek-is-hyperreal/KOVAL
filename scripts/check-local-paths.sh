#!/usr/bin/env bash
# Fail when a tracked file contains a machine-specific path.
# Patterns are generic on purpose, so this file does not name any person.
# Documented placeholders (e.g. /home/developer/) are allowed.
set -u
cd "$(git rev-parse --show-toplevel)" || exit 2

allowed='developer|user|username|example|koval|runner'
pool='/vectorlegis_''ssd_pool'
fail=0

if git grep -nI -e "$pool" -- . ; then
  echo "error: tracked files contain a machine-specific storage path (above)" >&2
  fail=1
fi

# /home/<name>/ or /Users/<name>/ where <name> is not a documented placeholder.
hits=$(git grep -nIE '/(home|Users)/[A-Za-z0-9_.-]+' -- . \
  | grep -vE "/(home|Users)/(${allowed})([^A-Za-z0-9_.-]|\$)" || true)
if [ -n "$hits" ]; then
  echo "$hits"
  echo "error: tracked files contain a home-directory path (above); use a placeholder such as /home/developer" >&2
  fail=1
fi
exit $fail
