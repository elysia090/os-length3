#include <vm/memory.h>
#include "memory-internal.h"
#include <stddef.h>
#include <stdint.h>

static int canonical(pl_u64 address)
{ return address >> 47u == 0u || address >> 47u == 0x1ffffu; }

#define LEAF 0x80000000u
void vm_memory_forget_walks(vm_memory *m)
{if(!m)return;m->walk_live=0u;for(pl_u32 i=0u;i<64u;++i)m->walks[i].depth=0u;for(pl_u32 i=0u;i<256u;++i){m->walk_watch[i]=0u;m->walk_tag[i]=0u;}}
void vm_memory_walk_publish(vm_memory *m,pl_u32 rank,const vm_walk_proof *proof)
{
    pl_u64 bit=1ull<<rank;vm_walk_proof *old=m->walks+rank;
    for(pl_u32 i=0u;i<old->depth;++i)m->walk_watch[(old->ancestors[i].offset>>12u)&255u]&=~bit;
    *old=*proof;for(pl_u32 i=0u;i<proof->depth;++i){
        pl_u32 page=proof->ancestors[i].offset>>12u,bucket=page&255u,tag=page+1u;
        /* Include even inactive candidate bits: stale mixed tags only lose
         * a shortcut. Distinct ancestors of this newly published row must
         * already participate before its live bit is finally installed. */
        if(!m->walk_watch[bucket])m->walk_tag[bucket]=tag;
        else if(m->walk_tag[bucket]!=tag)m->walk_tag[bucket]=~0u;
        m->walk_watch[bucket]|=bit;
    }
    m->walk_live|=bit;
}
void vm_memory_walk_write(vm_memory *m,pl_u32 offset,pl_u32 bytes)
{
    if(!m||!bytes||!m->walk_live)return;
    pl_u64 end=(pl_u64)offset+bytes,first=offset>>12u,last=(end-1u)>>12u,candidates=0u;
    if(last-first>=255u)candidates=m->walk_live;
    else for(pl_u64 page=first;page<=last;++page){pl_u32 bucket=(pl_u32)page&255u,tag=m->walk_tag[bucket];
        if(tag==~0u||(pl_u64)tag==page+1u)candidates|=m->walk_watch[bucket];}
    candidates&=m->walk_live;
    while(candidates){pl_u32 rank=(pl_u32)__builtin_ctzll(candidates);pl_u64 bit=1ull<<rank;const vm_walk_proof *p=m->walks+rank;
        for(pl_u32 i=0u;i<p->depth;++i){pl_u32 at=p->ancestors[i].offset;if(offset<(pl_u64)at+8u&&at<end){m->walk_live&=~bit;break;}}
        candidates&=candidates-1u;}
}
int vm_memory_external_write(vm_memory *m,pl_u32 offset,pl_u32 bytes)
{
    if(!m||!m->bytes||!m->generation||m->reservation.parts||!bytes||offset<m->reserved_bytes||(pl_u64)offset+bytes>m->byte_count)return -1;
    vm_memory_before_write(m,offset,bytes);return 0;
}
static pl_u32 leaf_rank(const vm_memory *memory, pl_u64 address)
{
    pl_u32 ref = memory->root;
    while (ref && !(ref & LEAF)) {
        const vm_memory_branch *branch = memory->branches + ref - 1u;
        ref = branch->child[!!(address & branch->bit)];
    }
    return ref;
}
/* leaf is the terminal reached when looking up the new (absent) address. */
static void index_append(vm_memory *memory, pl_u32 rank, pl_u32 leaf)
{
    pl_u64 address = memory->pages[rank].address;
    if (!rank) { memory->root = LEAF; return; }
    pl_u64 different = address ^ memory->pages[leaf & ~LEAF].address;
    pl_u64 bit = 1ull << (63u - (pl_u32)__builtin_clzll(different));
    pl_u32 *link = &memory->root;
    while (!(*link & LEAF) && memory->branches[*link - 1u].bit > bit) {
        vm_memory_branch *branch = memory->branches + *link - 1u;
        link = &branch->child[!!(address & branch->bit)];
    }
    vm_memory_branch *branch = memory->branches + rank - 1u;
    pl_u32 side = (pl_u32)!!(address & bit);
    branch->bit = bit;
    branch->child[side] = LEAF | rank;
    branch->child[side ^ 1u] = *link;
    *link = rank;
}

