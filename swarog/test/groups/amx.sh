# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group amx: AMX tiles in software (docs/stage6-amx.md). Sourced by run-tests.sh.
# Oracle: Intel SDE -spr (Sapphire Rapids).

AMXFE="-mamx-tile -mamx-int8 -Wall -Wno-unused-function"
AMXFP="$AMXFE -mamx-bf16 -mamx-fp16"

# amx_build <cpu> <clang arguments>...: compile or link with the pass
amx_build() { local cpu=$1; shift; SWAROG_TARGET_CPU=$cpu $CLANG -fpass-plugin="$PLUGIN" "$@"; }

run_amx() {
  echo "== amx: AMX tiles in software"
  group_equiv tiles "$HERE/amx_tiles.c" "$AMXFE" -spr \
    "x86-64-O2|x86-64|-O2|-p4p" "x86-64-O0|x86-64|-O0|native" "core2-O2|core2|-O2|-mrm" \
    "ivb-O2|ivybridge|-O2|-ivb" "ivb-O0|ivybridge|-O0|-ivb" "hsw-O2|haswell|-O2|-hsw" "hsw-O0|haswell|-O0|-hsw" \
    "skx-O2|skylake-avx512|-O2|-skx" "icl-O2|icelake-server|-O2|-icl" "icl-O0|icelake-server|-O0|-icl" \
    "adl-O2|alderlake|-O2|-adl"

  group_equiv fp "$HERE/amx_fp.c" "$AMXFP" -gnr \
    "x86-64-O2|x86-64|-O2|-p4p" "x86-64-O0|x86-64|-O0|native" "core2-O2|core2|-O2|-mrm" \
    "ivb-O2|ivybridge|-O2|-ivb" "ivb-O0|ivybridge|-O0|-ivb" "hsw-O2|haswell|-O2|-hsw" \
    "skx-O2|skylake-avx512|-O2|-skx" "skx-O0|skylake-avx512|-O0|-skx"

  group_equiv complex "$HERE/amx_cx.c" "$AMXFP -mamx-complex" -gnr \
    "x86-64-O2|x86-64|-O2|-p4p" "core2-O0|core2|-O0|-mrm" "ivb-O2|ivybridge|-O2|-ivb" "hsw-O0|haswell|-O0|-hsw" \
    "skx-O2|skylake-avx512|-O2|-skx"
  if [ "$LLVM_MAJOR" -ge 23 ]; then
    group_equiv fp8 "$HERE/amx_fp8.c" "$AMXFE -mamx-fp8" -dmr \
      "x86-64-O2|x86-64|-O2|-p4p" "core2-O0|core2|-O0|-mrm" "ivb-O2|ivybridge|-O2|-ivb" "hsw-O0|haswell|-O0|-hsw" \
      "skx-O2|skylake-avx512|-O2|-skx"
  else skip "amx/fp8" "AMX-FP8 needs the clang of LLVM 23"; fi
  local ROWFE="$AMXFE -mamx-movrs -mamx-avx512 -mavx10.2 -mavx512f"
  if [ "$LLVM_MAJOR" -ge 23 ]; then
    group_equiv rows "$HERE/amx_rows.c" "$ROWFE" -dmr \
      "x86-64-O2|x86-64|-O2|-p4p" "x86-64-O0|x86-64|-O0|native" "ivb-O2|ivybridge|-O2|-ivb" "hsw-O0|haswell|-O0|-hsw" \
      "skx-O2|skylake-avx512|-O2|-skx"
  else skip "amx/rows" "AMX-AVX512 and AMX-MOVRS need the clang of LLVM 23"; fi

  local B="$WORK/amx" o cpu run k
  mkdir -p "$B"
  if [ "$LLVM_MAJOR" -ge 23 ] && [ $HAVE_SDE = 1 ]; then
    if $CLANG -O1 $ROWFE -I"$HERE" "$HERE/amx_rows.c" -o "$B/rows.oracle" 2> "$B/rows.err" &&
       amx_build x86-64 -O2 $ROWFE -I"$HERE" "$HERE/amx_rows.c" -o "$B/rows" 2>> "$B/rows.err"; then
      : > "$B/rows.expect"; : > "$B/rows.got"
      for k in $(seq 0 6); do
        sde -dmr "$B/rows.oracle" $k > "$B/rows.o.out" 2>&1
        if grep -q '^#UD' "$B/rows.o.out"; then run=UD; elif grep -q '^#GP' "$B/rows.o.out"; then run=GP
        elif grep -q -x 'no fault' "$B/rows.o.out"; then run=none; elif grep -q -x 'end' "$B/rows.o.out"; then run=end
        else run="?"; fi
        echo "$k $run" >> "$B/rows.expect"
        { "$B/rows" $k > "$B/rows.l.out" 2>&1; run=$?; } 2> /dev/null
        case $run in 132) run=UD ;; 139) run=GP ;;
          0) if grep -q -x 'end' "$B/rows.l.out"; then run=end; else run=none; fi ;; *) run="exit$run" ;; esac
        echo "$k $run" >> "$B/rows.got"
      done
      check "amx/row faults: as under SDE" bash -c "[ \$(grep -c -E ' (UD|GP)$' $B/rows.expect) = 5 ] && diff $B/rows.expect $B/rows.got"
    else bad "amx/row faults build" "$(head -c 300 "$B/rows.err")"; fi
  fi
  # the runtime by itself, for x86-64 and for a 32-bit Pentium M (what Emu64 will call): the same results
  local RT="-O2 -DAMX_RT -I$HERE -Wall -Wno-unused-function -Xclang -load -Xclang $PLUGIN -mllvm -swarog-debug-amx-emit-runtime"
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  if ! amx_build x86-64 $RT "$HERE/amx_tiles.c" -o "$B/rt64" 2> "$B/rt64.err" || ! "$B/rt64" > "$B/rt64.out"; then
    bad "amx/runtime x86-64" "$(head -c 300 "$B/rt64.err")"
  else
    if [ $HAVE_SDE = 1 ] && [ -s tiles.oracle.out ]; then
      check "amx/runtime x86-64 equals the SDE oracle" bash -c "grep -v '^values ' tiles.oracle.out | cmp - $B/rt64.out"
    else skip "amx/runtime against the oracle" "SDE unset"; fi
    if [ ! -e /usr/lib32/libc.so.6 ] || [ ! -e /usr/lib32/libgcc_s.so.1 ]; then
      skip "amx/runtime pentium-m -m32" "no 32-bit C library (/usr/lib32)"
    elif ! amx_build pentium-m $RT $M32 -c "$HERE/amx_tiles.c" -o "$B/rt32.o" 2> "$B/rt32.err" ||
         ! $CLANG -m32 -c "$HERE/start32.s" -o "$B/start32.o" 2>> "$B/rt32.err" ||
         ! ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 "$B/rt32.o" "$B/start32.o" \
              /usr/lib32/libc.so.6 /usr/lib32/libgcc_s.so.1 -o "$B/rt32" 2>> "$B/rt32.err"; then
      bad "amx/runtime pentium-m -m32 build" "$(head -c 300 "$B/rt32.err")"
    else
      "$B/rt32" > "$B/rt32.out"
      check "amx/runtime: 32-bit Pentium M gives the results of x86-64" \
        bash -c "[ \$(wc -l < $B/rt64.out) = 8 ] && cmp $B/rt64.out $B/rt32.out"
      check "amx/runtime: the Pentium M program has no instruction outside the CPU" "$CHECKISA" "$B/rt32" pentium-m
      # the BF16 and FP16 kernels too: NaNs are one and the same in these results
      if amx_build x86-64 $RT "$HERE/amx_fp.c" -o "$B/fp64" 2> "$B/fp.err" && "$B/fp64" > "$B/fp64.out" &&
         amx_build pentium-m $RT $M32 -msse2 -c "$HERE/amx_fp.c" -o "$B/fp32.o" 2>> "$B/fp.err" &&
         ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 "$B/fp32.o" "$B/start32.o" \
              /usr/lib32/libc.so.6 /usr/lib32/libgcc_s.so.1 -o "$B/fp32" 2>> "$B/fp.err" && "$B/fp32" > "$B/fp32.out"; then
        check "amx/runtime BF16 and FP16: 32-bit Pentium M gives the results of x86-64" \
          bash -c "[ \$(wc -l < $B/fp64.out) = 4 ] && cmp $B/fp64.out $B/fp32.out"
        check "amx/runtime BF16 and FP16: no instruction outside the Pentium M" "$CHECKISA" "$B/fp32" pentium-m
      else bad "amx/runtime BF16 and FP16 -m32" "$(head -c 300 "$B/fp.err")"; fi
      if [ "$LLVM_MAJOR" -ge 23 ]; then
        if amx_build x86-64 $RT -msse2 "$HERE/amx_fp8.c" -o "$B/f8.64" 2> "$B/f8.err" && "$B/f8.64" > "$B/f8.64.out" &&
           amx_build pentium-m $RT $M32 -msse2 -c "$HERE/amx_fp8.c" -o "$B/f8.o" 2>> "$B/f8.err" &&
           ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 "$B/f8.o" "$B/start32.o" \
                /usr/lib32/libc.so.6 /usr/lib32/libgcc_s.so.1 -o "$B/f8.32" 2>> "$B/f8.err" && "$B/f8.32" > "$B/f8.32.out"; then
          check "amx/runtime FP8: 32-bit Pentium M gives the results of x86-64" \
            bash -c "[ \$(wc -l < $B/f8.64.out) = 4 ] && cmp $B/f8.64.out $B/f8.32.out"
        else bad "amx/runtime FP8 -m32" "$(head -c 300 "$B/f8.err")"; fi
      fi
    fi
  fi

  # Rust: core::arch casts tiles through <1024 x i8>. Needs a rustc on the plugin's LLVM that has the (unstable)
  # AMX intrinsics: the one that built the helpers, from LLVM 23 on.
  local RS; RS=$(sed -n 's/^SWAROG_HELPER_RUSTC:[A-Z]*=//p' "$(dirname "$PLUGIN")/CMakeCache.txt" 2> /dev/null)
  RS=${SWAROG_AMX_RUSTC:-$RS}
  local RF="--edition 2021 -Copt-level=2"
  if [ $HAVE_SDE = 0 ]; then skip "amx/rust" "SDE unset"
  elif [ "$LLVM_MAJOR" -lt 23 ] || [ ! -x "$RS" ]; then skip "amx/rust" "no rustc on LLVM 23 with the AMX intrinsics"
  elif ! RUSTC_BOOTSTRAP=1 "$RS" $RF "$HERE/amx_rust.rs" -o "$B/rs.oracle" 2> "$B/rs.err" ||
       ! sde -spr "$B/rs.oracle" > "$B/rs.expect"; then bad "amx/rust oracle" "$(head -c 300 "$B/rs.err")"
  else
    for cpu in x86-64 haswell; do
      if RUSTC_BOOTSTRAP=1 SWAROG_TARGET_CPU=$cpu "$RS" $RF -Zllvm-plugins="$PLUGIN" "$HERE/amx_rust.rs" -o "$B/rs.$cpu" 2> "$B/rs.err"; then
        if [ $cpu = haswell ]; then sde -hsw "$B/rs.$cpu" > "$B/rs.$cpu.out"; else "$B/rs.$cpu" > "$B/rs.$cpu.out"; fi
        check "amx/rust $cpu: both intrinsic families as under SDE" bash -c \
          "[ \$(wc -l < $B/rs.expect) = 2 ] && diff $B/rs.expect $B/rs.$cpu.out && ! objdump -d --no-show-raw-insn $B/rs.$cpu | grep -q -P '\\t(tdpb|tileload|ldtilecfg)[a-z0-9]*\\s'"
      else bad "amx/rust $cpu build" "$(head -c 300 "$B/rs.err")"; fi
    done
  fi

  # faults, one process each: SDE names the class, the lowered program dies of the signal for it
  if [ $HAVE_SDE = 1 ]; then
    if ! $CLANG -O1 $AMXFE "$HERE/amx_fault.c" -o "$B/fault.oracle" 2> "$B/fault.err"; then
      bad "amx/fault oracle build" "$(head -c 300 "$B/fault.err")"
    else
      : > "$B/fault.expect"
      for k in $(seq 0 39); do
        sde -spr "$B/fault.oracle" $k > "$B/fault.o.out" 2>&1
        if grep -q '^#UD' "$B/fault.o.out"; then run=UD; elif grep -q '^#GP' "$B/fault.o.out"; then run=GP
        elif grep -q -x 'no fault' "$B/fault.o.out"; then run=none; elif grep -q -x 'end' "$B/fault.o.out"; then run=end
        else run="?"; fi
        echo "$k $run" >> "$B/fault.expect"
      done
      for o in "x86-64 -O2" "haswell -O0"; do
        set -- $o
        if ! amx_build $1 $2 $AMXFE "$HERE/amx_fault.c" -o "$B/fault.$1" 2> "$B/fault.$1.err"; then
          bad "amx/fault $o build" "$(head -c 300 "$B/fault.$1.err")"; continue; fi
        : > "$B/fault.$1.got"
        for k in $(seq 0 39); do
          if [ $1 = haswell ]; then { sde -hsw "$B/fault.$1" $k > "$B/fault.l.out" 2>&1; run=$?; } 2> /dev/null
          else { "$B/fault.$1" $k > "$B/fault.l.out" 2>&1; run=$?; } 2> /dev/null; fi
          case $run in
            132) run=UD ;; 139) run=GP ;;
            0) if grep -q -x 'end' "$B/fault.l.out"; then run=end; else run=none; fi ;;
            *) run="exit$run" ;;
          esac
          echo "$k $run" >> "$B/fault.$1.got"
        done
        check "amx/fault $o: every case faults (or not) as under SDE" bash -c \
          "! grep -q '?' $B/fault.expect && [ \$(grep -c -E ' (UD|GP)$' $B/fault.expect) -ge 30 ] && diff $B/fault.expect $B/fault.$1.got"
      done
    fi
  else skip "amx/fault" "SDE unset"; fi

  # everything lowered on a target that has AMX (SWAROG_LOWER_ALL): the same results
  if [ $HAVE_SDE = 1 ] && [ -s tiles.oracle.out ]; then
    if SWAROG_LOWER_ALL=1 amx_build sapphirerapids -O2 $AMXFE "$HERE/amx_tiles.c" -o "$B/all" 2> "$B/all.err"; then
      sde -spr "$B/all" > "$B/all.out" 2>&1
      check "amx/lower-all on sapphirerapids: the results of the hardware, no tile instruction left" \
        bash -c "cmp tiles.oracle.out $B/all.out && ! objdump -d --no-show-raw-insn $B/all | grep -q -P '\\t(tdp|tileload|tilestore|ldtilecfg|tilezero)[a-z0-9]*\\s'"
    else bad "amx/lower-all build" "$(head -c 300 "$B/all.err")"; fi
  else skip "amx/lower-all" "SDE unset"; fi

  # one program with the tests native and lowered (amx_hw.c): against a real processor with AMX where this is one
  # (some GitHub runners), and under SDE to keep the program itself working
  if ! "$HERE/amx-hardware.sh" "$PLUGIN" "$B/hw" "$CLANG" > "$B/hw.build" 2>&1; then
    bad "amx/hardware program build" "$(head -c 300 "$B/hw.build")"
  else
    "$B/hw/amx-hw" > "$B/hw.out" 2>&1; run=$?
    if [ $run = 77 ]; then skip "amx/real processor" "$(sed -n 's/^amx-hw SKIP: //p' "$B/hw.out")"
    else check "amx/real processor: lowered tests, fault cases and the NaN model equal it" test $run = 0
      grep '^amx-hw' "$B/hw.out" | head -20; fi
    if [ $HAVE_SDE = 1 ]; then
      # The NaN model is reported, not checked, here: SDE 10.17 gives other NaN results on an AMD host than on an
      # Intel one, so it cannot decide this (docs/stage6-amx.md).
      AMX_HW_UNCHECKED=1 AMX_HW_FP16=1 sde -gnr "$B/hw/amx-hw" > "$B/hw.sde" 2>&1
      check "amx/hardware program under SDE -gnr: the three lowered variants equal the tile instructions" bash -c \
        "[ \$(grep -c 'amx-hw tiles .*equal to the processor' $B/hw.sde) = 3 ] && [ \$(grep -c 'amx-hw products .*equal to the processor' $B/hw.sde) = 3 ] && [ \$(grep -c 'NaN order' $B/hw.sde) = 2 ]"
      grep 'NaN order' "$B/hw.sde"
      # a processor with AMX but without AMX-FP16 (Sapphire Rapids): the program must not execute an FP16 tile product
      AMX_HW_UNCHECKED=1 AMX_NOFP16=1 sde -spr "$B/hw/amx-hw" > "$B/hw.spr" 2>&1
      check "amx/hardware program without AMX-FP16 (SDE -spr): runs to the end, everything equal" bash -c \
        "[ $? = 0 ] && grep -q -x 'amx-hw: all equal' $B/hw.spr && grep -q 'tdpfp16ps model: skipped' $B/hw.spr"
      grep 'denormal destination' "$B/hw.sde"
      # the NaN payloads: only where this SDE, on this host, agrees with the order the kernels are written for
      if [ "$(grep -c 'NaN order): 0 of' "$B/hw.sde")" = 2 ]; then
        if $CLANG -O2 $AMXFP -DNANBITS -I"$HERE" "$HERE/amx_fp.c" -o "$B/bits.oracle" 2> "$B/bits.err" &&
           sde -gnr "$B/bits.oracle" > "$B/bits.expect" 2>> "$B/bits.err"; then
          for o in "x86-64 -O2" "skylake-avx512 -O0"; do
            set -- $o
            run=""; [ $1 = skylake-avx512 ] && run="sde -skx"
            if amx_build $1 $2 $AMXFP -DNANBITS "$HERE/amx_fp.c" -o "$B/bits" 2> "$B/bits.err"; then
              ${run:-env} "$B/bits" > "$B/bits.got" 2>> "$B/bits.err"
              check "amx/NaN payloads of BF16 and FP16 $o: as under SDE" bash -c "[ \$(wc -l < $B/bits.expect) = 6 ] && diff $B/bits.expect $B/bits.got"
            else bad "amx/NaN payloads $o build" "$(head -c 300 "$B/bits.err")"; fi
          done
        else bad "amx/NaN payload oracle" "$(head -c 300 "$B/bits.err")"; fi
      else skip "amx/NaN payloads of BF16 and FP16" "SDE on this host gives another NaN order than the one written for"; fi
    else skip "amx/hardware program under SDE" "SDE unset"; fi
  fi

  # on a processor with AVX512-VNNI (none with AMX is needed): the VNNI kernel on the real thing
  if [ $HAVE_SDE = 1 ] && [ -s tiles.oracle.out ] && grep -q -w avx512_vnni /proc/cpuinfo; then
    if amx_build icelake-server -O2 $AMXFE "$HERE/amx_tiles.c" -o "$B/vnni" 2> "$B/vnni.err" && "$B/vnni" > "$B/vnni.out"; then
      check "amx/VNNI kernel on the real processor: the results of the oracle" cmp tiles.oracle.out "$B/vnni.out"
    else bad "amx/VNNI kernel on the real processor" "$(head -c 300 "$B/vnni.err")"; fi
  else skip "amx/VNNI kernel on the real processor" "no SDE, or a processor without AVX512-VNNI"; fi

  # what SDE cannot be asked: signal handlers around faults, one value as several operands
  for o in "x86-64 -O2" "ivybridge -O0" "core2 -O2"; do
    set -- $o
    for k in state:4 alias:3; do
      if ! amx_build $1 $2 $AMXFE "$HERE/amx_${k%:*}.c" -o "$B/${k%:*}" 2> "$B/${k%:*}.err"; then
        bad "amx/${k%:*} $o build" "$(head -c 300 "$B/${k%:*}.err")"; continue; fi
      { "$B/${k%:*}" > "$B/${k%:*}.out" 2>&1; } 2> /dev/null
      check "amx/${k%:*} $o: ${k#*:} checks ok" bash -c "[ \$(grep -c ' ok$' $B/${k%:*}.out) = ${k#*:} ] && ! grep -v ' ok$' $B/${k%:*}.out"
    done
  done

  # threads and fork; one state across objects and a shared library. Lines are compared sorted: parent and child.
  if [ $HAVE_SDE = 1 ]; then
    local S="$HERE/amx_multi.c"
    $CLANG -O2 $AMXFE -pthread "$HERE/amx_threads.c" -o "$B/thr.oracle" && sde -spr "$B/thr.oracle" | sort > "$B/thr.expect"
    $CLANG -O2 $AMXFE -DPART_A -c "$S" -o "$B/o.a.o" && $CLANG -O2 $AMXFE -DPART_B -c "$S" -o "$B/o.b.o" &&
      $CLANG -O2 $AMXFE -DMAIN "$S" "$B/o.a.o" "$B/o.b.o" -o "$B/multi.oracle" && sde -spr "$B/multi.oracle" > "$B/multi.expect"
    for o in "x86-64 -O2" "haswell -O0"; do
      set -- $o
      run=""; [ $1 = haswell ] && run="sde -hsw"
      if amx_build $1 $2 $AMXFE -pthread "$HERE/amx_threads.c" -o "$B/thr" 2> "$B/thr.err"; then
        ${run:-env} "$B/thr" | sort > "$B/thr.got"
        check "amx/threads and fork $o: as under SDE" bash -c "[ \$(wc -l < $B/thr.expect) = 6 ] && diff $B/thr.expect $B/thr.got"
      else bad "amx/threads $o build" "$(head -c 300 "$B/thr.err")"; fi
    done
    local F="-O2 $AMXFE -fPIC"
    if amx_build x86-64 $F -DPART_A -c "$S" -o "$B/a.o" && amx_build x86-64 $F -DPART_B -c "$S" -o "$B/b.o" &&
       amx_build x86-64 $F -DMAIN -c "$S" -o "$B/m.o" && $CLANG "$B/m.o" "$B/a.o" "$B/b.o" -o "$B/objects" &&
       $CLANG -shared "$B/a.o" -o "$B/liba.so" && $CLANG -shared "$B/a.o" "$B/b.o" -o "$B/libab.so" &&
       $CLANG "$B/m.o" "$B/b.o" "$B/liba.so" -Wl,-rpath,"$B" -o "$B/split" &&
       $CLANG "$B/m.o" "$B/libab.so" -Wl,-rpath,"$B" -o "$B/library"; then
      for k in objects split library; do
        "$B/$k" > "$B/$k.got" 2>&1
        check "amx/multi $k: one tile state, as under SDE" bash -c "[ \$(wc -l < $B/multi.expect) = 4 ] && diff $B/multi.expect $B/$k.got"
      done
    else bad "amx/multi build"; fi
  else skip "amx/threads, fork, objects, shared library" "SDE unset"; fi

  # what must be said
  amx_build x86-64 -O2 -mamx-tile -c "$HERE/amx_signal.c" -o "$B/sig.o" 2> "$B/sig.err"
  check "amx/warning: signal handlers that use tiles, and only those" bash -c \
    "[ \$(grep -c 'swarog: warning: signal handler' $B/sig.err) = 2 ] && grep -q 'handler tiles_signal uses AMX tiles' $B/sig.err && grep -q 'handler tiles_sigaction uses' $B/sig.err"
  expect_error amx/freestanding x86-64 "" "-mamx-tile -mamx-int8 -O2 -ffreestanding" "$HERE/amx_tiles.c" \
    "cannot lower llvm.x86.ldtilecfg in function .*freestanding" \
    "cannot lower llvm.x86.tdpbssd in function .*freestanding" \
    "cannot lower llvm.x86.tdpbssd.internal in function .*freestanding"
  check "amx/32-bit IR is refused" bash -c "! SWAROG_TARGET_CPU=pentium-m $OPT -load-pass-plugin=$PLUGIN -passes=swarog-lower $HERE/amx_32.ll -disable-output 2> $B/32.err && grep -q 'AMX exists only in 64-bit mode' $B/32.err"

  # programs without tiles, and targets with tiles, get nothing of the runtime
  amx_build ivybridge -O2 -c "$HERE/feat_strip.c" -msse4.2 -mavx2 -o "$B/none.o" 2> /dev/null
  amx_build sapphirerapids -O2 $AMXFE -c "$HERE/amx_tiles.c" -o "$B/spr.o" 2> /dev/null
  check "amx/no symbol of the runtime without tiles, or where the target has them" bash -c \
    "[ -s $B/none.o ] && [ -s $B/spr.o ] && ! nm $B/none.o $B/spr.o | grep -q -E ' swarog[._]' && objdump -d $B/spr.o | grep -q tdpbssd"
}
