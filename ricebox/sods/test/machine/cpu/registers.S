.code32
.global _start
_start:
    mov $0x1e000,%esp
    mov $0x18000,%edi
    xor %eax,%eax
    cpuid
    mov %eax,0(%edi)
    mov %ebx,4(%edi)
    mov %edx,8(%edi)
    mov %ecx,12(%edi)
    mov $1,%eax
    cpuid
    mov %edx,16(%edi)
    mov $0x80000000,%eax
    cpuid
    mov %eax,20(%edi)
    mov $0x80000001,%eax
    cpuid
    mov %edx,24(%edi)
    mov $0x80000008,%eax
    cpuid
    mov %eax,28(%edi)
    mov $0x80000001,%eax
    cpuid
    mov $1,%eax
    sub $2,%eax
    jc carry
    ud2
carry:
    cmp $-1,%eax
    jne bad
    mov $0x12345678,%ebx
    add $9,%ebx
    mov %ebx,32(%edi)
    hlt
bad:
    ud2
