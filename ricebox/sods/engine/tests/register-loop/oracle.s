# GNU x86-64 oracle. Observe without changing guest GPRs or RFLAGS. Unroll
# only the observer: its fourth lap stops after instruction 28. The .guest
# section is the unchanged nine-instruction natural loop checked by the Rust
# decoder. "jump" is the selected native Jcc mnemonic supplied by the caller.
.include "jump.inc"
.macro alu i
  .if \i == 0
    .if memory_read
      addq (%rsi),%rax
    .else
      addq $1,%rax
    .endif
  .elseif \i == 1
    incq %rbx
  .elseif \i == 2
    adcq %rdi,%rdx
  .elseif \i == 3
    subq $15,%r8
  .elseif \i == 4
    sbbq %r9,%r10
  .elseif \i == 5
    addq %r10,%rax
  .elseif \i == 6
    decq %r11
  .elseif \i == 7
    cmpq %r13,%r12
  .endif
.endm
.macro snapshot n pc last
  .set pos, 152*(\n)
  .irp reg,rax,rcx,rdx,rbx,rsp,rbp,rsi,rdi,r8,r9,r10,r11,r12,r13,r14,r15
    movq %\reg, trace+pos(%rip)
    .set pos, pos+8
  .endr
  movq $\pc, trace+pos(%rip)
  pushfq
  popq trace+pos+8(%rip)
  movq $\last, trace+pos+16(%rip)
.endm
.macro lap n
  .irp i,0,1,2,3,4,5,6,7
    .if (9*\n+\i) < 28
      alu \i
      snapshot (9*\n+\i+1), after\i, g\i
    .endif
  .endr
  .if \n < 3
    jump taken\@
    snapshot (9*\n+9), finish, g8
    mov $((9*\n+10)*152), %edx
    jmp write_trace
  taken\@:
    snapshot (9*\n+9), g0, g8
  .endif
.endm
.text
.global _start
_start:
  xor %eax,%eax
  xor %edi,%edi
  lea seed(%rip),%rsi
  mov $136,%edx
  syscall
  cmp $136,%rax
  jne bad
  .set pos,0
  .irp reg,rax,rcx,rdx,rbx,rsp,rbp,rsi,rdi,r8,r9,r10,r11,r12,r13,r14,r15
    movq seed+pos(%rip), %\reg
    .set pos,pos+8
  .endr
  pushq seed+128(%rip)
  popfq
  snapshot 0, g0, 0x1bada55
  lap 0
  lap 1
  lap 2
  lap 3
  mov $(29*152), %edx
write_trace:
  lea trace(%rip),%rsi
  mov $1,%edi
  mov $1,%eax
  syscall
  mov $37,%edi
  jmp exit
bad:
  mov $92,%edi
exit:
  mov $60,%eax
  syscall
.section .guest,"ax"
.irp i,0,1,2,3,4,5,6,7
g\i: alu \i
after\i:
.endr
g8: jump g0
finish:
.section .gueststack,"aw",@nobits
.p2align 12
.space 4096
.section .guestdata,"a"
.quad 7
.bss
.p2align 4
seed: .zero 136
trace: .zero (29*152)
.section .note.GNU-stack,"",@progbits