int vm_memory_open(vm_memory *memory, pl_u8 *bytes, pl_u64 byte_count,
                   pl_u32 reserved_bytes, vm_memory_page *pages,
                   pl_u32 page_count, pl_u32 capacity,
                   vm_memory_branch *branches, pl_u64 generation)
{
    if (!memory) return -1;
    *memory = (vm_memory){ 0 };
    if (!bytes || !generation || page_count > capacity || capacity > 0x100000u
            || (capacity && !pages) || (capacity > 1u && !branches)
            || ((uintptr_t)pages & 7u) || ((uintptr_t)branches & 7u)
            || ((uintptr_t)bytes & 7u) || byte_count > 0x100000000ull
            || reserved_bytes < sizeof(machine_memory_port)
            || reserved_bytes > byte_count) return -1;
    pl_u64 next = ((pl_u64)reserved_bytes + 4095u) & ~4095ull;
    for (pl_u32 i = 0u; i < page_count; ++i) {
        const vm_memory_page *page = pages + i;
        if ((page->address & 4095u) || !canonical(page->address)
                || (i && pages[i - 1u].address >= page->address)) return -1;
        if (page->kind == VM_MEMORY_RAM) {
            if ((page->offset & 4095u) || page->offset < reserved_bytes
                    || (pl_u64)page->offset + 4096u > byte_count
                    || !page->rights || page->rights & ~3u) return -1;
            if ((pl_u64)page->offset + 4096u > next) next = (pl_u64)page->offset + 4096u;
        } else if (page->kind == VM_MEMORY_FAULT) {
            if (page->fault_vector != 14u || !page->rights || page->rights & ~3u) return -1;
        } else if (page->kind != VM_MEMORY_DEFERRED) return -1;
    }
    *memory = (vm_memory){ .bytes = bytes, .byte_count = byte_count, .pages = pages,
        .branches = branches, .page_capacity = capacity, .next_offset = next,
        .page_count = page_count, .reserved_bytes = reserved_bytes, .generation = generation };
    for (pl_u32 i = 0u; i < page_count; ++i)
        index_append(memory, i, leaf_rank(memory, pages[i].address));
    return 0;
}

static inline pl_u32 cache_lane(pl_u64 address)
{ return (pl_u32)(address >> 12u) & 255u; }
static inline const vm_memory_page *cached_page(const vm_memory *memory, pl_u64 address)
{
    const vm_memory_page *recent = memory->recent[cache_lane(address)];
    return recent && recent->address == (address & ~4095ull) ? recent : NULL;
}
const vm_memory_page *vm_memory_find_readonly(const vm_memory *memory,pl_u64 address)
{
    if (!memory || !memory->generation || !memory->page_count) return NULL;
    pl_u64 page = address & ~4095ull;
    pl_u32 lane = (pl_u32)(page >> 12u) & 255u;
    const vm_memory_page *recent = memory->recent[lane];
    if (recent && recent->address == page) return recent;
    pl_u32 ref = leaf_rank(memory,page);
    const vm_memory_page *result = memory->pages + (ref & ~LEAF);
    if (result->address != page) return NULL;
    return result;
}
const vm_memory_page *vm_memory_find(vm_memory *memory,pl_u64 address)
{
    if(!memory||!memory->generation||!memory->page_count)return NULL;
    pl_u32 lane=(pl_u32)(address>>12u)&255u;
    const vm_memory_page *recent=memory->recent[lane];
    if(recent&&recent->address==(address&~4095ull))return recent;
    const vm_memory_page *page=vm_memory_find_readonly(memory,address);
    if(page)memory->recent[lane]=page;
    return page;
}

static int append(vm_memory *memory, pl_u64 address, pl_u32 offset, pl_u32 rights, pl_u32 kind)
{
    if (!memory || !memory->generation || memory->reservation.parts
            || memory->page_count >= memory->page_capacity
            || (address & 4095u) || !canonical(address)
            || cached_page(memory, address)) return -1;
    pl_u32 leaf = leaf_rank(memory, address);
    if (leaf) {
        const vm_memory_page *found = memory->pages + (leaf & ~LEAF);
        if (found->address == address) {
            memory->recent[cache_lane(address)] = found;
            return -1;
        }
    }
    if (kind != VM_MEMORY_DEVICE
            && ((pl_u64)offset != memory->next_offset || !rights || rights & ~3u
                || (pl_u64)offset + 4096u > memory->byte_count)) return -1;
    pl_u32 rank = memory->page_count;
    memory->pages[rank] = (vm_memory_page){address,offset,rights,kind,0u,0u};
    index_append(memory, rank, leaf);
    ++memory->page_count;
    if (kind != VM_MEMORY_DEVICE) memory->next_offset += 4096u;
    return 0;
}
int vm_memory_append(vm_memory *memory, pl_u64 address, pl_u32 offset, pl_u32 rights)
{ return append(memory,address,offset,rights,VM_MEMORY_RAM); }
int vm_memory_append_rom(vm_memory *memory, pl_u64 address, pl_u32 offset)
{ return append(memory,address,offset,3u,VM_MEMORY_ROM); }
int vm_memory_append_device(vm_memory *memory, pl_u64 address)
{ return append(memory,address,0u,3u,VM_MEMORY_DEVICE); }

