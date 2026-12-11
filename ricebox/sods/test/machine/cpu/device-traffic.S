/* A working direct-boot guest, not a host-provided transcript. Select 8N1,
   read actual data and receive register, write both to the transmitter, halt. */
.code32
.global _start
_start:
    mov $0x3fb,%edx; mov $3,%eax; outb %al,%dx
    mov $0x3f8,%edx
page_load: mov 0x20017,%eax
tx_page: outb %al,%dx
    mov $0x3fd,%edx
poll: xor %eax,%eax; inb %dx,%al
    cmp $0x61,%eax
    jnz poll
    mov $0x3f8,%edx
rx_wire: inb %dx,%al
    mov %eax,%ebx
tx_echo: outb %al,%dx
    hlt

/* Source frames 32,33 are absent until received. A REP may retire just three
   bytes before needing frame 33; a cross-page scalar commits all or none. */
rep_pages:
    mov $0x20ffd,%esi;mov $0x18010,%edi;mov $7,%ecx
rep_site: rep movsb
    hlt
split_store:
    mov $0xa8976432,%ecx
split_site: mov %ecx,0x20ffe
    hlt
outside: mov 0x1000000,%eax;hlt
archived: mov $0x77c1e235,%ebx;hlt

/* A source wait in the middle of a real guest interrupt frame. Initial flags
   land in resident 0x21000; CS and return EIP need the preceding frame. */
irq_stack:
    cli;mov $0x21004,%esp;lgdt gd;lidt id
    mov $0x11,%eax;outb %al,$0x20;outb %al,$0xa0
    mov $0x20,%eax;outb %al,$0x21;mov $0x28,%eax;outb %al,$0xa1
    mov $4,%eax;outb %al,$0x21;mov $2,%eax;outb %al,$0xa1
    mov $1,%eax;outb %al,$0x21;outb %al,$0xa1
    mov $0xfd,%eax;outb %al,$0x21;mov $0xff,%eax;outb %al,$0xa1
    sti;hlt
irq_returned: mov $73,%ebx;cli
irq_last: hlt
irq1:
    mov 0x18000,%eax;add $1,%eax;mov %eax,0x18000
    mov $0x20,%eax;outb %al,$0x20;iret
.balign 8
gdt: .quad 0,0x00cf9b000000ffff,0x00cf93000000ffff
gd: .word .-gdt-1;.long gdt
.balign 8
idt: .zero 0x21*8
    .word irq1-_start,8;.byte 0,0x8e;.word 1
id: .word .-idt-1;.long idt

/* Same architectural port indices, different bank under DLAB. Record what
   the CPU really saw after writing the divisor and at both wire stages. */
serial_registers:
    mov $0x3fb,%edx;mov $0x83,%eax;outb %al,%dx
    mov $0x3f8,%edx;mov $0xa6,%eax;outb %al,%dx
    mov $0x3f9,%edx;mov $0x18,%eax;outb %al,%dx
    xor %eax,%eax;inb %dx,%al;mov %eax,0x18000
    mov $0x3f8,%edx;inb %dx,%al;mov %eax,0x18004
    mov $0x3fb,%edx;mov $3,%eax;outb %al,%dx
    mov $0x3ff,%edx;mov $0xe1,%eax;outb %al,%dx
    xor %eax,%eax;inb %dx,%al;mov %eax,0x18008
    mov $0x3fa,%edx;mov $1,%eax;outb %al,%dx
    xor %eax,%eax;inb %dx,%al;mov %eax,0x1800c
    mov $0x3f8,%edx;mov $0x31,%eax;outb %al,%dx
    mov $0x3fd,%edx;xor %eax,%eax;inb %dx,%al;mov %eax,0x18010
    mov $0x3f8,%edx;mov $0x32,%eax;outb %al,%dx
    mov $0x3fd,%edx;xor %eax,%eax;inb %dx,%al;mov %eax,0x18014
    hlt

/* Same "both empty" criterion used by ordinary Linux early 8250 output.
   Guest progress past this loop is a positive drain witness, not an assumed
   successful host callback. The finite owner budget permits a real late ack. */
drain_wait:
    mov $0x3fb,%edx;mov $3,%eax;outb %al,%dx
    mov $0x3f8,%edx;mov $0x7e,%eax;outb %al,%dx
    mov $0x3fd,%edx
drain_poll:
    xor %eax,%eax;inb %dx,%al
    and $0x60,%eax;cmp $0x60,%eax;jne drain_poll
    mov $73,%ebx;hlt

/* Two guest pages reference the same lazy physical page. The first access
   supplies it; the second must use the already-installed physical bytes. */
.code32
paged_alias:
    mov $0x9003,%eax;mov %eax,0x8000
    mov $0x10003,%eax;mov %eax,0x9040
    mov $0x20003,%eax;mov %eax,0x90c0;mov %eax,0x90c4
    mov $0x8000,%eax;mov %eax,%cr3
    mov $0x80010011,%eax;mov %eax,%cr0
    mov 0x30017,%ebx;mov 0x31017,%ecx;add %ecx,%ebx;hlt
lazy_tables:
    mov $0x20000,%eax;mov %eax,%cr3
    mov $0x80010011,%eax;mov %eax,%cr0
lazy_fetch: mov $37,%ebx;hlt

/* A genuine guest IRQ4 gate: user-supplied RX goes into RBR; reading it in
   the guest ISR lowers the UART level and EOI/IRET completes the wakeup. */
uart_irq:
    cli;mov $0x1f000,%esp;lgdt gd;lidt id_uart
    mov $0x11,%eax;outb %al,$0x20;outb %al,$0xa0
    mov $0x20,%eax;outb %al,$0x21;mov $0x28,%eax;outb %al,$0xa1
    mov $4,%eax;outb %al,$0x21;mov $2,%eax;outb %al,$0xa1
    mov $1,%eax;outb %al,$0x21;outb %al,$0xa1
    mov $0xef,%eax;outb %al,$0x21;mov $0xff,%eax;outb %al,$0xa1
    mov $0x3fb,%edx;mov $3,%eax;outb %al,%dx
    mov $0x3f9,%edx;mov $1,%eax;outb %al,%dx
    mov $0x3fc,%edx;mov $8,%eax;outb %al,%dx
    sti;hlt
uart_returned: mov $73,%ebx;cli
uart_final: hlt
uart_irq4:
    xor %eax,%eax;mov $0x3fa,%edx;inb %dx,%al;mov %eax,0x18000
    mov $0x3f8,%edx;inb %dx,%al;mov %eax,0x18004
    mov $0x3fa,%edx;inb %dx,%al;mov %eax,0x18008
    mov $0x20,%eax;outb %al,$0x20;iret
.balign 8
idt_uart: .zero 0x24*8
    .word uart_irq4-_start,8;.byte 0,0x8e;.word 1
id_uart: .word .-idt_uart-1;.long idt_uart
