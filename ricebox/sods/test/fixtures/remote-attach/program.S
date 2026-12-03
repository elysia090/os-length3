// A child reaches the first indirect target. The parent's wait is an
// ordinary syscall return on which its Worker must see the late code.
.global _start
.text
_start:
    mov $39, %eax                 // getpid
    syscall
    test %rax, %rax
    jle .Lfail
    mov $57, %eax                 // fork
    syscall
    test %rax, %rax
    js .Lfail
    jz .Lfirst
    sub $16, %rsp
    movl $-1, (%rsp)
    mov %eax, %edi
    mov %rsp, %rsi
    xor %edx, %edx
    xor %r10d, %r10d
    mov $61, %eax                 // wait4
    syscall
    test %rax, %rax
    jle .Lfail
    cmpl $0, (%rsp)
    jne .Lfail
    mov $110, %eax                // getppid: marks return to ordinary guest code
    syscall
    call .Lsecond
.Lfirst:
    lea .Lone(%rip), %r11
    call *%r11
    cmp $11, %eax
    jne .Lfail
    xor %edi, %edi
    jmp .Lexit
.Lsecond:
    lea .Ltwo(%rip), %r11
    call *%r11
    cmp $29, %eax
    jne .Lfail
    ret
.Lfail:
    mov $1, %edi
.Lexit:
    mov $231, %eax                // exit_group
    syscall
    ud2
.Lone:
    mov $11, %eax
    ret
.Ltwo:
    mov $29, %eax
    ret
