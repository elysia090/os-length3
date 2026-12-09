#ifndef SODS_MACHINE_MEMORY_H
#define SODS_MACHINE_MEMORY_H

#include <stdint.h>

// Machine physical addresses are never host or Wasm addresses. Only machine_ram_span
// may turn a GPA into a local byte span after checking the complete range.
enum { MACHINE_NO_ROOT=-1, MACHINE_NONCANONICAL=-2, MACHINE_NOT_PRESENT=-3,
       MACHINE_RESERVED=-4, MACHINE_NO_RAM=-5, MACHINE_PROTECTION=-6, MACHINE_BAD_ARGUMENT=-7, MACHINE_PAGE_ABSENT=-8 };
enum { ACCESS_WRITE=1, ACCESS_EXEC=2, ACCESS_USER=4, ACCESS_WP=8 };
struct resolved {uint64_t gpa;uint32_t remaining;
#ifdef SODS_MACHINE_CPU
    unsigned leaf_shift; /* translation proof retained by decoded code */
#endif
};
int machine_has_root(void);
int machine_canonical(uint64_t linear);
int machine_resolve(uint64_t va,unsigned access,struct resolved *out);
#define MACHINE_PORT(name) __attribute__((export_name(name)))
uint8_t *machine_ram_span(uint64_t gpa, uint32_t length);
uint64_t machine_ram_address_mask(void);
int machine_get_physical8(uint64_t gpa);
int machine_read_linear8(uint64_t va);
int64_t machine_translate_read(uint64_t linear);
#endif
