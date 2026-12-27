; SPDX-License-Identifier: MIT
; Copyright (c) 2026 Koval contributors
;
; Functions that name one feature and mean those it implies (rustc 1.81 writes them so; clang names all). With the target
; given as a feature list the implied ones that it has must stay on the function: else "Cannot select".
target triple = "x86_64-unknown-linux-gnu"
define <32 x i8> @lowered(<32 x i8> %a, <32 x i8> %b) "target-cpu"="x86-64" "target-features"="+avx2" { ; to ssse3 pshufb
  %r = call <32 x i8> @llvm.x86.avx2.pshuf.b(<32 x i8> %a, <32 x i8> %b)
  ret <32 x i8> %r
}
define <8 x float> @native(<8 x float> %a) "target-cpu"="x86-64" "target-features"="+fma" { ; stays an AVX instruction
  %r = call <8 x float> @llvm.x86.avx.round.ps.256(<8 x float> %a, i32 1)
  ret <8 x float> %r
}
define <16 x i8> @without(<16 x i8> %a) "target-cpu"="x86-64" "target-features"="+avx2,-ssse3" { ; the minus wins
  %r = add <16 x i8> %a, %a
  ret <16 x i8> %r
}
define <16 x i8> @plain(<16 x i8> %a) "target-cpu"="x86-64" { ; compiled for no more than x86-64: nothing is added
  %r = add <16 x i8> %a, %a
  ret <16 x i8> %r
}
declare <32 x i8> @llvm.x86.avx2.pshuf.b(<32 x i8>, <32 x i8>)
declare <8 x float> @llvm.x86.avx.round.ps.256(<8 x float>, i32 immarg)
