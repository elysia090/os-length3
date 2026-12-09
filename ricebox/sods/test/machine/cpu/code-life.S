/* Guest-owned page tables, data and ordinary numeric results. No service or
   host edit/redirection takes part in the loop, remap or text update. */
.code32
.global _start
_start:
    lgdt gd; lidt id
    mov $0x1e000,%esp
    mov $32,%eax; mov %eax,%cr4
    mov $0x1000,%eax; mov %eax,%cr3
    mov $0xc0000080,%ecx; mov $0x901,%eax; xor %edx,%edx; wrmsr
    mov $0x80010011,%eax; mov %eax,%cr0
    ljmp $24,$start64
.code64
start64: jmp *%rsi

warm_plain: mov $plain_action,%r9d; jmp warm_setup
warm_data: mov $data_action,%r9d; jmp warm_setup
warm_neighbour: mov $near_action,%r9d; jmp warm_setup
warm_nohit: mov $miss_action,%r9d; jmp warm_setup
warm_noncanonical: mov $ignored_action,%r9d
warm_setup:
    movabs $0x1000000000000000,%r11
    mov $48,%ecx; xor %ebx,%ebx
    mov $after_hot,%r14d
warm_loop: jmp hot
after_hot: jmp *%r9
plain_action: nop; jmp round_done
data_action: mov %ebx,0x1c02c; jmp round_done
near_action: mov %ebx,hot+0x200; jmp round_done
miss_action: invlpg 0x70007000; jmp round_done
ignored_action: invlpg (%r11)
round_done: sub $1,%ecx; jne warm_loop; hlt

.macro visit where,row
    mov $.Lafter\@,%r14d
    mov $\where,%r10d
    jmp *%r10
.Lafter\@: mov %eax,0x18000+4*\row
.endm
.macro ordered_text
    pushfq; push %rax; push %rbx; push %rcx; push %rdx
    xor %eax,%eax; cpuid
    pop %rdx; pop %rcx; pop %rbx; pop %rax; popfq
.endm
.macro aliases
    mov $0x12003,%edx
    mov %rdx,0x4188                /* VA 31000 = physical 12000 */
    mov %rdx,0x4190                /* VA 32000 = same physical page */
    invlpg 0x31000; invlpg 0x32000
.endm
alias_write:
    aliases
    visit code_a,0
    visit 0x31001,1                /* overlapping start: same MOV without REX */
    visit guard_a,2                /* different bytes in the same physical frame */
    mov $73,%edx; mov %edx,0x32002 /* another alias writes the actual immediate */
    ordered_text
    visit code_a,3
    visit 0x31001,4
    visit guard_a,5
    hlt

self_fallthrough:
    movabs $0x000025bfa20fffff,%r13
    mov $after_change_1,%r14d; jmp write_and_fall
after_change_1: mov %edi,0x18000
    movabs $0x000049bfa20fffff,%r13
    mov $after_change_2,%r14d; jmp write_and_fall
after_change_2: mov %edi,0x18004; hlt

rep_alias_write:
    aliases
    visit code_a,0; visit 0x31001,1; visit guard_a,2
    mov $73,%eax; mov $0x32002,%edi; mov $1,%ecx; rep stosl
    ordered_text
    visit code_a,3; visit 0x31001,4; visit guard_a,5; hlt

/* This truly shared RAM byte is both the displacement of JMP rel8 and the
   guest's PTE flags. Only the hardware/software walker sets A, then D.
   The guest serializes before re-entering its modified code each time. */
ad_writes:
    mov $0x16003,%edx; mov %rdx,0x3010; invlpg 0x420000
    visit ad_branch,0
    mov 0x420000,%edx
    ordered_text
    visit ad_branch,1
    mov %edx,0x420000
    ordered_text
    visit ad_branch,2; hlt

remap_resident: xor %r8d,%r8d; jmp remap
remap_after_tlb_eviction: mov $1,%r8d
remap:
    aliases
    visit 0x31000,0; visit 0x32000,1
    cmp $0,%r8d; je set_other
    mov 0x51000,%edx               /* direct 4K TLB slot of 31000, not code */
set_other:
    mov $0x14003,%edx; mov %rdx,0x4188; invlpg 0x31037
    visit 0x31000,2; visit 0x32000,3; hlt

split_write:
    mov $0x13003,%edx; mov %rdx,0x4190; invlpg 0x32000
    visit split,0; visit split_guard,1
    mov $0x2345,%edx; mov %dx,0x32000 /* only high two bytes on the second frame */
    ordered_text
    visit split,2; visit split_guard,3; hlt

/* Install each mapping with explicit invalidation before first use. The
   4K control, and two distinct large leaves, all reach the same code GPAs. */
leaf_4k:
    mov $0x12003,%eax; mov %rax,0xb090
    mov $0x14003,%eax; mov %rax,0xb0a0
    mov $0xb003,%eax; mov %rax,0x3010
    invlpg 0x412000; invlpg 0x414000
    visit 0x412000,0; visit 0x414000,1
    invlpg 0x41d000
    visit 0x412000,2; visit 0x414000,3; hlt

