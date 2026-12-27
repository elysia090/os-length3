#include "tree.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "symbol.h"
#include "constant.h"
#include "scope.h"
#include "declaration.h"

Node ast[LIM_AST];
U32 na;
/* Fill the live arena row in place. These constructors run for each
 * expression node, including ordinary references and integer leaves. */
inline U32 add_node(U32 kind, U32 type, U32 op, U32 a, U32 b, U32 c, U32 value, U32 site) {
    const U32 id = ++na;
    if (id >= LIM_AST) {
        fail(tok[pos].offset, "expression too complex");
        return 0;
    }
    Node *node = ast + id;
    node->kind = (U16)kind;
    node->calls = 0;
    node->next = 0;
    node->ty = type;
    node->op = op;
    node->a = a;
    node->b = b;
    node->c = c;
    node->value = value;
    node->site = site;
    return id;
}
void integer_scalar(U32 n) {
    if (n && !value_integer(ast[n].ty)) {
        if (ast[n].kind == A_DEREF && ast[n].ty == TY_VOID)
            fail(ast[n].site, "void indirection has no integer value");
        else
            fail(tok[pos].offset, "expected an integer value");
    }
}
U32 value_type(U32 n) {
    const U32 type = ast[n].ty;
    if (type < TY_DERIVED) return type;
    if (array_type(type)) return pointer_to(pointed_type(type));
    if (function_type(type)) return pointer_to(type);
    return type;
}
int scalar_value(U32 n) {
    const U32 type = value_type(n);
    if (n && !value_integer(type) && !floating_or_complex(type) && !pointer_type(type))
        fail(tok[pos].offset, "expected a scalar value");
    return n && !errmsg;
}
int null_pointer_constant(U32 n) {
    const Node *value = ast + n;
    if (!n || errmsg) return 0;
    if (value->kind == A_CAST && pointer_type(value->ty) && pointed_type(value->ty) == TY_VOID)
        return null_pointer_constant(value->a);
    if (!value_integer(value->ty)) return 0;
    if (value->kind == A_CONST) return atom_value(value) == 0;
    if (value->kind != A_CAST && value->kind != A_UNARY && value->kind != A_BINARY &&
        value->kind != A_CHOICE)
        return 0;
    const U32 prior = at_error;
    const U64 bits = evaluate_constant(n, "expected integer constant");
    const int null = !errmsg && !bits;
    errmsg = 0;
    at_error = prior;
    return null;
}
/* Only the first pointed-to level can gain qualifiers implicitly. */
int compatible_pointees(U32 a, U32 b, int allow_void) {
    const U32 left = unqualified(a), right = unqualified(b);
    if (!((a ^ b) & QUAL_ATOMIC) && compatible_type(left, right)) return 1;
    return allow_void && (left == TY_VOID || right == TY_VOID) && !function_type(left) &&
           !function_type(right);
}
static int pointer_conversion(U32 n, U32 to) {
    const U32 from = value_type(n);
    if (pointer_type(from)) {
        const U32 a = pointed_type(from), b = pointed_type(to);
        if (!(a & (QUALIFIERS & ~QUAL_ATOMIC) & ~b) && compatible_pointees(a, b, 1)) return 1;
    }
    return null_pointer_constant(n);
}
void matches(U32 n, U32 ty) {
    if (!n || errmsg) return;
    const U32 from = ast[n].ty;
    if (ty <= TY_ULLONG) {
        if (from > TY_ULLONG && !floating_or_complex(from)) integer_scalar(n);
        return;
    }
    if (pointer_type(ty)) {
        if (!pointer_conversion(n, ty)) fail(tok[pos].offset, "incompatible pointer value");
    } else if (ty == TY_BOOL && pointer_type(value_type(n))) {
        return;
    } else if (agg(ty)) {
        if (from != ty) fail(tok[pos].offset, "expected matching pair type");
    } else if (floating_or_complex(ty)) {
        if (!floating_or_complex(from)) integer_scalar(n);
    } else if (!floating_or_complex(from))
        integer_scalar(n);
}
void matches_argument(U32 n, U32 ty, int visible, U32 call_site) {
    if (!n || errmsg) return;
    if (!visible) {
        if (narrow_integer(ty) || narrow_integer(ast[n].ty)) {
            fail(tok[call_site].offset, narrow_visible);
            return;
        }
        if (pointer_type(ty)) {
            fail(tok[call_site].offset,
                 "pointer forwarding requires a visible function declaration");
            return;
        }
    }
    matches(n, ty);
}
int object_place(U32 kind) {
    switch (kind) {
    case A_VAR:
    case A_DATA:
    case A_TLS_DATA:
    case A_DEREF:
    case A_STRING:
    case A_COMPOUND: return 1;
    default: return 0;
    }
}
int lvalue(U32 n) {
    const Node *place = ast + n;
    while (member_place(place->kind)) place = ast + place->a;
    return object_place(place->kind);
}
/* An element of a register array is reached through its decayed name. */
int register_place(U32 id) {
    const Node *place = ast + id;
    while (member_place(place->kind)) place = ast + place->a;
    if (place->kind == A_DEREF && ast[place->a].kind == A_POINTER_OP) {
        place = ast + ast[place->a].a;
        if (!array_type(place->ty)) return 0;
    }
    return place->kind == A_VAR && (place->op & OBJECT_REGISTER);
}
int writable(U32 n) {
    const Node *place = ast + n;
    if (!n || place->ty == TY_VOID ||
        (place->ty >= TY_DERIVED && (array_type(place->ty) || function_type(place->ty))))
        return 0;
    if (agg(place->ty) && (records[place->ty - RECORD_BASE].flags & RECORD_CONST)) return 0;
    while (member_place(place->kind) && !(place->op & QUAL_CONST)) place = ast + place->a;
    return !(place->op & QUAL_CONST) && object_place(place->kind);
}
U32 lvalue_type(U32 n) {
    const Node *place = ast + n;
    U32 qualifiers = place->op & QUALIFIERS;
    while (member_place(place->kind)) {
        place = ast + place->a;
        qualifiers |= place->op & (QUAL_CONST | QUAL_VOLATILE);
    }
    return qualify(ast[n].ty, qualifiers);
}
U64 pointer_stride(U32 type, U32 site) {
    const U32 target = unqualified(pointed_type(type));
    if (!pointer_type(type) || target == TY_VOID || function_type(target) ||
        (enum_type(target) && !complete_enum(target)) ||
        (agg(target) && !complete_record(target, site)) ||
        (array_type(target) && array_extent(target) == ARRAY_UNSIZED)) {
        fail(tok[site].offset, "pointer arithmetic requires a complete object type");
        return 1;
    }
    return object_size(target);
}
/* Whether two expressions without effects compute the same from the same
 * state. */
int same_tree(U32 a, U32 b) {
    if (a == b) return 1;
    if (!a || !b) return 0;
    const Node *x = ast + a, *y = ast + b;
    if (x->kind != y->kind || x->ty != y->ty || x->op != y->op || x->value != y->value) return 0;
    switch (x->kind) {
    case A_CONST: return x->a == y->a;
    case A_VAR:
    case A_DATA: return 1;
    case A_CHOICE: return same_tree(x->a, y->a) && same_tree(x->b, y->b) && same_tree(x->c, y->c);
    case A_BINARY:
    case A_POINTER_OP: return x->c == y->c && same_tree(x->a, y->a) && same_tree(x->b, y->b);
    case A_MEMBER: return x->b == y->b && same_tree(x->a, y->a);
    case A_DEREF:
    case A_ADDRESS:
    case A_CAST:
    case A_UNARY: return same_tree(x->a, y->a);
    default: return 0;
    }
}
