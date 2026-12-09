/* IN/OUT privilege and register semantics are x86 CPU responsibilities.
   Ports address guest-owned legacy chips, never host devices or host I/O. */
#include "core.h"
#include "../legacy/legacy.h"
MACHINE_PORT("legacyPort") int legacy_port(unsigned write, unsigned port) {
    if (!legacy_enabled)
        return unsupported();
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
    clock_sync_prefix();
    uint8_t v = (uint8_t)cpu.gpr[0];
    if (!pic_port(write, port, &v) && !pit_port(write, port, &v))
        return unsupported();
    if (!write)
        reg_write(0, 8, v);
    return 0;
}
