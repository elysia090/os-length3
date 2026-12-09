#ifndef SODS_MACHINE_CODE_DEPENDENCIES_H
#define SODS_MACHINE_CODE_DEPENDENCIES_H
#include <stdint.h>

/* Four checked ways per dispatch set. One extra subscriber exists only while
   the CPU is reading or the host is compiling an unpublished unit. */
enum { CODE_WAYS = 4, CODE_SETS = 32, CODE_SLOTS = CODE_WAYS * CODE_SETS, CODE_PENDING = CODE_SLOTS };
void code_begin(void);
void code_span(const uint8_t *physical, uint64_t linear, unsigned leaf_shift);
void code_consumed(unsigned bytes);
unsigned code_live(unsigned slot);
void code_forget(unsigned slot);
void code_publish(unsigned slot);
void code_invlpg(uint64_t linear);
void code_change_context(void);
#endif
