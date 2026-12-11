/* Direct protected-mode firmware promotes itself to long mode. Kernel stack,
   IST1 and the outer user stack are deliberately different and unaligned. */
.code32
.global _start
_start:
    cli; mov $0x1de0b,%esp; lgdt gd; lidt id
    mov $0x11,%eax; outb %al,$0x20; outb %al,$0xa0
    mov $0x20,%eax; outb %al,$0x21
    mov $0x28,%eax; outb %al,$0xa1
    mov $4,%eax; outb %al,$0x21
    mov $2,%eax; outb %al,$0xa1
    mov $1,%eax; outb %al,$0x21; outb %al,$0xa1
    mov $0xff,%eax; outb %al,$0x21; outb %al,$0xa1
    /* Both privilege-0 and IST stacks are supervisor-only physical pages.
       The user stack and user code remain reachable with U/S set. */
    mov $0x1d003,%eax; mov %eax,0x40e8
    mov $0x68,%eax; mov %ax,0x1b066
    mov $0xffffffff,%eax; mov %eax,0x1b06c
    cmp $5,%esi; jne 3f
    mov $0xfffffffd,%eax; mov %eax,0x1b06c
3:  mov $0x1da07,%eax; mov %eax,0x1b004
    mov $0x1dc03,%eax; mov %eax,0x1b024
    mov $0x20,%eax; mov %eax,%cr4
    mov $0x1000,%eax; mov %eax,%cr3
    mov $0xc0000080,%ecx; mov $0x901,%eax; xor %edx,%edx; wrmsr
    mov $0x80010011,%eax; mov %eax,%cr0
    ljmp $0x18,$kernel
.code64
kernel:
    mov $0x40,%eax; ltr %ax
    mov $0xc0000081,%ecx; xor %eax,%eax; mov $0x00280018,%edx; wrmsr
    mov $0xc0000082,%ecx; mov $returned,%eax; xor %edx,%edx; wrmsr
    cmp $3,%esi; jne 1f
    mov $id_ist,%edx; lidt (%rdx)
1:  mov $0x30,%eax; outb %al,$0x43
    mov $0xff,%eax; outb %al,$0x40; outb %al,$0x40
    mov $0xfe,%eax; outb %al,$0x21
    mov $37,%ebx
    cmp $2,%esi; je enter_user
    cmp $4,%esi; je enter_user
    cmp $5,%esi; je enter_user
    sti
kernel_sleep: hlt
kernel_after: jmp returned
enter_user:
    mov $0x33,%eax; push %rax
    mov $0x1fb09,%eax; push %rax
    mov $0x202,%eax; push %rax
    mov $0x3b,%eax; push %rax
    mov $user_site,%eax; push %rax
    iretq
user_site: mov %rsp,0x18038
    cmp $4,%esi; jb 2f
port_site: xor %eax,%eax
unauthorized_port: inb $0x21,%al
    mov %eax,0x18028
2:  syscall
returned: add $36,%ebx; mov %ebx,0x18030; cli
final_hlt: hlt
gp: mov 0(%rsp),%rax; mov %rax,0x18008
    mov 8(%rsp),%rax; mov %rax,0x18010
    mov $13,%ebx; cli
gp_hlt: hlt
irq0:
    mov %rsp,0x18000
    mov 0(%rsp),%rax; mov %rax,0x18008
    mov 8(%rsp),%rax; mov %rax,0x18010
    mov 16(%rsp),%rax; mov %rax,0x18018
    mov 24(%rsp),%rax; mov %rax,0x18020
    mov 32(%rsp),%rax; mov %rax,0x18028
    mov $0x20,%eax; outb %al,$0x20
    iretq
.balign 8
gdt: .quad 0,0x00cf9b000000ffff,0x00cf93000000ffff,0x00af9b000000ffff
    .quad 0x00cf93000000ffff,0x00cffb000000ffff,0x00cff3000000ffff,0x00affb000000ffff
    .quad 0x78|(0x1b000<<16)|(0x89<<40),0
gd: .word .-gdt-1; .long gdt
.balign 8
idt: .zero 13*16
.word gp-_start,0x18; .byte 0,0x8e; .word 1; .long 0,0
.zero (0x20-14)*16
.word irq0-_start,0x18; .byte 0,0x8e; .word 1; .long 0,0
id: .word .-idt-1; .long idt
.balign 8
idt_ist: .zero 0x20*16
.word irq0-_start,0x18; .byte 1,0x8f; .word 1; .long 0,0
id_ist: .word .-idt_ist-1; .quad idt_ist

/* Enable ordinary guest paging first. The new optional instruction's
   immediate is on the next valid page: merely decoding it sets its PTE.A. */
.code32
admission_start:
    cli; lgdt gd
    mov $0x20,%eax; mov %eax,%cr4
    mov $0x1000,%eax; mov %eax,%cr3
    mov $0xc0000080,%ecx; mov $0x901,%eax; xor %edx,%edx; wrmsr
    mov $0x80010011,%eax; mov %eax,%cr0
    ljmp $0x18,$admission_wide
.code64
admission_wide: jmp admission_io
.org 0xfff
admission_io: inb $0x21,%al
    hlt
