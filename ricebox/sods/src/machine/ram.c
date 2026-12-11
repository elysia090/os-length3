#include "memory.h"
#include "cpu/writes.h"
#include <stddef.h>
#ifdef SODS_MACHINE_CPU
#include "devices/ports.h"
#include "cpu/core.h"
#endif

extern uint8_t __heap_base;
static uint8_t *ram;
static uint32_t bytes;
static uint64_t address_mask;

// One zero-filled RAM allocation per machine. No input can address the Wasm
// stack, control state or translation cache. An unsuccessful init owns nothing.
MACHINE_PORT("initPhysical")
int machine_init_physical(uint32_t frames, uint32_t physical_bits) {
    if (ram || !frames || frames > (1u<<18) || physical_bits<36 || physical_bits>52)
        return 0;
    const uint32_t start=((uint32_t)(uintptr_t)&__heap_base+4095u)&~4095u;
    const uint32_t length=frames<<12;
#ifdef SODS_MACHINE_CPU
    // Exactly one private bit per admitted physical frame, outside guest RAM.
    const uint32_t want=(start+length+((frames+7u)>>3)+65535u)>>16;
#else
    const uint32_t want=(start+length+65535u)>>16;
#endif
    const uint32_t have=__builtin_wasm_memory_size(0);
    if (want>have && __builtin_wasm_memory_grow(0,want-have)==(size_t)-1) return 0;
    ram=(uint8_t *)(uintptr_t)start;
    bytes=length;
#ifdef SODS_MACHINE_CPU
    cpu_watch_bitmap(ram,ram+length);
#endif
    address_mask=((UINT64_C(1)<<physical_bits)-1)&~UINT64_C(4095);
    return 1;
}
uint8_t *machine_ram_span(uint64_t gpa, uint32_t n) {
    if (!ram || n>bytes || gpa>bytes-n) return 0;
#ifdef SODS_MACHINE_CPU
    if (pages_remaining && n &&
        !device_pages_cover((uint32_t)gpa >> 12, ((uint32_t)gpa + n - 1) >> 12, 1))
        return 0;
#endif
    return ram+(uint32_t)gpa;
}
uint64_t machine_ram_address_mask(void) { return address_mask; }

#ifdef SODS_MACHINE_CPU
// Diagnostic reads/writes cannot initiate guest transactions.
static int backed(uint64_t at, uint32_t n) {
    return !pages_remaining || !n || at > bytes || n > bytes || at > bytes - n ||
           device_pages_cover((uint32_t)at >> 12, ((uint32_t)at + n - 1) >> 12, 0);
}
#endif
MACHINE_PORT("putPhysical8")
int machine_put_physical8(uint64_t gpa, uint32_t value) {
#ifdef SODS_MACHINE_CPU
    if (!backed(gpa, 1))
        return 0;
#endif
    uint8_t *p=machine_ram_span(gpa,1);
    if (!p || value>255) return 0;
    *p=(uint8_t)value; MACHINE_COMMITTED(p,1); return 1;
}
MACHINE_PORT("putPhysical64")
int machine_put_physical64(uint64_t gpa, uint64_t value) {
#ifdef SODS_MACHINE_CPU
    if (!backed(gpa, 8))
        return 0;
#endif
    uint8_t *p=machine_ram_span(gpa,8);
    if (!p) return 0;
    __builtin_memcpy(p,&value,8);MACHINE_COMMITTED(p,8);
    return 1;
}
MACHINE_PORT("getPhysical8")
int machine_get_physical8(uint64_t gpa) {
#ifdef SODS_MACHINE_CPU
    if (!backed(gpa, 1))
        return MACHINE_PAGE_ABSENT;
#endif
    const uint8_t *p=machine_ram_span(gpa,1);
    return p ? *p : MACHINE_NO_RAM;
}

#ifdef SODS_MACHINE_CPU
// The guest RAM is already allocated, but these specific frames have an
// external immutable backing source. Once supplied, they are ordinary guest
// RAM forever. No page scan, duplicate cold request, or page copy on a hit.
unsigned pages_remaining;
static uint32_t source_first, source_count;
static uint8_t *resident;
MACHINE_PORT("enablePageSource") int enable_page_source(uint32_t first, uint32_t count) {
    const unsigned frames = bytes >> 12;
    if (!ram || cpu.booted || resident || !count || count > frames || first > frames - count)
        return 0;
    // The code-watch bitmap immediately follows RAM. This optional bitmap
    // needs exactly one bit per source frame and no writes to initialize.
    uint8_t *p = ram + bytes + ((frames + 7) >> 3);
    uint32_t end = (uint32_t)(uintptr_t)p + ((count + 7) >> 3), want = (end + 65535) >> 16;
    uint32_t have = __builtin_wasm_memory_size(0);
    if (want > have && __builtin_wasm_memory_grow(0, want - have) == (size_t)-1)
        return 0;
    resident = p;
    source_first = first;
    source_count = count;
    pages_remaining = count;
    return 1;
}
int device_pages_cover(uint32_t first, uint32_t last, int request) {
    if (first < source_first)
        first = source_first;
    if (last >= source_first + source_count)
        last = source_first + source_count - 1;
    for (uint32_t frame = first; frame <= last; frame++) {
        unsigned i = frame - source_first;
        if (!(resident[i >> 3] & (1u << (i & 7)))) {
            if (request)
                (void)device_issue(DEVICE_PAGE, frame);
            return 0;
        }
    }
    return 1;
}
MACHINE_PORT("pageDestination") uint32_t page_destination(uint64_t id, uint32_t frame) {
    if (cpu.status != CORE_PAGE || !device_matches(DEVICE_PAGE, id, frame))
        return 0;
    return (uint32_t)(uintptr_t)(ram + (frame << 12));
}
MACHINE_PORT("installPage") int install_page(uint64_t id, uint32_t frame) {
    if (!page_destination(id, frame))
        return 0;
    unsigned i = frame - source_first;
    resident[i >> 3] |= 1u << (i & 7);
    --pages_remaining;
    device_done(DEVICE_PAGE);
    cpu.status = CORE_RUN;
    return 1;
}
int machine_physical_ready(void) { return ram != 0; }
uint32_t machine_ram_size(void) { return bytes; }
#endif
