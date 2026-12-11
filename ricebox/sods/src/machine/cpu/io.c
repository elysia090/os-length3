/* IN/OUT privilege and register semantics are x86 CPU responsibilities.
   Ports address guest-owned legacy chips, never host devices or host I/O. */
#include "core.h"
#include "../legacy/legacy.h"
#include "../devices/ports.h"
// The same closed, side-effect-free decoder serves actual guest IN/OUT and
// board inspection. Peripheral handlers below it see only their own ports.
enum owner { UNOWNED, PIC, PIT, COM1 };
MACHINE_PORT("ioOwner") unsigned io_owner(unsigned port) {
    if (uart_enabled && port >= 0x3f8 && port <= 0x3ff)
        return COM1;
    if (legacy_enabled) {
        switch (port) {
        case 0x20: case 0x21: case 0xa0: case 0xa1: return PIC;
        case 0x40: case 0x43: return PIT;
        }
    }
    return UNOWNED;
}
static int apply_port(unsigned write, unsigned port) {
    if (cpl() > ((cpu.flags >> 12) & 3)) {
        if (!(cpu.tr.attr & 128) || cpu.tr.limit < 103)
            return fail(13, 0);
        const unsigned base = (unsigned)system_read(cpu.tr.base + 102, 2);
        if (cpu.status)
            return 1;
        const unsigned off = base + (port >> 3);
        if (off + 1 > cpu.tr.limit)
            return fail(13, 0);
        const unsigned bits = (unsigned)system_read(cpu.tr.base + off, 2);
        if (cpu.status)
            return 1;
        if (bits & (1u << (port & 7)))
            return fail(13, 0);
    }
    if (legacy_enabled)
        clock_sync_prefix();
    uint8_t v = (uint8_t)cpu.gpr[0];
    int ok;
    switch (io_owner(port)) {
    case COM1: ok = uart_port(write, port, &v); break;
    case PIC: ok = pic_port(write, port, &v); break;
    case PIT: ok = pit_port(write, port, &v); break;
    default: ok = 0; break;
    }
    if (!ok)
        return cpu.status == CORE_DEVICE_LIMIT ? 1 : unsupported();
    if (!write)
        reg_write(0, 8, v);
    return 0;
}

MACHINE_PORT("legacyPort") void legacy_port(unsigned write, unsigned port, uint64_t next) {
    // A fully accepted OUT retires even when wire completion needs an owner.
    // A denied port or fault reading a TSS does not advance the guest RIP.
    if (!apply_port(write, port))
        cpu.rip = next;
}
