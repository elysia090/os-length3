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
        if (!span(off, fs, size) || ms < fs || ms > MAX_IMAGE || !span(va, ms, UINT64_MAX) ||
            (flags & 3) == 3 ||
            (align > 1 && ((align & (align - 1)) || ((off ^ va) & (align - 1)))))
            return 0;
        if (ms == 0)
            continue;
        if (e->count == MAX_LOADS)
            return 0;
        for (unsigned j = 0; j < e->count; ++j) {
            Segment old = e->load[j];
            if (va < old.va + old.memsz && old.va < va + ms)
                return 0;
        }
        e->load[e->count++] = (Segment){va, (uint32_t)off, (uint32_t)fs, (uint32_t)ms, flags};
        if (va < e->base)
            e->base = va;
        if (va + ms > e->end)
            e->end = va + ms;
    }
    uint32_t available;
    return e->count && e->end - e->base <= MAX_IMAGE && elf_code(e, e->entry, &available) != 0;
}

const uint8_t *elf_code(const Elf *e, uint64_t va, uint32_t *available) {
    for (unsigned j = 0; j < e->count; ++j) {
        const Segment *s = &e->load[j];
        if ((s->flags & 1) && va >= s->va && va - s->va < s->filesz) {
            uint32_t delta = (uint32_t)(va - s->va);
            *available = s->filesz - delta;
            return e->file + s->offset + delta;
        }
    }
    *available = 0;
    return 0;
}
