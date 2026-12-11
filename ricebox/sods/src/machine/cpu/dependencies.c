/* Reverse dependencies of actually decoded bytes. Dispatch never scans guest
   bytes, page tables, or owner lists. The two indexes have different meanings:
   a physical write reaches aliases; an INVLPG affects just its old virtual leaf. */
#include "core.h"
#include "dependencies.h"
#include "writes.h"

enum {
    WATCH_SETS = 64,
    WATCH_WAYS = 4,
    WATCH_ROWS = WATCH_SETS * WATCH_WAYS,
    WORDS = (CODE_SLOTS + 1 + 31) / 32,
    MAX_SPANS = 2,
    NO_LEAF = WATCH_ROWS
};
struct watch {
    uint64_t key, context;
    uint32_t owner[WORDS];
    uint16_t count;
};
struct index {
    struct watch row[WATCH_ROWS];
    uint8_t hand[WATCH_SETS];
};
struct span {
    uint16_t frame, leaf, lo, end; // checked page offsets; end is exclusive (4096 fits)
};
struct refs {
    struct span span[MAX_SPANS];
    uint8_t count, live;
};
_Static_assert(sizeof(struct watch) == 40 && sizeof(struct index) == 10304 && sizeof(struct refs) == 18,
               "wasm32 reverse-index storage accounting");
