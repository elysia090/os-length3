#ifndef SODS_MACHINE_UNIT_CACHE_H
#define SODS_MACHINE_UNIT_CACHE_H
#include <stdint.h>
void begin_unit(uint64_t rip, uint64_t context);
void fetched_page(const uint8_t *proved_ram_pointer);
#endif
