/* Independent protected-mode boot state; no emulator sources or expected
   register values from the Wasm runner are linked into this witness. */
#include "../kvm-vcpu.h"
static void report(int cpu) {
    struct kvm_sregs s;
    struct kvm_regs r;
    CALL(cpu, KVM_GET_SREGS, &s);
    CALL(cpu, KVM_GET_REGS, &r);
    uint64_t w[] = {r.rip,      r.rax,       r.rcx,      r.rdx,         r.rbx,         r.rsp,
                    r.rbp,      r.rsi,       r.rdi,      r.rflags,      s.cr0,         s.cr2,
                    s.cr3,      s.cr4,       s.efer,     s.cs.selector, s.ds.selector, s.ss.selector,
                    s.gdt.base, s.gdt.limit, s.idt.base, s.idt.limit};
    for (unsigned i = 0; i < sizeof(w) / sizeof(*w); i++)
        printf("%s%" PRIx64, i ? " " : "", w[i]);
    putchar('\n');
}
// Only for the named stock kernel's independent feature-gate control. KVM
// executes the untouched instructions. Advertise only the two basic leaves
// consumed on this route, with the same explicit guest identity and leaf-1
// features; reject a host which cannot supply either requested feature.
static void limited_features(struct kvm_cpuid2 *id) {
    int found = 0;
    for (unsigned i = 0; i < id->nent; i++) {
        struct kvm_cpuid_entry2 *e = &id->entries[i];
        if (e->function == 0) {
            e->eax = 1;
            e->ebx = 0x73646f53;
            e->ecx = 0x6d736157;
            e->edx = 0x65726f43;
            found |= 1;
        } else if (e->function == 1) {
            require((e->edx & 0x60) == 0x60, "hardware MSR/PAE are required");
            e->eax = e->ebx = e->ecx = 0;
            e->edx = 0x60;
            found |= 2;
        }
    }
    require(found == 3, "both basic hardware CPUID leaves are required");
}
int main(int argc, char **argv) {
    (void)make_witness;
    (void)exception_error;
    require(argc >= 5, "usage: kvm-entry RAM IP step N | irq WINDOW FINAL");
    int step = !strcmp(argv[3], "step"), limited = !strcmp(argv[3], "limited-halt");
    require((step && argc == 5) || ((limited || !strcmp(argv[3], "halt")) && argc == 5) ||
                (!strcmp(argv[3], "irq") && argc == 6),
            "bounded observation");
    int k = open_kvm(), vm = CALL(k, KVM_CREATE_VM, 0);
    unsigned bits, large;
    if (!strcmp(argv[3], "irq")) {
        require(CALL(k, KVM_CHECK_EXTENSION, KVM_CAP_IRQCHIP) > 0, "real PIC is required");
        CALL(vm, KVM_CREATE_IRQCHIP, 0);
    }
    struct kvm_cpuid2 *ids = supported(k, &bits, &large);
    if (limited)
        limited_features(ids);
    struct witness v = witness_on_vm(k, vm, ids, argv[1]);
    struct kvm_sregs s;
    CALL(v.cpu, KVM_GET_SREGS, &s);
    s.cs = segment(1, 0);
    s.cs.db = 1;
    s.cs.l = 0;
    s.cs.selector = 16;
    s.ds = segment(0, 0);
    s.ds.selector = 24;
    s.es = s.ss = s.fs = s.gs = s.ds;
    s.cr0 = 0x11;
    s.cr2 = s.cr3 = s.cr4 = s.efer = 0;
    s.gdt.base = 0x7000;
    s.gdt.limit = 31;
    s.idt.base = s.idt.limit = 0;
    s.apic_base &= ~(UINT64_C(1) << 11);
    CALL(v.cpu, KVM_SET_SREGS, &s);
    struct kvm_regs r = {.rip = hex(argv[2]), .rsi = 0x9000, .rflags = 2};
    CALL(v.cpu, KVM_SET_REGS, &r);
    report(v.cpu);
    if (step) {
        unsigned n = hex(argv[4]);
        require(n > 0 && n <= 256, "1..256 actual entry instructions");
        struct kvm_guest_debug dbg = {.control = KVM_GUESTDBG_ENABLE | KVM_GUESTDBG_SINGLESTEP};
        CALL(v.cpu, KVM_SET_GUEST_DEBUG, &dbg);
        for (unsigned i = 0; i < n; i++) {
            CALL(v.cpu, KVM_RUN, 0);
            require(v.run->exit_reason == KVM_EXIT_DEBUG && v.run->debug.arch.exception == 1,
                    "genuine single-step");
            report(v.cpu);
        }
    } else if (limited || !strcmp(argv[3], "halt")) {
        CALL(v.cpu, KVM_RUN, 0);
        require(v.run->exit_reason == KVM_EXIT_HLT, "guest did not halt");
        report(v.cpu);
        for (unsigned i = 0; i < 160; i++) {
            printf("%02x", v.ram[0x60000 + i]);
        }
        putchar('\n');
    } else {
        struct kvm_guest_debug dbg = {.control = KVM_GUESTDBG_ENABLE | KVM_GUESTDBG_USE_HW_BP};
        dbg.arch.debugreg[7] = 0x401;
        for (unsigned i = 0; i < 2; i++) {
            uint64_t ip = hex(argv[4 + i]);
            dbg.arch.debugreg[0] = ip;
            CALL(v.cpu, KVM_SET_GUEST_DEBUG, &dbg);
            CALL(v.cpu, KVM_RUN, 0);
            CALL(v.cpu, KVM_GET_REGS, &r);
            require(v.run->exit_reason == KVM_EXIT_DEBUG && r.rip == ip,
                    "guest did not reach genuine kernel boundary");
            report(v.cpu);
            if (!i) {
                struct kvm_irq_level irq = {.irq = 1, .level = 1};
                CALL(vm, KVM_IRQ_LINE, &irq);
                irq.level = 0;
                CALL(vm, KVM_IRQ_LINE, &irq);
            }
        }
        for (unsigned i = 0; i < 160; i++) {
            printf("%02x", v.ram[0x60000 + i]);
        }
        putchar('\n');
    }
    return 0;
}
