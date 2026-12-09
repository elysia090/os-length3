#include "memory.h"

enum { SLOTS=32, PAGE_4K=0, PAGE_2M=1, PAGE_1G=2 };
static const unsigned shifts[]={12,21,30};
struct entry { uint64_t epoch, tag, frame; };
static struct entry cache[3][SLOTS];
static uint64_t epoch, root;
static uint64_t walks, hits, entry_reads;

// PCID/global translations are not part of this fixed four-level profile.
// Reloading even the same root flushes by epoch, with no walk or RAM scan.
MACHINE_PORT("selectPageRoot")
int machine_select_page_root(uint64_t gpa) {
    if ((gpa&4095) || !machine_ram_span(gpa,4096)) return 0;
    if (!++epoch) {
        for (unsigned i=0;i<3;i++) for(unsigned j=0;j<SLOTS;j++) cache[i][j].epoch=0;
        epoch=1;
    }
    root=gpa; return 1;
}

static int64_t resolved(unsigned kind,uint64_t linear,uint64_t frame) {
    const unsigned bits=shifts[kind];
    const uint64_t tag=linear>>bits;
    cache[kind][tag&(SLOTS-1)]=(struct entry){epoch,tag,frame};
    return (int64_t)(frame|(linear&((UINT64_C(1)<<bits)-1)));
}

// Supervisor data read, paging active, 48-bit canonical linear addresses,
// PAE, EFER.NXE, no protection keys/SMAP/PCID. Not a write or instruction
// fetch authorization. Status codes are this machine port's outcomes, not
// fabricated x86 exception frames. A valid GPA need not have a RAM device.
MACHINE_PORT("translateRead")
int64_t machine_translate_read(uint64_t linear) {
    if (!epoch) return MACHINE_NO_ROOT;
    const uint64_t upper=linear>>47;
    if (upper && upper!=0x1ffff) return MACHINE_NONCANONICAL;
    for (unsigned i=0;i<3;i++) {
        const unsigned bits=shifts[i];
        const uint64_t tag=linear>>bits;
        const struct entry *e=&cache[i][tag&(SLOTS-1)];
        if (e->epoch==epoch && e->tag==tag) {
            hits++;
            return (int64_t)(e->frame|(linear&((UINT64_C(1)<<bits)-1)));
        }
    }

    walks++;
    const uint64_t frame_mask=machine_ram_address_mask();
    const uint64_t reserved_address=UINT64_C(0x000ffffffffff000)&~frame_mask;
    uint64_t table=root;
    for (unsigned shift=39;;shift-=9) {
        const uint64_t index=(linear>>shift)&511;
        uint8_t *p=machine_ram_span(table+8*index,8);
        if (!p) return MACHINE_NO_RAM;
        uint64_t e; __builtin_memcpy(&e,p,8); entry_reads++;
        if (!(e&1)) return MACHINE_NOT_PRESENT;
        if (e&reserved_address) return MACHINE_RESERVED;
        const int large=shift!=12 && (e&128);
        if (large && (shift==39 || (e&((UINT64_C(1)<<shift)-1)&~UINT64_C(0x1fff))))
            return MACHINE_RESERVED; // large-leaf PAT is at bit 12, not address
        if (!(e&32)) *p=(uint8_t)(e|32); // mark only the accessed bit of this present entry
        if (large || shift==12) {
            const uint64_t frame=e&frame_mask&~((UINT64_C(1)<<shift)-1);
            return resolved(shift==30?PAGE_1G:shift==21?PAGE_2M:PAGE_4K,linear,frame);
        }
        table=e&frame_mask;
    }
}
MACHINE_PORT("walkCount") uint64_t walk_count(void){ return walks; }
MACHINE_PORT("translationHits") uint64_t translation_hits(void){ return hits; }
MACHINE_PORT("pageTableReads") uint64_t page_table_reads(void){ return entry_reads; }

MACHINE_PORT("readLinear8")
int machine_read_linear8(uint64_t linear) {
    const int64_t gpa=machine_translate_read(linear);
    return gpa<0 ? (int)gpa : machine_get_physical8((uint64_t)gpa);
}
