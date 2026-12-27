#ifndef COZAIC_X86_64_REAL_H
#define COZAIC_X86_64_REAL_H

#include "operand.h"
#include "../literal.h"

/* float and double are computed in vector registers. A long double is an
 * object in memory that passes through the x87 stack one operation at a
 * time, so that stack is empty between operations. */
Operand real_constant(U32 type, RealBits value);
Operand real_operation(U32 op, U32 type, Operand left, Operand right, U32 want);
Operand real_negation(Operand value, U32 want);

/* An outcome in the flags. An unordered comparison sets the parity flag,
 * which matters only to == and !=. */
typedef struct {
    enum Condition cc;
    int parity;
} Test;
Test compare_reals(U32 op, U32 type, Operand left, Operand right);
Test test_real(Operand value); /* whether it differs from zero */
Operand test_result(Test test, U32 type, U32 want);
Operand real_to_integer(Operand value, U32 to, U32 want);
Operand integer_to_real(Operand value, U32 to, U32 want);
Operand real_to_real(Operand value, U32 to, U32 want);
void push_x87(const Operand *object); /* load a real object onto the x87 stack */
void pop_x87(const Operand *object);

#endif
