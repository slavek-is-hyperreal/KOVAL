# SPDX-License-Identifier: 0BSD
	.text
	.globl first
first:
	movq %rdi, %rax
	ret
	.section .note.GNU-stack,"",@progbits
