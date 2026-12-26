// One file-backed read-only tail and one independent pure read-only PT_LOAD.
// Only read data; the permission oracle neither writes nor executes any page.
.section .text
.global _start
_start:
  mov $37,%edi
  cmpb $0x52,marker(%rip)
  jne wrong
  cmpb $0,partial+4096(%rip)
  jne wrong
  cmpb $0,zero+4096(%rip)
  je done
wrong:
  mov $93,%edi
done:
  mov $60,%eax
  syscall
.section .marker,"a",@progbits
marker:
  .ascii "Rfile123"
.section .tail,"a",@nobits
partial:
  .skip 8200
.section .pure,"a",@nobits
zero:
  .skip 8192
.section .after,"",@progbits
  .ascii "Ordinary non-allocated ELF note after file segment."
.section .note.GNU-stack,"",@progbits
