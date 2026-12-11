/* Two independently selected short programs. Normal data traffic must not
   invalidate code, while a store changing an actual instruction must. */
.code32
.global _start,stable,changed
_start: jmp *%esi
stable:
    mov $12,%ecx
    xor %eax,%eax
again:
    add $3,%eax
    mov %eax,0x18000
    sub $1,%ecx
    jne again
    hlt
changed:
    xor %esi,%esi
    jmp body
phase2:
    mov $1,%esi
    mov $42,%ebx
    mov %ebx,body+1
    jmp body
body:
    mov $17,%eax
    cmp $0,%esi
    je phase2
    hlt
