.file "two-functions.S"
// GNU assembler builds two ordinary programs on the same address layout.
// Each function is reached through a real x86 CALL and returns a different
// ordinary integer. Native Linux is the reference for both file outputs.
.section .text.start,"ax"
.global _start
_start:
    // With an extra argv, wait for one real stdin byte after Linux has
    // installed this ELF. Native rename does not retarget this live image.
    cmpq $2,(%rsp)
    jne 1f
    sub $16,%rsp
    mov %rsp,%rsi
    mov $1,%edx
    xor %edi,%edi
    xor %eax,%eax
    syscall
    add $16,%rsp
1:  call one
    mov %eax,%ebx
    call two
    add %eax,%ebx
#if SECOND
    cmp $30,%ebx
#else
    cmp $18,%ebx
#endif
    jne wrong
    mov $1,%eax
    mov $1,%edi
    lea line(%rip),%rsi
    mov $6,%edx
    syscall
#if SECOND
    mov $73,%edi
#else
    mov $37,%edi
#endif
    jmp done
wrong:
    mov $99,%edi
done:
    mov $60,%eax
    syscall
line:
#if SECOND
    .ascii "bravo\n"
#else
    .ascii "alpha\n"
#endif
.section .text.first,"ax"
.global one
one:
#if SECOND
    mov $13,%eax
#else
    mov $7,%eax
#endif
    ret
.section .text.second,"ax"
.global two
two:
#if SECOND
    mov $17,%eax
#else
    mov $11,%eax
#endif
    ret
.section .note.GNU-stack,"",@progbits
