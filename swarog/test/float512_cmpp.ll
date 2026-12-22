; Stage 5B float512: llvm.x86.avx512.mask.cmp.p* with every predicate (generated once).
declare <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float>, <4 x float>, i32 immarg, <4 x i1>)
define i32 @cmp_ps128_0(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 0, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_1(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 1, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_2(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 2, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_3(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 3, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_4(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 4, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_5(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 5, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_6(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 6, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_7(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 7, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_8(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 8, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_9(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 9, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_10(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 10, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_11(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 11, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_12(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 12, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_13(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 13, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_14(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 14, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_15(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 15, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_16(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 16, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_17(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 17, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_18(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 18, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_19(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 19, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_20(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 20, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_21(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 21, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_22(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 22, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_23(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 23, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_24(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 24, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_25(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 25, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_26(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 26, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_27(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 27, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_28(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 28, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_29(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 29, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_30(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 30, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps128_31(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x float>, ptr %a, align 1
  %y = load <4 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.ps.128(<4 x float> %x, <4 x float> %y, i32 31, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
declare <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float>, <8 x float>, i32 immarg, <8 x i1>)
define i32 @cmp_ps256_0(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 0, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_1(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 1, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_2(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 2, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_3(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 3, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_4(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 4, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_5(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 5, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_6(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 6, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_7(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 7, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_8(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 8, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_9(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 9, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_10(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 10, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_11(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 11, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_12(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 12, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_13(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 13, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_14(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 14, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_15(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 15, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_16(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 16, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_17(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 17, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_18(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 18, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_19(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 19, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_20(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 20, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_21(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 21, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_22(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 22, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_23(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 23, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_24(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 24, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_25(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 25, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_26(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 26, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_27(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 27, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_28(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 28, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_29(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 29, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_30(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 30, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps256_31(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x float>, ptr %a, align 1
  %y = load <8 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.ps.256(<8 x float> %x, <8 x float> %y, i32 31, <8 x i1> %mv)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
declare <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float>, <16 x float>, i32 immarg, <16 x i1>, i32 immarg)
define i32 @cmp_ps512_0(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 0, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_1(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 1, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_2(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 2, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_3(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 3, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_4(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 4, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_5(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 5, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_6(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 6, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_7(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 7, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_8(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 8, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_9(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 9, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_10(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 10, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_11(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 11, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_12(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 12, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_13(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 13, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_14(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 14, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_15(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 15, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_16(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 16, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_17(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 17, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_18(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 18, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_19(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 19, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_20(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 20, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_21(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 21, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_22(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 22, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_23(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 23, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_24(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 24, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_25(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 25, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_26(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 26, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_27(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 27, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_28(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 28, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_29(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 29, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_30(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 30, <16 x i1> %mv, i32 4)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
define i32 @cmp_ps512_31(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <16 x float>, ptr %a, align 1
  %y = load <16 x float>, ptr %b, align 1
  %mt = trunc i32 %m to i16
  %mv = bitcast i16 %mt to <16 x i1>
  %r = call <16 x i1> @llvm.x86.avx512.mask.cmp.ps.512(<16 x float> %x, <16 x float> %y, i32 31, <16 x i1> %mv, i32 8)
  %ri = bitcast <16 x i1> %r to i16
  %z = zext i16 %ri to i32
  ret i32 %z
}
declare <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double>, <2 x double>, i32 immarg, <2 x i1>)
define i32 @cmp_pd128_0(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 0, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_1(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 1, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_2(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 2, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_3(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 3, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_4(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 4, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_5(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 5, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_6(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 6, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_7(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 7, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_8(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 8, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_9(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 9, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_10(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 10, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_11(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 11, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_12(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 12, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_13(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 13, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_14(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 14, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_15(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 15, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_16(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 16, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_17(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 17, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_18(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 18, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_19(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 19, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_20(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 20, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_21(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 21, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_22(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 22, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_23(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 23, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_24(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 24, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_25(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 25, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_26(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 26, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_27(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 27, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_28(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 28, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_29(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 29, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_30(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 30, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd128_31(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <2 x double>, ptr %a, align 1
  %y = load <2 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i2
  %mv = bitcast i2 %mt to <2 x i1>
  %r = call <2 x i1> @llvm.x86.avx512.mask.cmp.pd.128(<2 x double> %x, <2 x double> %y, i32 31, <2 x i1> %mv)
  %ri = bitcast <2 x i1> %r to i2
  %z = zext i2 %ri to i32
  ret i32 %z
}
declare <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double>, <4 x double>, i32 immarg, <4 x i1>)
define i32 @cmp_pd256_0(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 0, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_1(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 1, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_2(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 2, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_3(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 3, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_4(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 4, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_5(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 5, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_6(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 6, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_7(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 7, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_8(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 8, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_9(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 9, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_10(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 10, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_11(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 11, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_12(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 12, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_13(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 13, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_14(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 14, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_15(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 15, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_16(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 16, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_17(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 17, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_18(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 18, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_19(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 19, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_20(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 20, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_21(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 21, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_22(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 22, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_23(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 23, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_24(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 24, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_25(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 25, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_26(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 26, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_27(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 27, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_28(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 28, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_29(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 29, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_30(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 30, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd256_31(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <4 x double>, ptr %a, align 1
  %y = load <4 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i4
  %mv = bitcast i4 %mt to <4 x i1>
  %r = call <4 x i1> @llvm.x86.avx512.mask.cmp.pd.256(<4 x double> %x, <4 x double> %y, i32 31, <4 x i1> %mv)
  %ri = bitcast <4 x i1> %r to i4
  %z = zext i4 %ri to i32
  ret i32 %z
}
declare <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double>, <8 x double>, i32 immarg, <8 x i1>, i32 immarg)
define i32 @cmp_pd512_0(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 0, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_1(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 1, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_2(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 2, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_3(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 3, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_4(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 4, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_5(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 5, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_6(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 6, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_7(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 7, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_8(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 8, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_9(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 9, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_10(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 10, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_11(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 11, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_12(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 12, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_13(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 13, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_14(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 14, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_15(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 15, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_16(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 16, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_17(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 17, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_18(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 18, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_19(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 19, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_20(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 20, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_21(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 21, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_22(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 22, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_23(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 23, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_24(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 24, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_25(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 25, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_26(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 26, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_27(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 27, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_28(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 28, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_29(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 29, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_30(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 30, <8 x i1> %mv, i32 4)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
define i32 @cmp_pd512_31(ptr %a, ptr %b, i32 %m) #0 {
  %x = load <8 x double>, ptr %a, align 1
  %y = load <8 x double>, ptr %b, align 1
  %mt = trunc i32 %m to i8
  %mv = bitcast i8 %mt to <8 x i1>
  %r = call <8 x i1> @llvm.x86.avx512.mask.cmp.pd.512(<8 x double> %x, <8 x double> %y, i32 31, <8 x i1> %mv, i32 8)
  %ri = bitcast <8 x i1> %r to i8
  %z = zext i8 %ri to i32
  ret i32 %z
}
attributes #0 = { nounwind "target-features"="+avx512f,+avx512vl" }
