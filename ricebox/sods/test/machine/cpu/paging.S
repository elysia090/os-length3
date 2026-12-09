.code32
.global _start,pae_latched,pae_nx_enabled,pae_nx_reserved,pae_rejected,legacy,strict_wp,gp_handler,pf_handler
_start:
    lgdt gd
    lidt id
    mov $0x1e000,%esp
    mov $0x18000,%edi
    jmp *%esi
.macro pae nx=0
    mov $0x20,%eax
    mov %eax,%cr4
    mov $0x5820,%eax
    mov %eax,%cr3
    mov $0xc0000080,%ecx
    mov $\nx,%eax
    xor %edx,%edx
    wrmsr
    mov $0x80010011,%eax
    mov %eax,%cr0
.endm
pae_latched:
    pae
    mov 0x40001000,%eax
    mov %eax,0(%edi)
    /* The four PDPTE registers are loaded by MOV CR, not per access. */
    mov $0x9001,%eax
    mov %eax,0x5828
    /* Same-value CR4 and WP-only CR0 changes do not reload hidden PDPTEs. */
    mov %cr4,%eax
    mov %eax,%cr4
    mov %cr0,%eax
    and $0xfffeffff,%eax
    mov %eax,%cr0
    mov 0x40002000,%eax
    mov %eax,4(%edi)
    mov %cr3,%eax
    mov %eax,%cr3
    mov 0x40002000,%eax
    mov %eax,8(%edi)
    hlt
pae_nx_enabled:
    pae 0x800
    mov 0x40003000,%eax
    mov %eax,(%edi)
    hlt
pae_nx_reserved:
    pae
    mov 0x40003000,%eax
    hlt
pae_rejected:
    pae
    mov $0x5a20,%eax
    mov %eax,%cr3
    hlt
legacy:
    mov $0xb000,%eax
    mov %eax,%cr3
    mov $0x80010011,%eax
    mov %eax,%cr0
    mov 0x19008,%eax
    mov %eax,(%edi)
    hlt
strict_wp:
    mov $0xb000,%eax
    mov %eax,%cr3
    mov $0x80010011,%eax
    mov %eax,%cr0
    mov $0x14acdef0,%eax
    mov %eax,0x1b000
    hlt
gp_handler:
    mov $13,%ebx
    jmp record
pf_handler:
    mov $14,%ebx
record:
    mov (%esp),%eax
    mov %eax,(%edi)
    mov 4(%esp),%eax
    mov %eax,4(%edi)
    mov %cr2,%eax
    mov %eax,8(%edi)
    mov %cr3,%eax
    mov %eax,12(%edi)
    mov %ebx,%eax
    hlt
gd: .word 23; .long 0x14000
id: .word 0xfff; .long 0x15000
