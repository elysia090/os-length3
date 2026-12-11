// Independent x86 execution and real binary wire, not a second CPU or a
// hardware 16550 claim. KVM reports actual byte port exits; a fresh raw PTY
// supplies or captures the wire byte. The guest itself must reach HLT.
#include "../kvm-vcpu.h"
#include <poll.h>
#include <pty.h>
#include <termios.h>
int main(int argc, char **argv) {
    (void)exception_error;
    require(argc == 4 || argc == 6, "usage: kvm-uart IMAGE ENTRY INPUT-BYTE [BOARD-ARG FINAL-HLT]");
    int board = argc == 6;
    unsigned bits, large;
    uint64_t val = hex(argv[3]);
    require(val <= 255, "not a wire byte");
    uint8_t incoming = (uint8_t)val;
    int kvm = open_kvm();
    int vm = CALL(kvm, KVM_CREATE_VM, 0);
    (void)make_witness;
    if (board) {
        CALL(vm, KVM_CREATE_IRQCHIP, 0);
        struct kvm_pit_config p = {0}; CALL(vm, KVM_CREATE_PIT2, &p);
    }
    struct witness v = witness_on_vm(kvm, vm, supported(kvm, &bits, &large), argv[1]);
    struct kvm_sregs s;
    CALL(v.cpu, KVM_GET_SREGS, &s);
    s.cs = segment(1, 0);
    s.cs.l = 0;
    s.cs.db = 1;
    s.ds = s.es = s.ss = s.fs = s.gs = segment(0, 0);
    s.cr0 = 0x11;
    s.cr2 = s.cr3 = s.cr4 = s.efer = 0;
    s.gdt.base = s.idt.base = 0;
    s.gdt.limit = s.idt.limit = 0;
    if (board) s.apic_base &= ~(UINT64_C(1) << 11);
    CALL(v.cpu, KVM_SET_SREGS, &s);
    struct kvm_regs r = {.rip = hex(argv[2]), .rflags = 2, .rsi = board ? hex(argv[4]) : 0};
    if (board) {
        // A real kernel irqchip may block on HLT. Observe the guest at that
        // instruction rather than claiming KVM completed a blocked halt.
        struct kvm_guest_debug d = {.control = KVM_GUESTDBG_ENABLE | KVM_GUESTDBG_USE_HW_BP};
        d.arch.debugreg[0] = hex(argv[5]); d.arch.debugreg[7] = 0x401;
        CALL(v.cpu, KVM_SET_GUEST_DEBUG, &d);
    }
    CALL(v.cpu, KVM_SET_REGS, &r);
    int peer, wire;
    struct termios mode;
    if (openpty(&peer, &wire, 0, 0, 0))
        die("private PTY");
    if (tcgetattr(wire, &mode))
        die("PTY");
    cfmakeraw(&mode);
    if (tcsetattr(wire, TCSANOW, &mode))
        die("raw PTY");
    require(write(peer, &incoming, 1) == 1, "could not send real incoming byte");
    unsigned outs = 0, ins = 0, io_count = 0;
    uint8_t captured[16];
    for (;;) {
        CALL(v.cpu, KVM_RUN, 0);
        if (v.run->exit_reason == (board ? KVM_EXIT_DEBUG : KVM_EXIT_HLT))
            break;
        require(v.run->exit_reason == KVM_EXIT_IO && v.run->io.count == 1 && v.run->io.size == 1 &&
                    io_count++ < 64,
                "unexpected port boundary");
        uint8_t *data = (uint8_t *)v.run + v.run->io.data_offset;
        int tx = v.run->io.direction == KVM_EXIT_IO_OUT;
        switch (v.run->io.port) {
        case 0x3fb:
            require(tx && *data == 3, "wire must be configured 8N1");
            break;
        case 0x3fd: {
            require(!tx, "LSR is read-only");
            struct pollfd ready = {.fd = wire, .events = POLLIN | POLLOUT};
            if (poll(&ready, 1, 1000) < 0)
                die("PTY readiness");
            *data = (ready.revents & POLLIN ? 1 : 0) | (ready.revents & POLLOUT ? 0x60 : 0);
            break;
        }
        case 0x3f8:
            if (tx) {
                require(outs < sizeof(captured) && write(wire, data, 1) == 1, "wire write");
                require(read(peer, captured + outs, 1) == 1, "wire capture");
                outs++;
            } else {
                require(ins++ == 0 && read(wire, data, 1) == 1, "wire read");
            }
            break;
        default:
            require(0, "guest selected a different physical port");
        }
    }
    require(ins == 1 && outs == 2, "guest wire protocol did not complete");
    CALL(v.cpu, KVM_GET_REGS, &r);
    printf("%" PRIx64 " %" PRIx64 " %02x%02x %u\n", (uint64_t)r.rip, (uint64_t)r.rbx, captured[0],
           captured[1], io_count);
    if (board) {
        struct kvm_pit_state2 p; CALL(vm, KVM_GET_PIT2, &p);
        struct kvm_irqchip c = {.chip_id = KVM_IRQCHIP_PIC_MASTER}; CALL(vm,KVM_GET_IRQCHIP,&c);
        require(r.rip == hex(argv[5]) && v.bytes > 0x18004, "did not reach the board halt");
        printf("%x %x %x\n", p.channels[0].count, c.chip.pic.imr, v.ram[0x18004]);
    }
    return 0;
}
