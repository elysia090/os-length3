/* An IA-32e guest is in compatibility mode between changing CR0 and taking
   a long jump. A 64-bit gate must already work in this interval. */
.section .text
.code32
.global _start, fault_in_compat, recovered, final_halt, gp_halt
.set OBS,0x60000
.ifndef BAD_CODE
.set BAD_CODE,0
.endif
_start:
    lgdt gdt_ptr
    ljmp $8,$compat_cs
compat_cs:
    movl $16,%eax
    movl %eax,%ds
    movl %eax,%es
    movl $32,%eax
    movl %eax,%ss       /* 32-bit SS base 0x10000, unlike the 64-bit handler's addressing */
    movl $0x38579,%esp
    movl $0x41003,%eax
    movl %eax,0x40000
    movl $0x42003,%eax
    movl %eax,0x41000
    movl $0x83,%eax
    movl %eax,0x42000
    movl $32,%eax
    movl %eax,%cr4
    movl $0x40000,%eax
    movl %eax,%cr3
    movl $0xc0000080,%ecx
    rdmsr
    orl $0x100,%eax
    wrmsr
    lidt idt_ptr
    movl %cr0,%eax
    orl $0x80000000,%eax
    movl %eax,%cr0
fault_in_compat:
    ud2
recovered:
    movl $79,%ebx
    movl %esp,OBS+56
    movl %ss,%eax
    movl %eax,OBS+60
final_halt:
    hlt
.code64
valid_handler:
    movq %rsp,OBS
    movq 0(%rsp),%rax
    movq %rax,OBS+8
    addq $2,%rax
    movq %rax,(%rsp)
    movq 8(%rsp),%rax
    movq %rax,OBS+16
    movq 16(%rsp),%rax
    movq %rax,OBS+24
    movq 24(%rsp),%rax
    movq %rax,OBS+32
    movq 32(%rsp),%rax
    movq %rax,OBS+40
    movq %cs,%rax
    movq %rax,OBS+48
    iretq
gp_handler:
    movq (%rsp),%rax
    movq %rax,OBS+72
    movl $83,%ebx
gp_halt:
    hlt
.p2align 3
gdt:
    .quad 0,0x00cf9b000000ffff,0x00cf93000000ffff,0x00af9b000000ffff,0x00cf93010000ffff
gdt_ptr:
    .word 39
    .long gdt
.macro gate target, selector
    .word (0x100000+(\target-_start))&65535
    .word \selector
    .byte 0,0x8e
    .word (0x100000+(\target-_start))>>16
    .long 0,0
.endm
.p2align 4
idt:
    .zero 6*16
    .if BAD_CODE
    gate valid_handler,8
    .else
    gate valid_handler,24
    .endif
    .zero 6*16
    gate gp_handler,24
idt_ptr:
    .word .-idt-1
    .long idt
