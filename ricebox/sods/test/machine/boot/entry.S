/* This is an independently assembled protocol client, not a Linux image.
   It runs from real protected entry, installs its own tables, handles a
   synchronous fault and an external IRQ, then returns to its own code. */
.section .text
.code32
.global _start, kernel64, bad_op, failed_read, after_irq, irq_window, final_hlt
.set OBS, 0x60000
_start:
    movl %esi, OBS
    movl %ebx, OBS+4
    movl %edi, OBS+8
    movl %ebp, OBS+12
    movl %cs, %eax
    movl %eax, OBS+16
    movl %ds, %eax
    movl %eax, OBS+20
    movl %cr0, %eax
    movl %eax, OBS+24
    movl $0x38000, %esp
    pushfl
    popl %eax
    movl %eax,OBS+28
    movl 0x228(%esi),%eax
    movl (%eax),%eax
    movl %eax,OBS+32
    movl 0x218(%esi),%eax
    movl (%eax),%eax
    movl %eax,OBS+36
    movl 0x21c(%esi),%eax
    movl %eax,OBS+40
    movzbl 0x1e8(%esi),%eax
    movl %eax,OBS+44
    movl 0x214(%esi),%eax
    movl %eax,OBS+48
    /* A guest call, stack return and far transfer, not a host PC assignment. */
    call numeric
    movl %eax,OBS+52
    lgdt own_gdtr
    pushl $8
    pushl $protected
    lret
numeric:
    leal 7(%esi),%eax
    ret
protected:
    movl $16,%eax
    movl %eax,%ds
    movl %eax,%ss
    /* Build the real identity map from fresh zero-filled guest RAM. */
    movl $0x41003,%eax
    movl %eax,0x40000
    movl $0x42003,%eax
    movl %eax,0x41000
    movl $0x83,%eax
    movl %eax,0x42000
    movl $0xd6794b1c,%eax
    movl %eax,0x50000
    movl $0x20,%eax
    movl %eax,%cr4
    movl $0x40000,%eax
    movl %eax,%cr3
    movl $0xc0000080,%ecx
    rdmsr
    orl $0x100,%eax
    wrmsr
    movl %cr0,%eax
    orl $0x80000000,%eax
    movl %eax,%cr0
    ljmp $24,$kernel64
.code64
kernel64:
    lidt own_idtr(%rip)
bad_op:
    ud2
    movabs $0xff00000000000001,%r8
    movabs $0x8ffffffffffffff0,%r10
    testq %r8,%r10
    pushfq
    popq %rax
    andq $-17,%rax /* TEST does not define AF. */
    movq %rax,OBS+128
    movq %r8,OBS+136
    movq %r10,OBS+144
    cmpl %eax,%eax
failed_read:
    testq %r8,0x450000
    pushfq
    popq %rax
    andq $-17,%rax
    movq %rax,OBS+152
    movl 0x450000,%eax
    movl %eax,OBS+104
    cmpl %eax,%eax /* all arithmetic flags defined before IRQ */
    /* Program an 8259 pair, with IRQ1 unmasked and timer masked. */
    movl $0x11,%eax
    outb %al,$0x20
    outb %al,$0xa0
    movl $0x20,%eax
    outb %al,$0x21
    movl $0x28,%eax
    outb %al,$0xa1
    movl $4,%eax
    outb %al,$0x21
    movl $2,%eax
    outb %al,$0xa1
    movl $1,%eax
    outb %al,$0x21
    outb %al,$0xa1
    movl $0xfd,%eax
    outb %al,$0x21
    movl $0xff,%eax
    outb %al,$0xa1
    sti
    nop
irq_window:
    cli
after_irq:
    movl $37,%ebx
final_hlt:
    hlt
ud_handler:
    movq (%rsp),%rax
    movq %rax,OBS+56
    addq $2,%rax
    movq %rax,(%rsp)
    movq 16(%rsp),%rax
    movq %rax,OBS+64
    iretq
pf_handler:
    movq (%rsp),%rax
    movq %rax,OBS+72
    movq 8(%rsp),%rax
    movq %rax,OBS+80
    movq 24(%rsp),%rax
    movq %rax,OBS+88
    movq %cr2,%rax
    movq %rax,OBS+96
    movl $0x83,%eax
    movl %eax,0x42010
    invlpg 0x450000
    addq $8,%rsp
    iretq
irq_handler:
    movq (%rsp),%rax
    movq %rax,OBS+112
    movq 16(%rsp),%rax
    movq %rax,OBS+120
    movl $0x20,%eax
    outb %al,$0x20
    iretq
.p2align 3
own_gdt:
    .quad 0,0x00cf9b000000ffff,0x00cf93000000ffff,0x00af9b000000ffff
own_gdtr:
    .word 31
    .long own_gdt
.macro gate symbol
    .word (0x100000+(\symbol-_start))&65535
    .word 24
    .byte 0,0x8e
    .word (0x100000+(\symbol-_start))>>16
    .long 0,0
.endm
.p2align 4
own_idt:
    .zero 16*6
    gate ud_handler
    .zero 16*(14-7)
    gate pf_handler
    .zero 16*(33-15)
    gate irq_handler
own_idtr:
    .word .-own_idt-1
    .quad own_idt
