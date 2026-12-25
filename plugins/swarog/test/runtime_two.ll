; SPDX-License-Identifier: MIT
; Copyright (c) 2026 Koval contributors
; Two RDRAND side by side. After swarog-lower and EarlyCSE both calls must still be there: a runtime
; function that is marked free of side effects would be called once, and a would equal b.
target triple = "x86_64-pc-linux-gnu"
define i64 @two() #0 {
  %a = call { i64, i32 } @llvm.x86.rdrand.64()
  %b = call { i64, i32 } @llvm.x86.rdrand.64()
  %x = extractvalue { i64, i32 } %a, 0
  %y = extractvalue { i64, i32 } %b, 0
  %r = xor i64 %x, %y
  ret i64 %r
}
declare { i64, i32 } @llvm.x86.rdrand.64()
attributes #0 = { "target-cpu"="x86-64" "target-features"="+rdrnd" }
