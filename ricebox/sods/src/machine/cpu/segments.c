#include "core.h"

int descriptor_read(uint16_t selector, struct segment *d) {
    if (selector & 4)
        return unsupported(); // no LDT in this direct-boot profile
    const unsigned index = selector & ~7u;
    if (!index || index + 7u > cpu.gdt.limit)
        return fail(13, index);
    const uint64_t x = system_read(cpu.gdt.base + index, 8);
    if (cpu.status)
        return 1;
    const unsigned a = ((x >> 40) & 255) | ((x >> 40) & 0xf000);
    const uint32_t low = (x & 65535) | ((x >> 32) & 0xf0000);
    *d = (struct segment){(uint32_t)(((x >> 16) & 0xffffff) | ((x >> 32) & 0xff000000)),
                          (a & 0x8000) ? (low << 12) | 4095 : low, selector, (uint16_t)a};
    return 0;
}
MACHINE_PORT("loadSeg") int load_seg(unsigned id, uint64_t value) {
    const uint16_t sel = (uint16_t)value;
    const unsigned index = sel & ~3u;
    if (id >= 6 || id == CS)
        return fail(6, 0);
    if (!index) {
        if (id == SS && (!long_code() || cpl() == 3 || (sel & 3) != cpl()))
            return fail(13, 0);
        cpu.seg[id] = (struct segment){.selector = sel};
        if (id == SS)
            block_after(BLOCK_SS);
        return 0;
    }
    struct segment d;
    if (descriptor_read(sel, &d))
        return 1;
    const unsigned a = d.attr, dpl = (a >> 5) & 3, level = cpl();
    if (!(a & 16) || (id == SS ? ((a & 8) || !(a & 2) || dpl != level || (sel & 3) != level)
                               : ((a & 8) && !(a & 2)) ||
                                     (!((a & 8) && (a & 4)) && (level > dpl || (sel & 3) > dpl))))
        return fail(13, index);
    if (!(a & 128))
        return fail(id == SS ? 12 : 11, index);
    if (id == SS && !long_code() && !(a & 0x4000))
        return unsupported(); // no 16-bit stack address size
    if ((a & 4) && !(a & 8))
        return unsupported(); // expand-down
    if (!(a & 1)) {
        if (system_write(cpu.gdt.base + (sel & ~7u) + 5, 1, (uint8_t)a | 1))
            return 1;
        d.attr |= 1;
    }
    cpu.seg[id] = d;
    if (id == SS)
        block_after(BLOCK_SS);
    return 0;
}
MACHINE_PORT("farJump") int far_jump(unsigned sel, uint64_t off) {
    struct segment d;
    if (descriptor_read((uint16_t)sel, &d))
        return 1;
    const unsigned a = d.attr, index = sel & ~3u, level = cpl();
    if (!(a & 16) || !(a & 8) ||
        ((a & 4) ? ((a >> 5) & 3) > level : (((a >> 5) & 3) != level || (sel & 3) > level)))
        return fail(13, index);
    if (!(a & 128))
        return fail(11, index);
    if ((a & 0x6000) == 0x6000)
        return fail(13, index);
    if (!(a & 0x4000) && (!(cpu.efer & EFER_LMA) || !(a & 0x2000)))
        return unsupported(); // 16-bit code
    if ((a & 0x2000) ? !machine_canonical(off) : (off > d.limit))
        return fail(13, 0);
    if (!(a & 1)) {
        if (system_write(cpu.gdt.base + (sel & ~7u) + 5, 1, (uint8_t)a | 1))
            return 1;
        d.attr |= 1;
    }
    d.selector = (sel & ~3u) | level;
    cpu.seg[CS] = d;
    cpu.rip = off;
    return 0;
}
MACHINE_PORT("loadTable") int load_table(unsigned id, unsigned seg, uint64_t off) {
    if (cpl())
        return fail(13, 0);
    const unsigned n = long_code() ? 8 : 4;
    uint64_t va;
    if (linear_address(seg, off, n + 2, 0, &va))
        return 1;
    const uint16_t lim = (uint16_t)mem_read(va, 2, seg);
    if (cpu.status)
        return 1;
    const uint64_t base = mem_read(va + 2, n, seg);
    if (cpu.status)
        return 1;
    if (long_code() && !machine_canonical(base))
        return fail(13, 0);
    *(id ? &cpu.idt : &cpu.gdt) = (struct descriptor_table){base, lim};
    return 0;
}
MACHINE_PORT("needSupervisor") int need_supervisor(void) {
    return cpl() ? fail(13, 0) : 0;
}
MACHINE_PORT("loadTask") int load_task(uint64_t value) {
    unsigned sel = (uint16_t)value, index = sel & ~3u;
    if (cpl())
        return fail(13, 0);
    if (sel & 4)
        return fail(13, index);
    struct segment d;
    if (descriptor_read(sel, &d))
        return 1;
    if ((d.attr & 31) != 9)
        return fail(13, index); // available 32/64-bit TSS only
    if (!(d.attr & 128))
        return fail(11, index);
    const uint64_t at = cpu.gdt.base + (sel & ~7u);
    if (cpu.efer & EFER_LMA) {
        if ((sel & ~7u) + 15u > cpu.gdt.limit)
            return fail(13, index);
        uint64_t high = system_read(at + 8, 8);
        if (cpu.status)
            return 1;
        if (high >> 32)
            return fail(13, index);
        d.base |= high << 32;
        if (!machine_canonical(d.base))
            return fail(13, index);
    }
    // The CPU owns a hidden descriptor cache. The guest owns the busy bit in its GDT.
    if (system_write(at + 5, 1, (uint8_t)d.attr | 2))
        return 1;
    d.attr |= 2;
    cpu.tr = d;
    return 0;
}
MACHINE_PORT("taskValue") uint64_t task_value(unsigned field) {
    return field == 0   ? cpu.tr.selector
           : field == 1 ? cpu.tr.base
           : field == 2 ? cpu.tr.limit
           : field == 3 ? cpu.tr.attr
                        : 0;
}
MACHINE_PORT("invlpg") int invlpg(unsigned seg, uint64_t off) {
    if (cpl())
        return fail(13, 0);
    uint64_t va;
    if (long_code()) {
        va = off + ((seg == FS || seg == GS) ? cpu.seg[seg].base : 0);
        if (!machine_canonical(va))
            return 0; // architectural INVLPG no-op
    } else if (linear_address(seg, off, 1, 0, &va))
        return 1;
    if (cpu.cr0 & CR0_PG)
        (void)machine_invalidate_linear(va);
    return 0;
}
