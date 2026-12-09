/* The actual CPU enters the guest's 64-bit IDT through its own task-state
   segment. The partial CPU owner instead stops before exception delivery. */
.code32
.global _start
_start:
    lgdt gd
    lidt id
    mov $0x1e000,%esp
    mov $0x20,%eax
    mov %eax,%cr4
    mov $0x1000,%eax
    mov %eax,%cr3
    mov $0xc0000080,%ecx
    mov $0x901,%eax
    xor %edx,%edx
    wrmsr
    mov $0x80010011,%eax
    mov %eax,%cr0
    ljmp $0x18,$kernel
.code64
kernel:
    mov $0x40,%ax
    ltr %ax
    mov $0x18000,%edi
    cmp $kernel_nullss,%esi
    je kernel_nullss
    cmp $kernel_zero,%esi
    je kernel_zero
    mov $0xc0000081,%ecx
    xor %eax,%eax
    mov $0x00280018,%edx
    wrmsr
    mov %esi,%ecx
    mov $2,%r11d
    sysretq
.global user_halt,user_cr,user_rdmsr,user_wrmsr,user_ltr,user_lgdt,user_invlpg,user_sysret,user_swapgs,user_cli,user_bad_ip,user_ud2
user_halt: hlt
user_cr: mov %cr0,%rax; hlt
user_rdmsr: mov $0xc0000080,%ecx; rdmsr; hlt
user_wrmsr: mov $0xc0000080,%ecx; wrmsr; hlt
user_ltr: ltr %ax; hlt
user_lgdt: lgdt gd(%rip); hlt
user_invlpg: invlpg (%rbx); hlt
user_sysret: sysretq; hlt
user_swapgs: swapgs; hlt
user_cli: cli; hlt
user_bad_ip: movabs $0x1000000000000000,%rbx; jmp *%rbx
user_ud2: ud2
user_ss: movabs $0x1000000000000000,%rsp; mov (%rsp),%rax; hlt
user_ds: movabs $0x1000000000000000,%rbx; mov (%rbx),%rax; hlt
user_ss_store: movabs $0x1000000000000000,%rbp; mov %rax,(%rbp); hlt
/* The low three register bits alone do not select the stack segment. */
user_ds_r12: movabs $0x1000000000000000,%r12; mov (%r12),%rax; hlt
user_ds_r13: movabs $0x1000000000000000,%r13; mov %rax,(%r13); hlt
user_ds_bp_index: movabs $0x1000000000000000,%rbp; mov 0(,%rbp,1),%rax; hlt
kernel_nullss: mov $3,%eax; mov %ax,%ss; hlt
kernel_zero: mov $0,%eax; mov %ax,%ss; hlt
.global gp64,ss64,ud64
gp64: mov $13,%edx; jmp save_error
ss64: mov $12,%edx
save_error:
    mov (%rsp),%rax
    mov %eax,(%rdi)
    mov 8(%rsp),%rax
    mov %rax,8(%rdi)
    mov 16(%rsp),%rax
    mov %eax,16(%rdi)
    mov 32(%rsp),%rax
    mov %rax,24(%rdi)
    mov %edx,%eax
    hlt
ud64:
    mov (%rsp),%rax
    mov %rax,8(%rdi)
    mov 8(%rsp),%rax
    mov %eax,16(%rdi)
    mov 24(%rsp),%rax
    mov %rax,24(%rdi)
    mov $6,%eax
    hlt
.balign 8
gdt: .quad 0,0x00cf9b000000ffff,0x00cf93000000ffff,0x00af9b000000ffff
    .quad 0x00cf93000000ffff,0x00cffb000000ffff,0x00cff3000000ffff,0x00affb000000ffff
    .quad 0x67|(0x1b000<<16)|(0x89<<40),0
gd: .word .-gdt-1; .long gdt
id: .word 0xfff; .long 0x15000
