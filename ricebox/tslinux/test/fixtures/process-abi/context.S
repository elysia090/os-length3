/* Ordinary handled signal. The saved RIP, carry, general register and both
 * XMM words are checked by the C handler; it edits one ucontext word and
 * clobbers the actual XMM register before returning through musl. */
.text
.globl check_context,after_signal
.type check_context,@function
check_context:
  push %r12
  mov $0x3456789a,%r12
  movdqu pattern(%rip),%xmm15
  mov %edi,%esi
  mov $12,%edx
  mov $234,%eax
  stc
  cmc
  jc bad
  cmc
  jnc bad
  clc
  jc bad
  std
  stc
  syscall
after_signal:
  pushfq
  pop %r8
  cld
  jnc bad
  test $0x400,%r8
  jz bad
  cmp $0x345678a1,%r12
  jne bad
  sub $16,%rsp
  movdqu %xmm15,(%rsp)
  mov (%rsp),%rax
  cmp pattern(%rip),%rax
  jne unstack
  mov 8(%rsp),%rax
  cmp pattern+8(%rip),%rax
  jne unstack
  add $16,%rsp
  mov $1,%eax
  pop %r12
  ret
unstack:
  add $16,%rsp
bad:
  xor %eax,%eax
  pop %r12
  ret
.section .rodata
.balign 16
pattern: .quad 0x0123456789abcdef,0xfedcba9876543210
.section .note.GNU-stack,"",@progbits
