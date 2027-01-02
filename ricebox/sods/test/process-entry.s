/* Run the same immutable ELF on Linux/amd64 and Wasm. The values tested
   here belong to the AMD64 psABI and ordinary Linux auxiliary vector, not
   to a particular address layout, environment order, or implementation. */
.global _start
.text
_start:
    mov %rsp, %rax
    and $15, %eax
    jne bad
    mov (%rsp), %rax
    cmp $3, %rax
    jne bad
    mov 32(%rsp), %rax    /* argv[argc] */
    cmp $0, %rax
    jne bad
    mov 48(%rsp), %rax    /* envp[1] */
    cmp $0, %rax
    jne bad
    movabs $0xab73ee00fff1ca27, %rax
    mov %rax, -24(%rsp)
    mov -24(%rsp), %r9
    cmp %rax, %r9
    jne bad

    lea 56(%rsp), %r8
    xor %r12d, %r12d
vector:
    mov (%r8), %ecx
    mov 8(%r8), %rax
    add $16, %r8
    cmp $0, %ecx
    je observed
    cmp $6, %ecx          /* AT_PAGESZ */
    jne not_pages
    cmp $4096, %rax
    jne bad
    jmp count
not_pages:
    cmp $9, %ecx          /* AT_ENTRY */
    jne not_entry
    lea _start(%rip), %r9
    cmp %r9, %rax
    jne bad
    jmp count
not_entry:
    cmp $3, %ecx          /* AT_PHDR: first ELF program header is PT_LOAD */
    jne not_table
    mov (%rax), %eax
    cmp $1, %eax
    jne bad
    jmp count
not_table:
    cmp $4, %ecx          /* AT_PHENT */
    jne not_width
    cmp $56, %eax
    jne bad
    jmp count
not_width:
    cmp $5, %ecx          /* AT_PHNUM */
    jne vector
    cmp $0, %eax
    je bad
count:
    inc %r12d
    jmp vector
observed:
    cmp $5, %r12d
    jne bad
    mov 16(%rsp), %rsi    /* argv[1], five UTF-8 bytes */
    mov $5, %edx
    mov $1, %edi
    mov $1, %eax
    syscall
    cmp $5, %eax
    jne bad
    mov 40(%rsp), %rsi    /* envp[0], seven bytes */
    mov $7, %edx
    mov $2, %edi
    mov $1, %eax
    syscall
    cmp $7, %eax
    jne bad
    mov $37, %edi
    jmp done
bad:
    mov $99, %edi
done:
    mov $60, %eax
    syscall
    ud2
.section .note.GNU-stack,"",@progbits
