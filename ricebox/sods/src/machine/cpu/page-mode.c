#include "core.h"
#include "page-mode.h"
struct cpu_paging machine_format;
// Intel SDM Vol.3, “Loading PDPTEs into the processor”: unlike IA-32e,
// protected-mode PAE takes four PDPTEs at CR load time, not on each walk.
// Validate every present entry before replacing even one of the old registers.
int cpu_load_root(uint64_t cr3, enum walk_format format, unsigned nx) {
    struct cpu_paging next = {.format = format, .nx = !!nx};
    if (format == PAE_PAGES) {
        const uint8_t *p = machine_ram_span((uint32_t)cr3 & ~UINT32_C(31), 32);
        if (!p) {
            (void)machine_bus_stop();
            return 1;
        }
        const uint64_t reserved = ~(machine_ram_address_mask() | UINT64_C(0xe19));
        for (unsigned i = 0; i < 4; i++) {
            uint64_t x;
            __builtin_memcpy(&x, p + 8 * i, 8);
            if ((x & 1) && (x & reserved))
                return fail(13, 0);
            next.pdpte[i] = x;
        }
    }
    if (!machine_select_page_root(cr3 & ~UINT64_C(4095)))
        return fail(13, 0);
    machine_format = next;
    return 0;
}
void cpu_set_xd(unsigned nx) {
    machine_format.nx = !!nx;
    // Changing EFER.NXE flushes cached permissions; PAE PDPTE registers do not
    // reload just because WRMSR changed a permission bit.
    (void)machine_select_page_root(cpu.cr3 & ~UINT64_C(4095));
}
