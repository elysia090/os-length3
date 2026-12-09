#include "translate.h"

/* Sparse, direct-address instruction starts. One start on a 4 KiB page
   needs no subtable. A second allocates a directory of 32-byte chunks;
   only a chunk with multiple starts receives a per-byte index. No address
   is hashed, and both promotions move just the one previous entry. */
enum { PAGE = 4096, CHUNK = 32, LINES = PAGE / CHUNK, WASM_PAGE = 65536 };
#define TABLE UINT32_C(0x80000000)
typedef struct {
    uint32_t key, entry;
} Page;
_Static_assert(MAX_INSNS <= UINT16_MAX + 1u, "instruction ID must fit");
_Static_assert(MAX_IMAGE / PAGE <= UINT16_MAX + 1u, "page ID must fit");
static uint16_t directory[MAX_IMAGE / PAGE];
static Page pages[MAX_IMAGE / PAGE];
static uint32_t used, page_tables, chunk_tables;

/* This index occupies the free suffix after the owned ELF source.
   Reuse never shrinks or clears old pages.
   memory.grow is called only when a new high-water mark crosses 64 KiB. */
static uint32_t arena_start, cursor, limit;
void starts_reset(uint32_t source_end) {
    arena_start = source_end;
    limit = __builtin_wasm_memory_size(0) * WASM_PAGE;
    cursor = arena_start;
    used = page_tables = chunk_tables = 0;
}
static uint32_t reserve(uint32_t bytes) {
    if (cursor >= TABLE - bytes)
        return 0;
    if (cursor + bytes > limit) {
        if (__builtin_wasm_memory_grow(0, 1) == (uintptr_t)-1)
            return 0;
        limit += WASM_PAGE;
    }
    uint32_t address = cursor;
    cursor += bytes;
    return address | TABLE;
}
/* Non-guest image metadata shares this image-owned monotone storage: one
   fixed page at a time; give callers a stable address, not the trie tag. */
void *starts_page(unsigned n) {
    uint32_t t=reserve(n);
    return t ? (void *)(uintptr_t)(t & ~TABLE) : 0;
}
static uint32_t *lines(uint32_t token) { return (uint32_t *)(uintptr_t)(token & ~TABLE); }
static uint16_t *slots(uint32_t token) { return (uint16_t *)(uintptr_t)(token & ~TABLE); }

static uint32_t probe(StartCursor *loc, const Node *nodes, uint32_t count, uint64_t base,
                     uint64_t pc) {
    uint32_t offset = (uint32_t)(pc - base), key = offset / PAGE, p = directory[key];
    if (loc) *loc = (StartCursor){offset, UINT32_MAX};
    if (p >= used || pages[p].key != key)
        return UINT32_MAX;
    if (loc) loc->page_id = p;
    uint32_t token = pages[p].entry;
    if (token & TABLE)
        token = lines(token)[offset % PAGE / CHUNK];
    if (!token)
        return UINT32_MAX;
    uint32_t i = token & TABLE ? slots(token)[offset % CHUNK] : token - 1;
    /* Dense byte slots need not be initialized: a candidate never counts
       unless the current live node confirms its exact 64-bit key. */
    return i < count && nodes[i].pc == pc ? i : UINT32_MAX;
}

uint32_t starts_find(StartCursor *loc, const Node *nodes, uint32_t count, uint64_t base,
                     uint64_t pc) { return probe(loc, nodes, count, base, pc); }

/* Warm code lookup neither prepares an insertion nor touches a temporary cursor. */
uint32_t starts_lookup(const Node *nodes, uint32_t count, uint64_t base, uint64_t pc) {
    return probe(0, nodes, count, base, pc);
}

int starts_insert(StartCursor loc, const Node *nodes, uint32_t index, uint64_t base) {
    uint32_t key = loc.offset / PAGE;
    if (loc.page_id == UINT32_MAX) {
        directory[key] = used;
        pages[used++] = (Page){key, index + 1};
        return 1;
    }
    uint32_t *entry = &pages[loc.page_id].entry;
    if (!(*entry & TABLE)) {
        uint32_t old = *entry, t = reserve(sizeof(uint32_t) * LINES);
        if (!t)
            return 0;
        uint32_t *dir = lines(t);
        for (unsigned i = 0; i < LINES; ++i)
            dir[i] = 0;
        dir[(nodes[old - 1].pc - base) % PAGE / CHUNK] = old;
        *entry = t;
        ++page_tables;
    }
    uint32_t *line = &lines(*entry)[loc.offset % PAGE / CHUNK];
    if (!*line) {
        *line = index + 1;
        return 1;
    }
    if (!(*line & TABLE)) {
        uint32_t old = *line - 1, t = reserve(sizeof(uint16_t) * CHUNK);
        if (!t)
            return 0;
        slots(t)[(nodes[old].pc - base) % CHUNK] = old;
        *line = t;
        ++chunk_tables;
    }
    slots(*line)[loc.offset % CHUNK] = index;
    return 1;
}

#define API(name) __attribute__((export_name(name)))
API("chunks") uint32_t starts_chunks(void) { return chunk_tables; }
API("indexPages") uint32_t starts_pages(void) { return used; }
API("pageTables") uint32_t starts_tables(void) { return page_tables; }
API("indexScratch") uint32_t starts_scratch(void) { return cursor - arena_start; }
API("indexReserved") uint32_t starts_reserved(void) { return limit - arena_start; }
