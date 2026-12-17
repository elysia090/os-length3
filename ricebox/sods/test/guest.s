/* This is an independent GNU as input, runnable unchanged by Linux/amd64. */
.section .text
.global _start
_start:
    mov $1000, %r8d
    xor %eax, %eax
again:
    add $3, %eax
    dec %r8d
    jnz again
    cmp $3000, %eax
    jne fail
    lea message(%rip), %rsi
    mov $message_size, %edx
    mov $1, %edi
    mov $1, %eax
    syscall
    cmp $message_size, %eax
    jne fail
    mov $37, %edi
    jmp stop
fail:
    mov $99, %edi
stop:
    mov $60, %eax
    syscall
    ud2
.section .rodata
message: .ascii "sods: native ELF\n"
.set message_size, . - message
