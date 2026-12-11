/*
 * Independent Linux/KVM oracle for the pinned diskless serial boot. No Sods
 * product code. KVM runs the vCPU/PIC/PIT; only COM1 transports bytes to/from
 * stdio. Unprovided devices do not receive backing or a successful request.
 */
#include "../kvm-vcpu.h"
#include <pthread.h>
#include <signal.h>
#include <sys/prctl.h>

struct uart {
    pthread_mutex_t mu;
    pthread_cond_t space;
    int vm, wire, reported;
    unsigned base, irq;
    uint8_t data, rx, ier, lcr, mcr, scr, dll, dlm, fifo, tx_edge;
};
static struct uart u = {.mu = PTHREAD_MUTEX_INITIALIZER, .space = PTHREAD_COND_INITIALIZER};

static unsigned cause(void) { // guest IIR priority under the UART mutex
    if (u.rx && (u.ier & 1))
        return 4;
    if (u.tx_edge && (u.ier & 2))
        return 2;
    return 1;
}
static void wire(void) {
    int high = (u.mcr & 8) && cause() != 1;
    if (high == u.wire)
        return;
    struct kvm_irq_level irq = {.irq = u.irq, .level = (unsigned)high};
    CALL(u.vm, KVM_IRQ_LINE, &irq);
    u.wire = high;
}
static uint8_t get_byte(unsigned r) {
    switch (r) {
    case 0:
        if (u.lcr & 128)
            return u.dll;
        if (u.rx) {
            u.rx = 0;
            pthread_cond_signal(&u.space);
        }
        return u.data;
    case 1:
        return u.lcr & 128 ? u.dlm : u.ier;
    case 2: {
        unsigned c = cause();
        if (c == 2)
            u.tx_edge = 0;
        return c | (u.fifo ? 0xc0 : 0);
    }
    case 3:
        return u.lcr;
    case 4:
        return u.mcr;
    case 5:
        return 0x60 | !!u.rx; // output drained to a raw pipe
    case 6:                   // Loopback maps guest output pins back to the corresponding inputs.
        if (u.mcr & 16)
            return ((u.mcr & 2) << 3) | ((u.mcr & 1) << 5) | ((u.mcr & 12) << 4);
        return 0xb0; // CTS/DSR/DCD on the attached serial wire
    case 7:
        return u.scr;
    default:
        return 0xff;
    }
}
static void put_byte(unsigned r, uint8_t v) {
    switch (r) {
    case 0:
        if (u.lcr & 128) {
            u.dll = v;
            break;
        }
        if (u.mcr & 16) {
            u.data = v;
            u.rx = 1;
        } else {
            if (write(STDOUT_FILENO, &v, 1) != 1)
                die("serial stdout");
            unsigned divisor = u.dll | ((unsigned)u.dlm << 8);
            if (!u.reported && divisor && (u.lcr & 63) == 3) {
                fprintf(stderr, "UART %x %u %u %u\n", u.base, u.irq, divisor, u.lcr & 63);
                u.reported = 1;
            }
        }
        u.tx_edge = 1;
        break;
    case 1:
        if (u.lcr & 128)
            u.dlm = v;
        else {
            if ((v & 2) && !(u.ier & 2))
                u.tx_edge = 1;
            u.ier = v & 15;
        }
        break;
    case 2:
        u.fifo = v & 1;
        if (v & 2) {
            u.rx = 0;
            pthread_cond_signal(&u.space);
        }
        if (v & 4)
            u.tx_edge = 1;
        break;
    case 3:
        u.lcr = v;
        break;
    case 4:
        u.mcr = v & 31;
        break;
    case 7:
        u.scr = v;
        break;
    }
}
static void *serial_input(void *unused) {
    (void)unused;
    uint8_t v;
    for (;;) {
        ssize_t n = read(STDIN_FILENO, &v, 1);
        if (n < 0 && errno == EINTR)
            continue;
        if (n <= 0)
            return NULL;
        pthread_mutex_lock(&u.mu);
        while (u.rx)
            pthread_cond_wait(&u.space, &u.mu);
        u.data = v;
        u.rx = 1;
        wire();
        pthread_mutex_unlock(&u.mu);
    }
}
int main(int argc, char **argv) {
    (void)make_witness;
    (void)exception_error;
    require(argc == 9, "usage: kvm-debian-reference RAM ENTRY GDT BOOT_PARAMS PA_BITS UART_BASE IRQ PARENT_PID");
    if (prctl(PR_SET_PDEATHSIG, SIGKILL) < 0)
        die("reference parent lifetime");
    require((uint64_t)getppid() == hex(argv[8]), "reference supervisor already retired");
    unsigned configured_bits = hex(argv[5]);
    u.base = hex(argv[6]);
    u.irq = hex(argv[7]);
    require(configured_bits >= 36 && configured_bits <= 52 && u.base <= 0xfff8 && u.irq > 0 && u.irq < 16 &&
                u.irq != 2,
            "board profile");
    unsigned bits, huge;
    int k = open_kvm(), vm = CALL(k, KVM_CREATE_VM, 0);
    require(CALL(k, KVM_CHECK_EXTENSION, KVM_CAP_IRQCHIP) > 0 &&
                CALL(k, KVM_CHECK_EXTENSION, KVM_CAP_PIT2) > 0,
            "requires real in-kernel PIC and PIT");
    CALL(vm, KVM_CREATE_IRQCHIP, 0);
    struct kvm_pit_config pit = {0};
    CALL(vm, KVM_CREATE_PIT2, &pit);
    struct kvm_cpuid2 *cpu = supported(k, &bits, &huge);
    require(bits >= configured_bits, "host cannot supply requested physical address width");
    // The reference can execute Linux's required real ISA. Its physical and
    // canonical address widths still match this board, with no LA57.
    for (unsigned i = 0; i < cpu->nent; ++i) {
        struct kvm_cpuid_entry2 *e = &cpu->entries[i];
        if (e->function == 0x80000008)
            e->eax = (e->eax & ~0xffffu) | (48u << 8) | configured_bits;
        if (e->function == 7 && !e->index)
            e->ecx &= ~(1u << 16);
    }
    struct witness v = witness_on_vm(k, vm, cpu, argv[1]);
    struct kvm_sregs s;
    CALL(v.cpu, KVM_GET_SREGS, &s);
    s.cs = segment(1, 0);
    s.cs.selector = 16;
    s.cs.db = 1;
    s.cs.l = 0;
    s.ds = segment(0, 0);
    s.ds.selector = 24;
    s.es = s.ss = s.fs = s.gs = s.ds;
    s.cr0 = 0x11;
    s.cr2 = s.cr3 = s.cr4 = s.efer = 0;
    s.gdt.base = hex(argv[3]);
    s.gdt.limit = 31;
    s.idt.base = s.idt.limit = 0;
    CALL(v.cpu, KVM_SET_SREGS, &s);
    struct kvm_regs r = {.rsi = hex(argv[4]), .rip = hex(argv[2]), .rflags = 2};
    CALL(v.cpu, KVM_SET_REGS, &r);
    u.vm = vm;
    pthread_t thread;
    require(!pthread_create(&thread, NULL, serial_input, NULL), "create serial receiver");
    for (;;) {
        CALL(v.cpu, KVM_RUN, 0);
        if (v.run->exit_reason != KVM_EXIT_IO) {
            CALL(v.cpu, KVM_GET_REGS, &r);
            fprintf(stderr, "unserved KVM exit %u, guest RIP 0x%" PRIx64 "\n", v.run->exit_reason,
                    (uint64_t)r.rip);
            return 1;
        }
        unsigned port = v.run->io.port, width = v.run->io.size, count = v.run->io.count;
        int input = v.run->io.direction == KVM_EXIT_IO_IN;
        uint8_t *data = (uint8_t *)v.run + v.run->io.data_offset;
        if (port < u.base || port > u.base + 7 || width != 1) {
            if (input)
                memset(data, 0xff, (size_t)count * width); // absence on the independent PC bus
            continue;
        }
        pthread_mutex_lock(&u.mu);
        for (unsigned i = 0; i < count; i++) {
            if (input)
                data[i] = get_byte(port - u.base);
            else
                put_byte(port - u.base, data[i]);
            wire();
        }
        pthread_mutex_unlock(&u.mu);
    }
}
