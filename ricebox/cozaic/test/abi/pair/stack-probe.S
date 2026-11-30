.text
.globl stack_probe_pair
.type stack_probe_pair,@function
stack_probe_pair:
    # First six eightbytes were integer-register class. Check both fields
    # of the packed argument at RSP+8, neighbor at +16, stack alignment.
    movl 8(%rsp), %eax
    xorl %edi,%eax
    movl 16(%rsp),%edx
    xorl %edx,%eax
    movl 12(%rsp),%ecx
    addl %r9d,%ecx
    xorl %edx,%ecx
    movl %esp,%edx
    andl $15,%edx
    xorl %edx,%ecx
    shlq $32,%rcx
    orq %rcx,%rax
    ret
.size stack_probe_pair,.-stack_probe_pair
.section .note.GNU-stack,"",@progbits
