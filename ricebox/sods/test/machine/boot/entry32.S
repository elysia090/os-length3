.section .text
.code32
.global _start, probe_ud, probe_gp, final_hlt
.set OBS,0x60000
_start:
    movl $0x36000,%esp
    lidt idtr
    movl $0xa5508001,%eax
    movl $0x3aa0ffff,%ecx
    testw %cx,%ax
    pushfl
    popl %edx
    andl $-17,%edx /* TEST leaves AF unspecified. */
    movl %edx,OBS+28
    testl %ecx,%eax
    pushfl
    popl %edx
    andl $-17,%edx
    movl %edx,OBS+32
    movl %ecx,OBS+36
    movl %eax,OBS+40
    cmpl %eax,%eax
probe_ud:
    ud2
    movl $0x28,%eax
probe_gp:
    movl %eax,%ds
    movl $73,%ebx
final_hlt:
    hlt
ud:
    movl (%esp),%eax
    movl %eax,OBS
    addl $2,%eax
    movl %eax,(%esp)
    movl 8(%esp),%eax
    movl %eax,OBS+4
    iret
gp:
    movl (%esp),%eax
    movl %eax,OBS+8
    movl 4(%esp),%eax
    movl %eax,OBS+12
    addl $2,%eax
    movl %eax,4(%esp)
    movl 12(%esp),%eax
    movl %eax,OBS+16
    addl $4,%esp
    iret
.macro gate symbol
    .word (0x100000+(\symbol-_start))&65535
    .word 16
    .byte 0,0x8f
    .word (0x100000+(\symbol-_start))>>16
.endm
.balign 8
idt:
    .zero 8*6
    gate ud
    .zero 8*(13-7)
    gate gp
idtr:
    .word .-idt-1
    .long idt
