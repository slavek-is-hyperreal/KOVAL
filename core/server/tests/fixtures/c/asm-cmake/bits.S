# SPDX-License-Identifier: 0BSD
# BMI2, LZCNT and MOVBE in assembly, for the 64-bit and the 32-bit ABI. NAME is given by the caller.
#ifdef __x86_64__
# define X %edi
# define Y %esi
# define LOAD
# define SLOT -4(%rsp)
#else
# define X %ecx
# define Y %edx
# define LOAD movl 4(%esp), X; movl 8(%esp), Y
# define SLOT 4(%esp)
#endif
	.macro mix a, b
	shlx \b, \a, %eax
	pext \b, \a, \a
	xorl \a, %eax
	.endm
	.text
	.globl NAME
	.type NAME, @function
NAME:
	LOAD
	mix X, Y
	lzcnt Y, X
	addl X, %eax
	movbe %eax, SLOT
	movl SLOT, %eax
	ret
	.size NAME, .-NAME
	.section .note.GNU-stack,"",@progbits
