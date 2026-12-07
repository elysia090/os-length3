.text
.globl stack_probe9
.type stack_probe9, @function
stack_probe9:
    movl 8(%rsp), %eax
    imull $29, %eax
    movl 16(%rsp), %r10d
    imull $41, %r10d
    addl %r10d, %eax
    movl 24(%rsp), %r10d
    imull $71, %r10d
    addl %r10d, %eax
    movl %esp, %r10d
    andl $15, %r10d
    xorl %r10d, %eax
    ret
.size stack_probe9, .-stack_probe9
.section .note.GNU-stack,"",@progbits
