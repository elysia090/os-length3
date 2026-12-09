/* A 32-bit protected direct entry, not BIOS or an already-long-mode snapshot.
   The same bytes and page tables run on an x86 vCPU. All mode transitions,
   arithmetic, GDT setup and MSR traffic below are issued by this guest. */
.code32
.global _start, long_entry
_start:
    cli
    lgdt gdtp
    lidt idtp
    mov $0x10,%ax
    mov %ax,%ds
    mov %ax,%ss
    mov $0x1e000,%esp
    mov %cr4,%eax
    or $0x20,%eax
    mov %eax,%cr4
    mov $0x1000,%eax
    mov %eax,%cr3
    mov $0xc0000080,%ecx
    rdmsr
    or $0x900,%eax
    wrmsr
    mov %cr0,%eax
    or $0x80010000,%eax
    mov %eax,%cr0
    ljmp $0x18,$long_entry
.code64
long_entry:
    mov %cs,%ax
    movzx %ax,%r8d
    mov %cr0,%r9
    mov %cr4,%r15
    mov $0xc0000080,%ecx
    rdmsr
    mov %eax,%r10d
    movabs $0x7fffffffffffffff,%r12
    add $1,%r12
    pushfq
    pop %r13
    xor %eax,%eax
    sub $1,%eax
    pushfq
    pop %r14
    mov $0xc0000100,%ecx
    mov $0x19000,%eax
    xor %edx,%edx
    wrmsr
    mov %fs:8,%r11
    mov $0xc0000100,%ecx
    rdmsr
    mov %eax,%edi
    mov %cr3,%rsi
    hlt
.balign 8
gdt:
    .quad 0
    .quad 0x00cf9b000000ffff
    .quad 0x00cf93000000ffff
    .quad 0x00af9b000000ffff
gdtp: .word .-gdt-1; .long gdt
idtp: .word 0xfff; .long 0x15000
