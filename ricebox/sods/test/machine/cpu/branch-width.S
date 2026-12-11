/* One program installs its low 16-bit target in its own ordinary physical
   RAM. Taken branches can reach either full-width label; both truly execute. */
.code32
.global _start,taken_jump,taken_jz,untaken_jnz,normal_jump,normal_jz
_start:
    mov low_body,%eax
    mov %eax,high_body-0x10000
    mov low_body+4,%eax
    mov %eax,high_body-0x10000+4
    xor %eax,%eax
    jmp *%esi
taken_jump: .byte 0x66,0xeb; .byte high_body-.-1
taken_jz: .byte 0x66,0x74; .byte high_body-.-1
untaken_jnz: .byte 0x66,0x75; .byte high_body-.-1
    mov $11,%ebx
    hlt
normal_jump: jmp high_body
normal_jz: jz high_body
    mov $99,%ebx
    hlt
high_body: mov $45,%ebx; hlt
low_body: mov $93,%ebx; hlt; .byte 0x90,0x90
