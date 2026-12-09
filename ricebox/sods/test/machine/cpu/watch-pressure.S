/* Six executable frames collide in the physical reverse index (flat mode).
   The paged arm instead maps six colliding virtual leaves to one physical
   code frame. Their distinct small offsets occupy different dispatch sets. */
.code32
.global _start
_start:
    cmp $0,%esi; jne paged
    mov $physical_targets,%esi; mov $physical0+1,%edx; jmp start
paged:
    mov $0xe003,%eax; mov %eax,0xc000
    .irp page,0x10,0x12,0x18,0x1d
    mov $(\page*4096+3),%eax; mov %eax,0xe000+4*\page
    .endr
    mov $0x12003,%eax
    .irp page,65,130,195,260,325,390
    mov %eax,0xe000+4*\page
    .endr
    mov $0xc000,%eax; mov %eax,%cr3
    mov $0x80010011,%eax; mov %eax,%cr0
    mov $virtual_targets,%esi; mov $shared0+1,%edx
start:
    mov $0x1d800,%esp; mov $64,%ebp
    xor %ebx,%ebx; mov $after,%edi
round: mov $0,%ecx
next:  mov (%esi,%ecx,4),%eax; jmp *%eax
after: add %eax,%ebx; add $1,%ecx; cmp $6,%ecx; jne next
    sub $1,%ebp; jne round
    mov %ebx,0x18000
    mov $17,%eax; mov %eax,(%edx)
    push %eax; push %ebx; push %ecx; push %edx
    xor %eax,%eax; cpuid
    pop %edx; pop %ecx; pop %ebx; pop %eax
    mov $finished,%edi; mov (%esi),%eax; jmp *%eax
finished: mov %eax,0x18004; hlt
physical_targets: .long physical0,physical1,physical2,physical3,physical4,physical5
virtual_targets:  .long 65*4096+8,130*4096+16,195*4096+24,260*4096+32,325*4096+40,390*4096+48
.macro routine base,offset,label,value
    .org \base*4096-0x10000+\offset
\label: mov $\value,%eax; jmp *%edi
.endm
routine 0x12,8,shared0,1
routine 0x12,16,shared1,3
routine 0x12,24,shared2,5
routine 0x12,32,shared3,7
routine 0x12,40,shared4,11
routine 0x12,48,shared5,13
routine 32,8,physical0,1
routine 97,16,physical1,3
routine 162,24,physical2,5
routine 227,32,physical3,7
routine 292,40,physical4,11
routine 357,48,physical5,13
