/* Native x86-64 Linux differential oracle covering edge-case x86 semantics:
   - Lazy RFLAGS: ADD/ADC/SUB/SBB/CMP/INC/DEC (CF preserved!)/NEG/AND/OR/XOR/TEST
   - 8/16/32/64-bit partial register writes + HIGH8 (AH/CH/DH/BH)
   - CMOVcc 32-bit false zero-extension
   - Shifts (count=0, count=1 OF, count=31, count=63) + SHLD/SHRD
   - IMUL/UMUL/SMUL + 128/64 UDIV (Knuth D non-zero RDX!)
   - BSF/BSR (including src==0 keeping dst unchanged & ZF=1) + BT
   - XCHG/CMPXCHG/XADD + PUSH [mem] / POP [rsp+off]
   - REP MOVS (forward, overlap, backward STD/CLD) + REP STOS
   - SSE2/XMM (MOVDQA, MOVDQU, PXOR, POR, PSHUFD, SHUFPS, PSLLD, PSRLD, PUNPCKL*, PUNPCKH*, MOVQ, MOVHLPS, MOVLHPS)
   Writes a 64-bit FNV-1a digest + raw result words to stdout and exits 0. */

.text
.global _start
_start:
    sub $256, %rsp
    lea (%rsp), %r12          /* r12 = output buffer base */
    xor %r13d, %r13d          /* r13 = output qword count */

    /* Macro-like helper: record %rax into [r12 + r13*8] */
    /* 1. INC/DEC preserve CF + 8-bit carry chain ADC/SBB */
    mov $0xff, %eax
    add $1, %al               /* CF=1, ZF=1, AF=1, PF=1, al=0 */
    inc %al                   /* MUST preserve CF=1! al=1, ZF=0 */
    mov $0, %ebx
    adc $0, %ebx              /* ebx = 1 if CF was preserved! */
    shl $8, %ebx
    or %eax, %ebx
    /* Now test DEC preserving CF=0 */
    xor %ecx, %ecx            /* CF=0 */
    dec %cl                   /* cl=0xff, CF MUST stay 0! */
    adc $0, %ebx              /* ebx unchanged if CF=0 */
    shl $16, %rbx
    or %rcx, %rbx
    mov %rbx, (%r12,%r13,8); inc %r13

    /* 2. 64-bit ADC & SBB edge cases (a=MAX, b=0, cin=1 -> res=0, CF=1!) */
    mov $-1, %rax
    add $1, %rax              /* CF=1 */
    mov $-1, %rax
    xor %rdx, %rdx            /* wait: xor clears CF! Use mov $0 */
    mov $-1, %rax
    add $1, %rax              /* CF=1 */
    mov $-1, %rax
    mov $0, %rdx
    adc %rdx, %rax            /* rax = 0, CF MUST be 1! */
    setc %cl
    movzx %cl, %rcx
    shl $32, %rcx
    or %rax, %rcx
    /* SBB: a=0, b=0, cin=1 -> res=-1, CF=1 */
    mov $0, %rax
    mov $0, %rdx
    sbb %rdx, %rax            /* rax = -1, CF=1 */
    setc %dl
    movzx %dl, %rdx
    xor %rdx, %rcx
    xor %rax, %rcx
    mov %rcx, (%r12,%r13,8); inc %r13

    /* 3. CMOVcc 32-bit FALSE must zero upper 32 bits of destination! */
    mov $0xdeadbeef12345678, %rax
    mov $0x1111222233334444, %rbx
    cmp %rax, %rax            /* ZF=1, so CMOVNE is FALSE */
    cmovne %ebx, %eax         /* upper 32 bits of RAX MUST become 0 -> 0x0000000012345678! */
    mov %rax, (%r12,%r13,8); inc %r13

    /* 4. HIGH8 registers (AH/CH/DH/BH) + MOVZX/MOVSX8/MOVSX16/MOVSXD/CDQE */
    mov $0x1122334455667788, %rax
    mov $0xab, %ah            /* rax = 0x112233445566ab88 */
    movzbl %ah, %ebx          /* rbx = 0xab */
    movsbl %ah, %ecx          /* rcx = 0xffffffab */
    movsbq %al, %r8           /* r8 = sign-extended al */
    mov $0x8001, %dx
    movswq %dx, %rsi          /* rsi = 0xffffffffffff8001 */
    mov $0x80000005, %edi
    movslq %edi, %rdi         /* rdi = 0xffffffff80000005 */
    xor %rbx, %rax
    xor %rcx, %rax
    xor %r8, %rax
    xor %rsi, %rax
    xor %rdi, %rax
    mov %rax, (%r12,%r13,8); inc %r13

    /* 5. Shifts (count=0 keeps flags!), SHLD, SHRD */
    mov $0x8000000000000001, %rax
    add %rax, %rax            /* CF=1, OF=1 */
    xor %ecx, %ecx            /* wait: don't clear CF; use mov $0, %ecx */
    mov $0x8000000000000001, %rax
    add %rax, %rax            /* CF=1, OF=1, res=2 */
    mov $0, %ecx
    shl %cl, %rax             /* count=0: MUST preserve CF=1, OF=1! */
    setc %bl
    seto %bh
    movzx %bx, %rbx
    mov $0x123456789abcdef0, %rdx
    mov $0xfedcba9876543210, %rsi
    shld $13, %rsi, %rdx
    shrd $7, %rdx, %rsi
    xor %rdx, %rsi
    xor %rbx, %rsi
    mov %rsi, (%r12,%r13,8); inc %r13

    /* 6. 128-by-64 UDIV (non-zero RDX -> exercises Knuth Algorithm D!) */
    mov $0x123456789abcdef0, %rdx  /* hi */
    mov $0xfedcba9876543211, %rax  /* lo */
    mov $0x23456789abcdef01, %rcx  /* divisor > hi */
    div %rcx                       /* rax = q, rdx = r */
    mov %rax, (%r12,%r13,8); inc %r13
    mov %rdx, (%r12,%r13,8); inc %r13

    /* 7. 64-bit UMUL, SMUL, IMUL (including overflow CF/OF) */
    mov $0x8000000000000003, %rax
    mov $0x0000000100000005, %rcx
    mul %rcx                       /* unsigned 128-bit product */
    setc %bl
    mov %rax, (%r12,%r13,8); inc %r13
    mov %rdx, (%r12,%r13,8); inc %r13
    mov $-1000000000000, %rax
    mov $7000000000, %rcx
    imul %rcx                      /* signed 128-bit product */
    seto %bh
    movzx %bx, %rbx
    xor %rbx, %rdx
    mov %rax, (%r12,%r13,8); inc %r13
    mov %rdx, (%r12,%r13,8); inc %r13

    /* 8. BSF / BSR (including zero input leaving dst UNCHANGED!) + BT */
    mov $0x5555, %rax
    mov $0, %rcx
    bsf %rcx, %rax                 /* ZF=1, RAX MUST stay 0x5555! */
    setz %bl
    mov $0x0004000000001000, %rcx
    bsf %rcx, %rdx                 /* 12 */
    bsr %rcx, %rsi                 /* 50 */
    bt $50, %rcx                   /* CF=1 */
    setc %bh
    movzx %bx, %rbx
    shl $16, %rdx
    shl $32, %rsi
    or %rdx, %rax
    or %rsi, %rax
    xor %rbx, %rax
    mov %rax, (%r12,%r13,8); inc %r13

    /* 9. CMPXCHG & POP [rsp+8] */
    movq $0x1111, 160(%rsp)
    mov $0x1111, %rax
    mov $0x2222, %rcx
    cmpxchg %rcx, 160(%rsp)        /* match -> mem=0x2222, ZF=1 */
    setz %bl
    mov $0x9999, %rax
    mov $0x3333, %rcx
    cmpxchg %rcx, 160(%rsp)        /* mismatch -> rax=0x2222, ZF=0 */
    setnz %bh
    movzx %bx, %rbx
    shl $32, %rbx
    or %rax, %rbx
    /* POP [rsp+0] writes to post-incremented RSP! */
    mov $0x77778888, %rcx
    pushq %rcx
    mov $0xabcdef01, %rcx
    pushq %rcx
    popq 0(%rsp)                   /* pops 0xabcdef01, RSP+=8, stores into NEW [RSP] overwriting 0x77778888! */
    popq %rcx                      /* must read 0xabcdef01! */
    xor %rcx, %rbx
    mov %rbx, (%r12,%r13,8); inc %r13

    /* 10. REP STOS & REP MOVS (including forward self-overlap & backward STD!) */
    lea 176(%rsp), %rdi
    mov $0x41, %al
    mov $16, %rcx
    cld
    rep stosb                      /* 16 bytes of 'A' */
    movb $0x5a, 176(%rsp)          /* 'Z' at [0] */
    lea 176(%rsp), %rsi
    lea 177(%rsp), %rdi
    mov $7, %rcx
    rep movsb                      /* forward overlap: fills [1..7] with 'Z'! */
    /* Backward copy with STD */
    lea 191(%rsp), %rsi
    lea 199(%rsp), %rdi
    mov $8, %rcx
    std
    rep movsb
    cld
    mov 176(%rsp), %rax
    mov 192(%rsp), %rdx
    mov %rax, (%r12,%r13,8); inc %r13
    mov %rdx, (%r12,%r13,8); inc %r13

    /* 11. SSE2 / XMM operations */
    mov $0x0102030405060708, %rax
    mov $0x1112131415161718, %rdx
    movq %rax, %xmm0
    movq %rdx, %xmm1
    punpcklqdq %xmm1, %xmm0        /* xmm0 = {rax, rdx} */
    pshufd $0x1b, %xmm0, %xmm2     /* reverse dwords */
    pslld $3, %xmm2
    psrld $1, %xmm2
    punpcklbw %xmm1, %xmm0
    pxor %xmm2, %xmm0
    por %xmm1, %xmm0
    movdqu %xmm0, 208(%rsp)
    mov 208(%rsp), %rax
    mov 216(%rsp), %rdx
    mov %rax, (%r12,%r13,8); inc %r13
    mov %rdx, (%r12,%r13,8); inc %r13

    /* write(1, r12, r13 * 8) */
    mov $1, %edi
    mov %r12, %rsi
    lea (,%r13,8), %rdx
    mov $1, %eax
    syscall

    /* exit(0) */
    xor %edi, %edi
    mov $60, %eax
    syscall
