#!/usr/bin/env bash
# Prints the commit that $1 (a tag, a branch or a full commit hash) names in the
# repository $2 today. The doctor is cached and built under the commit, because
# a name can move to another program.
set -euo pipefail
version=$1 repo=$2
if [[ $version =~ ^[0-9a-f]{40}$ ]]; then echo "$version"; exit 0; fi
# The peeled line (^{}) of an annotated tag is its commit; a tag beats a branch.
case $version in
  refs/*) want=("$version^{}" "$version") ;;
  *) want=("refs/tags/$version^{}" "refs/tags/$version" "refs/heads/$version") ;;
esac
refs=$(git ls-remote "$repo" "${want[@]}") || { echo "::error::cannot read the refs of $repo" >&2; exit 2; }
for w in "${want[@]}"; do
  commit=$(awk -v w="$w" '$2 == w { print $1 }' <<<"$refs")
  if [ -n "$commit" ]; then echo "$commit"; exit 0; fi
done
echo "::error::doctor-version '$version' is no tag, branch or full (40 characters) commit hash of $repo" >&2
exit 2
