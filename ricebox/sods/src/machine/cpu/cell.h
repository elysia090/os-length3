#ifndef SODS_MACHINE_CPU_CELL_H
#define SODS_MACHINE_CPU_CELL_H
#include <stdint.h>

// A checked, private scalar write grant lasts only inside one synchronous
// machine instruction. No callback, second EA translation or host pointer.
struct cpu_cell {
    uint8_t *first, *second;
    unsigned first_count;
};
int machine_prepare_write(uint64_t va, unsigned width, unsigned level, unsigned wp,
                          struct cpu_cell *cell);
#endif
