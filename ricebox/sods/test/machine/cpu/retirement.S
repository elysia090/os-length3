/* Ordinary instructions, data and clean exception handlers. Hardware reports
   the saved frame; the translated machine stops before exception delivery. */
.code32
.global _start
_start:
    lgdt gd
    lidt id
    mov $0x1e000,%esp
    mov $32,%eax; mov %eax,%cr4
    mov $0x1000,%eax; mov %eax,%cr3
    mov $0xc0000080,%ecx; mov $0x901,%eax; xor %edx,%edx; wrmsr
    mov $0x80010011,%eax; mov %eax,%cr0
    ljmp $24,$start64
.code64
start64:
    mov %rsi,%r15
    movabs $0x8877665544332211,%rax
    movabs $0xa411bab000000009,%rcx
    mov $0x24041,%esi
    mov $0x21ff1,%edi
    sub %r8,%r8                    /* known ZF before any failing operation */
    mov $0x20800,%r10d; mov %rax,(%r10) /* the prior instruction really commits */
    jmp *%r15
scalar_store: mov $0x21ffd,%edi
scalar_store_op: mov %rax,(%rdi); mov $99,%eax; hlt
scalar_load: mov $0x21ffd,%esi
scalar_load_op: mov (%rsi),%rax; mov $99,%eax; hlt
scalar_rmw: mov $0x21ffd,%edi
scalar_rmw_op: addq $0x43,(%rdi); mov $99,%eax; hlt
scalar_ro: mov $0x26020,%edi
scalar_ro_op: xor %rax,(%rdi); mov $99,%eax; hlt
scalar_ok: mov $0x20ffd,%edi; subq $0x7f,(%rdi); hlt
compare_ro: mov $0x26020,%edi; cmpq $-1,(%rdi); hlt
repeat_store: mov $9,%ecx
repeat_store_op: rep stosl; mov $99,%eax; hlt
repeat_back: mov $0x23009,%edi; mov $9,%ecx; std
repeat_back_op: rep stosl; mov $99,%eax; hlt
repeat_copy: mov $9,%ecx
repeat_copy_op: rep movsl; mov $99,%eax; hlt
repeat_src: mov $0x21ff1,%esi; mov $0x23122,%edi; mov $9,%ecx
repeat_src_op: rep movsl; mov $99,%eax; hlt
repeat_both: mov $0x22000,%esi; mov $0x2a000,%edi; mov $9,%ecx
repeat_both_op: rep movsb; mov $99,%eax; hlt
repeat_readonly: mov $0x26020,%edi; mov $9,%ecx
repeat_readonly_op: rep movsb; mov $99,%eax; hlt
source_gp: movabs $0x1000000000000000,%rsi; mov $0x22000,%edi; mov $9,%ecx
source_gp_op: rep movsb; mov $99,%eax; hlt
huge_count: mov $0x21ffe,%edi; movabs $0x100000000,%rcx
huge_count_op: rep stosb; mov $99,%eax; hlt
empty: movabs $0x1000000000000000,%rsi; mov $0x22000,%edi; xor %ecx,%ecx
    rep movsq; hlt
empty32: movabs $0xaa00000000022000,%rsi; movabs $0xbb0000000002a000,%rdi; movabs $0x100000000,%rcx
    addr32 rep movsw; hlt
plain32: movabs $0xaa00000000023003,%rsi; movabs $0xbb000000000231ed,%rdi; addr32 movsw; hlt
overlap_fwd: mov $0x23020,%esi; mov $0x23027,%edi; mov $147,%ecx; rep movsl; hlt
overlap_back: mov $0x233f1,%esi; mov $0x233ea,%edi; mov $147,%ecx; std; rep movsl; hlt
alias_fwd: mov $0x23020,%esi; mov $0x27027,%edi; mov $147,%ecx; rep movsl; hlt
alias_back: mov $0x233f1,%esi; mov $0x273ea,%edi; mov $147,%ecx; std; rep movsl; hlt
bulk: mov $0x23000,%esi; mov $0x24000,%edi; mov $8192,%ecx; rep movsb; hlt
one: mov $0x23000,%esi; mov $0x24000,%edi; mov $1,%ecx; rep movsb; hlt
fetch_late: mov $0x2dffa,%ebx; jmp *%rbx
fault_not_taken: mov $42,%eax; hlt
/* The shell only provides data. The guest itself restores the page and
   executes the same REP at the same RIP on every requested pass. */
