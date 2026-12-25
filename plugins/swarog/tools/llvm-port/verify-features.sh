#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Check the plugin's feature spec of llvm.x86.* names against the backend of the
# same LLVM: llc must select the intrinsic with the spec, and must fail when any
# one feature of it is removed (a spec that is too weak lets a call stay "native"
# on a target that lacks it, and llc aborts; one that is too strong refuses code
# the target runs).
#
# Usage: verify-features.sh <llc> <irbase> <features.txt> <name>...
#   <irbase>0 / <irbase>4: output dirs of gen-intrinsic-ir with imm 0 and imm 4
#     (some rounding immediates are only valid as 4 = current direction)
#   features.txt: output of `opt -load-pass-plugin=... -swarog-list-features`
# Prints per name: OK (selects with the spec, every feature needed),
#   NEEDLESS (selects without one feature of the spec), FAIL (cannot select with it).
LLC=$1; IR=$2; FT=$3; shift 3
sel() { prlimit --core=0 "$LLC" -mtriple=x86_64-unknown-linux-gnu -mattr="$1" -filetype=null "$2" > /dev/null 2>&1; }
for n in "$@"; do
  spec=$(grep -m1 "^swarog-feature: $n " "$FT" | awk '{print $4}')
  ok=""; IFS='|' read -ra alts <<< "$spec"
  for a in "${alts[@]}"; do
    attrs=$(echo "+$a" | sed 's/+/,+/g; s/^,//')
    for imm in 0 4; do
      f=$IR$imm/$n.ll
      [ -f "$f" ] || continue
      if sel "$attrs" "$f"; then
        ok="$a imm=$imm"
        IFS='+' read -ra fs <<< "$a"
        for d in "${fs[@]}"; do
          rest=$(printf '%s\n' "${fs[@]}" | grep -vx "$d" | sed 's/^/+/' | paste -sd, -)
          sel "${rest:+$rest,}-$d" "$f" && echo "NEEDLESS $n spec=$spec: selects without $d"
        done
        break 2
      fi
    done
  done 2> /dev/null
  [ -n "$ok" ] && echo "OK $n $spec ($ok)" || echo "FAIL $n spec=$spec"
done
