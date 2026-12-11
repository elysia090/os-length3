/* A regular protected-mode firmware program: configure a real PIC/PIT, wake
   from HLT, record the IDT frame and the chip's in-service/EOI transition,
   IRET to the interrupted guest, then execute an identifiable final HLT. */
.code32
.global _start
_start:
    cli; mov $0x1de00,%esp; lgdt gd; lidt id
    mov $0x11,%eax; outb %al,$0x20; outb %al,$0xa0
    mov $0x20,%eax; outb %al,$0x21
    mov $0x28,%eax; outb %al,$0xa1
    mov $4,%eax; outb %al,$0x21
    mov $2,%eax; outb %al,$0xa1
    mov $1,%eax; outb %al,$0x21; outb %al,$0xa1
    mov $0xff,%eax; outb %al,$0x21; outb %al,$0xa1
    cmp $0,%esi
    je one_shot
    jmp *%esi
one_shot:
    mov $0x30,%eax; outb %al,$0x43
    mov $0xff,%eax; outb %al,$0x40; outb %al,$0x40
    mov $0xfe,%eax; outb %al,$0x21
    mov $37,%ebx
    sti
sleep: hlt
resumed: add $36,%ebx; mov %ebx,0x18030; cli
final_hlt: hlt
irq0:
    push %eax
    mov %ecx,0x18020; mov %edi,0x18024; mov %ebx,0x1803c
    mov 4(%esp),%eax; mov %eax,0x18004
    mov 8(%esp),%eax; mov %eax,0x18008
    mov 12(%esp),%eax; mov %eax,0x1800c
    pushfl; pop %eax; mov %eax,0x18010
    mov %esp,0x18014
    cmp $0,%edi; je 4f
    movzbl -1(%edi),%eax; mov %eax,0x18034
    movzbl (%edi),%eax; mov %eax,0x18038
4:
    mov $0x0b,%eax; outb %al,$0x20
    xor %eax,%eax; inb $0x20,%al; mov %eax,0x18018
    mov $0x20,%eax; outb %al,$0x20
    xor %eax,%eax; inb $0x20,%al; mov %eax,0x1801c
    mov 0x18000,%eax; add $1,%eax; mov %eax,0x18000
    pop %eax; iret
/* Let a running REP expose its real partial data/register state to irq0.
   The vector-mask and the point where a virtual owner waits are independent
   of the guest's expected completion count. */
rep_case:
    mov $0x30,%eax; outb %al,$0x43
    mov $0xff,%eax; outb %al,$0x40; outb %al,$0x40
    mov $0xfe,%eax; outb %al,$0x21
    mov $0x79,%eax; mov $0x20000,%edi; mov $257,%ecx; mov $37,%ebx
    sti; nop
rep_site: rep stosb
rep_after:
    cmp $0,%ecx; jne failed
    mov 0x200fd,%eax; mov %eax,0x18028
    mov $73,%ebx; mov %ebx,0x18030; cli
rep_final: hlt
failed: mov $91,%ebx; cli; hlt

/* The physical test may assert ordinary pins while this CPU is halted.
   Both are pending before resuming: IRQ1 precedes the slave cascade. */
pins_case:
    mov $0xf9,%eax; outb %al,$0x21
    mov $0xfe,%eax; outb %al,$0xa1
    mov $0,%ecx; mov $37,%ebx
    sti
pins_sleep: hlt
pins_after:
    cmp $2,%ecx; jne failed
    mov $73,%ebx; mov %ebx,0x18030; cli
pins_final: hlt
irq1: mov $1,%edx; jmp pin_service
irq8: mov $8,%edx
pin_service:
    mov %edx,0x18000(,%ecx,4)
    mov (%esp),%eax; mov %eax,0x18008(,%ecx,4)
    mov $0x0b,%eax; outb %al,$0x20; outb %al,$0xa0
    xor %eax,%eax; inb $0x20,%al; mov %eax,0x18010(,%ecx,4)
    xor %eax,%eax; inb $0xa0,%al; mov %eax,0x18018(,%ecx,4)
    cmp $8,%edx; jne 1f
    mov $0x60,%eax; outb %al,$0xa0
1:  mov $0x20,%eax; outb %al,$0x20
    add $1,%ecx; iret

/* Real rate-generator reload; delivery is never synthesized by an I/O port. */
periodic_case:
    mov $0x34,%eax; outb %al,$0x43
    mov $0xff,%eax; outb %al,$0x40; outb %al,$0x40
    mov $0xfe,%eax; outb %al,$0x21
    mov $37,%ebx; sti
periodic_sleep: hlt
periodic_after:
    mov 0x18000,%eax; cmp $3,%eax; jb periodic_sleep
    mov $73,%ebx; mov %ebx,0x18030; cli
periodic_final: hlt

/* Masked IRQ0 stays pending even when IF is set. Its first legal service
   boundary is *after* the instruction that unmasks it. */
