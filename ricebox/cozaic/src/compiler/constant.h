#ifndef COZAIC_CONSTANT_H
#define COZAIC_CONSTANT_H

#include "base.h"
#include "type.h"
#include "source.h"
#include "literal.h"
#include "scope.h"
#include "tree.h"

extern U32 const_context;
extern int complex_values;

RealBits cast_constant(RealBits value, U32 from, U32 to, U32 site);
RealBits unary_arithmetic_constant(const Node *n, RealBits operand);
RealBits binary_arithmetic_constant(const Node *n, RealBits left, RealBits right);
RealBits evaluate_arithmetic(U32 root, U32 count, const char *required, int real_operands);
RealBits arithmetic_initializer(U32 root, U32 count, U32 type);
U64 file_integer_initializer(U32 type);
int integer_constant_expression(Body *x, U64 *value, U32 *type, const char *required);
int array_designator(Body *x, U64 *index);
int array_bound(Body *x, U64 *extent, U32 *node);

static inline RealBits real_node(const Node *n) {
    return (RealBits){(U64)n->a << 32 | n->value, (U16)n->b};
}
static inline int constant_truth(U32 type, RealBits value) {
    if (!floating_type(type)) return value.bits != 0;
    return unpack_real(type, value).magnitude != 0;
}
static inline U64 evaluate_constant(U32 root, U32 count, const char *required) {
    if (root && !errmsg && integer_atom(ast + root)) return atom_value(ast + root);
    return evaluate_arithmetic(root, count, required, 0).bits;
}

#endif
