; SPDX-License-Identifier: MIT
; Copyright (c) 2026 Koval contributors
;
; No 32-bit front end accepts the AMX intrinsics; hand-written IR must still be refused.
target datalayout = "e-m:e-p:32:32-p270:32:32-p271:32:32-p272:64:64-f64:32:64-f80:32-n8:16:32-S128"
target triple = "i386-unknown-linux-gnu"

define void @f(ptr %p) {
  call void @llvm.x86.ldtilecfg(ptr %p)
  call void @llvm.x86.tilerelease()
  ret void
}

declare void @llvm.x86.ldtilecfg(ptr)
declare void @llvm.x86.tilerelease()
