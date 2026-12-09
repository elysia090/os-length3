// Cache authority belongs to this machine. The JS linker owns opaque handles,
// not x86 addresses, page numbers, segment state or a second cache index.
#include "core.h"
#include "cache.h"
#include "writes.h"

enum { WAYS = 4, PAGE_SETS = 64, UNIT_SETS = 32, MAX_PAGES = 2 };
struct page {
    uint64_t stamp;
    uint32_t tag;
};
struct token {
    uint64_t stamp;
    uint16_t index;
};
struct unit {
    uint64_t ip, context, base;
    uint32_t limit, access;
    struct token part[MAX_PAGES];
    uint8_t n;
};
static struct page pages[PAGE_SETS * WAYS];
static struct unit units[UNIT_SETS * WAYS], candidate;
static uint8_t page_clock[PAGE_SETS], unit_clock[UNIT_SETS];
static uint64_t sequence, hits, invalidations, linked, dispatches;
static uint8_t *physical, *watched;
static unsigned table_base;
void cpu_watch_bitmap(uint8_t *ram, uint8_t *map) {
    physical = ram;
    watched = map;
}
static void forget(uint32_t tag) {
    watched[tag >> 3] &= (uint8_t)~(1u << (tag & 7));
}

static uint64_t next_stamp(void) {
    if (++sequence)
        return sequence;
    // Never alias a generation after wrap. Clear both bounded tables, not RAM.
    for (unsigned i = 0; i < PAGE_SETS * WAYS; i++)
        if (pages[i].stamp) {
            forget(pages[i].tag);
            pages[i].stamp = 0;
        }
    for (unsigned i = 0; i < UNIT_SETS * WAYS; i++)
        units[i].n = 0;
    candidate.n = 0;
    return ++sequence;
}
static unsigned page_set(uint32_t p) {
    return (p ^ (p >> 6)) & (PAGE_SETS - 1);
}
static unsigned unit_set(uint64_t ip) {
    return (unsigned)(ip ^ (ip >> 8) ^ (ip >> 17) ^ (ip >> 33)) & (UNIT_SETS - 1);
}
static uint32_t code_access(void) {
    return ((unsigned)cpu.seg[CS].attr << 3) | (!!cpu.shadow << 2) | cpl();
}
static int same_context(const struct unit *u) {
    return u->ip == cpu.rip && u->context == cpu.context && u->base == cpu.seg[CS].base &&
           u->limit == cpu.seg[CS].limit && u->access == code_access();
}
void begin_unit(uint64_t ip, uint64_t context) {
    candidate = (struct unit){.ip = ip,
                              .context = context,
                              .base = cpu.seg[CS].base,
                              .limit = cpu.seg[CS].limit,
                              .access = code_access()};
}
void fetched_page(const uint8_t *p) {
    const uint32_t tag = (uint32_t)(p - physical) >> 12;
    const unsigned set = page_set(tag), base = set * WAYS;
    unsigned i = base;
    for (; i < base + WAYS; i++)
        if (pages[i].stamp && pages[i].tag == tag)
            break;
    if (i == base + WAYS) {
        i = base + (page_clock[set]++ & (WAYS - 1));
        // The second code page of this same bounded instruction may share a set.
        if (candidate.n && i == candidate.part[0].index)
            i = base + (page_clock[set]++ & (WAYS - 1));
        if (pages[i].stamp)
            forget(pages[i].tag);
        const uint64_t stamp = next_stamp();
        pages[i] = (struct page){.stamp = stamp, .tag = tag};
        watched[tag >> 3] |= (uint8_t)(1u << (tag & 7));
    }
    for (unsigned k = 0; k < candidate.n; k++)
        if (candidate.part[k].index == i)
            return;
    if (candidate.n == MAX_PAGES) {
        unsupported();
        return;
    } // decoder contract: one unit, at most two 4K pages
    candidate.part[candidate.n++] = (struct token){pages[i].stamp, (uint16_t)i};
}
static void wrote_page(uint32_t tag) {
    if (!(watched[tag >> 3] & (1u << (tag & 7))))
        return; // ordinary data: one bit, no tag probes, no eviction
    unsigned base = page_set(tag) * WAYS;
    for (unsigned i = base; i < base + WAYS; i++)
        if (pages[i].stamp && pages[i].tag == tag) {
            pages[i].stamp = next_stamp();
            invalidations++;
            return;
        }
}
void cpu_wrote_ram(const uint8_t *p, unsigned n) {
    uint32_t a = (uint32_t)(p - physical);
    wrote_page((uint32_t)(a >> 12));
    if ((a & 4095u) + n > 4096u)
        wrote_page((uint32_t)(a >> 12) + 1);
}
static int live(const struct unit *u) {
    for (unsigned k = 0; k < u->n; k++)
        if (pages[u->part[k].index].stamp != u->part[k].stamp)
            return 0;
    return u->n != 0;
}
static unsigned find_unit(void) {
    unsigned base = unit_set(cpu.rip) * WAYS;
    for (unsigned i = base; i < base + WAYS; i++)
        if (same_context(&units[i]) && live(&units[i])) {
            hits++;
            return i + 1;
        }
    return 0;
}
MACHINE_PORT("installUnit") unsigned install_unit(void) {
    if (!same_context(&candidate) || !live(&candidate))
        return 0;
    const unsigned set = unit_set(cpu.rip), base = set * WAYS;
    unsigned i = base;
    for (; i < base + WAYS; i++)
        if (!units[i].n || same_context(&units[i]))
            break;
    if (i == base + WAYS)
        i = base + (unit_clock[set]++ & (WAYS - 1));
    units[i] = candidate;
    linked++;
    return i + 1;
}
MACHINE_PORT("unitCapacity") unsigned unit_capacity(void) {
    return UNIT_SETS * WAYS;
}
MACHINE_PORT("bindUnitTable") int bind_unit_table(unsigned first) {
    if (table_base || !first || first > UINT32_MAX - UNIT_SETS * WAYS)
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
MACHINE_PORT("watchedPageWrites") uint64_t watched_page_writes(void) {
    return invalidations;
}
