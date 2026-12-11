#ifndef SODS_MACHINE_LEGACY_H
#define SODS_MACHINE_LEGACY_H
#include <stdint.h>
/* Each device and its clock belong to exactly one CPU Wasm instance. */
extern unsigned legacy_enabled;
void legacy_device_line(unsigned irq,unsigned high);
void pic_init(void);
void pic_line(unsigned irq, unsigned high);
void pic_edge0(void);
int pic_timer_eligible(void), pic_pending(void), pic_take(void);
int pic_port(unsigned write, unsigned port, uint8_t *value);
void pit_init(void);
int pit_port(unsigned write, unsigned port, uint8_t *value);
void pit_elapse(uint64_t ticks);
uint32_t pit_next(void);
uint64_t clock_horizon(void);
void clock_begin(unsigned ops);
void clock_sync_prefix(void);
void clock_finish(int retired);
unsigned clock_elements(unsigned n);
void clock_completed_elements(unsigned n);
int clock_deliver(void);
int clock_irq_inflight(void);
#endif
