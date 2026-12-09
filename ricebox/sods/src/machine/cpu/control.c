#include "core.h"
#include "dependencies.h"
#include "page-mode.h"
static enum walk_format paging_mode(uint64_t efer, uint64_t cr4) {
    return efer & EFER_LME ? IA32E_PAGES : cr4 & CR4_PAE ? PAE_PAGES : LEGACY_PAGES;
}

MACHINE_PORT("readCr") uint64_t read_cr(unsigned id) {
    if (cpl()) {
        fail(13, 0);
        return 0;
    }
    switch (id) {
    case 0:
        return cpu.cr0;
    case 2:
        return cpu.cr2;
    case 3:
        return cpu.cr3;
    case 4:
        return cpu.cr4;
    case 8:
        unsupported();
        return 0;
    default:
        fail(6, 0);
        return 0;
    }
}
MACHINE_PORT("writeCr") int write_cr(unsigned id, uint64_t v) {
    if (cpl())
        return fail(13, 0);
    switch (id) {
    case 2:
        cpu.cr2 = v;
        return 0;
    case 3:
        if (v & ~(machine_ram_address_mask() | UINT64_C(4095)))
            return fail(13, 0);
        if ((cpu.cr0 & CR0_PG) && cpu_load_root(v, paging_mode(cpu.efer, cpu.cr4), cpu.efer & EFER_NXE))
            return 1;
        cpu.cr3 = v;
        code_change_context();
        return 0;
    case 4:
        if ((cpu.efer & EFER_LMA) && !(v & CR4_PAE))
            return fail(13, 0);
        if (v & ~UINT64_C(0x20))
            return unsupported(); // no undeclared paging/mode feature
        if (v != cpu.cr4) {
            if ((cpu.cr0 & CR0_PG) &&
                cpu_load_root(cpu.cr3, paging_mode(cpu.efer, v), cpu.efer & EFER_NXE))
                return 1;
            cpu.cr4 = v;
            code_change_context();
        }
        return 0;
    case 0: {
        if (v >> 32 || ((v & (1u << 29)) && !(v & (1u << 30))) || ((v & CR0_PG) && !(v & CR0_PE)))
            return fail(13, 0);
        if ((v & (1u << 18)) && (cpu.flags & (1u << 18)))
            return unsupported();
        if (!(v & CR0_PE))
            return unsupported(); // the boot API starts after real mode
        if ((v & CR0_PG) && !(cpu.cr0 & CR0_PG)) {
            if ((cpu.efer & EFER_LME) && !(cpu.cr4 & CR4_PAE))
                return fail(13, 0);
            if (cpu_load_root(cpu.cr3, paging_mode(cpu.efer, cpu.cr4), cpu.efer & EFER_NXE))
                return 1;
            if (cpu.efer & EFER_LME)
                cpu.efer |= EFER_LMA;
        } else if (!(v & CR0_PG) && (cpu.cr0 & CR0_PG)) {
            if (long_code())
                return fail(13, 0);
            cpu.efer &= ~(uint64_t)EFER_LMA;
        } else if ((v & cpu.cr0 & CR0_PG) && (cpu.cr4 & CR4_PAE) && !(cpu.efer & EFER_LME) &&
                   ((v ^ cpu.cr0) & UINT64_C(0x60000000))) {
            if (cpu_load_root(cpu.cr3, PAE_PAGES, cpu.efer & EFER_NXE))
                return 1;
        }
        const uint64_t next = (v & UINT64_C(0xe005003f)) | 16;
        if (next != cpu.cr0) {
            cpu.cr0 = next;
            code_change_context();
        }
        return 0;
    }
    case 8:
        return unsupported(); // APIC task-priority policy is not present
    default:
        return fail(6, 0);
    }
}
MACHINE_PORT("readMsr") int read_msr(void) {
    if (cpl())
        return fail(13, 0);
    uint64_t val;
    switch ((uint32_t)cpu.gpr[1]) {
    case 0xc0000080:
        val = cpu.efer;
        break;
    case 0xc0000081:
        val = cpu.star;
        break;
    case 0xc0000082:
        val = cpu.lstar;
        break;
    case 0xc0000083:
        val = cpu.cstar;
        break;
    case 0xc0000084:
        val = cpu.fmask;
        break;
    case 0xc0000100:
        val = cpu.seg[FS].base;
        break;
    case 0xc0000101:
        val = cpu.seg[GS].base;
        break;
    case 0xc0000102:
        val = cpu.kernel_gs;
        break;
    default:
        return fail(13, 0);
    }
    cpu.gpr[0] = (uint32_t)val;
    cpu.gpr[2] = (uint32_t)(val >> 32);
    return 0;
}
MACHINE_PORT("writeMsr") int write_msr(void) {
    if (cpl())
        return fail(13, 0);
    const uint64_t v = (uint32_t)cpu.gpr[0] | ((uint64_t)(uint32_t)cpu.gpr[2] << 32);
    switch ((uint32_t)cpu.gpr[1]) {
    case 0xc0000080:
        if (v & ~(uint64_t)(1 | EFER_LME | EFER_LMA | EFER_NXE))
            return fail(13, 0);
        if ((cpu.cr0 & CR0_PG) && ((cpu.efer ^ v) & EFER_LME))
            return fail(13, 0);
        if ((cpu.cr0 & CR0_PG) && ((cpu.efer ^ v) & EFER_NXE))
            cpu_set_xd(v & EFER_NXE);
        cpu.efer = (cpu.efer & EFER_LMA) | (v & (1 | EFER_LME | EFER_NXE));
        code_change_context();
        return 0;
    case 0xc0000081:
        cpu.star = v;
        return 0;
    case 0xc0000082:
    case 0xc0000083:
        if (!machine_canonical(v))
            return fail(13, 0);
        if ((uint32_t)cpu.gpr[1] == 0xc0000082)
            cpu.lstar = v;
        else
            cpu.cstar = v;
        return 0;
    case 0xc0000084:
        cpu.fmask = (uint32_t)v;
        return 0;
    case 0xc0000100:
    case 0xc0000101:
    case 0xc0000102:
        if (!machine_canonical(v))
            return fail(13, 0);
        if ((uint32_t)cpu.gpr[1] == 0xc0000100)
            cpu.seg[FS].base = v;
        else if ((uint32_t)cpu.gpr[1] == 0xc0000101)
            cpu.seg[GS].base = v;
        else
            cpu.kernel_gs = v;
        return 0;
    default:
        return fail(13, 0);
    }
}
MACHINE_PORT("swapGs") int swap_gs(void) {
    if (!long_code())
        return fail(6, 0);
    if (cpl())
        return fail(13, 0);
    uint64_t was = cpu.seg[GS].base;
    cpu.seg[GS].base = cpu.kernel_gs;
    cpu.kernel_gs = was;
    return 0;
}
MACHINE_PORT("cpuId") void cpu_id(void) {
    const uint32_t leaf = (uint32_t)cpu.gpr[0];
    uint32_t a = 0, b = 0, c = 0, d = 0;
    switch (leaf) {
    case 0:
        a = 1;
        b = 0x73646f53;
        d = 0x65726f43;
        c = 0x6d736157;
        break; // "SodsCoreWasm", virtual, not host
    case 1:
        d = (1u << 5) | (1u << 6);
        break; // MSR and PAE path into IA-32e
    case 0x80000000:
        a = 0x80000008;
        break;
    case 0x80000001:
        d = (1u << 11) | (1u << 20) | (1u << 26) | (1u << 29);
        break; // SYSCALL/SYSRET, NX, 1 GiB leaves, long mode
    case 0x80000008:
        a = (64u - __builtin_clzll(machine_ram_address_mask())) | (48u << 8);
        break;
    }
    cpu.gpr[0] = a;
    cpu.gpr[3] = b;
    cpu.gpr[1] = c;
    cpu.gpr[2] = d;
}

