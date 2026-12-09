// A string element is the architectural commit unit. One invocation accepts
// only spans proved by one translation on each side, at most one 4-KiB page.
// Unaligned split elements instead use the existing whole-scalar fault path.
#include "core.h"
#include "writes.h"
#include "../legacy/legacy.h"

struct grant {
    uint8_t *p; /* current element, even when walking back */
    uint64_t va;
    unsigned count; /* zero means this single element needs the split path */
};
static uint64_t grants, batches;
static unsigned minimum(unsigned a, unsigned b) {
    return a < b ? a : b;
}

static int grant(unsigned seg, uint64_t off, unsigned width, int back, int addr32, int write,
                 struct grant *r) {
    if (linear_address(seg, off, width, write, &r->va))
        return 1;
    const unsigned low = r->va & 4095u;
    if (low > 4096u - width) {
        r->count = 0;
        return 0;
    }
    unsigned n = back ? low / width + 1 : (4096u - low) / width;
    if (addr32 || !long_code()) {
        const uint32_t p = (uint32_t)off;
        uint64_t more =
            back ? p
                 : (uint64_t)(!long_code() ? cpu.seg[seg].limit - (uint32_t)(width - 1) : UINT32_MAX) -
                       p;
        if (more / width < n - 1)
            n = (unsigned)(more / width) + 1;
    }
    const unsigned a = (write ? ACCESS_WRITE : 0) | (cpl() == 3 ? ACCESS_USER : 0) |
                       ((cpu.cr0 & CR0_WP) ? ACCESS_WP : 0);
    uint64_t pa = r->va;
    if (cpu.cr0 & CR0_PG) {
        struct resolved s;
        const int st = machine_resolve(r->va, a, &s);
        if (st)
            return mmu_error(machine_report_resolution(st, r->va, a));
        pa = s.gpa;
    }
    const unsigned before = back ? (n - 1) * width : 0;
    uint8_t *const p = machine_ram_span(pa - before, n * width);
    if (!p) {
        (void)machine_bus_stop();
        return 1;
    }
    r->count = n;
    r->p = p + before;
    ++grants;
    return 0;
}
static uint64_t load_element(const uint8_t *p, unsigned width) {
    uint64_t v = 0;
    __builtin_memcpy(&v, p, width);
    return v;
}
static void store_element(uint8_t *p, unsigned width, uint64_t v) {
    __builtin_memcpy(p, &v, width);
}
static void fill(uint8_t *d, unsigned count, unsigned width, uint64_t word) {
    const unsigned size = count * width;
    if (width == 1) {
        __builtin_memset(d, (uint8_t)word, size);
        return;
    }
    store_element(d, width, word);
    // Double the verified pattern. Each copied source and destination is disjoint.
    for (unsigned at = width; at < size;) {
        const unsigned n = minimum(at, size - at);
        __builtin_memcpy(d + at, d, n);
        at += n;
    }
}
static void move(uint8_t *d, uint8_t *s, unsigned count, unsigned width, int back) {
    const unsigned size = count * width, delta = back ? size - width : 0;
    uint8_t *d0 = d - delta, *s0 = s - delta;
    // Aliasing is physical: two different VAs may describe the same bytes.
    const uintptr_t dp = (uintptr_t)d0, sp = (uintptr_t)s0;
    if (back ? !(dp < sp && sp - dp < size) : !(sp < dp && dp - sp < size)) {
        __builtin_memmove(d0, s0, size);
        return;
    }
    for (unsigned i = 0; i < count; i++) {
        unsigned pos = back ? (count - 1 - i) * width : i * width;
        store_element(d0 + pos, width, load_element(s0 + pos, width));
    }
}
static void transfer(int copy, unsigned width, int addr32, unsigned seg, int rep, uint64_t next) {
    uint64_t count = rep ? (addr32 ? (uint32_t)cpu.gpr[1] : cpu.gpr[1]) : 1;
    const uint64_t si = addr32 ? (uint32_t)cpu.gpr[6] : cpu.gpr[6],
                   di = addr32 ? (uint32_t)cpu.gpr[7] : cpu.gpr[7];
    // 67 REP with an empty ECX clears the upper halves of the registers it
    // owns, without consulting either memory operand (as on native x86).
    if (!count) {
        if (addr32) {
            cpu.gpr[1] = 0;
            cpu.gpr[7] = di;
            if (copy)
                cpu.gpr[6] = si;
        }
        cpu.rip = next;
        return;
    }
    if (legacy_enabled)
        clock_sync_prefix();
    const int back = !!(cpu.flags & 1024);
    struct grant from = {0}, to = {0};
    uint64_t value = cpu.gpr[0];
    if (copy) {
        if (grant(seg, si, width, back, addr32, 0, &from))
            return;
        if (!from.count) {
            value = mem_read(from.va, width, seg);
            if (cpu.status)
                return;
        }
    }
    if (grant(ES, di, width, back, addr32, 1, &to))
        return;
    unsigned n = 1;
    if (!to.count) {
        if (copy && from.count)
            value = load_element(from.p, width);
        if (mem_write(to.va, width, value, ES))
            return;
    } else {
        n = copy ? minimum(to.count, from.count ? from.count : 1) : to.count;
        if (count < n)
            n = (unsigned)count;
        if (legacy_enabled)
            n = clock_elements(n);
        // The interrupt window has architectural meaning between iterations,
        // not after an entire long REP. Never force byte-sized work normally.
        if (cpu.request_window && cpu.shadow && (cpu.flags & 512))
            n = 1;
        uint8_t *d0 = to.p - (back ? (n - 1) * width : 0);
        if (copy && from.count)
            move(to.p, from.p, n, width, back);
        else
            fill(d0, n, width, value);
        MACHINE_COMMITTED(d0, n * width);
    }
    if (legacy_enabled) {
        clock_completed_elements(n);
        cpu.partial_rep = (n != count);
    }
    const uint64_t advance = back ? -(uint64_t)(n * width) : (uint64_t)(n * width);
    if (copy)
        reg_write(6, addr32 ? 32 : 64, si + advance);
    reg_write(7, addr32 ? 32 : 64, di + advance);
    if (rep)
        reg_write(1, addr32 ? 32 : 64, count - n);
    if (n == count)
        cpu.rip = next; // otherwise restart at exactly this REP prefix
    ++batches;
}
MACHINE_PORT("moveString") void move_string(unsigned w, int a, unsigned s, int r, uint64_t next) {
    transfer(1, w, a, s, r, next);
}
MACHINE_PORT("storeString") void store_string(unsigned w, int a, unsigned s, int r, uint64_t next) {
    (void)s;
    transfer(0, w, a, ES, r, next);
}
MACHINE_PORT("stringGrants") uint64_t string_grants(void) {
    return grants;
}
MACHINE_PORT("stringBatches") uint64_t string_batches(void) {
    return batches;
}