alias_matrix: mov 0x19010,%r13d
alias_loop:
    cld
    mov $0x28000,%esi; mov $0x23000,%edi; mov $4096,%ecx; rep movsb
    mov $0x29000,%esi; mov $0x24000,%edi; mov $4096,%ecx; rep movsb
    mov 0x19000,%esi; mov 0x19004,%edi; mov 0x19008,%ecx
    mov 0x1900c,%edx; cmp $0,%edx; je alias_direction_ready; std
alias_direction_ready: sti; nop
alias_instruction: rep movsl
alias_after: cli; cld; sub $1,%r13d; jnz alias_loop; hlt
bus_src_bad_dst: mov $0x2c000,%esi; mov $0x22000,%edi; mov $3,%ecx; rep movsb; hlt
bad_src_bus_dst: mov $0x22000,%esi; mov $0x2c000,%edi; mov $3,%ecx
bad_src_bus_dst_op: rep movsb; hlt
/* Each documented memory-destination ALU form commits in its actual operand
   width, not in the size of the host or the nearest physical page. */
alu_widths:
    mov $0x20ffc,%edi
    mov $0x1234,%eax; addw %ax,(%rdi); pushfq; pop %r9; mov %r9,0x18000
    orl $0x12000004,2(%rdi); pushfq; pop %r9; mov %r9,0x18008
    andq $-8,3(%rdi); pushfq; pop %r9; mov %r9,0x18010
    mov $0x76543211,%eax; xorq %rax,2(%rdi); pushfq; pop %r9; mov %r9,0x18018
    subw $0x51,8(%rdi); pushfq; pop %r9; mov %r9,0x18020
    cmpq $-1,2(%rdi); pushfq; pop %r9; mov %r9,0x18028
    hlt
/* A normal FS-relative source element and a flat destination each cross a
   different pair of valid pages. The string computes its own next addresses. */
string_widths:
    mov $0xc0000100,%ecx; xor %edx,%edx; mov $0x3000,%eax; wrmsr
    movabs $0xada0000000020ffd,%rsi; movabs $0xbdb0000000024ffb,%rdi; mov $3,%ecx
    addr32 fs rep movsq
    mov %rsi,0x18000; mov %rdi,0x18008; mov %rcx,0x18010
    movabs $0x8877665544332211,%rax; mov $0x24105,%edi; mov $3,%ecx; std; rep stosw
    mov %rdi,0x18018
    mov $0x21003,%edi; mov $3,%ecx; rep stosq; mov %rdi,0x18020
    cld; mov $0x25031,%edi; movabs $0xda00000000000000,%rcx; stosq; hlt
sti_fault: mov $0x22000,%esi; mov $3,%ecx; sti
sti_fault_op: rep movsb; hlt
string_caps:
    xor %eax,%eax; cpuid; mov %eax,0x18000
    mov $7,%eax; xor %ecx,%ecx; cpuid
    mov %ebx,0x18004; mov %edx,0x18008; hlt
no_misc_msr: mov $0x1a0,%ecx
no_misc_msr_op: rdmsr; hlt

gp64: mov $13,%r14d; jmp record
pf64: mov $14,%r14d
record:
    mov %r14d,0x18000
    mov (%rsp),%r12d; mov %r12d,0x18004
    mov 8(%rsp),%r12; mov %r12,0x18008
    mov 24(%rsp),%r12; mov %r12,0x18010
    mov %rax,0x18018; mov %rcx,0x18020; mov %rsi,0x18028; mov %rdi,0x18030
    mov %cr2,%r12; mov %r12,0x18038
    hlt
.balign 8
gdt: .quad 0,0x00cf9b000000ffff,0x00cf93000000ffff,0x00af9b000000ffff
gd: .word .-gdt-1; .long gdt
id: .word 0xfff; .long 0x15000
