# A freestanding PIE with one ELF64 RELA. Establish the load bias from RIP,
# verify the untouched file word and auxv, then relocate in guest code.
.global _start
.text
_start:
    lea __ehdr_start(%rip), %r15
    mov (%rsp), %rcx
    lea 16(%rsp,%rcx,8), %r8
env:
    mov (%r8), %r10
    add $8, %r8
    cmp $0, %r10
    jne env
    xor %ebp, %ebp
aux:
    mov (%r8), %r10
    mov 8(%r8), %r11
    add $16, %r8
    cmp $3, %r10
    je phdr
    cmp $9, %r10
    je entry
    cmp $0, %r10
    jne aux
    cmp $2, %ebp
    jne bad
    jmp begin_reloc
phdr:
    lea 64(%r15), %rax
    cmp %rax, %r11
    jne bad
    inc %ebp
    jmp aux
entry:
    lea _start(%rip), %rax
    cmp %rax, %r11
    jne bad
    inc %ebp
    jmp aux
begin_reloc:
    lea slot(%rip), %r8
    mov (%r8), %r9
    mov %r9d, %eax
    cmp %rax, %r9
    jne bad                     # A host which pre-applies RELA fails here.
    lea _DYNAMIC(%rip), %rax
dynamic:
    mov (%rax), %r10
    cmp $7, %r10                # DT_RELA
    je rela
    cmp $0, %r10
    je bad
    add $16, %rax
    jmp dynamic
rela:
    mov 8(%rax), %rax
    add %r15, %rax
    mov 8(%rax), %r9
    cmp $8, %r9                 # R_X86_64_RELATIVE, no symbol
    jne bad
    mov (%rax), %r10
    add %r15, %r10
    cmp %r8, %r10
    jne bad
    mov 16(%rax), %r9
    add %r15, %r9
    mov %r9, (%r10)             # The guest performs the one relocation.
    mov slot(%rip), %rsi
    mov $4, %edx
    mov $1, %edi
    mov $1, %eax
    syscall
    mov $37, %edi
    jmp finish
bad:
    mov $99, %edi
finish:
    mov $60, %eax
    syscall
    ud2
.section .rodata
message: .ascii "pie\n"
.data
.balign 8
slot: .quad message
.section .note.GNU-stack,"",@progbits
