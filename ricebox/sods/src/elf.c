#include "translate.h"

static uint64_t le(const uint8_t *p, unsigned width) {
    uint64_t v = 0;
    for (unsigned i = 0; i < width; ++i)
        v |= (uint64_t)p[i] << (8 * i);
    return v;
}

static int span(uint64_t off, uint64_t n, uint64_t limit) {
    return off <= limit && n <= limit - off;
}

int elf_open(Elf *e, const uint8_t *p, uint32_t size) {
    if (size < 64 || le(p, 4) != 0x464c457f || p[4] != 2 || p[5] != 1 || p[6] != 1 ||
        le(p + 16, 2) != 2 || le(p + 18, 2) != 62 || le(p + 20, 4) != 1 || le(p + 52, 2) != 64 ||
        le(p + 54, 2) != 56)
        return 0;

    uint64_t ph = le(p + 32, 8), count = le(p + 56, 2);
    if (!span(ph, count * 56, size))
        return 0;
    e->file = p;
    e->entry = le(p + 24, 8);
    e->count = 0;
    e->phnum = (uint16_t)count;
    e->has_phdr = 0;
    e->base = UINT64_MAX;
    e->end = 0;
    for (unsigned i = 0; i < count; ++i) {
        const uint8_t *h = p + ph + i * 56;
        uint32_t type = le(h, 4), flags = le(h + 4, 4);
        if (type == 2 || type == 3 || type == 7)
            return 0; /* dynamic, interpreter, TLS */
        if (type != 1)
            continue;
        uint64_t off = le(h + 8, 8), va = le(h + 16, 8), fs = le(h + 32, 8);
        uint64_t ms = le(h + 40, 8), align = le(h + 48, 8);
        /* A pure BSS segment has no file range. GNU ld may give it the
           next page offset even when the file ends before that page. */
        if ((fs && !span(off, fs, size)) || ms < fs || ms > MAX_IMAGE || !span(va, ms, UINT64_MAX) ||
            (flags & 3) == 3 ||
            (align > 1 && ((align & (align - 1)) || ((off ^ va) & (align - 1)))))
            return 0;
        if (ms == 0)
            continue;
        if (e->count == MAX_LOADS)
            return 0;
        /* The ELF ABI orders PT_LOAD entries by virtual address. In that
           order a single predecessor is a complete overlap check. */
        if (e->count && va < e->end)
            return 0;
        e->load[e->count++] = (Segment){va, fs ? (uint32_t)off : 0, (uint32_t)fs, (uint32_t)ms, flags};
        if (e->count == 1)
            e->base = va;
        e->end = va + ms;
        if ((flags & 4) && ph >= off && span(ph - off, count * 56, fs)) {
            e->phdr = va + (ph - off);
            e->has_phdr = 1;
        }
    }
    if (!e->count || e->end - e->base > MAX_IMAGE ||
        (e->base < STACK_VA + STACK_BYTES && STACK_VA < e->end))
        return 0;
    e->entry_segment = elf_code_segment(e, e->entry);
    return e->entry_segment != NO_SEGMENT;
}

static const Segment *predecessor(const Elf *e, uint64_t pc) {
    unsigned lo = 0, hi = e->count;
    while (lo < hi) {
        unsigned mid = lo + (hi - lo) / 2;
        if (e->load[mid].va <= pc)
            lo = mid + 1;
        else
            hi = mid;
    }
    return lo ? &e->load[lo - 1] : 0;
}

uint8_t elf_code_segment(const Elf *e, uint64_t pc) {
    const Segment *s = predecessor(e, pc);
    return s && elf_contains_code(s, pc) ? (uint8_t)(s - e->load) : NO_SEGMENT;
}

uint32_t fixed_offset(const Elf *e, uint64_t address, unsigned bytes, unsigned permission) {
    if ((6 & permission) == permission && address >= STACK_VA &&
        span(address - STACK_VA, bytes, STACK_BYTES))
        return stack_offset(e) + (uint32_t)(address - STACK_VA);
    const Segment *s = predecessor(e, address);
    if (s && (s->flags & permission) == permission && span(address - s->va, bytes, s->memsz))
        return (uint32_t)(address - e->base);
    return UINT32_MAX;
}
