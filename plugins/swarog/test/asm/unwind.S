// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Replaced instructions in a function that uses the red zone, with the frame given by the stack
// pointer, then by another register.
	.text
	.globl asm_unwind, asm_unwind_end
	.type asm_unwind, @function
asm_unwind:
	.cfi_startproc
	movq %rdi, -8(%rsp)
	movq %rdx, -128(%rsp)
	shlxq %rsi, %rdi, %rax
	pdepq -128(%rsp), %rax, %rcx
	pushq %rbx
	.cfi_adjust_cfa_offset 8
	.cfi_offset %rbx, -16
	mulxq (%rsp), %rbx, %r8
	addq %r8, %rcx
	movq %rsp, %r11
	.cfi_def_cfa_register %r11
	subq $40, %rsp
	andq $-64, %rsp
	bextrq %rsi, %rcx, %rax
	lzcntq %rcx, %r9
	popcntq %rcx, %r10
	movq %r11, %rsp
	.cfi_def_cfa_register %rsp
	popq %rbx
	.cfi_adjust_cfa_offset -8
	.cfi_restore %rbx
	addq -8(%rsp), %rax
	addq -128(%rsp), %rax
	addq %rcx, %rax
	leaq (%rax,%r9,8), %rax
	addq %r10, %rax
	ret
	.cfi_endproc
	.size asm_unwind, .-asm_unwind
asm_unwind_end:
	.section .note.GNU-stack,"",@progbits
