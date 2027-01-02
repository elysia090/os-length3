#ifndef COZAIC_C_RECORD_LAYOUT_H
#define COZAIC_C_RECORD_LAYOUT_H

#include <stdint.h>

/* Linux x86-64 System V places fields at ascending byte and bit offsets.
 * Track the next free byte and its bit so a large C17 type keeps its full size. */
typedef struct {
    uint64_t bytes;
    uint32_t alignment;
    unsigned bit;
} RecordLayout;

static inline uint64_t layout_align(uint64_t offset, uint32_t alignment) {
    const uint64_t mask = alignment - 1u;
    return (offset + mask) & ~mask;
}

static inline void layout_align_to(RecordLayout *layout, uint32_t alignment) {
    if (layout->alignment < alignment) layout->alignment = alignment;
}

static inline uint64_t layout_member(RecordLayout *layout, int is_union, uint64_t size,
                                     uint32_t alignment) {
    layout_align_to(layout, alignment);
    if (is_union) {
        if (layout->bytes < size) layout->bytes = size;
        return 0;
    }
    const uint64_t offset = layout_align(layout->bytes + (layout->bit != 0), alignment);
    layout->bytes = offset + size;
    layout->bit = 0;
    return offset;
}

static inline uint64_t layout_bit_field(RecordLayout *layout, int is_union, int named,
                                        uint32_t unit, unsigned width, unsigned *shift) {
    if (named) layout_align_to(layout, unit);
    if (is_union) {
        const unsigned bytes = (width + 7u) / 8u;
        if (layout->bytes < bytes) layout->bytes = bytes;
        *shift = 0;
        return 0;
    }
    const unsigned used = (unsigned)(layout->bytes & (unit - 1u)) * 8u + layout->bit;
    if (!width || used + width > unit * 8u) {
        layout->bytes = layout_align(layout->bytes + (layout->bit != 0), unit);
        layout->bit = 0;
    }
    const uint64_t offset = layout->bytes;
    *shift = layout->bit;
    layout->bytes += (layout->bit + width) / 8u;
    layout->bit = (layout->bit + width) % 8u;
    return offset;
}

static inline uint64_t layout_size(const RecordLayout *layout) {
    return layout_align(layout->bytes + (layout->bit != 0), layout->alignment);
}

#endif
