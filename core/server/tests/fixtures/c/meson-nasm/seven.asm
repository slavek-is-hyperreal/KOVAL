; SPDX-License-Identifier: 0BSD
; The same text is right for 64-bit and 32-bit x86.
global seven
section .text
seven:
    mov eax, 7
    ret
section .note.GNU-stack noalloc noexec nowrite progbits
