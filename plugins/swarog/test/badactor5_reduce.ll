; Finding 5.2: sums and products of half vectors that may be reassociated, lengths that are no power of two.
define i16 @sum3(ptr %p) #0 {
  %v = load <3 x half>, ptr %p, align 2
  %r = call reassoc half @llvm.vector.reduce.fadd.v3f16(half -0.0, <3 x half> %v)
  %i = bitcast half %r to i16
  ret i16 %i
}
define i16 @sum6(ptr %p) #0 {
  %v = load <6 x half>, ptr %p, align 2
  %r = call reassoc half @llvm.vector.reduce.fadd.v6f16(half -0.0, <6 x half> %v)
  %i = bitcast half %r to i16
  ret i16 %i
}
define i16 @prod5(ptr %p) #0 {
  %v = load <5 x half>, ptr %p, align 2
  %r = call reassoc half @llvm.vector.reduce.fmul.v5f16(half 1.0, <5 x half> %v)
  %i = bitcast half %r to i16
  ret i16 %i
}
declare half @llvm.vector.reduce.fadd.v3f16(half, <3 x half>)
declare half @llvm.vector.reduce.fadd.v6f16(half, <6 x half>)
declare half @llvm.vector.reduce.fmul.v5f16(half, <5 x half>)
attributes #0 = { noinline "target-cpu"="sapphirerapids" }