mask_case:
    mov $0x30,%eax; outb %al,$0x43
    mov $0xff,%eax; outb %al,$0x40; outb %al,$0x40
    mov $37,%ebx; sti; nop
mask_probe:
    mov $0x0a,%eax; outb %al,$0x20
    xor %eax,%eax; inb $0x20,%al; mov %eax,0x1802c
    mov $0xfe,%eax; outb %al,$0x21
mask_after: add $36,%ebx; mov %ebx,0x18030; cli
mask_final: hlt

/* An already-latched unmasked timer cannot pass CLI or the STI shadow.
   The first STI is followed by CLI; only the second STI's successor retires. */
shadow_case:
    mov $0x30,%eax; outb %al,$0x43
    mov $0xff,%eax; outb %al,$0x40; outb %al,$0x40
    mov $0xfe,%eax; outb %al,$0x21
    mov $37,%ebx; jmp shadow_probe
shadow_probe: sti; cli; mov $41,%ebx; sti; add $2,%ebx
shadow_after: add $30,%ebx; mov %ebx,0x18030; cli
shadow_final: hlt

/* No clock or hardware scheduling required to verify guest-owned tick costs,
   fault retirement, latch semantics and no-access 0-count REP. */
ticks:
    nop; nop; mov $3,%ecx; mov $0x22000,%edi; mov $0x5a,%eax
    rep stosb
    rep stosb
    add $1,%eax
ticks_fault: ud2
latch_case:
    mov $0x30,%eax; outb %al,$0x43
    mov $0x35,%eax; outb %al,$0x40
    mov $0x12,%eax; outb %al,$0x40
    mov $0,%eax; outb %al,$0x43
    inb $0x40,%al; mov %eax,0x18000
    .rept 13
    nop
    .endr
    xor %eax,%eax; inb $0x40,%al; mov %eax,0x18004
    cli; hlt
/* After terminal count the mode-0 counter still wraps; the output
   remains high and the timer must not retrigger the pending request. */
wrap_count:
    mov $0x30,%eax; outb %al,$0x43
    mov $3,%eax; outb %al,$0x40
    mov $0,%eax; outb %al,$0x40
    .rept 7
    nop
    .endr
    outb %al,$0x43
    inb $0x40,%al; mov %eax,0x18000
    xor %eax,%eax; inb $0x40,%al; mov %eax,0x18004
    cli; hlt
rate_reload:
    mov $0x14,%eax; outb %al,$0x43
    mov $32,%eax; outb %al,$0x40
    mov $9,%eax; outb %al,$0x40
    cli; hlt
zero_pit:
    mov $0x30,%eax; outb %al,$0x43
    xor %eax,%eax; outb %al,$0x40; outb %al,$0x40
    cli; hlt
/* Enter the very same arithmetic addresses once before any timer (warm
   variant), or start cold with the equivalent architectural EBX. */
hot_warm: xor %edx,%edx; xor %ebx,%ebx; jmp hot_body
hot_cold: mov $32,%ebx; jmp hot_arm
hot_body:
    .rept 32
    add $1,%ebx
    .endr
    cmp $0,%edx; jne hot_done
hot_arm:
    mov $1,%edx; mov $0x10,%eax; outb %al,$0x43
    mov $15,%eax; outb %al,$0x40
    mov $0xfe,%eax; outb %al,$0x21
    sti; nop; jmp hot_body
hot_done: cli; hlt
extend_warm: xor %edx,%edx; mov $0x1234,%ebx; jmp extend_body
extend_cold: mov $0x1234,%ebx; jmp extend_arm
extend_body:
    .rept 32
    movzwl %bx,%esi
    .endr
    cmp $0,%edx; jne extend_done
extend_arm:
    mov $1,%edx; mov $0x10,%eax; outb %al,$0x43
    mov $15,%eax; outb %al,$0x40
    mov $0xfe,%eax; outb %al,$0x21
    sti; nop; jmp extend_body
extend_done: cli; hlt
batch_cpu:
    .rept 100
    add $1,%ebx
    .endr
    hlt
masked_halt: cli; hlt
unsupported_port: mov $0x44556677,%eax
unknown_io: inb $0x33,%al
    hlt
unsupported_wide: inw $0x40,%ax; hlt
unsupported_chip: mov $0xa0,%eax; outb %al,$0x20; hlt
unsupported_pit: mov $0x37,%eax; outb %al,$0x43; hlt
.balign 8
gdt: .quad 0,0x00cf9b000000ffff,0x00cf93000000ffff
gd: .word .-gdt-1; .long gdt
.balign 8
idt: .zero 0x20*8
.macro gate handler
.word \handler-_start,8; .byte 0,0x8e; .word 1
.endm
gate irq0
gate irq1
.zero 6*8
gate irq8
id: .word .-idt-1; .long idt
