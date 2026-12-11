// Enter real protected mode with paging OFF. Observe HLT only after the CPU
// itself executes the test program; no port hook or written expected result.
#include "../kvm-vcpu.h"

int main(int argc, char **argv) {
    // Other hardware witnesses use this private header helper for a fault error.
    // Our guest handlers instead export the full frame in ordinary RAM.
    (void)exception_error;
    require(argc == 4 || argc == 7,
            "usage: kvm-core IMAGE ENTRY ARG [halt|bus|unhandled|window|resume|element-step GPA BYTES]");
    int extended = argc == 7,
        window = extended && (!strcmp(argv[4], "window") || !strcmp(argv[4], "resume"));
    int step = extended && !strcmp(argv[4], "element-step");
    int resume = window && !strcmp(argv[4], "resume"), bus = extended && !strcmp(argv[4], "bus");
    int unhandled = extended && !strcmp(argv[4], "unhandled");
    require(!extended || window || bus || unhandled || step || !strcmp(argv[4], "halt"), "unknown observation");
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
    // Hardware-debug step after a real IRQ window. No guest PC, GPR, memory
    // or RFLAGS are supplied from a translation result. Save every observed
    // register tuple; the independent test checks exact element boundaries.
    uint64_t trace[257][4];
    unsigned samples = 0;
    if (step) {
        v.run->request_interrupt_window = 1;
        CALL(fd, KVM_RUN, 0);
        require(v.run->exit_reason == KVM_EXIT_IRQ_WINDOW_OPEN && v.run->ready_for_interrupt_injection,
                "did not reach a real window before REP");
        CALL(fd, KVM_GET_REGS, &r);
        require(r.rcx && r.rcx <= 256, "bounded step witness");
        struct kvm_guest_debug dbg = {.control = KVM_GUESTDBG_ENABLE | KVM_GUESTDBG_SINGLESTEP};
        CALL(fd, KVM_SET_GUEST_DEBUG, &dbg);
        uint64_t start = r.rip;
        v.run->request_interrupt_window = 0;
        for (;;) {
            require(samples < 257, "too many normal REP observations");
            trace[samples][0] = r.rip;
            trace[samples][1] = r.rcx;
            trace[samples][2] = r.rsi;
            trace[samples][3] = r.rdi;
            samples++;
            if (r.rip != start)
                break;
            CALL(fd, KVM_RUN, 0);
            require(v.run->exit_reason == KVM_EXIT_DEBUG && v.run->debug.arch.exception == 1,
                    "the hardware did not single step a string element");
            CALL(fd, KVM_GET_REGS, &r);
        }
        dbg = (struct kvm_guest_debug){0};
        CALL(fd, KVM_SET_GUEST_DEBUG, &dbg);
    }
    for (int turn = 0; turn < (resume ? 2 : 1); turn++) {
        v.run->request_interrupt_window = window && !turn;
        CALL(fd, KVM_RUN, 0);
        const unsigned reason = v.run->exit_reason;
        if (reason != KVM_EXIT_HLT && !(window && !turn && reason == KVM_EXIT_IRQ_WINDOW_OPEN) &&
            !((bus || unhandled) && reason == KVM_EXIT_MMIO) && !(unhandled && reason == KVM_EXIT_IO)) {
            fprintf(stderr, "CPU exit %u\n", reason);
            require(0, "unexpected hardware exit");
        }
        if (reason == KVM_EXIT_IRQ_WINDOW_OPEN)
            require(v.run->ready_for_interrupt_injection && v.run->if_flag, "not an open IRQ window");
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
        if (extended) {
            const uint64_t a = hex(argv[5]), n = hex(argv[6]);
            require(n <= 65536 && n <= v.bytes && a <= v.bytes - n, "witness slice exceeds RAM");
            printf("%s\n", reason == KVM_EXIT_HLT    ? "halt"
                           : reason == KVM_EXIT_MMIO ? "bus"
                           : reason == KVM_EXIT_IO   ? "port"
                                                     : "interrupt-window");
            for (uint64_t i = 0; i < n; i++)
                printf("%02x", v.ram[a + i]);
            putchar('\n');
            if (unhandled && (reason == KVM_EXIT_IO || reason == KVM_EXIT_MMIO)) {
                // Do not re-enter KVM_RUN or supply read data: an unowned
                // I/O boundary isn't a successful controller transaction.
                const int io = reason == KVM_EXIT_IO;
                require(!io || v.run->io.count == 1, "single port operation required");
                const unsigned write = io ? v.run->io.direction == KVM_EXIT_IO_OUT : v.run->mmio.is_write;
                const uint64_t addr = io ? v.run->io.port : v.run->mmio.phys_addr;
                const unsigned size = io ? v.run->io.size : v.run->mmio.len;
                const uint8_t *payload = io ? (uint8_t *)v.run + v.run->io.data_offset : v.run->mmio.data;
                require(size && size <= 8, "bounded observation");
                printf("%s %" PRIx64 " %u ", write ? "write" : "read", addr, size);
                if (write) {
                    for (unsigned j = 0; j < size; j++) printf("%02x", payload[j]);
                } else putchar('-');
                putchar('\n');
            }
        }
        if (reason != KVM_EXIT_IRQ_WINDOW_OPEN)
            break;
    }
    for (unsigned i = 0; i < samples; i++)
        printf("step %" PRIx64 " %" PRIx64 " %" PRIx64 " %" PRIx64 "\n", trace[i][0], trace[i][1],
               trace[i][2], trace[i][3]);
    return 0;
}
