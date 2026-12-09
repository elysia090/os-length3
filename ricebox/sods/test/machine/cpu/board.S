/* On the SAME guest entry, ESI alone selects the real port or physical
   address. Sentinels distinguish an unserviced read/write from completion. */
.code32
.global _start
_start:
boot_read: mov %esi,%edx;mov $0x356c9a42,%eax
read_port: inb %dx,%al
read_ok: mov %eax,0x18000;hlt
boot_write: mov %esi,%edx;mov $0x356c9a42,%eax
write_port: outb %al,%dx
write_ok: mov %eax,0x18000;hlt
boot_pci: mov %esi,%edx;mov $0x80000000,%eax
pci_cycle: outl %eax,%dx
pci_ok: mov %eax,0x18000;hlt
data_read: mov $0x1938c75b,%ebx
read_phys: mov (%esi),%ebx
mov %ebx,0x18000;hlt
data_write: mov $0x1938c75b,%ebx
write_phys: mov %ebx,(%esi)
mov %ebx,0x18000;hlt
/* No source page or host storage is involved here: the bytes the guest reads
   are in its own RAM. The final HLT is not a fabricated process exit. */
ram_payload: mov (%esi),%eax;mov 4(%esi),%ecx;xor %ecx,%eax;mov 8(%esi),%ecx;add %ecx,%eax;mov %eax,12(%esi);hlt
/* Program the board's PIT and PIC then transport the actual byte in RAM. */
peripherals:
    mov $0x34,%eax;outb %al,$0x43
    mov $0x34,%eax;outb %al,$0x40
    mov $0x12,%eax;outb %al,$0x40
    mov $0x5e,%eax;outb %al,$0x21
    xor %eax,%eax;inb $0x21,%al;mov %eax,0x18004
    mov $0x3fb,%edx;mov $3,%eax;outb %al,%dx
    mov $0x3f8,%edx;mov (%esi),%eax;outb %al,%dx
    xor %eax,%eax;inb %dx,%al;mov %eax,%ebx;outb %al,%dx
board_halt: hlt