huge_2m: xor %r8d,%r8d; jmp set_2m
huge_2m_evict: mov $1,%r8d
set_2m:
    mov $0x83,%eax; mov %rax,0x3010; mov %rax,0x3110
    invlpg 0x412000; invlpg 0x4412000
    visit 0x412000,0; visit 0x414000,1
    cmp $0,%r8d; je inv_2m
    visit 0x4412000,6           /* leaf 34 evicts leaf 2 from the direct TLB */
inv_2m: invlpg 0x41d000
    visit 0x412000,2; visit 0x414000,3
    cmp $0,%r8d; je split_2m
    visit 0x4412000,7           /* distinct leaf unaffected by other leaf's INVLPG */
split_2m:
    mov $0x14003,%eax; mov %rax,0xb090
    mov $0x12003,%eax; mov %rax,0xb0a0
    mov $0xb003,%eax; mov %rax,0x3010
    invlpg 0x412000; invlpg 0x414000
    visit 0x412000,4; visit 0x414000,5; hlt
huge_1g: xor %r8d,%r8d; jmp set_1g
huge_1g_evict: mov $1,%r8d
set_1g:
    mov $0x83,%eax; mov %rax,0x2008; mov %rax,0x2108
    invlpg 0x40012000
    movabs $0x840012000,%r12; invlpg (%r12)
    visit 0x40012000,0; visit 0x40014000,1
    cmp $0,%r8d; je inv_1g
    mov $cont_1g_a,%r14d; jmp *%r12
cont_1g_a: mov %eax,0x18018
inv_1g: invlpg 0x4007d000
    visit 0x40012000,2; visit 0x40014000,3
    cmp $0,%r8d; je end_1g
    mov $cont_1g_b,%r14d; jmp *%r12
cont_1g_b: mov %eax,0x1801c
end_1g: hlt

/* Six independent starts with the same unit-set index. More than 256 real
   replacements wrap the bounded round-robin chooser; stale slot membership
   must never determine the numeric result. */
rotate_slots:
    mov $64,%r11d; xor %ebx,%ebx; mov $slot_after,%r14d
slot_round: mov $slot_table,%esi; mov $6,%ecx
slot_next: mov (%rsi),%r10d; add $4,%esi; jmp *%r10
slot_after: add %eax,%ebx; sub $1,%ecx; jnz slot_next
    sub $1,%r11d; jnz slot_round; mov %ebx,0x18000; hlt
life_ud: pushq $0; mov $6,%r14d; jmp life_frame
life_gp: mov $13,%r14d; jmp life_frame
life_pf: mov $14,%r14d
life_frame:
    mov %r14,0x18100; mov (%rsp),%r12; mov %r12,0x18108
    mov 8(%rsp),%r12; mov %r12,0x18110; mov %cr2,%r12; mov %r12,0x18118
    mov 0x2008,%r12; mov %r12,0x18120; mov 0x3010,%r12; mov %r12,0x18128
    mov $0x80000001,%eax; cpuid; mov %edx,0x18130; hlt
slot_table: .long s0,s1,s2,s3,s4,s5
.balign 8
gdt: .quad 0,0x00cf9b000000ffff,0x00cf93000000ffff,0x00af9b000000ffff
gd: .word .-gdt-1; .long gdt
id: .word 0xfff; .long 0x17000

.org 0x1000
hot: add $3,%ebx; jmp *%r14
.org 0x2000
code_a: .byte 0x40
code_a_without_rex: mov $37,%eax; jmp *%r14
.org 0x2080
guard_a: mov $99,%eax; jmp *%r14
.org 0x2ffd
split: mov $0x00123425,%eax; jmp *%r14
.org 0x3060
split_guard: mov $88,%eax; jmp *%r14
.org 0x4000
code_b: mov $73,%eax; jmp *%r14
.org 0x4200
s0: mov $1,%eax; jmp *%r14
.org 0x4220
s1: mov $3,%eax; jmp *%r14
.org 0x4240
s2: mov $5,%eax; jmp *%r14
.org 0x4260
s3: mov $7,%eax; jmp *%r14
.org 0x4280
s4: mov $11,%eax; jmp *%r14
.org 0x42a0
s5: mov $13,%eax; jmp *%r14
.org 0x60ff
ad_branch: .byte 0xeb
ad_pte: .quad 0x1c013
.org 0x6114
ad_no_flags: mov $37,%eax; jmp *%r14
.org 0x6134
ad_accessed: mov $73,%eax; jmp *%r14
.org 0x6174
ad_dirty: mov $99,%eax; jmp *%r14
/* An actual eight-byte write crosses a physical page seam. It overlaps
   the current instruction's last two displacement bytes, the serializing
   CPUID at its fallthrough, and the next MOV's changing immediate. */
.org 0xaff9
write_and_fall: mov %r13,-2(%rip)
fallthrough: cpuid
number_after_cut: mov $37,%edi
    xor %eax,%eax; xor %ebx,%ebx; xor %ecx,%ecx; xor %edx,%edx; jmp *%r14
