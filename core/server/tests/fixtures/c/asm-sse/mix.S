# SPDX-License-Identifier: 0BSD
# SSSE3, SSE4.1 and SSE4.2 in assembly, for the 64-bit and the 32-bit ABI:
# unsigned mix(const unsigned char *in, unsigned char *out), 16 bytes each.
	.text
	.globl mix
	.type mix, @function
mix:
#ifdef __x86_64__
# define IN %rdi
# define OUT %rsi
#else
	movl 4(%esp), %ecx
	movl 8(%esp), %edx
# define IN %ecx
# define OUT %edx
#endif
	movdqu (IN), %xmm0
	movdqa %xmm0, %xmm1
	psrlw $4, %xmm1
	pshufb %xmm1, %xmm0
	pmaxsd %xmm1, %xmm0
	palignr $5, %xmm1, %xmm0
	movdqu %xmm0, (OUT)
	pextrd $2, %xmm0, %eax
	crc32l (IN), %eax
	ptest %xmm1, %xmm1
	jz 1f
	addl $1, %eax
1:	ret
	.size mix, .-mix
	.section .note.GNU-stack,"",@progbits
