// Enter real protected mode with paging OFF. Observe HLT only after the CPU
// itself executes the test program; no port hook or written expected result.
#include "../kvm-vcpu.h"

int main(int argc, char **argv) {
    // Other hardware witnesses use this private header helper for a fault error.
    // Our guest handlers instead export the full frame in ordinary RAM.
    (void)exception_error;
    require(argc == 4, "usage: kvm-core PHYSICAL-IMAGE ENTRY BOOT_ARGUMENT");
    unsigned bits, large;
    int kvm = open_kvm();
    struct kvm_cpuid2 *cap = supported(kvm, &bits, &large);
    struct witness v = make_witness(kvm, cap, argv[1]);
    int fd = v.cpu;
    struct kvm_sregs s;
    CALL(fd, KVM_GET_SREGS, &s);
    s.cs = segment(1, 0);
    s.cs.l = 0;
    s.cs.db = 1;
    s.ds = s.es = s.ss = s.fs = s.gs = segment(0, 0);
    s.cr0 = 0x11;
    s.cr2 = s.cr3 = s.cr4 = s.efer = 0;
    s.gdt.base = s.idt.base = 0;
    s.gdt.limit = s.idt.limit = 0;
    CALL(fd, KVM_SET_SREGS, &s);
    struct kvm_regs r = {.rip = hex(argv[2]), .rflags = 2, .rsi = hex(argv[3])};
    CALL(fd, KVM_SET_REGS, &r);
    CALL(fd, KVM_RUN, 0);
    if (v.run->exit_reason != KVM_EXIT_HLT)
        fprintf(stderr, "CPU exit %u\n", v.run->exit_reason);
    require(v.run->exit_reason == KVM_EXIT_HLT, "guest did not halt");
    CALL(fd, KVM_GET_SREGS, &s);
    CALL(fd, KVM_GET_REGS, &r);
    const uint64_t all[] = {r.rax,  r.rcx,      r.rdx,       r.rbx,      r.rsp,       r.rbp,
                            r.rsi,  r.rdi,      r.r8,        r.r9,       r.r10,       r.r11,
                            r.r12,  r.r13,      r.r14,       r.r15,      r.rip,       r.rflags,
                            s.cr0,  s.cr2,      s.cr3,       s.cr4,      s.efer,      s.cs.selector,
                            s.cs.l, s.gdt.base, s.gdt.limit, s.idt.base, s.idt.limit, s.fs.base};
    for (unsigned i = 0; i < sizeof(all) / sizeof(*all); i++)
        printf("%s%" PRIx64, i ? " " : "", all[i]);
    putchar('\n');
    require(v.bytes >= 0x18040, "missing guest observation storage");
    for (unsigned i = 0; i < 64; i++)
        printf("%02x", v.ram[0x18000 + i]);
    putchar('\n');
    return 0;
}
