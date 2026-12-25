# SPDX-License-Identifier: 0BSD
	.text
	.globl wide
wide:
	shlx %rdi, %rdi, %rax
	vpaddd %ymm0, %ymm0, %ymm0
	vzeroupper
	ret
	.section .note.GNU-stack,"",@progbits
