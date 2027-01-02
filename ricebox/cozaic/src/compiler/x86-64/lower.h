#ifndef COZAIC_X86_64_LOWER_H
#define COZAIC_X86_64_LOWER_H

#include "operand.h"
#include "../symbol.h"

/* Translate one parsed definition and append it to the text section. */
void generate_function(Fn *f, U32 statements);

/* Arithmetic on any C type. The operands have the common type, except
 * the count of a shift and a real operand of a complex operation. */
Operand operate(U32 op, U32 type, Operand left, Operand right, U32 want);
Operand convert(Operand value, U32 to, U32 want);

#endif
