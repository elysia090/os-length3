#ifndef SODS_MACHINE_CPU_WRITES_H
#define SODS_MACHINE_CPU_WRITES_H
// Called only after a successful RAM commit, on the already-checked span.
// The standalone memory instrument has no translator and emits no hooks.
#ifdef SODS_MACHINE_CPU
#include <stdint.h>
void cpu_watch_bitmap(uint8_t *ram, uint8_t *map);
void cpu_wrote_ram(const uint8_t *p, unsigned n);
#define MACHINE_COMMITTED(p, n) cpu_wrote_ram(p, n)
#else
#define MACHINE_COMMITTED(p, n) ((void)0)
#endif
#endif
