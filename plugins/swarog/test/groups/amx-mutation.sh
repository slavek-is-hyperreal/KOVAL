# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations of group amx (160..). Sourced by run-mutation.sh; a mutation that is not detected sets fail=1.
if [ -n "${SDE:-}" ]; then
  AMXFE="-mamx-tile -mamx-int8 -w"
  AMXCPU=x86-64
  # amx_mutant <mutation; 0 none> <clang arguments>...
  amx_mutant() {
    local n=$1; shift
    SWAROG_TARGET_CPU=$AMXCPU $CLANG -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" -mllvm -swarog-debug-amx-mutation=$n $AMXFE "$@"
  }
  $CLANG -O2 $AMXFE "$HERE/amx_tiles.c" -o amx.oracle && "$SDE" -spr -- ./amx.oracle > amx.oracle.out 2> /dev/null
  # amx_run <mutation>: the tests of amx_tiles.c that differ from the oracle
  amx_run() {
    amx_mutant $1 -O2 "$HERE/amx_tiles.c" -o amx.bin 2> amx.err || return 2
    { ./amx.bin > amx.out; } 2> /dev/null # a mutant may trap
    DIFFS=$(diff amx.oracle.out amx.out | grep '^<' | awk '{print $2}' | tr '\n' ' ')
    [ -s amx.oracle.out ] && cmp -s amx.oracle.out amx.out
  }
  if amx_run 0; then echo "amx control: the lowering equals the oracle (ok)"; else echo "amx control FAILED: $DIFFS"; fail=1; fi
  # expect_amx <number> <tests that must differ, one of them> <text>
  expect_amx() {
    echo "== mutation $1: $3"
    if amx_run $1; then echo "MUTATION NOT DETECTED"; fail=1
    elif printf '%s\n' $DIFFS | grep -qE "^($2)\$"; then echo "detected: differing tests: $DIFFS"
    else echo "UNEXPECTED set of differing tests: $DIFFS"; fail=1; fi
  }
  expect_amx 160 'reuse' "a load keeps the split form of the tile"
  expect_amx 161 'reuse' "a zeroed or written destination keeps its split form"
  expect_amx 163 'tdpbsud|tdpbusd|tdpbuud' "unsigned bytes are split as signed"
  expect_amx 164 'loadstore|startrow' "a new configuration does not zero the tiles"
  expect_amx 165 'startrow|config' "start_row stays after an operation"
  expect_amx 167 'values' "a __tile product does not start from its accumulator"
  expect_amx 170 'loadstore' "a partial row copies 64 bytes"
  expect_amx 171 'startrow' "loads and stores ignore start_row"
  expect_amx 172 'reuse' "the split form of the other signedness is reused"
  expect_amx 173 'tdpbsud|tdpbusd' "signedness of the two operands swapped"

  expect_amx 177 'tdpbssd|tdpbsud|tdpbusd|tdpbuud' "zero skipping looks at the low half of a dword"
  # the VNNI kernel, under SDE Ice Lake
  AMXCPU=icelake-server
  amx_vnni() {
    amx_mutant $1 -O2 "$HERE/amx_tiles.c" -o amx.bin 2> amx.err || return 2
    { "$SDE" -icl -- ./amx.bin > amx.out; } 2> /dev/null
    DIFFS=$(diff amx.oracle.out amx.out | grep '^<' | awk '{print $2}' | tr '\n' ' ')
    [ -s amx.oracle.out ] && cmp -s amx.oracle.out amx.out
  }
  if amx_vnni 0; then echo "amx control: the VNNI lowering equals the oracle (ok)"; else echo "amx control FAILED (VNNI): $DIFFS"; fail=1; fi
  expect_vnni() {
    echo "== mutation $1: $3"
    if amx_vnni $1; then echo "MUTATION NOT DETECTED"; fail=1
    elif printf '%s\n' $DIFFS | grep -qE "^($2)\$"; then echo "detected: differing tests: $DIFFS"
    else echo "UNEXPECTED set of differing tests: $DIFFS"; fail=1; fi
  }
  expect_vnni 174 'tdpbssd' "VNNI: the column sums of b are not subtracted"
  expect_vnni 175 'tdpbuud' "VNNI: the row sum of a is not added"
  expect_vnni 176 'tdpbssd|tdpbsud|tdpbusd|tdpbuud' "VNNI: the saturating vpdpbusds"
  AMXCPU=x86-64

  # BF16 and FP16, under SDE Granite Rapids; with -DNANBITS the raw NaNs count
  AMXFP="$AMXFE -mamx-bf16 -mamx-fp16"
  $CLANG -O2 $AMXFP -I"$HERE" "$HERE/amx_fp.c" -o amx.fp.oracle && "$SDE" -gnr -- ./amx.fp.oracle > amx.fp.expect 2> /dev/null
  $CLANG -O2 $AMXFP -DNANBITS -I"$HERE" "$HERE/amx_fp.c" -o amx.bits.oracle && "$SDE" -gnr -- ./amx.bits.oracle > amx.bits.expect 2> /dev/null
  # amx_fp_run <mutation> <fp|bits> <define>
  amx_fp_run() {
    amx_mutant $1 -O2 -mamx-bf16 -mamx-fp16 ${3:-} "$HERE/amx_fp.c" -o amx.fp 2> amx.err || return 2
    { ./amx.fp > amx.fp.out; } 2> /dev/null
    DIFFS=$(diff amx.$2.expect amx.fp.out | grep '^<' | awk '{print $2}' | tr '\n' ' ')
    [ -s amx.$2.expect ] && cmp -s amx.$2.expect amx.fp.out
  }
  if amx_fp_run 0 fp; then echo "amx control: BF16 and FP16 equal the oracle (ok)"; else echo "amx control FAILED (fp): $DIFFS"; fail=1; fi
  # which NaN comes out can be compared only where this SDE, on this host, follows the order written for (amx_hw.c)
  NANSDE=0
  if "$HERE/amx-hardware.sh" "$PLUGIN" amx.hw "$CLANG" > amx.hw.build 2>&1; then
    AMX_HW_UNCHECKED=1 "$SDE" -gnr -- ./amx.hw/amx-hw > amx.hw.out 2>&1
    [ "$(grep -c 'NaN order): 0 of' amx.hw.out)" = 2 ] && NANSDE=1
  else echo "amx control FAILED (hardware program build)"; fail=1; fi
  if [ $NANSDE = 0 ]; then echo "== mutations 179, 183 SKIPPED (SDE on this host gives another NaN order)"
  elif amx_fp_run 0 bits -DNANBITS; then echo "amx control: the NaN payloads equal the oracle (ok)"
  else echo "amx control FAILED (NaN bits): $DIFFS"; fail=1; fi
  # expect_fp <number> <fp|bits> <define> <tests that must differ> <text>
  expect_fp() {
    echo "== mutation $1: $5"
    if amx_fp_run $1 $2 $3; then echo "MUTATION NOT DETECTED"; fail=1
    elif printf '%s\n' $DIFFS | grep -qE "^($4)\$"; then echo "detected: differing tests: $DIFFS"
    else echo "UNEXPECTED set of differing tests: $DIFFS"; fail=1; fi
  }
  expect_fp 178 fp "" 'tdpbf16ps|values-bf16' "BF16 takes mulps + addps from exponent sum 120"
  [ $NANSDE = 0 ] || expect_fp 179 bits -DNANBITS 'tdpbf16ps|tdpfp16ps' "the NaN of the second operand before that of the first"
  expect_fp 180 fp "" 'mxcsr' "MXCSR is not restored"
  expect_fp 182 fp "" 'mix' "a float product takes any split form of the tile"
  [ $NANSDE = 0 ] || expect_fp 183 bits -DNANBITS 'tdpbf16ps|tdpfp16ps' "no NaN order in the last two additions"
  expect_fp 184 fp "" 'tdpbf16ps' "the accumulation order of VDPBF16PS"
  expect_fp 185 fp "" 'tdpbf16ps|mxcsr' "the caller's MXCSR rounds the products"

  echo "== complex products"
  $CLANG -O2 $AMXFP -mamx-complex -I"$HERE" "$HERE/amx_cx.c" -o amx.cx.oracle && "$SDE" -gnr -- ./amx.cx.oracle > amx.cx.expect 2> /dev/null
  amx_cx_run() {
    amx_mutant $1 -O2 -mamx-bf16 -mamx-fp16 -mamx-complex "$HERE/amx_cx.c" -o amx.cx 2> amx.err || return 2
    { ./amx.cx > amx.cx.out; } 2> /dev/null
    DIFFS=$(diff amx.cx.expect amx.cx.out | grep '^<' | awk '{print $2}' | tr '\n' ' ')
    [ -s amx.cx.expect ] && cmp -s amx.cx.expect amx.cx.out
  }
  if amx_cx_run 0; then echo "amx control: the complex products equal the oracle (ok)"; else echo "amx control FAILED (complex): $DIFFS"; fail=1; fi
  for n in 186 187; do
    echo "== mutation $n: a wrong term of a complex part"
    if amx_cx_run $n; then echo "MUTATION NOT DETECTED"; fail=1; else echo "detected: differing tests: $DIFFS"; fi
  done
  if [ "$LLVM_MAJOR" -ge 23 ]; then
    ROWFE="$AMXFE -mamx-movrs -mamx-avx512 -mavx10.2 -mavx512f"
    $CLANG -O2 $ROWFE -I"$HERE" "$HERE/amx_rows.c" -o amx.rows.oracle && "$SDE" -dmr -- ./amx.rows.oracle > amx.rows.expect 2> /dev/null
    amx_rows_run() {
      amx_mutant $1 -O2 -mamx-movrs -mamx-avx512 -mavx10.2 -mavx512f "$HERE/amx_rows.c" -o amx.rows 2> amx.err || return 2
      { ./amx.rows > amx.rows.out; } 2> /dev/null
      [ -s amx.rows.expect ] && cmp -s amx.rows.expect amx.rows.out
    }
    if amx_rows_run 0; then echo "amx control: the row forms equal the oracle (ok)"; else echo "amx control FAILED (rows)"; fail=1; fi
    $CLANG -O2 $AMXFE -mamx-fp8 -I"$HERE" "$HERE/amx_fp8.c" -o amx.f8.oracle && "$SDE" -dmr -- ./amx.f8.oracle > amx.f8.expect 2> /dev/null
    amx_f8_run() {
      amx_mutant $1 -O2 -mamx-fp8 "$HERE/amx_fp8.c" -o amx.f8 2> amx.err || return 2
      { ./amx.f8 > amx.f8.out; } 2> /dev/null
      DIFFS=$(diff amx.f8.expect amx.f8.out | grep '^<' | awk '{print $2}' | tr '\n' ' ')
      [ -s amx.f8.expect ] && cmp -s amx.f8.expect amx.f8.out
    }
    if amx_f8_run 0; then echo "amx control: the FP8 products equal the oracle (ok)"; else echo "amx control FAILED (fp8): $DIFFS"; fail=1; fi
    for n in 193 194 195; do
      echo "== mutation $n: a wrong FP8 sum"
      if amx_f8_run $n; then echo "MUTATION NOT DETECTED"; fail=1; else echo "detected: differing tests: $DIFFS"; fi
    done
    for n in 190 191 192; do
      echo "== mutation $n: a wrong row conversion"
      if amx_rows_run $n; then echo "MUTATION NOT DETECTED"; fail=1; else echo detected; fi
    done
  else echo "== mutations 190-195 SKIPPED (the row forms and FP8 need LLVM 23)"; fi

  echo "== mutation 162: a load drops the split form only after the copy (fault in the middle)"
  amx_state() { amx_mutant $1 -O2 "$HERE/amx_state.c" -o amx.state 2> amx.err || return 2; { ./amx.state > amx.state.out 2>&1; } 2> /dev/null; grep -c ' ok$' amx.state.out; }
  [ "$(amx_state 0)" = 5 ] && echo "control: 5 checks ok" || { echo "control FAILED"; fail=1; }
  amx_state 162 > /dev/null
  if grep -q '^fault-load-longjmp FAIL' amx.state.out; then echo "detected"; else echo "MUTATION NOT DETECTED"; fail=1; fi

  echo "== mutation 166: the tile state is private to each object"
  amx_objects() {
    amx_mutant $1 -O2 -DPART_A -c "$HERE/amx_multi.c" -o amx.a.o && amx_mutant $1 -O2 -DPART_B -c "$HERE/amx_multi.c" -o amx.b.o &&
    amx_mutant $1 -O2 -DMAIN "$HERE/amx_multi.c" amx.a.o amx.b.o -o amx.multi && { ./amx.multi > amx.multi.out; } 2> /dev/null &&
    cmp -s amx.multi.expect amx.multi.out; }
  $CLANG -O2 $AMXFE -DPART_A -c "$HERE/amx_multi.c" -o amx.oa.o && $CLANG -O2 $AMXFE -DPART_B -c "$HERE/amx_multi.c" -o amx.ob.o &&
    $CLANG -O2 $AMXFE -DMAIN "$HERE/amx_multi.c" amx.oa.o amx.ob.o -o amx.multi.oracle && "$SDE" -spr -- ./amx.multi.oracle > amx.multi.expect 2> /dev/null
  if amx_objects 0; then echo "control: three objects, one state (ok)"; else echo "control FAILED"; fail=1; fi
  if amx_objects 166; then echo "MUTATION NOT DETECTED"; fail=1; else echo "detected"; fi

  echo "== mutation 168: ldtilecfg takes any configuration"
  amx_fault() { amx_mutant $1 -O2 "$HERE/amx_fault.c" -o amx.fault 2> amx.err || return 2; : > amx.fault.got
    for k in 0 2 3 5 7 9 11; do { ./amx.fault $k > /dev/null 2>&1; echo "$k $?" >> amx.fault.got; } 2> /dev/null; done; grep -c ' 139$' amx.fault.got; }
  [ "$(amx_fault 0)" = 7 ] && echo "control: 7 of 7 configurations raise #GP (ok)" || { echo "control FAILED"; fail=1; }
  if [ "$(amx_fault 168)" = 0 ]; then echo "detected"; else echo "MUTATION NOT DETECTED"; fail=1; fi

  echo "== mutation 197: start_row is not kept during a load"
  amx_state 197 > /dev/null
  if grep -q '^fault-load-start-row FAIL' amx.state.out; then echo "detected"; else echo "MUTATION NOT DETECTED"; fail=1; fi
  echo "== mutation 198: __tile_zero takes any shape"
  for n in 0 198; do
    amx_mutant $n -O2 -DCASE=9 "$HERE/badactor5_amx.c" -o amx.zero || { echo "control FAILED (build)"; fail=1; break; }
    { ./amx.zero 17 64; } 2> /dev/null; rc=$?
    if [ $n = 0 ]; then [ $rc = 139 ] && echo "control: #GP (ok)" || { echo "control FAILED"; fail=1; }
    elif [ $rc = 0 ]; then echo "detected"; else echo "MUTATION NOT DETECTED"; fail=1; fi
  done
  echo "== mutation 196: a function that forbids AVX shares the copies of one that has it"
  for n in 0 196; do
    AMXCPU=ivybridge amx_mutant $n -O2 -DCASE=7 -S -emit-llvm "$HERE/badactor5_amx.c" -o amx.noavx.ll || { echo "control FAILED (build)"; fail=1; break; }
    python3 -I "$HERE/badactor5_noavx.py" amx.noavx.ll > amx.noavx.out 2>&1; rc=$?
    if [ $n = 0 ]; then [ $rc = 0 ] && echo "control: copies of its own (ok)" || { echo "control FAILED"; fail=1; }
    elif [ $rc != 0 ]; then echo "detected: $(cat amx.noavx.out)"; else echo "MUTATION NOT DETECTED"; fail=1; fi
  done
else echo "== mutations 160-198 SKIPPED (no SDE: the oracle is Sapphire Rapids under it)"; fi
