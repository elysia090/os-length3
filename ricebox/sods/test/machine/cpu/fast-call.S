/* This guest owns its service routine. Sods provides only the documented CPU
   transition: no host syscall numbers, credential emulation or host services. */
.code32
.global _start, first_user, returned_user
_start:
    cli
    lgdt gdtp
    lidt idtp
    mov $0x1e000,%esp
    mov $0x20,%eax
    mov %eax,%cr4
    mov $0x1000,%eax
    mov %eax,%cr3
    mov $0xc0000080,%ecx
    mov $0x901,%eax
    xor %edx,%edx
    wrmsr
    mov $0x80010011,%eax
    mov %eax,%cr0
    ljmp $0x18,$kernel_setup
.code64
kernel_setup:
    /* IA32_STAR's two derived selector layouts are intentionally distinct. */
    mov $0xc0000081,%ecx
    xor %eax,%eax
    mov $0x00280018,%edx
    wrmsr
    mov $0xc0000082,%ecx
    mov $service,%eax
    xor %edx,%edx
    wrmsr
    mov $0xc0000084,%ecx
    mov $0x601,%eax
    wrmsr
    mov $0xc0000101,%ecx
    mov $0x19000,%eax
    wrmsr
    mov $0xc0000102,%ecx
    mov $0x1a000,%eax
    wrmsr
    mov $first_user,%ecx
    mov $0x603,%r11d
    mov $0x18000,%edi
    mov $0,%r14d
    sysretq
first_user:
    mov %cs,%ax
    mov %ax,(%rdi)
    mov %ss,%ax
    mov %ax,2(%rdi)
    pushfq
    pop %rbx
    mov %rbx,8(%rdi)
    mov %gs:8,%r10
    mov %r10,16(%rdi)
    syscall
returned_user:
    mov %cs,%ax
    mov %ax,4(%rdi)
    mov %gs:8,%r10
    mov %r10,48(%rdi)
    syscall
service:
    pushfq
    pop %r15
    cmp $0,%r14d
    jne finished
    mov %cs,%ax
    mov %ax,6(%rdi)
    mov %rcx,24(%rdi)
    mov %r11,32(%rdi)
    mov %r15,40(%rdi)
    swapgs
    mov %gs:8,%r10
    mov %r10,56(%rdi)
    swapgs
    mov $1,%r14d
    sysretq
finished:
    hlt
.balign 8
gdt: .quad 0,0x00cf9b000000ffff,0x00cf93000000ffff,0x00af9b000000ffff
    .quad 0x00cf93000000ffff,0x00cffb000000ffff,0x00cff3000000ffff,0x00affb000000ffff
gdtp: .word .-gdt-1; .long gdt
idtp: .word 0xfff; .long 0x15000
