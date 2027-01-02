#ifndef COZAIC_X86_64_INTEGER_H
#define COZAIC_X86_64_INTEGER_H

#include "operand.h"
#include "../token.h"

/* Operands have the type of the operation, except the count of a shift.
 * Every function releases what it is given. */
Operand integer_operation(U32 op, U32 type, Operand left, Operand right, U32 want);
Operand integer_unary(U32 op, U32 type, Operand value, U32 want);
enum Condition compare_integers(U32 op, U32 type, Operand left, Operand right);
/* Apply + - & | ^ or a constant shift to an object in place. */
void modify_integer(U32 op, const Operand *object, Operand right);
int modifies_in_place(U32 op, const Operand *right);

/* The operator of a compound assignment. */
U32 base_operator(U32 op);
static inline int comparison(U32 op) {
    return op == '<' || op == '>' || op == T_LE || op == T_GE || op == T_EQ || op == T_NE;
}

#endif
