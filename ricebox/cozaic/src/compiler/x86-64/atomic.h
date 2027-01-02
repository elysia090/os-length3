#ifndef COZAIC_X86_64_ATOMIC_H
#define COZAIC_X86_64_ATOMIC_H

#include "operand.h"

/* Sequentially consistent operations. Naturally aligned objects of 1, 2,
 * 4 and 8 bytes use one instruction, others the run-time library. */
int atomic_lock_free(U32 type);
Operand atomic_load(Operand object);
void atomic_store(Operand object, Operand value);
Operand atomic_exchange(Operand object, Operand value);
/* Replace the object by (object op right), computed in the type
 * `common`, and return the value before or after. */
Operand atomic_update(U32 op, U32 common, Operand object, Operand right, int previous);
Operand atomic_compare(Operand object, Operand expected, Operand desired);

#endif
