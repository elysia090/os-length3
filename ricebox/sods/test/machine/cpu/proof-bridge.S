/* The same x86 value site executes three times. First warm it, write disjoint
   RAM, observe the old byte at COM1, rewrite its immediate in guest RAM, and
   observe the new byte. A serializing CPUID precedes re-entry on the real CPU. */
.code32
.global _start
_start:
    mov $0x3fb,%edx;mov $3,%eax;outb %al,%dx
    mov $0x3f8,%edx;xor %edi,%edi;jmp value_site
value_site: mov $49,%eax
    cmp $0,%edi;je warmup
visible: outb %al,%dx
after_out:
    cmp $1,%edi;jne finish
    mov $115,%ecx;mov %ecx,value_site+1
    xor %eax,%eax;cpuid
    mov $0x3f8,%edx;mov $2,%edi;jmp value_site
warmup:
    mov %eax,0x18000;mov %eax,disjoint
    mov $1,%edi;jmp value_site
finish:
    xor %eax,%eax;inb %dx,%al;mov %eax,%ebx;hlt
.p2align 8
disjoint: .long 0
