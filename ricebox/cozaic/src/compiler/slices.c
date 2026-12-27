#include "slices.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "scope.h"
#include "tree.h"
#include "initializer.h"

/* A value computed from inputs that no lap writes is the same in every
 * lap (sods/proof/Execution.lean: slice_run). The loop becomes
 *
 *     if (test) { value = ...; do { ... } while (test); }
 *
 * so the value is computed only where the first lap would compute it. It
 * is looked for only where that lap surely arrives: up to the first
 * branch, and up to the first call if computing it could fail. */
enum { LIM_SLICES = 8, LIM_SEARCH = 4096, NODES_NEEDED = 1024, WORTH = 4 };
typedef struct {
    U32 node, local;
} Slice;
static Slice slices[LIM_SLICES];
static U32 nslices, work, loop_id;
static U32 written_in[LIM_LOCALS]; /* the last loop found to write a local */
static int writes_memory, calls, incomplete;

static void note_effects(U32 id);
static void note_store(U32 id) {
    const Node *n = ast + id;
    while (n->kind == A_MEMBER || n->kind == A_BIT_FIELD) n = ast + n->a;
    if (n->kind == A_VAR && !(locals[n->value].flags & LOCAL_ADDRESSED))
        written_in[n->value] = loop_id;
    else
        writes_memory = 1;
    note_effects(id);
}
static void note_initializers(U32 first) {
    for (U32 i = first; i; i = initializers[i - 1u].next)
        if (initializers[i - 1u].kind == INIT_EXPRESSION ||
            initializers[i - 1u].kind == INIT_BIT_FIELD)
            note_effects(initializers[i - 1u].node);
}
/* Which variables and whether memory can change in the loop. */
static void note_effects(U32 id) {
    if (!id || incomplete) return;
    if (++work > LIM_SEARCH) {
        incomplete = 1;
        return;
    }
    const Node *n = ast + id;
    switch (n->kind) {
    case A_CONST:
    case A_REAL:
    case A_STRING:
    case A_VAR:
    case A_DATA:
    case A_FUNCTION: return;
    case A_DEREF:
    case A_MEMBER:
    case A_BIT_FIELD:
    case A_ADDRESS:
    case A_CAST:
    case A_UNARY:
    case A_BIT_COUNT: note_effects(n->a); return;
    case A_COMPLEX:
    case A_BINARY:
    case A_POINTER_OP:
        note_effects(n->a);
        note_effects(n->b);
        return;
    case A_CHOICE:
        note_effects(n->a);
        note_effects(n->b);
        note_effects(n->c);
        return;
    case A_ASSIGN:
        note_store(n->a);
        note_effects(n->b);
        return;
    case A_CHANGE: note_store(n->a); return;
    case A_CALL:
    case A_INDIRECT_CALL:
        calls = writes_memory = 1;
        if (n->kind == A_INDIRECT_CALL) note_effects(n->value);
        for (U32 arg = n->b; arg; arg = ast[arg].next) note_effects(arg);
        return;
    default: incomplete = 1; return;
    }
}
static void note_statements(U32 list) {
    for (U32 id = list; id && !incomplete; id = ast[id].next) {
        const Node *n = ast + id;
        switch (n->kind) {
        case S_INITIALIZE:
            written_in[n->value] = loop_id;
            if (locals[n->value].flags & LOCAL_ADDRESSED) writes_memory = 1;
            note_initializers(n->a);
            break;
        case S_EXPRESSION:
        case S_RETURN: note_effects(n->a); break;
        case S_IF:
        case S_WHILE:
        case S_DO:
            note_effects(n->a);
            note_statements(n->b);
            note_statements(n->c);
            break;
        case S_SWITCH:
            note_effects(n->a);
            note_statements(n->b);
            break;
        case S_GOTO:
        case S_BREAK:
        case S_CONTINUE: break;
        default: incomplete = 1; return; /* a label could enter past the first test */
        }
    }
}
/* Returns whether a scalar is the same in every lap, with the cost of
 * computing it and whether that can fail. */
typedef struct {
    U32 cost;
    int fails;
} Price;
static int still(U32 id, Price *price) {
    if (++work > LIM_SEARCH) return 0;
    const Node *n = ast + id;
    if ((n->ty | (storage(n) ? n->op : 0)) & (QUAL_VOLATILE | QUAL_ATOMIC)) return 0;
    const U32 type = value_type(id);
    if (!value_integer(type) && !pointer_type(type) && !agg(type)) return 0;
    switch (n->kind) {
    case A_CONST: return 1;
    case A_VAR:
        if (written_in[n->value] == loop_id || locals[n->value].flags & LOCAL_DYNAMIC) return 0;
        return !(locals[n->value].flags & LOCAL_ADDRESSED) || !writes_memory || only_address(n);
    case A_DATA:
        if (!only_address(n)) price->cost += 1;
        return !writes_memory || only_address(n);
    case A_DEREF:
        price->cost += 1;
        price->fails = 1;
        return (!writes_memory || only_address(n)) && still(n->a, price);
    case A_MEMBER: return (!writes_memory || only_address(n)) && still(n->a, price);
    case A_CAST:
    case A_UNARY: price->cost += n->kind == A_UNARY; return !agg(type) && still(n->a, price);
    case A_POINTER_OP:
    case A_BINARY:
        if (n->op == ',' || !still(n->a, price) || !still(n->b, price)) return 0;
        price->cost += 1;
        if (n->op == '*') price->cost += 2;
        if ((n->op == '/' || n->op == '%') ||
            (n->kind == A_POINTER_OP && n->op == '-' && !pointer_type(n->ty))) {
            price->cost += 20;
            price->fails |= n->kind == A_BINARY && ast[n->b].kind != A_CONST;
        }
        return 1;
    default: return 0;
    }
}
/* Replace the node in place by a variable that holds its value. */
static void take_out(U32 id) {
    const U32 type = value_type(id), site = ast[id].site;
    U32 i = 0;
    while (i < nslices && !same_tree(slices[i].node, id)) i++;
    if (i == nslices) {
        if (nslices == LIM_SLICES) return;
        const U32 copy = add_node(A_NONE, type, 0, 0, 0, 0, 0, site);
        const U32 next = ast[id].next;
        ast[copy] = ast[id];
        ast[copy].next = 0;
        ast[id].next = next;
        slices[nslices++] = (Slice){copy, add_local(type, 0, 0, pos)};
    }
    const U32 next = ast[id].next;
    ast[id] =
        (Node){.kind = A_VAR, .ty = type, .value = slices[i].local, .site = site, .next = next};
}
/* Look below a node that every lap evaluates. Returns zero once the lap
 * may not get further. */
