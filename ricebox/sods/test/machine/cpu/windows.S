.code32
.global _start
_start: lgdt gd; mov $0x10,%eax; mov $0x1f000,%esp; jmp *%esi
sti_mov: sti; mov $37,%ebx
after_sti_mov: mov $73,%ebx; hlt
sti_sti: sti; sti
after_double_sti: mov $73,%ebx; hlt
ss_sti: mov %ax,%ss; sti
ss_sti_successor: mov $21,%ebx
after_ss_sti: mov $73,%ebx; hlt
sti_ss: sti; mov %ax,%ss
sti_ss_successor: mov $33,%ebx
after_sti_ss: mov $73,%ebx; hlt
sti_cli: sti; cli; mov $37,%ebx; hlt
sti_ss_ss: sti; mov %ax,%ss; mov %ax,%ss
after_double_ss: mov $53,%ebx
double_ss_resume: mov $73,%ebx; hlt
popf_if: mov $0x202,%eax; push %eax; popfl
after_popf: mov $73,%ebx; hlt
sti_rep: mov $8192,%ecx; mov $0x20000,%edi; mov $0x66,%eax; sti
window_rep: rep stosb
after_rep: hlt
.balign 8
gdt: .quad 0,0x00cf9b000000ffff,0x00cf93000000ffff
gd: .word .-gdt-1; .long gdt
