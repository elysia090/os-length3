/* Pure compute hot loop: 10,000,000 iterations (~60M retired x86 instructions).
   Uses only instructions supported by BOTH baseline Sods AND our prototype.
   Writes the 8-byte final checksum to stdout and exits 0. */
.text
.global _start
_start:
    sub $16, %rsp
    mov $10000000, %rcx         /* 10M iterations */
    mov $0x123456789abcdef1, %rax
    mov $0x9e3779b97f4a7c15, %rdx
.Lloop:
    add %rdx, %rax
    mov %rax, %rsi
    shr $17, %rsi
    xor %rsi, %rax
    dec %rcx
    jnz .Lloop

    mov %rax, (%rsp)
    mov $1, %edi
    mov %rsp, %rsi
    mov $8, %edx
    mov $1, %eax
    syscall

    xor %edi, %edi
    mov $60, %eax
    syscall
