// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// asm_run: loads every register and the flags from asm_state, runs asm_target, and stores
// everything again. The code of a case ends with a jump to asm_done.
	.text
	.globl asm_run, asm_done, _start
	.type asm_run, @function
#ifdef __x86_64__
#define S(n) asm_state+8*n(%rip)
asm_run:
	pushq %rbx
	pushq %rbp
	pushq %r12
	pushq %r13
	pushq %r14
	pushq %r15
	movq %rsp, asm_stack(%rip)
	pushq S(16)
	popfq
	movq S(0), %rax
	movq S(1), %rcx
	movq S(2), %rdx
	movq S(3), %rbx
	movq S(4), %rsp
	movq S(5), %rbp
	movq S(6), %rsi
	movq S(7), %rdi
	movq S(8), %r8
	movq S(9), %r9
	movq S(10), %r10
	movq S(11), %r11
	movq S(12), %r12
	movq S(13), %r13
	movq S(14), %r14
	movq S(15), %r15
#ifdef XMM
	movups asm_xmm+0(%rip), %xmm0
	movups asm_xmm+16(%rip), %xmm1
	movups asm_xmm+32(%rip), %xmm2
	movups asm_xmm+48(%rip), %xmm3
	movups asm_xmm+64(%rip), %xmm4
	movups asm_xmm+80(%rip), %xmm5
	movups asm_xmm+96(%rip), %xmm6
	movups asm_xmm+112(%rip), %xmm7
	movups asm_xmm+128(%rip), %xmm8
	movups asm_xmm+144(%rip), %xmm9
	movups asm_xmm+160(%rip), %xmm10
	movups asm_xmm+176(%rip), %xmm11
	movups asm_xmm+192(%rip), %xmm12
	movups asm_xmm+208(%rip), %xmm13
	movups asm_xmm+224(%rip), %xmm14
	movups asm_xmm+240(%rip), %xmm15
	ldmxcsr asm_xmm+256(%rip)
#endif
	jmp *asm_target(%rip)
asm_done:
#ifdef XMM
	movups %xmm0, asm_xmm+0(%rip)
	movups %xmm1, asm_xmm+16(%rip)
	movups %xmm2, asm_xmm+32(%rip)
	movups %xmm3, asm_xmm+48(%rip)
	movups %xmm4, asm_xmm+64(%rip)
	movups %xmm5, asm_xmm+80(%rip)
	movups %xmm6, asm_xmm+96(%rip)
	movups %xmm7, asm_xmm+112(%rip)
	movups %xmm8, asm_xmm+128(%rip)
	movups %xmm9, asm_xmm+144(%rip)
	movups %xmm10, asm_xmm+160(%rip)
	movups %xmm11, asm_xmm+176(%rip)
	movups %xmm12, asm_xmm+192(%rip)
	movups %xmm13, asm_xmm+208(%rip)
	movups %xmm14, asm_xmm+224(%rip)
	movups %xmm15, asm_xmm+240(%rip)
	stmxcsr asm_xmm+256(%rip)
#endif
	movq %rax, S(0)
	movq %rcx, S(1)
	movq %rdx, S(2)
	movq %rbx, S(3)
	movq %rsp, S(4)
	movq %rbp, S(5)
	movq %rsi, S(6)
	movq %rdi, S(7)
	movq %r8, S(8)
	movq %r9, S(9)
	movq %r10, S(10)
	movq %r11, S(11)
	movq %r12, S(12)
	movq %r13, S(13)
	movq %r14, S(14)
	movq %r15, S(15)
	movq asm_stack(%rip), %rsp
	pushfq
	popq S(16)
	cld
	popq %r15
	popq %r14
	popq %r13
	popq %r12
	popq %rbp
	popq %rbx
	ret
_start:
	xorl %ebp, %ebp
	movq (%rsp), %rdi
	leaq 8(%rsp), %rsi
	andq $-16, %rsp
	call asm_main
#else
#define S(n) asm_state+4*n
asm_run:
	pushl %ebx
	pushl %ebp
	pushl %esi
	pushl %edi
	movl %esp, asm_stack
	pushl S(8)
	popfl
	movl S(0), %eax
	movl S(1), %ecx
	movl S(2), %edx
	movl S(3), %ebx
	movl S(4), %esp
	movl S(5), %ebp
	movl S(6), %esi
	movl S(7), %edi
#ifdef XMM
	movups asm_xmm+0, %xmm0
	movups asm_xmm+16, %xmm1
	movups asm_xmm+32, %xmm2
	movups asm_xmm+48, %xmm3
	movups asm_xmm+64, %xmm4
	movups asm_xmm+80, %xmm5
	movups asm_xmm+96, %xmm6
	movups asm_xmm+112, %xmm7
	ldmxcsr asm_xmm+128
#endif
	jmp *asm_target
asm_done:
#ifdef XMM
	movups %xmm0, asm_xmm+0
	movups %xmm1, asm_xmm+16
	movups %xmm2, asm_xmm+32
	movups %xmm3, asm_xmm+48
	movups %xmm4, asm_xmm+64
	movups %xmm5, asm_xmm+80
	movups %xmm6, asm_xmm+96
	movups %xmm7, asm_xmm+112
	stmxcsr asm_xmm+128
#endif
	movl %eax, S(0)
	movl %ecx, S(1)
	movl %edx, S(2)
	movl %ebx, S(3)
	movl %esp, S(4)
	movl %ebp, S(5)
	movl %esi, S(6)
	movl %edi, S(7)
	movl asm_stack, %esp
	pushfl
	popl S(8)
	cld
	popl %edi
	popl %esi
	popl %ebp
	popl %ebx
	ret
_start:
	xorl %ebp, %ebp
	movl (%esp), %eax
	leal 4(%esp), %edx
	andl $-16, %esp
	subl $8, %esp
	pushl %edx
	pushl %eax
	call asm_main
#endif
	hlt
	.section .note.GNU-stack,"",@progbits
