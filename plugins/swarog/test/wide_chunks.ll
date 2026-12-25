; SPDX-License-Identifier: MIT
; Copyright (c) 2026 Koval contributors
;
; Operations on vectors that the pass computes in four or more pieces and joins again.
; Called by wide_chunks_main.c, which checks every lane.
target triple = "x86_64-unknown-linux-gnu"

define void @w_fpext16(ptr %a, ptr %o) #0 {
  %h = load <16 x half>, ptr %a, align 1
  %e = fpext <16 x half> %h to <16 x float>
  store <16 x float> %e, ptr %o, align 1
  ret void
}
define void @w_add32(ptr %a, ptr %b, ptr %o) #1 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %r = fadd <32 x half> %x, %y
  store <32 x half> %r, ptr %o, align 1
  ret void
}
define void @w_floor16(ptr %a, ptr %o) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %r = call <16 x float> @llvm.floor.v16f32(<16 x float> %x)
  store <16 x float> %r, ptr %o, align 1
  ret void
}
define void @w_floor8d(ptr %a, ptr %o) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %r = call <8 x double> @llvm.floor.v8f64(<8 x double> %x)
  store <8 x double> %r, ptr %o, align 1
  ret void
}
declare <16 x float> @llvm.floor.v16f32(<16 x float>)
declare <8 x double> @llvm.floor.v8f64(<8 x double>)
attributes #0 = { noinline "target-features"="+avx512f" }
attributes #1 = { noinline "target-features"="+avx512fp16,+avx512vl,+avx512bw" }
