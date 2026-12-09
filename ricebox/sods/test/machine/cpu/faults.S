/* The entry offsets select independent ordinary control-register/MSR cases.
   IDT is a real protected-mode IDT, including normal #GP and #UD handlers. */
.code32
.global _start
_start:
    lgdt gdtp
    lidt idtp
    mov $0x1e000,%esp
    mov $0x18000,%edi
    jmp *%esi
.balign 16
gp_handler:
    mov (%esp),%eax
    mov %eax,0(%edi)
    mov 4(%esp),%eax
    mov %eax,4(%edi)
    mov $13,%eax
    hlt
ud_handler:
    mov (%esp),%eax
    mov %eax,4(%edi)
    mov $6,%eax
    hlt
.balign 16
.global bad_msr,bad_cr0,bad_lme,und,known_msr,legal_efer
bad_msr:
    mov $0xc0009ff7,%ecx
    rdmsr
    hlt
bad_cr0:
    mov $0x80000010,%eax
    mov %eax,%cr0
    hlt
bad_lme:
    mov $0xc0000080,%ecx
    mov $0x900,%eax
    xor %edx,%edx
    wrmsr
    mov $0x80000011,%eax
    mov %eax,%cr0
    hlt
overlength:
    .rept 15; .byte 0x66; .endr
    nop
    hlt
max_length:
    .rept 14; .byte 0x66; .endr
    nop
    hlt
und:
    ud2
known_msr:
    mov $0xc0000080,%ecx
    rdmsr
    hlt
legal_efer:
    mov $0xc0000080,%ecx
    mov $0x400,%eax
    xor %edx,%edx
    wrmsr
    rdmsr
    hlt
gdtp: .word 23; .long 0x14000
idtp: .word 0xfff; .long 0x15000
