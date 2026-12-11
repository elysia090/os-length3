/* A normal process reads its own Linux initial stack and emits the explicitly
 * supplied 16 replay bytes. No file is opened and no address is guessed. */
.global _start
.text
_start:
    mov (%rsp), %r8
    lea 16(%rsp,%r8,8), %r8
1:  mov (%r8), %rax
    add $8,%r8
    test %rax,%rax
    jne 1b
2:  mov (%r8),%rcx
    mov 8(%r8),%rsi
    add $16,%r8
    cmp $25,%rcx
    je 3f
    test %rcx,%rcx
    jne 2b
    mov $99,%edi
    jmp 4f
3:  mov $1,%eax
    mov $1,%edi
    mov $16,%edx
    syscall
    mov $37,%edi
4:  mov $60,%eax
    syscall
