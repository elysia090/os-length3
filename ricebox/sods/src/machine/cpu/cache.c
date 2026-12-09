// Cache authority belongs to this machine. The JS linker owns opaque handles,
// not x86 addresses, page numbers, segment state or a second cache index.
#include "core.h"
#include "cache.h"
#include "dependencies.h"

struct unit {
    uint64_t ip, context, base;
    uint32_t limit, access;
};
static struct unit units[CODE_SLOTS],candidate;
static uint8_t unit_clock[CODE_SETS];
static uint64_t hits, linked, dispatches, slot_evictions;
static unsigned table_base;
static unsigned unit_set(uint64_t ip) {
    return (unsigned)(ip ^ (ip >> 8) ^ (ip >> 17) ^ (ip >> 33)) & (CODE_SETS - 1);
}
static uint32_t code_access(void) {
    return ((unsigned)cpu.seg[CS].attr << 3) | (!!cpu.shadow << 2) | cpl();
}
static int same_context(const struct unit *u) {
    return u->ip == cpu.rip && u->context == cpu.context && u->base == cpu.seg[CS].base &&
           u->limit == cpu.seg[CS].limit && u->access == code_access();
}
void begin_unit(uint64_t ip, uint64_t context) {
    code_begin();
    candidate = (struct unit){.ip = ip,
                              .context = context,
                              .base = cpu.seg[CS].base,
                              .limit = cpu.seg[CS].limit,
                              .access = code_access()};
}
static unsigned find_unit(void) {
    unsigned base = unit_set(cpu.rip) * CODE_WAYS;
    for (unsigned i = base; i < base + CODE_WAYS; i++)
        if (code_live(i) && same_context(&units[i])) {
            hits++;
            return i + 1;
        }
    return 0;
}
MACHINE_PORT("installUnit") unsigned install_unit(void) {
    if (!same_context(&candidate) || !code_live(CODE_PENDING)) {
        code_forget(CODE_PENDING);
        return 0;
    }
    const unsigned set = unit_set(cpu.rip), base = set * CODE_WAYS;
    unsigned i = base;
    for (; i < base + CODE_WAYS; i++)
        if (!code_live(i) || same_context(&units[i]))
            break;
    if (i == base + CODE_WAYS) {
        i = base + (unit_clock[set]++ & (CODE_WAYS - 1));
        slot_evictions++;
    }
    code_publish(i);
    units[i] = candidate;
    linked++;
    return i + 1;
}
MACHINE_PORT("unitCapacity") unsigned unit_capacity(void) {
    return CODE_SETS * CODE_WAYS;
}
MACHINE_PORT("bindUnitTable") int bind_unit_table(unsigned first) {
    if (table_base || !first || first > UINT32_MAX - CODE_SETS * CODE_WAYS)
        return 0;
    table_base = first;
    return 1;
}
// Warm control is entirely Wasm: resolve an opaque checked slot and invoke the
// linked generated Wasm function. Only a real miss, stop, or budget reaches JS.
MACHINE_PORT("dispatchUnits") unsigned dispatch_units(unsigned budget) {
    if (!table_base || !cpu.booted)
        return 0;
    unsigned executed = 0;
    dispatches++;
    while (!cpu.status) {
        if (cpu.request_window && (cpu.flags & 512) && !cpu.shadow) {
            cpu.status = CORE_WINDOW;
            break;
        }
        if (executed == budget)
            break;
        const unsigned id = find_unit();
        if (!id)
            break;
        ((void (*)(void))(uintptr_t)(table_base + id - 1))();
        if (cpu.shadow || cpu.next_shadow) {
            if (!cpu.status || cpu.status == CORE_HALT)
                cpu.shadow = cpu.next_shadow;
            cpu.next_shadow = 0;
        }
        ++executed;
    }
    return executed;
}
// The host requests an observable boundary, not an emulated external IRQ.
MACHINE_PORT("requestWindow") void request_window(unsigned enabled) {
    if (cpu.status == CORE_WINDOW)
        cpu.status = CORE_RUN;
    cpu.request_window = !!enabled;
}
MACHINE_PORT("dispatchCalls") uint64_t dispatch_calls(void) {
    return dispatches;
}
MACHINE_PORT("unitHits") uint64_t unit_hits(void) {
    return hits;
}
MACHINE_PORT("unitLinks") uint64_t unit_links(void) {
    return linked;
}

MACHINE_PORT("unitSlotEvictions") uint64_t unit_slot_evictions(void) { return slot_evictions; }
