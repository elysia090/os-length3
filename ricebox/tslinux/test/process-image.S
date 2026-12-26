// A fixed-address Linux process. A linker-resolved pointer prints its own
// rodata, only after checking the first and last bytes of a separate BSS.
.section .text
.global _start
_start:
  cmpq $3,(%rsp)
  jne refused
  movabs $scratch,%rax
  cmpb $0,(%rax)
  jne refused
  cmpb $0,90000(%rax)
  jne refused
  movb $37,90000(%rax)
  mov $1,%eax
  mov $1,%edi
  mov message_pointer(%rip),%rsi
  mov $(message_end-message),%edx
  syscall
  cmp $(message_end-message),%rax
  jne refused
  mov $37,%edi
  jmp done
refused:
  mov $93,%edi
done:
  mov $60,%eax
  syscall
.section .rodata
.align 8
message_pointer:
  .quad message
message:
  .ascii "fixed image and zero BSS\n"
message_end:
.section .bss
.align 4096
scratch:
  .skip 90001
.section .note.GNU-stack,"",@progbits
