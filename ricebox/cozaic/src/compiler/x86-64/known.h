#ifndef COZAIC_X86_64_KNOWN_H
#define COZAIC_X86_64_KNOWN_H

#include "encode.h"

/* What the registers and flags are known to hold while a function is
 * emitted, so that nothing is loaded, extended or tested twice. A claim
 * is made by whoever emits a load or store and lasts until an instruction
 * may change either side. Where paths meet, what all of them know stays
 * (sods/proof/Execution.lean: justified_run). */
void begin_known(void);
void known_new_label(U32 label);
void forget_known(void);
void known_instruction(U32 opcode, U32 field, const Place *place);
void known_call(void);

/* The register now holds what loading the place would give, or after a
 * store, has the stored bytes at its low end. */
void learn_load(U32 reg, const Place *place, U32 width, int sign, U32 to_width);
void learn_store(U32 reg, const Place *place, U32 width);
/* A variable was just set from another register, which is its copy now. */
void learn_copy(U32 variable, U32 from, U32 width);
/* A register that holds what this load would give, `want` if it does, or
 * NO_REGISTER.
 * `low_only` tells that only its low bytes do. */
U32 known_register(const Place *place, U32 width, int sign, U32 to_width, U32 want, int *low_only);
int holds_known(U32 reg);
/* The condition under which this register is not zero, or NO_CONDITION
 * if the flags do not tell. */
enum { NO_CONDITION = 16 };
U32 known_truth(U32 reg, U32 width);

void known_at_jump(U32 label);             /* a path leaves for a label */
void known_at_label(U32 label, int falls); /* all paths but the one above came before */
void known_at_unknown_label(U32 label);    /* others may come later */

#endif
