#ifndef COZAIC_TREE_H
#define COZAIC_TREE_H

#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "scope.h"

/* One typed tree holds a whole function. The parser builds it without
 * knowing the target; the code generator reads it without parsing.
 * Operands are node numbers, and zero means none. */
enum {
    A_NONE,
    A_CONST,         /* integer: value, high half in a */
    A_REAL,          /* floating: significand in value and a, exponent in b */
    A_COMPLEX,       /* a + b*i, either part may be absent */
    A_STRING,        /* value: first string token */
    A_VAR,           /* value: local */
    A_DATA,          /* value: data symbol */
    A_TLS_DATA,      /* value: thread-local data symbol */
    A_FUNCTION,      /* value: function symbol */
    A_COMPOUND,      /* compound literal. value: local, a: first initializer */
    A_FORMAL_BOUND,  /* a parameter inside a prototype, never evaluated */
    A_DEREF,         /* *a */
    A_MEMBER,        /* a.member at byte offset b:value */
    A_BIT_FIELD,     /* a.member as A_MEMBER, bits described by c */
    A_ADDRESS,       /* &a */
    A_CAST,          /* a converted to the node's type */
    A_UNARY,         /* op a */
    A_BINARY,        /* a op b, computed in the type `value` */
    A_POINTER_OP,    /* a op b on pointers, element size c:value, zero if variable */
    A_ASSIGN,        /* a op= b, computed in the type `value`; element size c:value */
    A_CHANGE,        /* ++ or -- on a by c:b, postfix if value */
    A_CHOICE,        /* a ? b : c */
    A_CALL,          /* function `value`, op arguments from b, signature c */
    A_INDIRECT_CALL, /* the same with callee node `value` */
    A_BIT_COUNT,     /* op: COUNT_TRAILING or COUNT_LEADING zeros of a */
    A_COPY,          /* memcpy(a, b, c:value) */
    A_ATOMIC,        /* op on object type `value` */
    A_VA_START,
    A_VA_ARG,
    A_VA_COPY,
    A_VA_END,
    A_RUNTIME_SIZE, /* size of run-time bound `value` after evaluating bounds b..c */
    A_RUNTIME_CAST, /* a after evaluating bounds b..c */

    S_EXPRESSION, /* evaluate a, discard */
    S_INITIALIZE, /* local `value` from initializers starting at a */
    S_BOUNDS,     /* evaluate run-time bounds b..c */
    S_ALLOCATE,   /* reserve the run-time sized local `value` */
    S_RELEASE,    /* restore the stack saved by local value-1, if any */
    S_IF,         /* a ? list b : list c */
    S_WHILE,      /* while (a) list b, then list c. value: locals before the loop */
    S_DO,         /* do list b, then list c, while (a). value: locals before the loop */
    S_SWITCH,     /* on a: list b, sorted S_CASE chain c, label op or zero */
    S_CASE,       /* constant value in value and a, label op, linked by c */
    S_LABEL,      /* label `value`, with c locals before it */
    S_GOTO,       /* to label `value`, after releasing local c-1 */
    S_TRANSFER,   /* c words of op bytes to address a, from address b or copies of b */
    S_BREAK,
    S_CONTINUE,
    S_RETURN
};
enum { COUNT_TRAILING, COUNT_LEADING };
enum { UNSIGNED_BIT_FIELD = 1u << 16 };

typedef struct {
    U16 kind, calls; /* calls: evaluation reaches a call instruction */
    U32 ty, op, a, b, c, value, site;
    U32 next; /* the next argument, or the next statement of a list */
} Node;
/* Even the shortest statement spends about a token on each node. */
enum { LIM_AST = LIM_TOKENS };
extern Node ast[LIM_AST];
/* Deepest nesting the code generator follows. */
enum { LIM_TREE_DEPTH = 512 };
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
int register_place(U32 id);
int writable(U32 n);
U32 lvalue_type(U32 n);
U64 pointer_stride(U32 type, U32 site);
int same_tree(U32 a, U32 b);

static inline U32 leaf_at(U32 kind, U32 type, U32 value, U32 qualifiers, U32 site) {
    return add_node(kind, type, qualifiers, 0, 0, 0, value, site);
}
static inline U32 leaf(U32 kind, U32 ty, U32 value) {
    return leaf_at(kind, ty, value, 0, tok[pos].offset & TOKEN_SITE_MASK);
}
static inline U32 integer_leaf(U32 ty, U64 bits, U32 at) {
    return add_node(A_CONST, ty, 0, (U32)(bits >> 32), 0, 0, (U32)bits, at & TOKEN_SITE_MASK);
}
static inline U32 operator_ast(U32 kind, U32 op, U32 ty, U32 a, U32 b, U32 c, U32 site) {
    return add_node(kind, ty, op, a, b, c, 0, tok[site].offset & TOKEN_SITE_MASK);
}
static inline U32 op_ast(U32 kind, U32 op, U32 ty, U32 a, U32 b, U32 c) {
    return operator_ast(kind, op, ty, a, b, c, pos);
}
static inline int member_place(U32 kind) { return kind == A_MEMBER || kind == A_BIT_FIELD; }
static inline int integer_atom(const Node *n) { return n->kind == A_CONST; }
static inline U64 atom_value(const Node *n) {
    return integer_bits((U64)n->a << 32 | n->value, n->ty);
}
/* An object with an address of its own. */
static inline int storage(const Node *n) {
    return n->kind == A_VAR || n->kind == A_DATA || n->kind == A_DEREF || n->kind == A_MEMBER;
}
/* An array or function named in an expression is only an address. */
static inline int only_address(const Node *n) {
    return n->ty >= TY_DERIVED && (array_type(n->ty) || function_type(n->ty));
}
static inline U64 element_size(const Node *n) { return (U64)n->c << 32 | n->value; }
static inline U64 member_offset(const Node *n) { return (U64)n->b << 32 | n->value; }

#endif
