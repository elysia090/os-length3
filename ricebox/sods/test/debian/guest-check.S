# Two process-boundary checks for the serial observer. With no arguments
# fault at zero. Otherwise acquire the redirected tty and exec argv[1:].
.global _start
_start:
    cmpq $1, (%rsp)
    jne session
    xor %eax, %eax
    mov (%rax), %eax
    jmp failed
session:
    mov $112, %eax                  # setsid
    syscall
    test %rax, %rax
    js failed
    mov $16, %eax                   # ioctl(stdin, TIOCSCTTY, 0)
    xor %edi, %edi
    mov $0x540e, %esi
    xor %edx, %edx
    syscall
    test %rax, %rax
    js failed
    mov 16(%rsp), %rdi
    lea 16(%rsp), %rsi
    mov (%rsp), %rax
    lea 16(%rsp,%rax,8), %rdx
    mov $59, %eax                   # execve
    syscall
failed:
    mov $111, %edi
    mov $60, %eax
    syscall
