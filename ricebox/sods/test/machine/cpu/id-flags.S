.code32
.global _start
_start:
    mov $0x1e000,%esp
    pushfl
    pop %edx
    mov %edx,%eax
    xor $0x200000,%eax
    push %eax
    popfl
    pushfl
    pop %esi
    push %edx
    popfl
    pushfl
    pop %ecx
    mov $0x18000,%edi
    mov %edx,(%edi)
    mov %esi,4(%edi)
    mov %ecx,8(%edi)
    mov $0x1e0d3,%esp
    mov $0xa1b25c03,%eax
    movzx %ah,%ebx
    mov %ebx,12(%edi)
    hlt
