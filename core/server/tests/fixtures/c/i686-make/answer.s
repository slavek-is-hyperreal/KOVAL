# SPDX-License-Identifier: 0BSD
# 32-bit x86 (and, by accident of the encoding, also valid on x86-64).
	.text
	.globl answer
	.type answer, @function
answer:
	movl $42, %eax
	ret
	.size answer, .-answer
	.section .note.GNU-stack,"",@progbits
