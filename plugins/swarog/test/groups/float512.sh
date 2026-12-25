# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Test group float512: floating point: FP16 and half fixes, AVX-512 arithmetic, conversions and special functions. Sourced by run-tests.sh.
# The packed compares with a predicate come from IR (clang writes fcmp for them).
float512_cmpp() {
  if [ $HAVE_SDE = 0 ]; then skip "float512/cmpp" "SDE unset"; return; fi
  $CLANG -O2 -c "$HERE/float512_cmpp.c" -o cmpp_main.o && $LLC -O2 -mcpu=skylake-avx512 -filetype=obj -relocation-model=pic "$HERE/float512_cmpp.ll" -o cmpp.native.o &&
    $CLANG cmpp_main.o cmpp.native.o -o cmpp.oracle || { bad "float512/cmpp oracle build"; return; }
  if grep -qw avx512vl /proc/cpuinfo; then ./cmpp.oracle > cmpp.oracle.out; else sde -skx ./cmpp.oracle > cmpp.oracle.out; fi || { bad "float512/cmpp oracle"; return; }
  local cpu
  local chip
  for cpu in core2 ivybridge; do
    [ $cpu = core2 ] && chip=-mrm || chip=-ivb
    if ! SWAROG_TARGET_CPU=$cpu $OPT -load-pass-plugin="$PLUGIN" -passes=swarog-lower "$HERE/float512_cmpp.ll" -o "cmpp.$cpu.bc" 2> "cmpp.$cpu.err" ||
       ! $LLC -O2 -mcpu=$cpu -filetype=obj -relocation-model=pic "cmpp.$cpu.bc" -o "cmpp.$cpu.o" || ! $CLANG cmpp_main.o "cmpp.$cpu.o" -o "cmpp.$cpu.bin"; then
      bad "float512/cmpp $cpu build" "$(head -c 200 cmpp.$cpu.err)"; continue; fi
    sde $chip "./cmpp.$cpu.bin" > "cmpp.$cpu.out" 2> /dev/null
    check "float512/cmpp on $cpu: $(wc -l < cmpp.oracle.out) lines equal the oracle" cmp cmpp.oracle.out "cmpp.$cpu.out"
  done
}
run_float512() {
  echo "== float512"
  local M32="-m32 -DSWAROG_NOLIBC -D__MM_MALLOC_H"
  local R=("core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" "x86-64-O2|x86-64|-O2|-p4p"
    "ivb-O2|ivybridge|-O2|-ivb" "ivb-O0|ivybridge|-O0|native" "hsw-O2|haswell|-O2|-hsw"
    "pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-O0|pentium-m|-O0 $M32|native")
  local W="-Wall -Wno-unused-function"
  group_equiv fmahalf "$HERE/float512_fmahalf.c" "-mavx512fp16 -mavx512vl -mavx512bw $W" -spr "${R[@]}"
  # special values against the table of real processors: needs neither SDE nor AVX-512 here
  local FMASPECIAL_MD5=2041ce3b148e219abd2702502827e21b
  local sc
  for sc in "core2 -O2" "core2 -O0" "ivybridge -O2"; do
    local so=${sc#* } sn; sn=fmaspecial.${sc// /}
    if swarog_cc ${sc% *} "" $so -mavx512fp16 -mavx512vl "$HERE/float512_fmaspecial.c" -o $sn 2> $sn.err; then
      check "float512/fmaspecial $sc: all triples of special values as on a Xeon with FP16" \
        bash -c "[ \"\$(./$sn | md5sum | cut -c1-32)\" = $FMASPECIAL_MD5 ]"
    else bad "float512/fmaspecial $sc build" "$(head -c 200 $sn.err)"; fi
  done
  # fmahalf leaves 0 * infinity + NaN out (an emulating SDE answers otherwise than processors), so that table is
  # the only guard of it: a processor with FP16 checks the table itself, and shows the rows where it differs
  local hwf; hwf=$(grep -m1 '^flags' "${CPUINFO:-/proc/cpuinfo}")
  if grep -q -w avx512_fp16 <<<"$hwf" && grep -q -w avx512vl <<<"$hwf"; then
    rm -f fmaspecial.hw fmaspecial.hw.out
    if $CLANG -O2 -mavx512fp16 -mavx512vl "$HERE/float512_fmaspecial.c" -o fmaspecial.hw 2> fmaspecial.hw.err; then
      ./fmaspecial.hw > fmaspecial.hw.out 2>> fmaspecial.hw.err
      if [ "$(md5sum < fmaspecial.hw.out | cut -c1-32)" = $FMASPECIAL_MD5 ]; then ok "float512/fmaspecial: the table is what this processor answers"
      else
        bad "float512/fmaspecial: the table is what this processor answers" "rows: processor (<), lowered core2 (>)"
        # the nightly shows these lines by their prefix
        ./fmaspecial.core2-O2 2> /dev/null | diff fmaspecial.hw.out - | head -20 | sed 's/^/  diagnostic: /'
      fi
    else bad "float512/fmaspecial native build" "$(head -c 200 fmaspecial.hw.err)"; fi
  else skip "float512/fmaspecial: the table is what this processor answers" "no AVX512-FP16 here"; fi
  group_equiv u2f "$HERE/float512_u2f.c" "-mavx512fp16 -mavx512vl -mavx512dq $W" -spr "${R[@]}"
  group_equiv ps2ph "$HERE/float512_ps2ph.c" "-mf16c $W" -ivb "core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" \
    "x86-64-O2|x86-64|-O2|-p4p" "pentium-m-m32|pentium-m|-O2 $M32|-p4"
  ORACLE_FE="-DORACLE_FMA3 -mfma -mno-fma4" group_equiv fma4 "$HERE/float512_fma4.c" "-mfma4 $W" -hsw \
    "core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" "x86-64-O2|x86-64|-O2|-p4p" \
    "ivb-O2|ivybridge|-O2|-ivb" "pentium-m-m32|pentium-m|-O2 $M32|-p4"

  # real hardware as the oracle where this processor has the instructions (else SDE Skylake-X)
  local SKX=-skx; grep -qw avx512dq /proc/cpuinfo && grep -qw avx512vl /proc/cpuinfo && SKX=native
  local AFE="-mavx512f -mavx512vl -mavx512dq $W"
  local R64=("core2-O2|core2|-O2|-mrm" "core2-O0|core2|-O0|native" "x86-64-O2|x86-64|-O2|-p4p" "ivb-O2|ivybridge|-O2|-ivb" "hsw-O2|haswell|-O2|-hsw")
  local R32=("pentium-m-m32|pentium-m|-O2 $M32|-p4" "pentium-m-m32-O0|pentium-m|-O0 $M32|native")
  group_equiv arith "$HERE/float512_arith.c" "$AFE" "$SKX" "${R64[@]}" "${R32[@]}"
  group_equiv cvt "$HERE/float512_cvt.c" "$AFE" "$SKX" "${R64[@]}" "${R32[@]}"
  # the oracle is always SDE: AMD processors return other approximations of rcp14 and rsqrt14 than Intel's
  group_equiv rcp14 "$HERE/float512_rcp14.c" "$AFE" -skx "${R64[@]}" "${R32[@]}"
  group_equiv cvt64 "$HERE/float512_cvt64.c" "$AFE" "$SKX" "${R64[@]}"
  group_equiv special "$HERE/float512_special.c" "$AFE" "$SKX" "${R64[@]}" "${R32[@]}"
  float512_cmpp

  # femms: only LLVM up to 18 has the intrinsic
  if [ "$LLVM_MAJOR" -le 18 ]; then
    printf '#include <mm3dnow.h>\nvoid f(void) { _m_femms(); }\n' > f3dn.c
    check "float512/femms lowered to emms for core2" bash -c "SWAROG_TARGET_CPU=core2 $CLANG -fpass-plugin=$PLUGIN -m3dnow -O2 -c f3dn.c -o f3dn.o && objdump -d f3dn.o | grep -q -w emms && ! objdump -d f3dn.o | grep -q -w femms"
  fi

  # the list of 64-bit-only intrinsics against the data it came from: every llvm name whose C
  # functions all cannot be compiled for 32 bits must be in it
  check "float512/64-bit-only list covers matrix/x86 (LLVM $LLVM_MAJOR)" python3 -I - "$ROOT" "$LLVM_MAJOR" <<'EOS'
import json, os, re, sys, collections
root, v = sys.argv[1:]
x = os.path.join(root, "matrix", "x86")
if not os.path.exists(os.path.join(x, "states-llvm%s.json" % v)): v = "19"
cat = json.load(open(os.path.join(x, "intrinsics-llvm%s.json" % v)))["intrinsics"]
st = json.load(open(os.path.join(x, "states-llvm%s.json" % v)))["intrinsics"]
src = open(os.path.join(root, "lib", "lower", "float512.inc")).read()
body = src[src.index("static bool f512Only64("):]
pre = re.findall(r'"([^"]+)"', body[body.index("for (StringRef P : {"):body.index("static const char *const Exact")])
exact = set(re.findall(r'"([^"]+)"', body[body.index("Exact[] = {"):body.index("return llvm::is_contained(Exact")]))
use = collections.defaultdict(list)
for k, e in cat.items():
    for l in e.get("llvm", []):
        if l.startswith("llvm.x86.") and k in st: use[l[9:]].append(st[k]["s"][0] == ".")
# (_m_pextrw is a macro the catalogue cannot compile for 32 bits; the instruction exists there)
missing = sorted(n for n, u in use.items() if all(u) and n != "mmx.pextr.w" and n not in exact and not n.startswith(tuple(pre)))
print(missing)
sys.exit(1 if missing else 0)
EOS

  # intrinsics of 64-bit mode in a 32-bit module
  local ALL="-swarog-target-features=+sse2,+sse4.2,+avx2,+bmi,+bmi2,+fsgsbase,+rdrnd,+cmpccxadd,+fxsr"
  local n
  for n in "rdfsbase.64|i64|" "sse2.cvtsd2si64|i64|<2 x double>" "fxsave64|void|ptr" "cmpccxadd32|i32|ptr, i32, i32, i32 immarg"; do
    local name ret args
    IFS='|' read -r name ret args <<<"$n"
    local formals="" actuals="" i=0 a
    local IFS_=$IFS; IFS=','
    for a in $args; do
      a=${a# }
      if [[ $a == *immarg ]]; then actuals+="${actuals:+, }i32 2"
      else formals+="${formals:+, }$a %a$i"; actuals+="${actuals:+, }$a %a$i"; fi
      i=$((i+1))
    done
    IFS=$IFS_
    { echo 'target triple = "i686-unknown-linux-gnu"'
      echo "declare $ret @llvm.x86.$name($args)"
      echo "define $ret @f($formals) {"
      if [ "$ret" = void ]; then echo "  call void @llvm.x86.$name($actuals)"; echo "  ret void"
      else echo "  %r = call $ret @llvm.x86.$name($actuals)"; echo "  ret $ret %r"; fi
      echo "}"; } > "only64.$name.ll"
    check "float512/$name refused on a 32-bit target" bash -c "! prlimit --as=4000000000 timeout 60 $OPT -load-pass-plugin=$PLUGIN -passes=swarog-lower -swarog-target-cpu=haswell $ALL only64.$name.ll -disable-output 2> only64.$name.err && grep -q 'cannot lower llvm.x86.$name .*requires a 64-bit target' only64.$name.err"
  done
  check "float512/crc32.64 is lowered on a 32-bit target that has SSE4.2" bash -c "prlimit --as=4000000000 timeout 60 $OPT -load-pass-plugin=$PLUGIN -passes=swarog-lower -swarog-target-cpu=haswell $HERE/float512_only64.ll -S -o only64.crc.ll && ! grep -q 'call i64 @llvm.x86.sse42.crc32.64.64' only64.crc.ll && prlimit --as=4000000000 timeout 60 $LLC -mcpu=haswell only64.crc.ll -o only64.crc.s"
}
