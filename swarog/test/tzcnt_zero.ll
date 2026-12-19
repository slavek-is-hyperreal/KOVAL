; SPDX-License-Identifier: MIT
; cttz with is_zero_poison = false: on a target without BMI1 LLVM must NOT rely
; on tzcnt's "zero input gives the width" (it emits `rep bsf`, which executes as
; BSF there). tzcnt_main.c checks the zero cases under SDE Merom and natively.
define i32 @z32(i32 %x) {
  %r = call i32 @llvm.cttz.i32(i32 %x, i1 false)
  ret i32 %r
}
define i64 @z64(i64 %x) {
  %r = call i64 @llvm.cttz.i64(i64 %x, i1 false)
  ret i64 %r
}
define i16 @z16(i16 %x) {
  %r = call i16 @llvm.cttz.i16(i16 %x, i1 false)
  ret i16 %r
}
define i8 @z8(i8 %x) {
  %r = call i8 @llvm.cttz.i8(i8 %x, i1 false)
  ret i8 %r
}
declare i32 @llvm.cttz.i32(i32, i1)
declare i64 @llvm.cttz.i64(i64, i1)
declare i16 @llvm.cttz.i16(i16, i1)
declare i8 @llvm.cttz.i8(i8, i1)