machine_result vm_memory_device_check(vm_memory *m,pl_u64 address,pl_u32 bytes,pl_u32 access)
{
    if(!m||!m->device_transfer||(bytes!=1u&&bytes!=2u&&bytes!=4u&&bytes!=8u)
        ||(address&4095u)+bytes>4096u||(access&~7u)
        ||((access&3u)!=MACHINE_MEMORY_READ&&(access&3u)!=MACHINE_MEMORY_WRITE))return MACHINE_RESULT_ENTRY_MAP;
    pl_u64 ignored=0u;return m->device_transfer(m->device_owner,address,bytes,access,0u,&ignored);
}
machine_result vm_memory_device_word(vm_memory *m,pl_u32 port,pl_u64 address,pl_u32 bytes,pl_u32 access,pl_u64 value)
{
    machine_result result=vm_memory_device_check(m,address,bytes,access);if(result)return result;
    result=m->device_transfer(m->device_owner,address,bytes,access,(access&2u)?2u:1u,&value);
    if(!result&&(access&1u))vm_memory_store(m->bytes+port+offsetof(machine_memory_port,value),value,8u);
    return result;
}

static pl_u64 read_word(const pl_u8 *bytes)
{ return vm_memory_load(bytes, 8u); }
static void write_word(pl_u8 *bytes, pl_u64 value, pl_u32 count)
{ vm_memory_store(bytes, value, count); }

static machine_result fault(pl_u8 *port, pl_u64 address,
                             pl_u32 vector, pl_u32 error)
{
    write_word(port + offsetof(machine_memory_port, fault_address), address, 8u);
    write_word(port + offsetof(machine_memory_port, fault_vector), vector, 4u);
    write_word(port + offsetof(machine_memory_port, fault_error), error, 4u);
    return machine_result_make(MACHINE_RESULT_FAULT, vector);
}

static machine_result defer(pl_u8 *port, pl_u64 address, pl_u32 bytes, pl_u32 access)
{
    write_word(port + offsetof(machine_memory_port, request_address), address, 8u);
    write_word(port + offsetof(machine_memory_port, request_bytes), bytes, 4u);
    write_word(port + offsetof(machine_memory_port, request_access), access, 4u);
    return machine_result_make(MACHINE_RESULT_BARRIER, 0u);
}