static int search(U32 id) {
    if (!id) return 1;
    if (++work > LIM_SEARCH) return 0;
    Node *n = ast + id;
    Price price = {0};
    const U32 type = value_type(id);
    if ((value_integer(type) || pointer_type(type)) && still(id, &price)) {
        if (price.cost >= WORTH && !(price.fails && calls)) take_out(id);
        return 1;
    }
    switch (n->kind) {
    case A_DEREF:
    case A_CAST:
    case A_UNARY: return search(n->a);
    case A_MEMBER: return search(n->a);
    case A_BINARY:
        if (!search(n->a)) return 0;
        if (n->op == T_LOG_AND || n->op == T_LOG_OR) return 0;
        return search(n->b);
    case A_POINTER_OP: return search(n->a) && search(n->b);
    case A_ASSIGN: return search(n->b) && (ast[n->a].kind != A_DEREF || search(ast[n->a].a));
    case A_CHANGE: return ast[n->a].kind != A_DEREF || search(ast[n->a].a);
    case A_CONST:
    case A_REAL:
    case A_VAR:
    case A_DATA: return 1;
    default: return 0;
    }
}
static void search_statements(U32 list) {
    for (U32 id = list; id; id = ast[id].next) {
        const Node *n = ast + id;
        if (n->kind == S_INITIALIZE) {
            const Initializer *entry = initializers + n->a - 1u;
            if (!n->a || entry->kind != INIT_EXPRESSION || entry->next || !search(entry->node))
                return;
        } else if (n->kind == S_IF) {
            (void)search(n->a);
            return;
        } else if (n->kind != S_EXPRESSION || !search(n->a))
            return;
    }
}
/* A separate copy of the test, for before the loop. */
static U32 copy_test(U32 id) {
    if (!id) return 0;
    const Node n = ast[id];
    U32 a = n.a, b = n.b, c = n.c;
    switch (n.kind) {
    case A_CONST:
    case A_REAL:
    case A_VAR:
    case A_DATA: break;
    case A_CHOICE: c = copy_test(n.c); /* fall through */
    case A_BINARY:
    case A_POINTER_OP:
    case A_ASSIGN: b = copy_test(n.b); /* fall through */
    case A_DEREF:
    case A_MEMBER:
    case A_CAST:
    case A_UNARY:
    case A_CHANGE: a = copy_test(n.a); break;
    default: incomplete = 1; return 0;
    }
    return add_node(n.kind, n.ty, n.op, a, b, c, n.value, n.site);
}
/* Returns the statement that now stands for the loop. */
static U32 hoist_from(U32 id) {
    if (na + NODES_NEEDED >= LIM_AST || nlocals + LIM_SLICES >= LIM_LOCALS) return id;
    Node *loop = ast + id;
    nslices = work = 0;
    writes_memory = calls = incomplete = 0;
    ++loop_id;
    note_effects(loop->a);
    note_statements(loop->b);
    note_statements(loop->c);
    if (incomplete) return id;
    work = 0;
    const U32 mark = na, test = loop->kind == S_WHILE ? copy_test(loop->a) : 0;
    if (incomplete || na - mark > NODES_NEEDED / 4u) {
        na = mark;
        return id;
    }
    if (loop->kind == S_DO || search(loop->a)) search_statements(loop->b);
    if (!nslices) {
        na = mark;
        return id;
    }
    U32 first = 0;
    for (U32 i = nslices; i-- > 0;) {
        const U32 type = locals[slices[i].local].ty, site = loop->site;
        const U32 target = leaf_at(A_VAR, type, slices[i].local, 0, site);
        const U32 value = add_node(A_ASSIGN, type, '=', target, slices[i].node, 0, type, site);
        const U32 set = add_node(S_EXPRESSION, TY_VOID, 0, value, 0, 0, 0, site);
        ast[set].next = first ? first : id;
        first = set;
    }
    loop->value = nlocals; /* the slices live through every lap */
    if (!test) return first;
    loop->kind = S_DO;
    const U32 next = loop->next, whole = add_node(S_IF, TY_VOID, 0, test, first, 0, 0, loop->site);
    loop->next = 0;
    ast[whole].next = next;
    return whole;
}
U32 hoist_slices(U32 statements) {
    U32 first = statements, *link = &first;
    for (U32 id = statements; id && !errmsg; id = *link) {
        Node *n = ast + id;
        if (n->kind == S_IF || n->kind == S_WHILE || n->kind == S_DO || n->kind == S_SWITCH) {
            n->b = hoist_slices(n->b);
            if (n->kind != S_SWITCH) n->c = hoist_slices(n->c);
        }
        if (n->kind == S_WHILE || n->kind == S_DO) {
            *link = hoist_from(id);
            while (*link != id && ast[*link].kind != S_IF) link = &ast[*link].next;
        }
        link = &ast[*link].next;
    }
    return first;
}
