    .text
    .globl abi_entry_mod16
    .type abi_entry_mod16,@function
abi_entry_mod16:
    mov %rsp,%rax
    and $15,%eax
    ret
    .size abi_entry_mod16,.-abi_entry_mod16

    # GCC -> handwritten ABI probe -> Cozaic -> native callbacks.
    # The normal C oracle separately checks return values.
    .globl abi_check_saved
    .type abi_check_saved,@function
abi_check_saved:
    push %rbp
    push %rbx
    push %r12
    push %r13
    push %r14
    push %r15
    sub $8,%rsp
    mov $100,%ebp
    mov $110,%ebx
    mov $120,%r12d
    mov $130,%r13d
    mov $140,%r14d
    mov $150,%r15d
    mov $0x89abcdef,%edi
    mov $0xffffffff,%esi
    mov $0x80000000,%edx
    mov $0xfedcba98,%ecx
    mov $119,%r8d
    mov $147,%r9d
    call coz_mix
    xor %eax,%eax
    cmp $100,%rbp
    jne .Lbad
    cmp $110,%rbx
    jne .Lbad
    cmp $120,%r12
    jne .Lbad
    cmp $130,%r13
    jne .Lbad
    cmp $140,%r14
    jne .Lbad
    cmp $150,%r15
    je .Ldone
.Lbad:
    mov $1,%eax
.Ldone:
    add $8,%rsp
    pop %r15
    pop %r14
    pop %r13
    pop %r12
    pop %rbx
    pop %rbp
    ret
    .size abi_check_saved,.-abi_check_saved
    .section .note.GNU-stack,"",@progbits
