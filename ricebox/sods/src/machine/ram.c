#include "memory.h"
#include "cpu/writes.h"
#include <stddef.h>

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
    return ram+(uint32_t)gpa;
}
uint64_t machine_ram_address_mask(void) { return address_mask; }

MACHINE_PORT("putPhysical8")
int machine_put_physical8(uint64_t gpa, uint32_t value) {
    uint8_t *p=machine_ram_span(gpa,1);
    if (!p || value>255) return 0;
    *p=(uint8_t)value; MACHINE_COMMITTED(p,1); return 1;
}
MACHINE_PORT("putPhysical64")
int machine_put_physical64(uint64_t gpa, uint64_t value) {
    uint8_t *p=machine_ram_span(gpa,8);
    if (!p) return 0;
    __builtin_memcpy(p,&value,8);MACHINE_COMMITTED(p,8);
    return 1;
}
MACHINE_PORT("getPhysical8")
int machine_get_physical8(uint64_t gpa) {
    const uint8_t *p=machine_ram_span(gpa,1);
    return p ? *p : MACHINE_NO_RAM;
}
