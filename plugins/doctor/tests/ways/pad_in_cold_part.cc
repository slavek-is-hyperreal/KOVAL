// link: pie
// look: target
// An exception handler in a part that the function jumps to after its test:
// a throw comes there without that jump.
#include "ways.h"
NAMED KEEP void thrower(int on) { if (on) throw 1; }
extern "C" void split(int);
#define HANDLER ".Lpad: mov %rax,%rdi\ncall __cxa_begin_catch\ncall __cxa_end_catch\n"
__asm__(".text\n.type split,@function\n"
        "split: .cfi_startproc\n.cfi_personality 0x9b,DW.ref.__gxx_personality_v0\n.cfi_lsda 0x1b,.Ltable\n"
        "push %rbx\n.cfi_def_cfa_offset 16\n.cfi_offset 3,-16\n"
        "1: call thrower\n2: cmpl $0,have(%rip)\nje 3f\njmp target\n" PICK(HANDLER, "") "3: pop %rbx\nret\n.cfi_endproc\n.size split,.-split\n.balign 64\n"
        ".type target,@function\ntarget: .cfi_startproc\n.cfi_def_cfa_offset 16\n.cfi_offset 3,-16\n"
        "jmp 4f\n" PICK("", HANDLER) "4: vpaddd %ymm0,%ymm0,%ymm0\npop %rbx\nret\n.cfi_endproc\n.size target,.-target\n"
        ".section .gcc_except_table,\"a\",@progbits\n.balign 4\n.Ltable: .byte 0xff,0x9b\n.uleb128 7f-6f\n6: .byte 1\n.uleb128 9f-8f\n8:\n"
        ".uleb128 1b-split\n.uleb128 2b-1b\n.uleb128 .Lpad-split\n.uleb128 1\n9:\n.byte 1,0\n.balign 4\n.long 0\n7:\n.text\n"
        ".hidden DW.ref.__gxx_personality_v0\n.weak DW.ref.__gxx_personality_v0\n"
        ".section .data.rel.local.DW.ref.__gxx_personality_v0,\"awG\",@progbits,DW.ref.__gxx_personality_v0,comdat\n.balign 8\n"
        ".type DW.ref.__gxx_personality_v0,@object\n.size DW.ref.__gxx_personality_v0,8\nDW.ref.__gxx_personality_v0: .quad __gxx_personality_v0\n.text\n");
extern "C" void way(int *a, int on) { split(on); }
