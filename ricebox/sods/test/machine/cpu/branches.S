/* Branch arms preserve FLAGS. A wrong individual CC produces a different
   32-bit word in the guest output, not just a plausible final exit. */
.code32
.global _start
_start:
    mov $0x18000,%edi
    mov $0x1e000,%esp
    jmp *%esi
.global signed_max,zero,min_minus_one,borrow,equal_16
signed_max: mov $0x7fffffff,%ebp; add $1,%ebp; jmp matrix
zero: mov $0xffffffff,%ebp; add $1,%ebp; jmp matrix
min_minus_one: mov $0x80000000,%ebp; sub $1,%ebp; jmp matrix
borrow: mov $0,%ebp; sub $0x81,%ebp; jmp matrix
equal_16: mov $0x92fe80ff,%ebp; cmpw $0x80ff,%bp; jmp matrix
matrix:
    pushfl
    pop %ebx
.macro observe cc,n
    mov $0,%eax
    /* Force the near form in half the columns without introducing a flag update. */
    .if (\n & 1)
    .byte 0x0f,0x80+\n
    .long yes\@-.-4
    .else
    j\cc yes\@
    .endif
    jmp store\@
yes\@:
    mov $1,%eax
store\@:
    mov %eax,(4*\n)(%edi)
.endm
    observe o,0
    observe no,1
    observe b,2
    observe ae,3
    observe e,4
    observe ne,5
    observe be,6
    observe a,7
    observe s,8
    observe ns,9
    observe p,10
    observe np,11
    observe l,12
    observe ge,13
    observe le,14
    observe g,15
    hlt
