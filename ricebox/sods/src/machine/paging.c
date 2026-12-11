#include "memory.h"
#include "cpu/writes.h"
#ifdef SODS_MACHINE_CPU
#include "cpu/page-mode.h"
#include "cpu/dependencies.h"
static uint64_t tlb_drops;
MACHINE_PORT("invalidatedTlbEntries") uint64_t invalidated_tlb_entries(void){return tlb_drops;}
#endif

enum { SLOTS=32, PAGE_4K=0, PAGE_2M=1, PAGE_1G=2 };
enum { PTE_PRESENT=1, PTE_RW=2, PTE_USER=4, PTE_A=32, PTE_D=64, PTE_PS=128 };
enum { ALLOW_EXEC=8 };
static const unsigned shifts[]={12,21,30};
struct entry {
    uint64_t epoch,tag,frame;
    uint8_t *leaf; // checked, fixed guest-physical PTE byte, not a guest virtual pointer
    uint8_t rights,dirty;
};
_Static_assert(sizeof(struct entry)==32,"account for each wasm32 cache row");
static struct entry cache[3][SLOTS];
static uint64_t epoch,root,walks,hits,entry_reads,ad_writes;

int machine_has_root(void){return epoch!=0;}
int machine_canonical(uint64_t linear) {
    const uint64_t upper=linear>>47;return !upper || upper==0x1ffff;
}
MACHINE_PORT("selectPageRoot")
int machine_select_page_root(uint64_t gpa) {
#ifdef SODS_MACHINE_CPU
    // Loading an architectural CR3 does not fetch an IA-32e directory. A
    // genuinely non-backed page-table fetch is reported at its first use.
    if(gpa&~machine_ram_address_mask())return 0;
#else
    if ((gpa&4095) || !machine_ram_span(gpa,4096)) return 0;
#endif
    if (!++epoch) {
        for (unsigned i=0;i<3;i++) for(unsigned j=0;j<SLOTS;j++) cache[i][j].epoch=0;
        epoch=1;
    }
    root=gpa;return 1;
}
// A huge entry covers the entire huge leaf, including a different 4K subpage.
// Do not evict a different full tag merely because it shares the direct slot.
MACHINE_PORT("invalidateLinear")
int machine_invalidate_linear(uint64_t va) {
    if (!epoch || !machine_canonical(va)) return 0;
    for(unsigned k=0;k<3;k++) {
        const uint64_t tag=va>>shifts[k];
        struct entry *e=&cache[k][tag&(SLOTS-1)];
        if(e->epoch==epoch && e->tag==tag){
            e->epoch=0;
#ifdef SODS_MACHINE_CPU
            tlb_drops++;
#endif
        }
    }
#ifdef SODS_MACHINE_CPU
    code_invlpg(va); // independent of whether the translating TLB line is still resident
#endif
    return 1;
}
static int allowed(unsigned rights,unsigned req) {
    return (rights&req)==req;
}
static void mark(uint8_t *p,unsigned bits) {
    const unsigned before=*p;
    if((before&bits)!=bits){*p=(uint8_t)(before|bits);ad_writes++;MACHINE_COMMITTED(p,1);}
}
static void extent(struct resolved *out,uint64_t va,uint64_t frame,unsigned shift) {
    const uint32_t size=UINT32_C(1)<<shift,offset=(uint32_t)va&(size-1);
    out->gpa=frame|offset;out->remaining=size-offset;
#ifdef SODS_MACHINE_CPU
    out->leaf_shift=shift;
#endif
}
// Flags correspond to the hardware walk, not to Linux VMAs. W/P and CPL are
// consulted on every access even when a translation is cached. All present
// and reserved-entry checks precede the final combined permission check.
int machine_resolve(uint64_t va,unsigned access,struct resolved *out) {
    if (!epoch)return MACHINE_NO_ROOT;
    if (!machine_canonical(va))return MACHINE_NONCANONICAL;
    const unsigned req=(access&ACCESS_USER?PTE_USER:0) |
        (access&ACCESS_EXEC?ALLOW_EXEC:0) |
        ((access&ACCESS_WRITE) && (access&(ACCESS_USER|ACCESS_WP))?PTE_RW:0);
    for(unsigned k=0;k<3;k++) {
        const uint64_t tag=va>>shifts[k];struct entry *e=&cache[k][tag&(SLOTS-1)];
        if(e->epoch!=epoch || e->tag!=tag)continue;
        hits++;if(!allowed(e->rights,req))return MACHINE_PROTECTION;
        if((access&ACCESS_WRITE) && !e->dirty){
            mark(e->leaf,PTE_D);
            e->dirty=1;
        }
        extent(out,va,e->frame,shifts[k]);return 0;
    }
    walks++;
    const uint64_t frame_mask=machine_ram_address_mask();
    uint64_t reserved_address=UINT64_C(0x000ffffffffff000)&~frame_mask;
    uint64_t table=root;
    uint8_t *need_a[3];unsigned count=0,rights=PTE_RW|PTE_USER|ALLOW_EXEC;
    unsigned first=39,stride=9,mask=511,bytes=8;
#ifdef SODS_MACHINE_CPU
    if(machine_format.format==PAE_PAGES){
        const uint64_t pdpte=machine_format.pdpte[(uint32_t)va>>30];
        if(!(pdpte&1))return MACHINE_NOT_PRESENT;
        table=pdpte&frame_mask;first=21;
        reserved_address|=UINT64_C(0x7ff0000000000000);
    }else if(machine_format.format==LEGACY_PAGES){
        first=22;stride=10;mask=1023;bytes=4;
    }
    if(!machine_format.nx)reserved_address|=UINT64_C(1)<<63;
#endif
    for(unsigned shift=first;;shift-=stride) {
        const uint64_t index=(va>>shift)&mask;
        uint8_t *p=machine_ram_span(table+bytes*index,bytes);
        if(!p)return MACHINE_NO_RAM;
        uint64_t e=0;__builtin_memcpy(&e,p,bytes);entry_reads++;
        if(!(e&PTE_PRESENT))return MACHINE_NOT_PRESENT;
        if(e&reserved_address)return MACHINE_RESERVED;
        int large=shift!=12 && (e&PTE_PS);
#ifdef SODS_MACHINE_CPU
        // 32-bit non-PAE: PSE is not advertised; PDE.PS is ignored with PSE=0.
        if(machine_format.format==LEGACY_PAGES)large=0;
        // PAT support is not advertised. Its leaf bits must not act as RAM
        // address bits or silently manufacture a different memory type.
        if((large&&(e&4096))||(shift==12&&(e&PTE_PS)))return MACHINE_RESERVED;
#endif
        if(large && (shift==39 || (e&((UINT64_C(1)<<shift)-1)&~UINT64_C(0x1fff))))
            return MACHINE_RESERVED;
        rights&=(unsigned)(e&(PTE_USER|PTE_RW))|((e>>63)?0:ALLOW_EXEC);
        if(large || shift==12){
            if(!allowed(rights,req))return MACHINE_PROTECTION;
            for(unsigned i=0;i<count;i++)if(need_a[i]!=p)mark(need_a[i],PTE_A);
            const unsigned want=PTE_A|(access&ACCESS_WRITE?PTE_D:0);
            if((e&want)!=want)mark(p,want);
            const unsigned k=shift==30?PAGE_1G:shift==21?PAGE_2M:PAGE_4K;
            const uint64_t tag=va>>shift,frame=e&frame_mask&~((UINT64_C(1)<<shift)-1);
            cache[k][tag&(SLOTS-1)]=(struct entry){epoch,tag,frame,p,(uint8_t)rights,
                (uint8_t)(((e|want)&PTE_D)!=0)};
            extent(out,va,frame,shift);return 0;
        }
        if(!(e&PTE_A))need_a[count++]=p;
        table=e&frame_mask;
    }
}
MACHINE_PORT("walkCount") uint64_t walk_count(void){return walks;}
MACHINE_PORT("translationHits") uint64_t translation_hits(void){return hits;}
MACHINE_PORT("pageTableReads") uint64_t page_table_reads(void){return entry_reads;}
MACHINE_PORT("accessDirtyWrites") uint64_t access_dirty_writes(void){return ad_writes;}
