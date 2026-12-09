#include "core.h"
#include "writes.h"
#include "../devices/ports.h"
struct core cpu;

int fail(unsigned vector, unsigned error) {
    cpu.status = CORE_FAULT;
    cpu.vector = vector;
    cpu.error = error;
    return 1;
}
int unsupported(void) {
    cpu.status = CORE_UNSUPPORTED;
    return 1;
}
int machine_bus_stop(void) {
    if (cpu.status != CORE_DEVICE_LIMIT)
        cpu.status = device_page_wait() ? CORE_PAGE : CORE_BUS;
    return 1;
}
int mmu_error(int st) {
    if (st == MACHINE_NO_RAM)
        return machine_bus_stop();
    const unsigned vector = machine_fault_vector();
    if (!vector)
        return unsupported();
    if (vector == 14)
        cpu.cr2 = machine_cr2();
    return fail(vector, machine_fault_error());
}
MACHINE_PORT("seedRange") unsigned seed_range(uint64_t at, unsigned n) {
    return cpu.booted ? 0 : (unsigned)(uintptr_t)machine_ram_span(at, n);
}
MACHINE_PORT("boot32") int boot32(uint64_t entry, uint32_t boot_arg) {
    if (cpu.booted || entry > UINT32_MAX || !machine_physical_ready())
        return 0;
    // Direct protected-mode boot: caches contain flat descriptors, but the
    // guest owns and must install the descriptor tables it wants to use.
    const struct segment data = {0, UINT32_MAX, 16, 0xc093}, code = {0, UINT32_MAX, 8, 0xc09b};
    for (unsigned i = 0; i < 6; i++)
        cpu.seg[i] = data;
    cpu.seg[CS] = code;
    cpu.rip = entry;
    cpu.flags = 2;
    cpu.cr0 = 0x11;
    cpu.gpr[6] = boot_arg;
    cpu.context = 1;
    cpu.booted = 1;
    return 1;
}
MACHINE_PORT("readGpr") uint64_t reg_value(unsigned i) {
    return i < 16 ? cpu.gpr[i] : 0;
}
MACHINE_PORT("writeGpr") void reg_write(unsigned i, unsigned width, uint64_t v) {
    if (i >= 16)
        return;
    if (width == 64)
        cpu.gpr[i] = v;
    else if (width == 32)
        cpu.gpr[i] = (uint32_t)v;
    else if (width == 16)
        cpu.gpr[i] = (cpu.gpr[i] & ~UINT64_C(65535)) | (uint16_t)v;
    else if (width == 8)
        cpu.gpr[i] = (cpu.gpr[i] & ~UINT64_C(255)) | (uint8_t)v;
}
MACHINE_PORT("cpuStatus") unsigned cpu_status(void) {
    return cpu.status;
}
MACHINE_PORT("cpuVector") unsigned cpu_vector(void) {
    return cpu.vector;
}
MACHINE_PORT("cpuError") unsigned cpu_error(void) {
    return cpu.error;
}
MACHINE_PORT("readRip") uint64_t cpu_rip(void) {
    return cpu.rip;
}
MACHINE_PORT("atRip") void at_rip(uint64_t v) {
    cpu.rip = v;
}
MACHINE_PORT("readFlags") uint64_t cpu_flags(void) {
    return cpu.flags;
}
MACHINE_PORT("modeBits") unsigned mode_bits(void) {
    return long_code() ? 64 : 32;
}
MACHINE_PORT("cpuContext") uint64_t cpu_context(void) {
    return cpu.context;
}
MACHINE_PORT("segmentValue") uint64_t seg_value(unsigned s, unsigned field) {
    if (s >= 6)
        return 0;
    return field == 0   ? cpu.seg[s].selector
           : field == 1 ? cpu.seg[s].base
           : field == 2 ? cpu.seg[s].limit
           : field == 3 ? cpu.seg[s].attr
                        : 0;
}
MACHINE_PORT("tableValue") uint64_t table_value(unsigned which, unsigned field) {
    const struct descriptor_table *p = which ? &cpu.idt : &cpu.gdt;
    return field ? p->limit : p->base;
}
MACHINE_PORT("controlValue") uint64_t control_value(unsigned i) {
    return i == 0   ? cpu.cr0
           : i == 2 ? cpu.cr2
           : i == 3 ? cpu.cr3
           : i == 4 ? cpu.cr4
           : i == 8 ? cpu.efer
                    : 0;
}
static uint64_t scalar_load(uint8_t *p, unsigned n) {
    if (n == 1)
        return *p;
    if (n == 2) {
        uint16_t x;
        __builtin_memcpy(&x, p, 2);
        return x;
    }
    if (n == 4) {
        uint32_t x;
        __builtin_memcpy(&x, p, 4);
        return x;
    }
    uint64_t x;
    __builtin_memcpy(&x, p, 8);
    return x;
}
static int data_error(int status, unsigned seg) {
    // The linear memory owner cannot know which x86 segment selected this VA.
    // A noncanonical SS memory operand delivers #SS(0), not the usual #GP(0).
    return status == MACHINE_NONCANONICAL && seg == SS ? fail(12, 0) : mmu_error(status);
}
static uint64_t read_at(uint64_t va, unsigned n, unsigned level, unsigned seg) {
    if (!(cpu.cr0 & CR0_PG)) {
        uint8_t *p = machine_ram_span(va, n);
        if (!p) {
            machine_bus_stop();
            return 0;
        }
        return scalar_load(p, n);
    }
    int st = machine_read_operand(va, n, level);
    if (st) {
        data_error(st, seg);
        return 0;
    }
    return machine_last_value();
}
uint64_t mem_read(uint64_t va, unsigned n, unsigned seg) {
    return read_at(va, n, cpl(), seg);
}
uint64_t system_read(uint64_t va, unsigned n) {
    return read_at(va, n, 0, DS);
}
static int write_at(uint64_t va, unsigned n, uint64_t v, unsigned level, unsigned seg) {
    if (!(cpu.cr0 & CR0_PG)) {
        uint8_t *p = machine_ram_span(va, n);
        if (!p)
            return machine_bus_stop();
        __builtin_memcpy(p, &v, n);
        MACHINE_COMMITTED(p, n);
        return 0;
    }
    int st = machine_write_operand(va, n, level, !!(cpu.cr0 & CR0_WP), v);
    return st ? data_error(st, seg) : 0;
}
int mem_write(uint64_t va, unsigned n, uint64_t v, unsigned seg) {
    return write_at(va, n, v, cpl(), seg);
}
int system_write(uint64_t va, unsigned n, uint64_t v) {
    return write_at(va, n, v, 0, DS);
}
int linear_address(unsigned id, uint64_t off, unsigned n, int write, uint64_t *va) {
    if (id >= 6)
        return unsupported();
    const struct segment *s = &cpu.seg[id];
    if (long_code()) {
        *va = off + (id == FS || id == GS ? s->base : 0);
        return 0;
    }
    const uint32_t pos = (uint32_t)off;
    const unsigned attr = s->attr;
    if (!(attr & 0x80) || (write && ((attr & 8) || !(attr & 2))) || (uint64_t)pos + n - 1 > s->limit)
        return fail(id == SS ? 12 : 13, 0);
    *va = (uint32_t)(s->base + pos);
    return 0;
}
MACHINE_PORT("loadMem") uint64_t load_mem(unsigned seg, uint64_t off, unsigned n) {
    uint64_t va;
    if (linear_address(seg, off, n, 0, &va))
        return 0;
    return mem_read(va, n, seg);
}
MACHINE_PORT("storeMem") int store_mem(unsigned seg, uint64_t off, unsigned n, uint64_t v) {
    uint64_t va;
    if (linear_address(seg, off, n, 1, &va))
        return 1;
    return mem_write(va, n, v, seg);
}
MACHINE_PORT("pushWord") int push_word(unsigned n, uint64_t value) {
    const uint64_t sp = long_code() ? cpu.gpr[4] - n : (uint32_t)(cpu.gpr[4] - n);
    if (store_mem(SS, sp, n, value))
        return 1;
    cpu.gpr[4] = sp;
    return 0;
}
MACHINE_PORT("popWord") uint64_t pop_word(unsigned n) {
    uint64_t v = load_mem(SS, cpu.gpr[4], n);
    if (!cpu.status)
        cpu.gpr[4] = long_code() ? cpu.gpr[4] + n : (uint32_t)(cpu.gpr[4] + n);
    return v;
}
MACHINE_PORT("nearJump") int near_jump(uint64_t target) {
    if (long_code()) {
        if (!machine_canonical(target))
            return fail(13, 0);
    } else if ((uint32_t)target > cpu.seg[CS].limit)
        return fail(13, 0);
    cpu.rip = long_code() ? target : (uint32_t)target;
    return 0;
}
// Same-ring near RET and 32-bit far RET: snapshot the stack and commit
// RSP only after the return address/selector checks succeeded.
MACHINE_PORT("nearOrFarReturn") int near_or_far_return(unsigned n, unsigned far) {
    uint64_t sp = cpu.gpr[4], target = load_mem(SS, sp, n);
    if (cpu.status)
        return 1;
    if (far) {
        uint16_t selector = (uint16_t)load_mem(SS, (uint32_t)(sp + n), n);
        if (cpu.status)
            return 1;
        if ((selector & 3) != cpl())
            return unsupported();
        if (far_jump(selector, target))
            return 1;
    } else if (near_jump(target))
        return 1;
    cpu.gpr[4] = (n == 8) ? sp + n : (uint32_t)(sp + (1u + far) * n);
    return 0;
}
MACHINE_PORT("popFlags") int pop_flags(unsigned n) {
    uint64_t v = load_mem(SS, cpu.gpr[4], n);
    if (cpu.status)
        return 1;
    uint64_t allowed = UINT64_C(0x244dd5); // arithmetic, TF, DF, OF, NT, AC and ID
    if (!cpl())
        allowed |= UINT64_C(3) << 12;
    if (cpl() <= ((cpu.flags >> 12) & 3))
        allowed |= 512;
    if (n == 2)
        allowed &= 65535;
    const uint64_t next = (cpu.flags & ~allowed) | (v & allowed) | 2;
    if (!flags_supported(next))
        return unsupported();
    cpu.flags = next;
    cpu.gpr[4] = long_code() ? cpu.gpr[4] + n : (uint32_t)(cpu.gpr[4] + n);
    return 0;
}
MACHINE_PORT("stopUnsupported") int stop_unsupported(void) {
    return unsupported();
}
MACHINE_PORT("raiseGP") int raise_gp(void) {
    return fail(13, 0);
}
MACHINE_PORT("raiseUD") int raise_ud(void) {
    return fail(6, 0);
}
MACHINE_PORT("haltCpu") int halt_cpu(void) {
    if (cpl())
        return fail(13, 0);
    cpu.status = CORE_HALT;
    return 0;
}
MACHINE_PORT("directionFlag") void direction_flag(unsigned back) {
    cpu.flags = (cpu.flags & ~UINT64_C(1024)) | (back ? 1024 : 0);
}
MACHINE_PORT("interruptFlag") int interrupt_flag(unsigned on) {
    if (cpl() > ((cpu.flags >> 12) & 3))
        return fail(13, 0);
    if (on && !(cpu.flags & 512))
        block_after(BLOCK_STI);
    cpu.flags = (cpu.flags & ~UINT64_C(512)) | (on ? 512 : 0);
    return 0;
}
