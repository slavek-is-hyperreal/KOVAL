; SPDX-License-Identifier: MIT
; Copyright (c) 2026 Koval contributors
;
; Run-time shuffles whose table has undefined elements that no index selects: the instruction gives a defined result, so
; the lowered code may not be poison. Constant indices reach the run-time form through a vector that the pass cannot read
; and the optimizer can (insertelement). Correct: every function returns the constant 0x07 in every byte.
target triple = "x86_64-unknown-linux-gnu"
define <16 x i8> @pshufb() "target-features"="+ssse3" {
  %z = xor <16 x i8> zeroinitializer, zeroinitializer
  %r = call <16 x i8> @llvm.x86.ssse3.pshuf.b.128(<16 x i8> <i8 7, i8 poison, i8 poison, i8 poison, i8 poison, i8 poison, i8 poison, i8 poison, i8 poison, i8 poison, i8 poison, i8 poison, i8 poison, i8 poison, i8 poison, i8 poison>, <16 x i8> %z)
  ret <16 x i8> %r
}
define <8 x i32> @permd() "target-features"="+avx2" {
  %z = xor <8 x i32> zeroinitializer, zeroinitializer
  %r = call <8 x i32> @llvm.x86.avx2.permd(<8 x i32> <i32 117901063, i32 poison, i32 poison, i32 poison, i32 poison, i32 poison, i32 poison, i32 poison>, <8 x i32> %z)
  ret <8 x i32> %r
}
define <16 x i32> @permvar() "target-features"="+avx512f" {
  %z = xor <16 x i32> zeroinitializer, zeroinitializer
  %t = insertelement <16 x i32> poison, i32 117901063, i64 0
  %r = call <16 x i32> @llvm.x86.avx512.permvar.si.512(<16 x i32> %t, <16 x i32> %z)
  ret <16 x i32> %r
}
define <16 x i8> @permb() "target-features"="+avx512vbmi,+avx512vl" {
  %z = xor <16 x i8> zeroinitializer, zeroinitializer
  %t = insertelement <16 x i8> poison, i8 7, i64 0
  %r = call <16 x i8> @llvm.x86.avx512.permvar.qi.128(<16 x i8> %t, <16 x i8> %z)
  ret <16 x i8> %r
}
declare <16 x i8> @llvm.x86.ssse3.pshuf.b.128(<16 x i8>, <16 x i8>)
declare <8 x i32> @llvm.x86.avx2.permd(<8 x i32>, <8 x i32>)
declare <16 x i32> @llvm.x86.avx512.permvar.si.512(<16 x i32>, <16 x i32>)
declare <16 x i8> @llvm.x86.avx512.permvar.qi.128(<16 x i8>, <16 x i8>)