machine_result vm_memory_access(vm_memory *memory, pl_u32 port_offset,
                                pl_u64 address, pl_u32 bytes,
                                pl_u32 access, pl_u64 value)
{
    vm_memory_abort(memory);
    if (!memory || !memory->bytes || !memory->generation || (port_offset & 7u)
            || (pl_u64)port_offset + sizeof(machine_memory_port) > memory->reserved_bytes
            || (bytes != 1u && bytes != 2u && bytes != 4u && bytes != 8u)
            || (access & ~7u) || ((access & 3u) != MACHINE_MEMORY_READ
                                && (access & 3u) != MACHINE_MEMORY_WRITE))
        return machine_result_make(MACHINE_RESULT_ENTRY_MAP, 0u);
    pl_u8 *port = memory->bytes + port_offset;
    if (read_word(port + offsetof(machine_memory_port, generation)) != memory->generation)
        return machine_result_make(MACHINE_RESULT_STALE_GENERATION, 0u);
    if (!canonical(address) || address > ~0ull - (bytes - 1u)
            || !canonical(address + bytes - 1u))
        return fault(port, address, access & MACHINE_MEMORY_STACK ? 12u : 13u, 0u);
    /* Preflight every fragment before touching payload. Missing translations,
     * nonresident RAM, devices and permission misses request admission. Only
     * an explicitly cached architectural exception is a guest page fault. */
    pl_u32 offsets[2], lengths[2], parts = 0u, consumed = 0u, discard = 0u;
    while (consumed < bytes) {
        pl_u64 current = address + consumed;
        const vm_memory_page *page = vm_memory_find(memory, current);
        if (!page || page->kind == VM_MEMORY_DEFERRED)
            return defer(port, address, bytes, access);
        if(page->kind==VM_MEMORY_DEVICE){
            if(consumed)return MACHINE_RESULT_ENTRY_MAP;
            return vm_memory_device_word(memory,port_offset,address,bytes,access,value);
        }
        if (page->kind == VM_MEMORY_FAULT && (page->rights & (access & 3u)))
            return fault(port, current, page->fault_vector, page->fault_error);
        if ((page->kind != VM_MEMORY_RAM && page->kind != VM_MEMORY_ROM)
                || !(page->rights & (access & 3u)))
            return defer(port, address, bytes, access);
        pl_u32 offset = (pl_u32)(current & 4095u);
        pl_u32 length = 4096u - offset;
        if (length > bytes - consumed) length = bytes - consumed;
        if (page->kind == VM_MEMORY_ROM) discard |= 1u << parts;
        offsets[parts] = page->offset + offset; lengths[parts++] = length;
        consumed += length;
    }
    if (access & MACHINE_MEMORY_WRITE) {
        consumed = 0u;
        for (pl_u32 part = 0u; part < parts; ++part) {
            if (!(discard & (1u << part))) {
                vm_memory_before_write(memory,offsets[part],lengths[part]);
                write_word(memory->bytes + offsets[part], value >> (consumed * 8u), lengths[part]);
                memory->write_touched = 1u;
            }
            consumed += lengths[part];
        }
    } else {
        value = 0u;
        consumed = 0u;
        for (pl_u32 part = 0u; part < parts; ++part)
            for (pl_u32 i = 0u; i < lengths[part]; ++i)
                value |= (pl_u64)memory->bytes[offsets[part] + i] << (consumed++ * 8u);
        write_word(port + offsetof(machine_memory_port, value), value, 8u);
    }
    return machine_result_make(MACHINE_RESULT_DIRECT, 0u);
}

void vm_memory_abort(vm_memory *memory)
{ if (memory) memory->reservation = (vm_memory_reservation){ 0 }; }

machine_result vm_memory_commit_record(vm_memory *memory, pl_u32 port_offset,
                                       const pl_u8 *value, pl_u32 bytes)
{
    if (!memory) return MACHINE_RESULT_ENTRY_MAP;
    vm_memory_reservation saved = memory->reservation;
    vm_memory_abort(memory);
    if (!memory->bytes || !memory->generation || (port_offset & 7u)
            || (pl_u64)port_offset + sizeof(machine_memory_port) > memory->reserved_bytes)
        return MACHINE_RESULT_ENTRY_MAP;
    if (read_word(memory->bytes + port_offset) != memory->generation)
        return MACHINE_RESULT_STALE_GENERATION;
    if (saved.generation != memory->generation || saved.port != port_offset
            || !saved.parts || saved.parts > 2u || !value || !bytes || bytes>16u
            || (saved.discard & VM_MEMORY_WRITE_FRONTIER))
        return MACHINE_RESULT_ENTRY_MAP;
    pl_u32 total=0u;
    for (pl_u32 i=0u;i<saved.parts;++i) {
        if (!saved.lengths[i] || saved.lengths[i]>16u
                || (pl_u64)saved.offsets[i]+saved.lengths[i]>memory->byte_count)
            return MACHINE_RESULT_ENTRY_MAP;
        total+=saved.lengths[i];
    }
    if (total!=bytes) return MACHINE_RESULT_ENTRY_MAP;
    pl_u32 consumed = 0u;
    for (pl_u32 i = 0u; i < saved.parts; ++i) {
        if (!(saved.discard & (1u << i))) {
            vm_memory_before_write(memory,saved.offsets[i],saved.lengths[i]);
            for (pl_u32 j=0u;j<saved.lengths[i];++j)
                memory->bytes[saved.offsets[i]+j]=value[consumed+j];
            memory->write_touched = 1u;
        }
        consumed += saved.lengths[i];
    }
    return 0u;
}

