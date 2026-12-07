.text
.globl probe_registers
.type probe_registers,@function
probe_registers:
    movq %xmm0,%rax
    movabsq $0x3ff4000000000000,%rcx
    cmpq %rax,%rcx
    jne .Lbad
    cmpq $17,%rdi
    jne .Lbad
    cmpq $21,%r9
    jne .Lbad
    cmpq $44,8(%rsp)
    jne .Lbad
    movq %rsp,%rcx
    andl $15,%ecx
    cmpl $8,%ecx
    jne .Lbad
    movl $123,%eax
    ret
.Lbad:
    xorl %eax,%eax
    ret
.size probe_registers,.-probe_registers

.globl vector_count
.type vector_count,@function
vector_count:
    movzbl %al,%eax
    ret
.size vector_count,.-vector_count
.section .note.GNU-stack,"",@progbits