// CPU transitions only: these do not interpret a service number or run host OS
// services. The selected guest instruction pointer runs exactly like any other.
static struct segment system_seg(uint16_t sel, int code, unsigned level, int wide) {
    return (struct segment){
        .base = 0,
        .limit = UINT32_MAX,
        .selector = (uint16_t)((sel & ~3u) | level),
        .attr = (uint16_t)((code && wide ? 0xa000 : 0xc000) | 0x90 | (level << 5) | (code ? 11 : 3))};
}
MACHINE_PORT("systemCall") int system_call(uint64_t next) {
    if (!(cpu.efer & 1) || !(cpu.efer & EFER_LMA))
        return fail(6, 0);
    if (!long_code())
        return fail(6, 0); // Intel-style long-mode-only instruction
    const uint16_t selector = (uint16_t)(cpu.star >> 32) & ~3u;
    cpu.gpr[1] = next;
    cpu.gpr[11] = cpu.flags & ~UINT64_C(0x10000);
    cpu.flags = (cpu.gpr[11] & ~cpu.fmask) | 2;
    cpu.seg[CS] = system_seg(selector, 1, 0, 1);
    cpu.seg[SS] = system_seg(selector + 8, 0, 0, 0);
    cpu.rip = cpu.lstar;
    return 0;
}
MACHINE_PORT("systemReturn") int system_return(unsigned wide) {
    if (!(cpu.efer & 1) || !(cpu.efer & EFER_LMA))
        return fail(6, 0);
    if (!long_code())
        return fail(6, 0);
    if (cpl())
        return fail(13, 0);
    uint64_t dest = wide ? cpu.gpr[1] : (uint32_t)cpu.gpr[1];
    if (wide && !machine_canonical(dest))
        return fail(13, 0);
    const uint64_t flags = (cpu.gpr[11] & UINT64_C(0x3c7fd7)) | 2;
    if (!flags_supported(flags))
        return unsupported();
    const uint16_t selector = (uint16_t)(cpu.star >> 48);
    cpu.seg[CS] = system_seg(selector + (wide ? 16 : 0), 1, 3, wide);
    cpu.seg[SS] = system_seg(selector + 8, 0, 3, 0);
    cpu.flags = flags;
    cpu.rip = dest;
    return 0;
}