static struct refs ref[CODE_SLOTS + 1];
static struct index frames, leaves;
static uint8_t *ram, *watched;
static uint64_t watched_writes, write_drops, map_drops, capacity_drops, write_checks, map_requests;
static unsigned set_of(uint64_t key, uint64_t context) {
    uint64_t h = key ^ (key >> 6) ^ (key >> 17) ^ (key >> 32) ^ context ^ (context >> 19);
    return (unsigned)h & (WATCH_SETS - 1);
}
void cpu_watch_bitmap(uint8_t *physical, uint8_t *map) {
    ram = physical;
    watched = map;
}
static uint32_t bit(unsigned id) {
    return UINT32_C(1) << (id & 31);
}
static int holds(const struct watch *w, unsigned id) {
    return (w->owner[id >> 5] & bit(id)) != 0;
}
static void attach(struct index *ix, unsigned row, unsigned id) {
    struct watch *w = &ix->row[row];
    if (!holds(w, id)) {
        w->owner[id >> 5] |= bit(id);
        if (!w->count++ && ix == &frames)
            watched[w->key >> 3] |= (uint8_t)(1u << (w->key & 7));
    }
}
static void detach(struct index *ix, unsigned row, unsigned id) {
    struct watch *w = &ix->row[row];
    if (holds(w, id)) {
        w->owner[id >> 5] &= ~bit(id);
        if (!--w->count && ix == &frames)
            watched[w->key >> 3] &= (uint8_t)~(1u << (w->key & 7));
    }
}
void code_forget(unsigned id) {
    struct refs *r = &ref[id];
    for (unsigned i = 0; i < r->count; i++) {
        const struct span *s = &r->span[i];
        detach(&frames, s->frame, id);
        if (s->leaf != NO_LEAF)
            detach(&leaves, s->leaf, id);
    }
    r->count = r->live = 0;
}
enum why { WRITE, INVLPG, REPLACED };
static int overlaps(unsigned id, unsigned row, unsigned lo, unsigned end) {
    const struct refs *r = &ref[id];
    for (unsigned i = 0; i < r->count; i++) {
        const struct span *s = &r->span[i];
        if (s->frame == row && lo < s->end && s->lo < end)
            return 1;
    }
    return 0;
}
static void drop_owners(struct index *ix, unsigned row, enum why why, unsigned lo, unsigned end) {
    const struct watch *w = &ix->row[row];
    for (unsigned k = 0; k < WORDS; k++) {
        uint32_t set = w->owner[k];
        while (set) {
            const unsigned id = k * 32 + (unsigned)__builtin_ctz(set);
            set &= set - 1;
            if (why == WRITE) {
                write_checks++;
                if (!overlaps(id, row, lo, end))
                    continue;
            }
            code_forget(id);
            if (why == WRITE)
                write_drops++;
            else if (why == INVLPG)
                map_drops++;
            else
                capacity_drops++;
        }
    }
}
static unsigned lookup(struct index *ix, uint64_t key, uint64_t context, int insert) {
    const unsigned set = set_of(key, context), base = set * WATCH_WAYS;
    unsigned free = WATCH_ROWS;
    for (unsigned i = base; i < base + WATCH_WAYS; i++) {
        const struct watch *w = &ix->row[i];
        if (w->count) {
            if (w->key == key && w->context == context)
                return i;
        } else if (free == WATCH_ROWS)
            free = i;
    }
    if (!insert)
        return WATCH_ROWS;
    if (free == WATCH_ROWS) {
        // A candidate has at most two spans: do not evict its first page while
        // reading the second. Other subscribers are unlinked before tag reuse.
        do {
            free = base + (ix->hand[set]++ & (WATCH_WAYS - 1));
        } while (holds(&ix->row[free], CODE_PENDING));
        drop_owners(ix, free, REPLACED, 0, 0);
    }
    ix->row[free].key = key;
    ix->row[free].context = context;
    return free;
}
static uint64_t leaf_key(uint64_t va, unsigned shift) {
    // Low two bits distinguish equal numeric tags from different page sizes.
    return ((va >> shift) << 2) | (shift == 12 ? 0u : shift == 21 ? 1u : 2u);
}
void code_begin(void) {
    code_forget(CODE_PENDING);
    ref[CODE_PENDING].live = 1;
}
void code_span(const uint8_t *p, uint64_t linear, unsigned shift) {
    struct refs *r = &ref[CODE_PENDING];
    if (!r->live)
        return;
    if (r->count == MAX_SPANS) {
        unsupported();
        return;
    }
    const uint32_t pa = (uint32_t)(p - ram);
    const unsigned frame = lookup(&frames, pa >> 12, 0, 1);
    attach(&frames, frame, CODE_PENDING);
    unsigned leaf = NO_LEAF;
    if (shift) {
        leaf = lookup(&leaves, leaf_key(linear, shift), cpu.context, 1);
        attach(&leaves, leaf, CODE_PENDING);
    }
    r->span[r->count++] = (struct span){(uint16_t)frame, (uint16_t)leaf, (uint16_t)(pa & 4095), 4096};
}
void code_consumed(unsigned n) {
    struct refs *r = &ref[CODE_PENDING];
    if (r->live && r->count) {
        struct span *s = &r->span[r->count - 1];
        s->end = (uint16_t)(s->lo + n);
    }
}
unsigned code_live(unsigned slot) {
    return ref[slot].live && ref[slot].count;
}
void code_publish(unsigned id) {
    code_forget(id);
    ref[id] = ref[CODE_PENDING];
    for (unsigned i = 0; i < ref[id].count; i++) {
        const struct span *s = &ref[id].span[i];
        attach(&frames, s->frame, id);
        if (s->leaf != NO_LEAF)
            attach(&leaves, s->leaf, id);
    }
    code_forget(CODE_PENDING);
}
static void wrote_frame(uint32_t tag, unsigned lo, unsigned n) {
    if (!(watched[tag >> 3] & (1u << (tag & 7))))
        return; // ordinary data: one bit, no table probes
    const unsigned row = lookup(&frames, tag, 0, 0);
    if (row != WATCH_ROWS) {
        watched_writes++;
        drop_owners(&frames, row, WRITE, lo, lo + n);
    }
}
void cpu_wrote_ram(const uint8_t *p, unsigned n) {
    uint32_t pa = (uint32_t)(p - ram);
    while (n) {
        const unsigned lo = pa & 4095, part = n < 4096 - lo ? n : 4096 - lo;
        wrote_frame(pa >> 12, lo, part);
        pa += part;
        n -= part;
    }
}
void code_invlpg(uint64_t va) {
    map_requests++;
    for (unsigned shift = 12; shift <= 30; shift += 9) {
        const unsigned row = lookup(&leaves, leaf_key(va, shift), cpu.context, 0);
        if (row != WATCH_ROWS)
            drop_owners(&leaves, row, INVLPG, 0, 0);
    }
}
void code_change_context(void) {
    // Clearing only on arithmetic wrap keeps ordinary address-space changes
    // constant-time. No frame/slot lifetime is represented by a wrapping ID.
    if (++cpu.context)
        return;
    for (unsigned i = 0; i <= CODE_PENDING; i++)
        code_forget(i);
    cpu.context = 1;
}
MACHINE_PORT("watchedPageWrites") uint64_t watched_page_writes(void) {
    return watched_writes;
}
MACHINE_PORT("codeWriteDrops") uint64_t code_write_drops(void) {
    return write_drops;
}
MACHINE_PORT("codeMapDrops") uint64_t code_map_drops(void) {
    return map_drops;
}
MACHINE_PORT("codeWatchEvictions") uint64_t code_watch_evictions(void) {
    return capacity_drops;
}
MACHINE_PORT("codeWriteChecks") uint64_t code_write_checks(void) {
    return write_checks;
}
MACHINE_PORT("codeMapRequests") uint64_t code_map_requests(void) {
    return map_requests;
}
