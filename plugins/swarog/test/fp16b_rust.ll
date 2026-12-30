; Stage 5C fp16b: the names Rust's core::arch calls where clang writes generic IR (generated once):
; llvm.x86.avx512fp16.mask.cmp.ph.* with every predicate and the narrow sitofp.round / uitofp.round.
declare <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half>, <8 x half>, i32 immarg, <8 x i1>)
define i32 @cmp128_0(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 0, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_1(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 1, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_2(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 2, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_3(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 3, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_4(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 4, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_5(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 5, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_6(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 6, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_7(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 7, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_8(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 8, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_9(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 9, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_10(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 10, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_11(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 11, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_12(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 12, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_13(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 13, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_14(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 14, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_15(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 15, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_16(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 16, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_17(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 17, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_18(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 18, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_19(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 19, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_20(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 20, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_21(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 21, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_22(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 22, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_23(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 23, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_24(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 24, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_25(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 25, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_26(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 26, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_27(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 27, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_28(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 28, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_29(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 29, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_30(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 30, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp128_31(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x half>, ptr %a, align 1
  %y = load <8 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.128(<8 x half> %x, <8 x half> %y, i32 31, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
declare <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half>, <16 x half>, i32 immarg, <16 x i1>)
define i32 @cmp256_0(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 0, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_1(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 1, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_2(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 2, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_3(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 3, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_4(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 4, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_5(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 5, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_6(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 6, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_7(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 7, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_8(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 8, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_9(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 9, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_10(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 10, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_11(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 11, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_12(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 12, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_13(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 13, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_14(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 14, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_15(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 15, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_16(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 16, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_17(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 17, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_18(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 18, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_19(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 19, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_20(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 20, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_21(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 21, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_22(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 22, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_23(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 23, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_24(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 24, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_25(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 25, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_26(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 26, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_27(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 27, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_28(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 28, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_29(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 29, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_30(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 30, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp256_31(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x half>, ptr %a, align 1
  %y = load <16 x half>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.256(<16 x half> %x, <16 x half> %y, i32 31, <16 x i1> %mv)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
declare <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half>, <32 x half>, i32 immarg, <32 x i1>, i32 immarg)
define i32 @cmp512_0(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 0, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_1(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 1, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_2(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 2, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_3(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 3, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_4(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 4, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_5(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 5, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_6(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 6, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_7(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 7, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_8(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 8, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_9(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 9, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_10(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 10, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_11(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 11, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_12(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 12, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_13(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 13, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_14(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 14, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_15(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 15, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_16(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 16, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_17(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 17, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_18(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 18, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_19(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 19, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_20(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 20, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_21(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 21, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_22(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 22, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_23(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 23, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_24(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 24, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_25(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 25, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_26(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 26, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_27(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 27, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_28(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 28, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_29(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 29, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_30(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 30, <32 x i1> %mv, i32 4)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
define i32 @cmp512_31(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <32 x half>, ptr %a, align 1
  %y = load <32 x half>, ptr %b, align 1
  %mv = bitcast i32 %m to <32 x i1>
  %r = call <32 x i1> @llvm.x86.avx512fp16.mask.cmp.ph.512(<32 x half> %x, <32 x half> %y, i32 31, <32 x i1> %mv, i32 8)
  %ri = bitcast <32 x i1> %r to i32
  ret i32 %ri
}
declare <8 x half> @llvm.x86.avx512.sitofp.round.v8f16.v8i16(<8 x i16>, i32 immarg)
define void @sitofp_v8i16_4(ptr %a, ptr %o) #0 {
  %x = load <8 x i16>, ptr %a, align 1
  %r = call <8 x half> @llvm.x86.avx512.sitofp.round.v8f16.v8i16(<8 x i16> %x, i32 4)
  store <8 x half> %r, ptr %o, align 1
  ret void
}
declare <16 x half> @llvm.x86.avx512.sitofp.round.v16f16.v16i16(<16 x i16>, i32 immarg)
define void @sitofp_v16i16_4(ptr %a, ptr %o) #0 {
  %x = load <16 x i16>, ptr %a, align 1
  %r = call <16 x half> @llvm.x86.avx512.sitofp.round.v16f16.v16i16(<16 x i16> %x, i32 4)
  store <16 x half> %r, ptr %o, align 1
  ret void
}
declare <8 x half> @llvm.x86.avx512.sitofp.round.v8f16.v8i32(<8 x i32>, i32 immarg)
define void @sitofp_v8i32_4(ptr %a, ptr %o) #0 {
  %x = load <8 x i32>, ptr %a, align 1
  %r = call <8 x half> @llvm.x86.avx512.sitofp.round.v8f16.v8i32(<8 x i32> %x, i32 4)
  store <8 x half> %r, ptr %o, align 1
  ret void
}
declare <8 x half> @llvm.x86.avx512.uitofp.round.v8f16.v8i16(<8 x i16>, i32 immarg)
define void @uitofp_v8i16_4(ptr %a, ptr %o) #0 {
  %x = load <8 x i16>, ptr %a, align 1
  %r = call <8 x half> @llvm.x86.avx512.uitofp.round.v8f16.v8i16(<8 x i16> %x, i32 4)
  store <8 x half> %r, ptr %o, align 1
  ret void
}
declare <16 x half> @llvm.x86.avx512.uitofp.round.v16f16.v16i16(<16 x i16>, i32 immarg)
define void @uitofp_v16i16_4(ptr %a, ptr %o) #0 {
  %x = load <16 x i16>, ptr %a, align 1
  %r = call <16 x half> @llvm.x86.avx512.uitofp.round.v16f16.v16i16(<16 x i16> %x, i32 4)
  store <16 x half> %r, ptr %o, align 1
  ret void
}
declare <8 x half> @llvm.x86.avx512.uitofp.round.v8f16.v8i32(<8 x i32>, i32 immarg)
define void @uitofp_v8i32_4(ptr %a, ptr %o) #0 {
  %x = load <8 x i32>, ptr %a, align 1
  %r = call <8 x half> @llvm.x86.avx512.uitofp.round.v8f16.v8i32(<8 x i32> %x, i32 4)
  store <8 x half> %r, ptr %o, align 1
  ret void
}
attributes #0 = { "target-features"="+avx512fp16,+avx512vl,+avx512bw,+avx512dq,+avx512f,+avx2,+f16c,+fma,+sse4.2" }
