#ifndef COZAIC_X86_64_COMPLEX_H
#define COZAIC_X86_64_COMPLEX_H

#include "operand.h"

/* A complex value is an object in memory holding two real components. */
Operand complex_value(U32 type, Operand real, Operand imaginary);
/* Each operand is complex of the given type or real of its component
 * type. C keeps a real operand real, so signs of zero survive. */
Operand complex_operation(U32 op, U32 type, Operand left, Operand right);
Operand complex_equality(U32 op, Operand left, Operand right);
Operand complex_negation(Operand value);
Operand complex_conversion(Operand value, U32 to);

#endif
