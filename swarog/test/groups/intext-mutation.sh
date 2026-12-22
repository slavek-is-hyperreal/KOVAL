# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations of group intext. Sourced by run-mutation.sh; a mutation that is not detected sets fail=1.
#  120. vpdpbusd by one pmaddubsw (the 16-bit sums saturate)
#  121. vpdpwssds without the case where pmaddwd wraps
#  122. signed x unsigned word products by two saturating additions
#  123. IFMA without the carry out of the low product; SHA-512, SM3 and SM4 rotations off by one
#  124. GF(2^8) multiplication with another polynomial
#  125. the affine matrix read in the wrong row order
#  126. byte permutes without the top index bit
#  127. vpmultishiftqb without the following byte
#  128. vp2intersect without the last rotation
#  129. a data-chosen element read in IFMA and GFNI (checked in group intext/ct)
# The control builds every program for core2 and compares it with the native instructions on SDE.
if [ -z "${SDE:-}" ] || [ ! -x "${SDE:-}" ]; then
  echo "== mutations 120-129: SKIPPED (SDE unset)"
else
ix_run() { # test program, extra clang options...; 0 when the output equals the oracle's
  local t=$1; shift
  $CLANG -O2 ${IXF[$t]} -c "$HERE/intext_$t.c" -o "ix.$t.o" -fpass-plugin="$PLUGIN" -Xclang -load -Xclang "$PLUGIN" "$@" 2> ix.err || return 2
  $CLANG "ix.$t.o" -o "ix.$t.bin" || return 2
  prlimit --core=0 "./ix.$t.bin" > "ix.$t.out" && cmp -s "ix.$t.out" "ix.$t.oracle.out"
}
declare -A IXF IXC
IXF[vnni]="-mavx512f -mavx512bw -mavx512vl -mavx512vnni"; IXC[vnni]=-icl
IXF[ifma]="-mavx512f -mavx512bw -mavx512vl -mavx512ifma"; IXC[ifma]=-icl
IXF[gfni]="-mavx512f -mavx512bw -mavx512vl -mgfni -maes"; IXC[gfni]=-icl
IXF[vbmi]="-mavx512f -mavx512bw -mavx512vl -mavx512vbmi -mavx512bitalg"; IXC[vbmi]=-icl
IXF[vp2]="-mavx512f -mavx512vl -mavx512vp2intersect"; IXC[vp2]=-tgl
IXF[int16]="-mavx2 -mavxvnniint16"; IXC[int16]=-lnl
IXF[hash]="-mavx2 -msha512 -msm3 -msm4 -maes"; IXC[hash]=-lnl
ix_tests="vnni ifma gfni vbmi vp2"; [ "$LLVM_MAJOR" -ge 17 ] && ix_tests="$ix_tests int16 hash"
for t in $ix_tests; do
  $CLANG -O2 ${IXF[$t]} "$HERE/intext_$t.c" -o "ix.$t.oracle" && prlimit --core=0 "$SDE" ${IXC[$t]} -- "./ix.$t.oracle" > "ix.$t.oracle.out" &&
    SWAROG_TARGET_CPU=core2 ix_run "$t" && echo "control: intext_$t on core2 equals the instructions (ok)" || { echo "control FAILED (intext_$t)"; fail=1; }
done
ix_mut() { # number, test program, what
  case " $ix_tests " in *" $2 "*) ;; *) return ;; esac
  SWAROG_TARGET_CPU=core2 ix_run "$2" -mllvm "-swarog-debug-intext-mutation=$1"; local rc=$?
  if [ $rc = 1 ]; then echo "detected ($1, $3): $(diff "ix.$2.oracle.out" "ix.$2.out" | grep -c '^>') of $(wc -l < "ix.$2.oracle.out") lines of intext_$2 differ"
  else echo "MUTATION NOT DETECTED ($1, $3) rc=$rc"; fail=1; fi
}
echo "== mutations 120-129: intext"
ix_mut 120 vnni "one pmaddubsw"
ix_mut 121 vnni "no 0x80000000 case"
ix_mut 122 int16 "two saturating additions"
ix_mut 123 ifma "IFMA carry dropped"
ix_mut 123 hash "SHA-512, SM3, SM4 rotation"
ix_mut 124 gfni "GF(2^8) polynomial"
ix_mut 125 gfni "matrix row order"
ix_mut 126 vbmi "top index bit"
ix_mut 127 vbmi "next byte"
ix_mut 128 vp2 "one rotation"
fi
