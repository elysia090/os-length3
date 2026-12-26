.file "measure.S"
.text
.global fixed_function,measure
.type fixed_function,@function
fixed_function: mov $37,%eax; ret
.type measure,@function
measure:
    push %rbx
    push %r12
    push %r13
    mov %edi,%ebx
    mov %rsi,%r12
    mov $39,%eax
    mov $0x534f4453,%edi
    mov %ebx,%esi
    xor %edx,%edx
    mov %r12,%r10
    syscall
    call *%r12
    mov %eax,%r13d
    mov $39,%eax
    mov $0x534f4453,%edi
    mov %ebx,%esi
    mov $1,%edx
    mov %r12,%r10
    syscall
    mov %r13d,%eax
    pop %r13
    pop %r12
    pop %rbx
    ret
.section .note.GNU-stack,"",@progbits
