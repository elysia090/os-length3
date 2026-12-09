#ifndef SODS_MACHINE_MEMORY_H
#define SODS_MACHINE_MEMORY_H

#include <stdint.h>

// Machine physical addresses are never host or Wasm addresses. Only machine_ram_span
// may turn a GPA into a local byte span after checking the complete range.
enum { MACHINE_NO_ROOT=-1, MACHINE_NONCANONICAL=-2, MACHINE_NOT_PRESENT=-3,
       MACHINE_RESERVED=-4, MACHINE_NO_RAM=-5 };
#define MACHINE_PORT(name) __attribute__((export_name(name)))
uint8_t *machine_ram_span(uint64_t gpa, uint32_t length);
uint64_t machine_ram_address_mask(void);
int machine_get_physical8(uint64_t gpa);
int machine_read_linear8(uint64_t va);
int64_t machine_translate_read(uint64_t linear);
#endif
