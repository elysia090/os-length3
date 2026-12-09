#ifndef SODS_MACHINE_CPU_PAGE_MODE_H
#define SODS_MACHINE_CPU_PAGE_MODE_H
#include <stdint.h>
// Additions to the CPU build only. Rights, TLBs, A/D marking, ordered memory
// accesses and actual declared RAM remain the one machine memory path.
enum walk_format { IA32E_PAGES, PAE_PAGES, LEGACY_PAGES };
struct cpu_paging {
    uint64_t pdpte[4];
    enum walk_format format;
    unsigned nx;
};
extern struct cpu_paging machine_format;
int cpu_load_root(uint64_t cr3, enum walk_format mode, unsigned nx);
void cpu_set_xd(unsigned nx);
#endif
