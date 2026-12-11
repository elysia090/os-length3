#ifndef SODS_MACHINE_UNIT_CACHE_H
#define SODS_MACHINE_UNIT_CACHE_H
#include <stdint.h>
enum { MAX_OPS = 32 };
void set_unit_ops(unsigned ops, int deadline_cut);
void begin_unit(uint64_t rip, uint64_t context);
#endif
