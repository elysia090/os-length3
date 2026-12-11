/* The in-kernel 8259A and PIT receive the guest's own port I/O. A hardware
   execution breakpoint observes the final HLT without mistaking a blocked
   vCPU (or a user-space timer callback) for execution of its handler. */
#include "../kvm-vcpu.h"
#include <time.h>
int main(int argc, char **argv) {
    (void)exception_error;
    (void)make_witness;
    require(argc == 5 || argc == 7,
            "usage: kvm-legacy-irq RAM entry arg final-HLT [rep|pins first-breakpoint]");
    int kvm = open_kvm(), vm = CALL(kvm, KVM_CREATE_VM, 0);
    require(CALL(kvm, KVM_CHECK_EXTENSION, KVM_CAP_IRQCHIP) > 0 &&
                CALL(kvm, KVM_CHECK_EXTENSION, KVM_CAP_PIT2) > 0,
            "kernel irqchip and PIT2 are required");
    CALL(vm, KVM_CREATE_IRQCHIP, 0);
    struct kvm_pit_config pit = {0};
    CALL(vm, KVM_CREATE_PIT2, &pit);
    unsigned bits, huge;
    struct witness v = witness_on_vm(kvm, vm, supported(kvm, &bits, &huge), argv[1]);
    struct kvm_sregs s;
    CALL(v.cpu, KVM_GET_SREGS, &s);
    s.cs = segment(1, 0);
    s.cs.l = 0;
    s.cs.db = 1;
    s.ds = s.es = s.ss = s.fs = s.gs = segment(0, 0);
    s.cr0 = 0x11;
    s.cr3 = s.cr4 = s.efer = 0;
    s.gdt.base = s.idt.base = 0;
    s.gdt.limit = s.idt.limit = 0;
    s.apic_base &= ~(UINT64_C(1) << 11);
    CALL(v.cpu, KVM_SET_SREGS, &s);
    struct kvm_regs r = {.rip = hex(argv[2]), .rsi = hex(argv[3]), .rflags = 2};
    CALL(v.cpu, KVM_SET_REGS, &r);
    struct kvm_guest_debug dbg = {.control = KVM_GUESTDBG_ENABLE | KVM_GUESTDBG_USE_HW_BP};
    const uint64_t last = hex(argv[4]), first = argc == 7 ? hex(argv[6]) : last;
    dbg.arch.debugreg[0] = first;
    dbg.arch.debugreg[7] = 0x401;
    CALL(v.cpu, KVM_SET_GUEST_DEBUG, &dbg);
    CALL(v.cpu, KVM_RUN, 0);
    CALL(v.cpu, KVM_GET_REGS, &r);
    require(v.run->exit_reason == KVM_EXIT_DEBUG && r.rip == first, "first genuine guest breakpoint");
    if (argc == 7) {
        if (!strcmp(argv[5], "rep") || !strcmp(argv[5], "wait-pit")) {
            if (!strcmp(argv[5], "rep")) {
                require(r.rcx == 257 && r.rdi == 0x20000, "REP reached with full input");
                struct kvm_guest_debug step = {.control =
                                                   KVM_GUESTDBG_ENABLE | KVM_GUESTDBG_SINGLESTEP};
                CALL(v.cpu, KVM_SET_GUEST_DEBUG, &step);
                for (unsigned i = 1; i <= 7; i++) {
                    CALL(v.cpu, KVM_RUN, 0);
                    CALL(v.cpu, KVM_GET_REGS, &r);
                    require(v.run->exit_reason == KVM_EXIT_DEBUG && r.rip == first &&
                                r.rcx == 257 - i && r.rdi == 0x20000 + i,
                            "real single-stepped REP prefix");
                    require(v.ram[0x20000 + i - 1] == 0x79 && v.ram[0x20000 + i] == 0,
                            "actual committed prefix");
                }
            }
            /* Do not inject a synthetic timer or vector. Observe the genuine
               in-kernel PIT edge while the real CPU is paused at a legal boundary. */
            struct kvm_irqchip chip = {.chip_id = KVM_IRQCHIP_PIC_MASTER};
            for (unsigned i = 0; i < 280; i++) {
                CALL(vm, KVM_GET_IRQCHIP, &chip);
                if (chip.chip.pic.irr & 1)
                    break;
                struct timespec wait = {.tv_nsec = 1000000};
                nanosleep(&wait, NULL);
            }
            require(chip.chip.pic.irr & 1, "actual PIT0 edge in the real PIC");
        } else {
            require(!strcmp(argv[5], "pins"), "unknown independent stimulus");
            /* Wired devices, not KVM_INTERRUPT: the actual 8259 pair arbitrates. */
            for (unsigned n = 0; n < 2; n++) {
                struct kvm_irq_level irq = {.irq = n ? 1 : 8, .level = 1};
                CALL(vm, KVM_IRQ_LINE, &irq);
                irq.level = 0;
                CALL(vm, KVM_IRQ_LINE, &irq);
            }
        }
        dbg.arch.debugreg[0] = last;
        CALL(v.cpu, KVM_SET_GUEST_DEBUG, &dbg);
        CALL(v.cpu, KVM_RUN, 0);
        CALL(v.cpu, KVM_GET_REGS, &r);
    }
    if (v.run->exit_reason != KVM_EXIT_DEBUG || r.rip != last) {
        fprintf(stderr, "actual exit=%u IP=%" PRIx64 " BX=%" PRIx64 "\n", v.run->exit_reason,
                (uint64_t)r.rip, (uint64_t)r.rbx);
        require(0, "guest did not reach final HLT");
    }
    printf("rip=%" PRIx64 " flags=%" PRIx64 " rsp=%" PRIx64 " bx=%" PRIx64 "\n", (uint64_t)r.rip,
           (uint64_t)r.rflags, (uint64_t)r.rsp, (uint64_t)r.rbx);
    for (unsigned j = 0; j < 64; j++) {
        printf("%02x", v.ram[0x18000 + j]);
    }
    putchar('\n');
    for (unsigned j = 0; j < 257; j++) {
        printf("%02x", v.ram[0x20000 + j]);
    }
    putchar('\n');
    return 0;
}
