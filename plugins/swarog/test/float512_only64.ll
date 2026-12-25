target triple = "i686-unknown-linux-gnu"
define i64 @f_crc(i64 %a, i64 %b) #0 {
  %r = call i64 @llvm.x86.sse42.crc32.64.64(i64 %a, i64 %b)
  ret i64 %r
}
declare i64 @llvm.x86.sse42.crc32.64.64(i64, i64)
attributes #0 = { "target-features"="+sse4.2" }
