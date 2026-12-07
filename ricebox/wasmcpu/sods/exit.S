.section .text
.global _start
_start:
  mov $60, %eax
  mov $37, %edi
  syscall
