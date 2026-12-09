#include "translate.h"

/* ELF structure is decided by Wasm. The host only transports these disjoint
   file slices into the instance, with fresh views after possible memory.grow. */
enum { WASM_PAGE = 65536, HEADER = 64 };
typedef struct { uint32_t file, length; uint8_t *dest; } Transfer;
_Static_assert(sizeof(Transfer) == 12, "transport records contain three wasm32 words");
typedef struct { uint32_t lo, hi; uint8_t *bytes; } Slice;
static uint8_t header[HEADER];
static ElfLayout layout;
static Slice ph;
static Transfer requests[MAX_LOADS + 2]; /* minus two already-owned intervals */
static unsigned phase, nreq;
static uint32_t base, high, size, transferred, staged, mapped, zeros, ranges;

#define API(name) __attribute__((export_name(name)))
API("sourceRequests") const Transfer *source_requests(void) { return requests; }
API("sourceCopied") uint32_t source_copied(void) { return transferred; } /* from caller */
API("sourceStaged") uint32_t source_staged(void) { return staged; } /* metadata reused in Wasm */
API("sourceMapped") uint32_t source_mapped(void) { return mapped; } /* per virtual mapping */
API("sourceZero") uint32_t source_zero(void) { return zeros; } /* independent zero-initialized BSS */
API("sourceHeaders") uint32_t source_headers(void) { return layout.visited; }
API("sourceRanges") uint32_t source_ranges(void) { return ranges; }
API("sourceReserved") uint32_t source_reserved(void) { return high-base; }

static uint8_t *at(uint32_t address) { return (uint8_t *)(uintptr_t)address; }
/* Only the caller's retained high water gets reserved, never MAX_IMAGE.
   The PC index may reuse all pages above high. Old source values need no clear. */
static int own(uint32_t bytes) {
    uint32_t end = base + bytes;
    uint32_t pages = (end + WASM_PAGE-1) / WASM_PAGE;
    uint32_t present = __builtin_wasm_memory_size(0);
    if (pages > present && __builtin_wasm_memory_grow(0, pages-present) == (uintptr_t)-1)
        return 0;
    if (pages * WASM_PAGE > high) high = pages * WASM_PAGE;
    return 1;
}
API("sourceHeader") uint8_t *source_header(uint32_t length) {
    phase = 0;
    if (length < HEADER) return 0;
    if (!base) base = high = __builtin_wasm_memory_size(0) * WASM_PAGE;
    size=length; mapped=zeros=staged=ranges=nreq=0; transferred=HEADER;
    namespace_reset(); phase=1; return header;
}
static void request(uint32_t lo, uint32_t hi, uint8_t *dest) {
    if (lo == hi) return;
    requests[nreq++] = (Transfer){lo,hi-lo,dest};
    transferred += hi-lo;
}
/* Split an interval around a previously received part. Bytes in that
   intersection never cross the host boundary twice. */
static uint32_t covered(Slice target, uint32_t from, Slice prior) {
    uint32_t lo = from > prior.lo ? from : prior.lo;
    uint32_t hi = target.hi < prior.hi ? target.hi : prior.hi;
    if (lo >= hi) return from;
    request(from,lo,target.bytes+(from-target.lo));
    uint8_t *to = target.bytes+(lo-target.lo);
    const uint8_t *src = prior.bytes+(lo-prior.lo);
    for (uint32_t i=0;i<hi-lo;++i) to[i]=src[i];
    staged+=hi-lo;
    return hi;
}
/* Program headers are consumed before emitting the root (including the
   dynamic-table descriptor). Reuse its not-yet-written output scratch. */
_Static_assert((UINT16_MAX-1)*56 <= MAX_OUTPUT, "all ordinary ELF64 program headers fit");
int source_programs(Elf *e, uint64_t bias, int explicit_bias, uint8_t *output_scratch) {
    if (phase!=1) return -1;
    phase=0; nreq=0;
    if (!elf_header(e,&layout,header,size,bias,explicit_bias)) return -1;
    ph=(Slice){layout.phoff,layout.phoff+layout.phbytes,output_scratch};
    uint32_t tail=covered(ph,ph.lo,(Slice){0,HEADER,header});
    request(tail,ph.hi,ph.bytes+(tail-ph.lo));
    phase=2; return (int)nreq;
}
int source_segments(Elf *e) {
    if (phase!=2) return -1;
    phase=0; nreq=0;
    if (!elf_segments(e,&layout,ph.bytes)) return -1;

    /* Immutable input backing is the UNION of file intervals. Virtual
       mappings remain separate in the emitted guest. Source order is often
       already sorted; even reverse order takes at most 32*31/2 comparisons. */
    uint8_t order[MAX_LOADS];
    unsigned count=0;
    for (unsigned i=0;i<e->count;++i) {
        Segment *s=&e->load[i];
        mapped+=s->filesz; zeros+=s->memsz-s->filesz;
        if (!s->filesz) continue;
        unsigned j=count++;
        while (j && s->offset<e->load[order[j-1]].offset) { order[j]=order[j-1]; --j; }
        order[j]=(uint8_t)i;
    }
    /* The module contains each virtual mapping's complete initializer. No
       admitted root can squeeze these literal bytes PLUS its code into less. */
    if (mapped >= MAX_OUTPUT) return -1;
    /* Only the union of load bytes gets lasting storage. */
    Slice unioned[MAX_LOADS];
    uint32_t used=0;
    for (unsigned i=0;i<count;) {
        unsigned first=i;
        const Segment *s=&e->load[order[i++]];
        uint32_t lo=s->offset, hi=lo+s->filesz;
        while (i<count) {
            s=&e->load[order[i]];
            if (s->offset>hi) break;
            uint32_t end=s->offset+s->filesz;
            if (end>hi) hi=end;
            ++i;
        }
        Slice out={lo,hi,at(base+used)};
        for (unsigned j=first;j<i;++j) {
            Segment *dst=&e->load[order[j]];
            dst->source=out.bytes+(dst->offset-lo);
        }
        used+=hi-lo;
        unioned[ranges++]=out;
    }
    if (!own(used)) return -1; /* At most one growth for the complete data plan. */
    for (unsigned i=0; i<ranges; ++i) {
        Slice out=unioned[i];
        uint32_t tail=covered(out,out.lo,(Slice){0,HEADER,header});
        tail=covered(out,tail,ph);
        request(tail,out.hi,out.bytes+(tail-out.lo));
    }
    phase=3; return (int)nreq;
}
uint32_t source_finish(const Elf *e) {
    if (phase!=3) return 0;
    phase=0;
    int ready=elf_ready(e,&layout);
    layout.dynamic=0; ph=(Slice){0}; /* the emitter may now reuse that output area */
    return ready ? high : 0;
}