machine_result vm_memory_commit(vm_memory *memory, pl_u32 port_offset, pl_u64 value)
{
    pl_u8 record[8];
    for (pl_u32 i=0u;i<8u;++i) record[i]=(pl_u8)(value>>(i*8u));
    pl_u32 bytes=0u;
    if (memory) for (pl_u32 i=0u;i<memory->reservation.parts && i<2u;++i)
        bytes+=memory->reservation.lengths[i];
    if (bytes>8u) { vm_memory_abort(memory); return MACHINE_RESULT_ENTRY_MAP; }
    return vm_memory_commit_record(memory,port_offset,record,bytes);
}

static machine_result write_frontier(vm_memory *memory, pl_u32 port_offset)
{
    if (!memory || !memory->bytes || !memory->generation || (port_offset & 7u)
            || (pl_u64)port_offset+sizeof(machine_memory_port)>memory->reserved_bytes)
        return MACHINE_RESULT_ENTRY_MAP;
    if (read_word(memory->bytes+port_offset)!=memory->generation)
        return MACHINE_RESULT_STALE_GENERATION;
    const vm_memory_reservation *saved=&memory->reservation;
    if (saved->generation!=memory->generation || saved->port!=port_offset
            || !saved->parts || saved->parts>2u || !(saved->discard & VM_MEMORY_WRITE_FRONTIER))
            return MACHINE_RESULT_ENTRY_MAP;
    if(saved->discard&VM_MEMORY_DEVICE_FRONTIER)
        return saved->parts==1u&&saved->lengths[0]<=8u&&saved->cursor<=saved->lengths[0]
            ?0u:MACHINE_RESULT_ENTRY_MAP;
    pl_u32 total=0u;
    for (pl_u32 i=0u;i<saved->parts;++i) {
        if (!saved->lengths[i] || saved->lengths[i]>VM_MEMORY_MAX_WRITE_BYTES
                || (pl_u64)saved->offsets[i]+saved->lengths[i]>memory->byte_count)
            return MACHINE_RESULT_ENTRY_MAP;
        total+=saved->lengths[i];
    }
    return total<=VM_MEMORY_MAX_WRITE_BYTES && saved->cursor<=total ? 0u : MACHINE_RESULT_ENTRY_MAP;
}

machine_result vm_memory_write_word(vm_memory *memory, pl_u32 port_offset,
                                    pl_u32 offset, pl_u32 bytes, pl_u64 value)
{
    machine_result status=write_frontier(memory,port_offset);
    if (status) { vm_memory_abort(memory); return status; }
    vm_memory_reservation *saved=&memory->reservation;
    if(saved->discard&VM_MEMORY_DEVICE_FRONTIER){
        if(offset||saved->cursor||bytes!=saved->lengths[0]){vm_memory_abort(memory);return MACHINE_RESULT_ENTRY_MAP;}
        saved->device_value=value;saved->cursor=bytes;return 0u;
    }
    pl_u32 total=saved->lengths[0]+(saved->parts==2u ? saved->lengths[1] : 0u);
    if (!bytes || bytes>8u || offset<saved->cursor || offset>total || bytes>total-offset) {
        vm_memory_abort(memory); return MACHINE_RESULT_ENTRY_MAP;
    }
    pl_u32 at=offset,consumed=0u;
    for (pl_u32 i=0u;i<saved->parts && consumed<bytes;++i) {
        if (at>=saved->lengths[i]) { at-=saved->lengths[i]; continue; }
        pl_u32 length=saved->lengths[i]-at;
        if (length>bytes-consumed) length=bytes-consumed;
        if (!(saved->discard & (1u<<i))) {
            vm_memory_before_write(memory,saved->offsets[i]+at,length);
            write_word(memory->bytes+saved->offsets[i]+at,value>>(consumed*8u),length);
            memory->write_touched=1u;
        }
        consumed+=length; at=0u;
    }
    saved->cursor=offset+bytes;
    return 0u;
}

machine_result vm_memory_write_end(vm_memory *memory, pl_u32 port_offset)
{
    machine_result status=write_frontier(memory,port_offset);
    vm_memory_reservation saved=memory?memory->reservation:(vm_memory_reservation){0};
    vm_memory_abort(memory);
    if(!status&&(saved.discard&VM_MEMORY_DEVICE_FRONTIER)){
        if(saved.cursor!=saved.lengths[0])return MACHINE_RESULT_ENTRY_MAP;
        return vm_memory_device_word(memory,port_offset,saved.device_address,saved.lengths[0],MACHINE_MEMORY_WRITE,saved.device_value);
    }
    return status;
}
