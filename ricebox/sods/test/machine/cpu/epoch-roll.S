/* Two real legacy page-table roots change the code at the same virtual PC.
   The guest never writes either physical code page. */
.code32
.global _start
_start:
  mov $0xe003,%eax; mov %eax,0xc000
  mov $0xf003,%eax; mov %eax,0xd000
  .irp page,0x10,0x18
  mov $(\page * 4096 + 3),%eax
  mov %eax,0xe000+4*\page
  mov %eax,0xf000+4*\page
  .endr
  mov $0x12003,%eax; mov %eax,0xe0c4
  mov $0x14003,%eax; mov %eax,0xf0c4
  mov $0xc000,%eax; mov %eax,%cr3
  mov $0x80010011,%eax; mov %eax,%cr0
  mov $0xc000,%eax; jmp select_first
select_first: mov %eax,%cr3
  mov $after_first,%edi; mov $0x31000,%ecx; jmp *%ecx
after_first: mov %eax,0x18000
  mov $0xd000,%eax; jmp select_second
select_second: mov %eax,%cr3
  mov $after_second,%edi; mov $0x31000,%ecx; jmp *%ecx
after_second: mov %eax,0x18004; hlt
.org 0x2000
  mov $37,%eax; jmp *%edi
.org 0x4000
  mov $73,%eax; jmp *%edi
