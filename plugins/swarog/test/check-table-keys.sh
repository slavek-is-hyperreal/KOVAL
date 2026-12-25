#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
# check-table-keys.sh <td_names.txt> <table_keys.txt>
# td_names.txt: x86_* names from `llvm-tblgen -gen-intrinsic-enums -intrinsic-prefix=x86`
# table_keys.txt: "swarog-table: <key>" lines from `-swarog-list-table` (other lines,
# such as "swarog-generic: pdep" for generic intrinsics, are ignored here).
# Exit 1 (and name the keys) if a lowering-table key is not a real LLVM intrinsic.
exec awk 'NR==FNR{td[$1]=1;next}
  !/^swarog-table: /{next}
  {k=$0; sub(/^swarog-table: /,"",k); gsub(/\./,"_",k);
   # overloaded names with type suffixes of their own (mask.compress.v16i32, sitofp.round.v2f64.v2i64)
   sub(/(_v[0-9]+[if][0-9]+)+$/,"",k)
   if(!(("x86_" k) in td)){print "dead key: " $0; n++}}
  END{exit n>0}' "$1" "$2"
