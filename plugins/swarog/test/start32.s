// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// Minimal i386 crt1 replacement (no 32-bit libc development files on the host).
	.text
	.globl _start
_start:
	xorl %ebp, %ebp
	popl %esi
	movl %esp, %ecx
	andl $-16, %esp
	pushl %eax
	pushl %esp
	pushl %edx
	pushl $0
	pushl $0
	pushl %ecx
	pushl %esi
	pushl $main
	call __libc_start_main
	hlt
	.section .note.GNU-stack,"",@progbits
