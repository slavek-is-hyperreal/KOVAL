# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations of group intext. Sourced by run-mutation.sh; a mutation that is not detected sets fail=1.
#  120. vpdpbusd by one pmaddubsw (the 16-bit sums saturate)
#  121. vpdpwssds without the case where pmaddwd wraps
#  122. signed x unsigned word products by two saturating additions; odd signed bytes zero-extended
#  123. IFMA without the carry out of the low product; SHA-512, SM3 and SM4 rotations off by one
#  124. GF(2^8) multiplication with another polynomial
#  125. the affine matrix read in the wrong row order
#  126. byte permutes without the top index bit
#  127. vpmultishiftqb without the following byte; vpshufbitqmb taking it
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
IXF[gfni]="-mavx512f -mavx512bw -mavx512vl -mgfni"; IXC[gfni]=-icl
IXF[vbmi]="-mavx512f -mavx512bw -mavx512vl -mavx512vbmi -mavx512bitalg"; IXC[vbmi]=-icl
IXF[vp2]="-mavx512f -mavx512vl -mavx512vp2intersect"; IXC[vp2]=-tgl
IXF[int16]="-mavx2 -mavxvnniint16"; IXC[int16]=-lnl
IXF[int8]="-mavx2 -mavxvnniint8"; IXC[int8]=-lnl
IXF[hash]="-mavx2 -msha512 -msm3 -msm4"; IXC[hash]=-lnl
ix_tests="vnni ifma gfni vbmi vp2 int8"; [ "$LLVM_MAJOR" -ge 17 ] && ix_tests="$ix_tests int16 hash"
for t in $ix_tests; do
  $CLANG -O2 ${IXF[$t]} "$HERE/intext_$t.c" -o "ix.$t.oracle" && prlimit --core=0 "$SDE" ${IXC[$t]} -- "./ix.$t.oracle" > "ix.$t.oracle.out" &&
    SWAROG_TARGET_CPU=core2 ix_run "$t" && echo "control: intext_$t on core2 equals the instructions (ok)" || { echo "control FAILED (intext_$t)"; fail=1; }
done
ix_mut() { # number, test program, what, lines (regex of their names), how many of them must differ
  case " $ix_tests " in *" $2 "*) ;; *) return ;; esac
  SWAROG_TARGET_CPU=${IXCPU:-core2} ix_run "$2" -mllvm "-swarog-debug-${IXOPT:-intext}-mutation=$1"; local rc=$? n=0
  [ $rc = 1 ] && n=$(diff "ix.$2.oracle.out" "ix.$2.out" | grep -c -E "^> ($4) ")
  if [ "$n" = "$5" ]; then echo "detected ($1, $3): $n of $5 expected lines of intext_$2 differ"
  else echo "MUTATION NOT DETECTED ($1, $3): $n of $5 expected lines of intext_$2 differ, rc=$rc"; fail=1; fi
}
echo "== mutations 120-129: intext"
ix_mut 120 vnni "one pmaddubsw" "dpbusds?_[0-9]+" 6
ix_mut 121 vnni "no 0x80000000 case" "dpwssds_[0-9]+" 3
ix_mut 122 int16 "two saturating additions" "dpw(su|us)ds_[0-9]+" 4
ix_mut 122 int8 "odd signed bytes zero-extended" "dpb(ss|su)ds?_[0-9]+" 8
ix_mut 123 ifma "IFMA carry dropped" "(mask_|maskz_)?hi[0-9]+" 9
ix_mut 123 hash "SHA-512 and SM4 rotations" "sha512(msg1|msg2|rnds2)|sm4[a-z0-9_]+" 8
ix_mut 123 hash "SM3 rotations" "sm3(msg1|msg2|rnds2_all_imm)" 3
ix_mut 124 gfni "GF(2^8) polynomial" "mul_all_pairs" 1
ix_mut 125 gfni "matrix row order" "affine(inv)?_all_imm" 2
ix_mut 126 vbmi "top index bit" "[a-z0-9_]*perm[a-z0-9_]+" 24
ix_mut 127 vbmi "multishift: next byte" "(mask_|const_)?multishift[0-9]+" 9
ix_mut 127 vbmi "vpshufbitqmb: wrong byte" "(mask_)?shufbitqmb[0-9]+" 6
ix_mut 128 vp2 "one rotation" "intersect_[dq][0-9]+" 6
# SM4: one mutation for each way to compute the S-box (-swarog-debug-sm4-mutation). The first
# three controls above ran on core2 (pshufb); SSE2 and AES-NI need their own.
if [ "$LLVM_MAJOR" -ge 17 ]; then
  for c in x86-64; do
    SWAROG_TARGET_CPU=$c ix_run hash && echo "control: intext_hash on $c equals the instructions (ok)" || { echo "control FAILED (intext_hash on $c)"; fail=1; }
  done
  SM4ALL="sm4[a-z0-9_]+|kat_sm4[a-z0-9_]+"
  IXOPT=sm4 ix_mut 1 hash "SM4, pshufb inverse with 1/0 = 0" "$SM4ALL" 6
  IXOPT=sm4 ix_mut 2 hash "SM4, high nibble ignored (pshufb)" "$SM4ALL" 6
  IXOPT=sm4 ix_mut 3 gfni "constant matrix of the second quadword (pshufb)" "constant_matrices" 1
  IXOPT=sm4 IXCPU=x86-64 ix_mut 4 hash "SM4, constant of the output map (SSE2)" "$SM4ALL" 6
fi
fi
