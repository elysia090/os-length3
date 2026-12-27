#ifndef COZAIC_TREE_H
#define COZAIC_TREE_H

#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "scope.h"

enum {
    A_CONST = 1,
    A_VAR,
    A_INDEX,
    A_DATA,
    A_CALL,
    A_BINARY,
    A_UNARY,
    A_ASSIGN,
    A_CHANGE,
    A_CHOICE,
    A_MEMBER,
    A_PAIR,
    A_CAST,
    A_CONST64,
    A_WIDTH_CAST,
    A_CTZ,
    A_BYTE_INDEX,
    A_COPY_FIXED,
    A_BYTE_OFFSET,
    A_CLZLL,
    A_BYTE_STEP,
    A_CTZLL,
    A_STRING,
    A_INDIRECT_CALL,
    A_MUTABLE_ASSIGN,
    A_ADDRESS,
    A_DEREF,
    A_FUNCTION,
    A_POINTER_OP,
    A_BIT_FIELD,
    A_COMPOUND,
    A_RUNTIME_SIZE,
    A_RUNTIME_CAST,
    A_FORMAL_BOUND,
    A_REAL,
    A_VA_START,
    A_VA_ARG,
    A_VA_COPY,
    A_VA_END,
    A_TLS_DATA,
    A_COMPLEX,
    A_ATOMIC
};
enum { UNSIGNED_BIT_FIELD = 1u << 16 };
#define CALL_ABI_PLAN (1u << 31)
typedef struct {
    U32 kind, ty, op, a, b, c, value;
    union {
        U32 narg, site;
    };
    U32 next; /* Set by the argument chain that uses the row. */
} Node;

extern Node ast[LIM_AST];
extern U32 na;

U32 add_node(U32 kind, U32 type, U32 op, U32 a, U32 b, U32 c, U32 value, U32 site);
void integer_scalar(U32 n);
U32 value_type(U32 n);
int scalar_value(U32 n);
int null_pointer_constant(U32 n);
int compatible_pointees(U32 a, U32 b, int allow_void);
void matches(U32 n, U32 ty);
void matches_argument(U32 n, U32 ty, int visible, U32 call_site);
int object_place(U32 kind);
int lvalue(U32 n);
int register_place(Body *x, U32 id);
int writable(U32 n);
U32 lvalue_type(U32 n);
U64 pointer_stride(U32 type, U32 site);

static inline U32 leaf_at(U32 kind, U32 type, U32 value, U32 qualifiers, U32 site) {
    return add_node(kind, type, qualifiers, 0, 0, 0, value, site);
}
static inline U32 leaf(U32 kind, U32 ty, U32 value) {
    return leaf_at(kind, ty, value, 0, tok[pos].offset & TOKEN_SITE_MASK);
}
static inline U32 integer_leaf(U32 ty, U64 bits, U32 at) {
    const U32 high = (U32)(bits >> 32);
    return add_node(wide_integer(ty) && high ? A_CONST64 : A_CONST, ty, 0, high, 0, 0, (U32)bits,
                    at & TOKEN_SITE_MASK);
}
static inline U32 operator_ast(U32 kind, U32 op, U32 ty, U32 a, U32 b, U32 c, U32 site) {
    return add_node(kind, ty, op, a, b, c, 0, tok[site].offset & TOKEN_SITE_MASK);
}
static inline U32 op_ast(U32 kind, U32 op, U32 ty, U32 a, U32 b, U32 c) {
    return operator_ast(kind, op, ty, a, b, c, pos);
}
static inline int member_place(U32 kind) { return kind == A_MEMBER || kind == A_BIT_FIELD; }
static inline int integer_atom(const Node *n) { return n->kind == A_CONST || n->kind == A_CONST64; }
static inline U64 atom_value(const Node *n) {
    return integer_bits((n->kind == A_CONST64 ? (U64)n->a << 32 : 0u) | n->value, n->ty);
}

#endif
