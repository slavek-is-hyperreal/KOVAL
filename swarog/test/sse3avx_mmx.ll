; SPDX-License-Identifier: MIT
; Copyright (c) 2026 Koval contributors
;
; The SSSE3 intrinsics of the MMX registers as LLVM 20 and later name them (operands <1 x i64>).
; clang writes SSE2 for them now, so only IR like this (or old bitcode) reaches their rules.
; Each function: out = intrinsic(a, b). Driver: sse3avx_mmx_main.c.
declare <1 x i64> @llvm.x86.ssse3.pabs.b(<1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.pabs.w(<1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.pabs.d(<1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.phadd.w(<1 x i64>, <1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.phadd.d(<1 x i64>, <1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.phadd.sw(<1 x i64>, <1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.phsub.w(<1 x i64>, <1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.phsub.d(<1 x i64>, <1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.phsub.sw(<1 x i64>, <1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.pmadd.ub.sw(<1 x i64>, <1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.pmul.hr.sw(<1 x i64>, <1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.pshuf.b(<1 x i64>, <1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.psign.b(<1 x i64>, <1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.psign.w(<1 x i64>, <1 x i64>)
declare <1 x i64> @llvm.x86.ssse3.psign.d(<1 x i64>, <1 x i64>)
declare <1 x i64> @llvm.x86.mmx.palignr.b(<1 x i64>, <1 x i64>, i8 immarg)

define void @mm_abs8(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.pabs.b(<1 x i64> %x)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_abs16(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.pabs.w(<1 x i64> %x)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_abs32(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.pabs.d(<1 x i64> %x)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_haddw(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.phadd.w(<1 x i64> %x, <1 x i64> %y)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_haddd(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.phadd.d(<1 x i64> %x, <1 x i64> %y)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_haddsw(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.phadd.sw(<1 x i64> %x, <1 x i64> %y)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_hsubw(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.phsub.w(<1 x i64> %x, <1 x i64> %y)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_hsubd(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.phsub.d(<1 x i64> %x, <1 x i64> %y)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_hsubsw(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.phsub.sw(<1 x i64> %x, <1 x i64> %y)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_maddubs(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.pmadd.ub.sw(<1 x i64> %x, <1 x i64> %y)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_mulhrs(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.pmul.hr.sw(<1 x i64> %x, <1 x i64> %y)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_shufb(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.pshuf.b(<1 x i64> %x, <1 x i64> %y)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_signb(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.psign.b(<1 x i64> %x, <1 x i64> %y)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_signw(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.psign.w(<1 x i64> %x, <1 x i64> %y)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_signd(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.ssse3.psign.d(<1 x i64> %x, <1 x i64> %y)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_alignr0(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.mmx.palignr.b(<1 x i64> %x, <1 x i64> %y, i8 0)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_alignr3(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.mmx.palignr.b(<1 x i64> %x, <1 x i64> %y, i8 3)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_alignr7(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.mmx.palignr.b(<1 x i64> %x, <1 x i64> %y, i8 7)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_alignr8(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.mmx.palignr.b(<1 x i64> %x, <1 x i64> %y, i8 8)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_alignr11(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.mmx.palignr.b(<1 x i64> %x, <1 x i64> %y, i8 11)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_alignr15(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.mmx.palignr.b(<1 x i64> %x, <1 x i64> %y, i8 15)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_alignr16(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.mmx.palignr.b(<1 x i64> %x, <1 x i64> %y, i8 16)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

define void @mm_alignr200(ptr %a, ptr %b, ptr %o) #0 {
  %x = load <1 x i64>, ptr %a, align 1
  %y = load <1 x i64>, ptr %b, align 1
  %r = call <1 x i64> @llvm.x86.mmx.palignr.b(<1 x i64> %x, <1 x i64> %y, i8 -56)
  store <1 x i64> %r, ptr %o, align 1
  ret void
}

attributes #0 = { nounwind "target-features"="+ssse3" }
