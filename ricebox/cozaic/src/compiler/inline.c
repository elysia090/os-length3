#include "inline.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "constant.h"
#include "attribute.h"
#include "scope.h"
#include "tree.h"
#include "initializer.h"
#include "statement.h"

/* A body without loops is one expression: a statement list becomes a
 * comma expression and an if becomes a conditional expression. A call
 * then becomes
 *
 *     (parameter = argument, ..., effects, result = value, result)
 *
 * on variables of its own. Another call in the same full expression runs
 * wholly before or after it: whatever the body computes after an effect
 * is held in its own variable, and a single later read of memory may
 * take place on either side.
 *
 * A longer body that has only one call is moved to it as the statements
 * it is, if the call stands where its statement always gets to it. The
 * effects of that statement keep their order.
 *
 * Bodies are kept in parse order, so a function never contains itself. */
enum {
    SHORT_BODY = 20,        /* nodes of a body worth repeating at every call */
    LIM_BODY = 1024,        /* nodes of one that a single call takes over */
    LIM_BODY_LOCALS = 32,   /* its parameters and variables */
    LIM_BODY_OBJECTS = 256, /* bytes of its arrays and records */
    LIM_KEPT = COZAIC_LARGE_HOST ? 131072 : 4096,
    LIM_GROWTH = LIM_AST / 16 /* nodes that all calls together may add to a function */
};
typedef struct {
    U32 type, qualifiers, alignment, flags;
} BodyLocal;
typedef struct {
    U32 root, signature;
    U32 written; /* one bit for each local whose value can change */
    U32 first_local;
    U32 labels;
    U16 depth;                    /* of statements inside statements */
    U8 parameters, locals, moves; /* moves: the root is a statement list */
} FunctionBody;
static Node kept[LIM_KEPT];
static BodyLocal kept_locals[LIM_KEPT / 2u];
static FunctionBody bodies[LIM_KEPT / 8u];
static U16 body_of[LIM_FN];
static U8 uses[LIM_FN];
static U32 nkept, nkept_locals, nbodies, started, limit, depth;

/* A name in a function body or an initializer may be a use. The name of
 * a declaration stands before its parameters outside every brace. */
void begin_inlining(void) {
    for (U32 i = 0; i < nf; i++) body_of[i] = uses[i] = 0;
    nkept = nbodies = 1; /* zero means none */
    nkept_locals = 0;
    U32 depth = 0;
    for (U32 i = 0; i < nt; i++) {
        const U32 kind = tok[i].kind;
        if (kind == '{')
            ++depth;
        else if (kind == '}')
            --depth;
        else if (kind == T_ID && (depth || tok[i + 1u].kind != '(')) {
            const int index = findfn(i);
            if (index >= 0 && uses[index] < 2u) ++uses[index];
        }
    }
}

/* Copies a tree between the function's nodes and the kept ones. */
static int keeping;          /* the direction */
static FunctionBody *copied; /* the body that is kept or put in place */
/* What its variables, labels and constant parameters become. */
typedef struct {
    U32 room, label_room, stands_for[LIM_BODY_LOCALS];
} Placement;
static Placement placed;
static int refused;
static U32 copy(U32 id);
static U32 keep(Node n) {
    if (nkept == LIM_KEPT || nkept - started >= limit) {
        refused = 1;
        return 0;
    }
    kept[nkept] = n;
    return nkept++;
}
static int plain_scalar(U32 type) {
    return value_integer(type) || pointer_type(type) || floating_type(type);
}
static U32 copy_list(U32 first) {
    U32 head = 0, last = 0;
    Node *to = keeping ? kept : ast;
    for (U32 id = first; id && !refused; id = (keeping ? ast : kept)[id].next) {
        const U32 made = copy(id);
        if (last)
            to[last].next = made;
        else
            head = made;
        last = made;
    }
    return head;
}
static void note_write(U32 id) {
    if (ast[id].kind == A_VAR) copied->written |= 1u << ast[id].value;
}
static U32 copy(U32 id) {
    if (!id || refused) return 0;
    Node n = (keeping ? ast : kept)[id];
    n.next = 0;
    if (keeping && (storage(&n) || n.kind == A_BIT_FIELD) && n.op & QUAL_ATOMIC) refused = 1;
    switch (n.kind) {
    case A_CONST:
    case A_REAL:
    case A_STRING:
    case A_DATA:
    case A_FUNCTION: break;
    case A_VAR:
        if (keeping) break;
        if (placed.stands_for[n.value]) { /* the argument itself */
            n = ast[placed.stands_for[n.value]];
            n.next = 0;
        } else
            n.value += placed.room;
        break;
    case A_CHOICE:
        n.a = copy(n.a);
        if (!keeping && integer_atom(ast + n.a) && (n.ty == TY_VOID || value_integer(n.ty))) {
            const U32 way = copy(atom_value(ast + n.a) ? n.b : n.c);
            return n.ty == TY_VOID || ast[way].ty == n.ty
                       ? way
                       : fold_constant(add_node(A_CAST, n.ty, 0, way, 0, 0, 0, n.site));
        }
        n.b = copy(n.b);
        n.c = copy(n.c);
        break;
    case A_ASSIGN:
        if (keeping) note_write(n.a); /* fall through */
    case A_COMPLEX:
    case A_BINARY:
    case A_POINTER_OP:
        n.a = copy(n.a);
        n.b = copy(n.b);
        break;
    case A_CHANGE:
        if (keeping) note_write(n.a); /* fall through */
    case A_DEREF:
    case A_MEMBER:
    case A_BIT_FIELD:
    case A_ADDRESS:
    case A_CAST:
    case A_UNARY:
    case A_BIT_COUNT: n.a = copy(n.a); break;
    case A_INDIRECT_CALL: n.value = copy(n.value); /* fall through */
    case A_CALL: n.b = copy_list(n.b); break;
    case S_EXPRESSION:
    case S_RETURN: n.a = copy(n.a); break;
    case S_INITIALIZE: {
        /* Kept as an assignment, for initializers go with their function. */
        const Initializer *entry = initializers + n.a - 1u;
        const U32 type = locals[n.value].ty;
        if (!n.a || entry->kind != INIT_EXPRESSION || entry->next || !plain_scalar(type)) {
            refused = 1;
            return 0;
        }
        const Node whole = {
            .kind = A_ASSIGN,
            .ty = type,
            .op = '=',
            .a = keep((Node){.kind = A_VAR, .ty = type, .value = n.value, .site = n.site}),
            .b = copy(entry->node),
            .value = type,
            .site = n.site};
        n = (Node){.kind = S_EXPRESSION, .ty = TY_VOID, .a = keep(whole), .site = n.site};
        break;
    }
    case S_WHILE:
    case S_DO:
        if (!keeping) n.value += placed.room; /* fall through */
    case S_IF:
        n.a = copy(n.a);
        if (++depth > copied->depth) copied->depth = (U16)depth;
        n.b = copy_list(n.b);
        n.c = copy_list(n.c);
        --depth;
        break;
    case S_SWITCH:
        n.a = copy(n.a);
        if (++depth > copied->depth) copied->depth = (U16)depth;
        n.b = copy_list(n.b);
        --depth;
        n.c = copy(n.c);
        if (!keeping && n.op) n.op += placed.label_room;
        break;
    case S_CASE:
        n.c = copy(n.c);
        if (!keeping) n.op += placed.label_room;
        break;
    case S_LABEL:
        if (!keeping) {
            n.value += placed.label_room;
            n.c += placed.room;
        }
        break;
    case S_GOTO:
        if (n.c) refused = 1;
        if (!keeping) n.value += placed.label_room;
        break;
    case S_BREAK:
    case S_CONTINUE: break;
    default: refused = 1; return 0;
    }
    if (refused) return 0;
    if (keeping) return keep(n);
    const U32 made = add_node(n.kind, n.ty, n.op, n.a, n.b, n.c, n.value, n.site);
    return n.kind == A_CAST || n.kind == A_UNARY || (n.kind == A_BINARY && n.op != ',')
               ? fold_constant(made)
               : made;
}

static U32 assign(U32 local, U32 type, U32 value, U32 site) {
    return add_node(A_ASSIGN, type, '=', leaf_at(A_VAR, type, local, 0, site), value, 0, type,
                    site);
}
static U32 in_order(U32 first, U32 second) {
    if (!first || !second) return first ? first : second;
    return add_node(A_BINARY, value_type(second), ',', first, second, 0, 0, ast[first].site);
}
static U32 nothing(U32 site) {
    return add_node(A_CAST, TY_VOID, 0, integer_leaf(TY_INT, 0, site), 0, 0, 0, site);
}
static U32 without_value(U32 id, U32 site) {
    if (!id) return nothing(site);
    return ast[id].ty == TY_VOID ? id : add_node(A_CAST, TY_VOID, 0, id, 0, 0, 0, site);
}
/* The expression that a statement list computes. Every way through the
 * list has to return, or none. Falling off the end of the last list of a
 * void function returns too. */
typedef struct {
    U32 value;
    int returns;
} Meaning;
static Meaning meaning(U32 list, U32 result, int last) {
    U32 sofar = 0;
    for (U32 id = list; id && !refused; id = ast[id].next) {
        const Node n = ast[id];
        if (na + 8u >= LIM_AST) refused = 1;
        switch (n.kind) {
        case S_EXPRESSION: sofar = in_order(sofar, n.a); break;
        case S_INITIALIZE: {
            const Initializer *entry = initializers + n.a - 1u;
            const U32 type = locals[n.value].ty;
            /* The value of one member is not that of the record around it. */
            if (!n.a || entry->kind != INIT_EXPRESSION || entry->next ||
                (!plain_scalar(type) && value_type(entry->node) != type)) {
                refused = 1;
                break;
            }
            sofar = in_order(sofar, assign(n.value, type, entry->node, n.site));
            break;
        }
        case S_RETURN: {
            U32 value = n.a;
            if (result == TY_VOID)
                value = nothing(n.site);
            else if (ast[value].ty != result)
                value = add_node(A_CAST, result, 0, value, 0, 0, 0, n.site);
            return (Meaning){in_order(sofar, value), 1};
        }
        case S_IF: {
            const int ends = last && !n.next;
            Meaning yes = meaning(n.b, result, ends), no = meaning(n.c, result, ends);
            const int returns = yes.returns || no.returns;
            if (yes.returns != no.returns) {
                /* One way returns, so what follows belongs to the other. */
                Meaning *way = yes.returns ? &no : &yes;
                const Meaning rest = meaning(n.next, result, last);
                if (!rest.returns && (result != TY_VOID || !last)) refused = 1;
                way->value = in_order(way->value, rest.value);
            }
            const U32 type = returns ? result : TY_VOID;
            if (type == TY_VOID) {
                yes.value = without_value(yes.value, n.site);
                no.value = without_value(no.value, n.site);
            }
            if (refused) return (Meaning){0};
            sofar =
                in_order(sofar, add_node(A_CHOICE, type, '?', n.a, yes.value, no.value, 0, n.site));
            if (returns) return (Meaning){sofar, 1};
            break;
        }
        default: refused = 1; break;
        }
    }
    return (Meaning){sofar, 0};
}

int remember_body(const Fn *f, U32 statements, int keeps_objects) {
    const Signature *signature = signatures + f->signature - SIGNATURE_BASE;
    if (errmsg || f->noinline || f->entry_signature || f->declarator_at || nruntime_extents ||
        f->definition == FN_INLINE_DEF ||
        !(f->internal || f->inline_declared || f->visibility == VISIBILITY_HIDDEN) ||
        signature->style != SIG_PROTOTYPE || nlocals > LIM_BODY_LOCALS || na > 8u * LIM_BODY ||
        (f->ty != TY_VOID && !plain_scalar(f->ty)) || nbodies == LIM_KEPT / 8u ||
        nkept_locals + nlocals > LIM_KEPT / 2u)
        return 0;
    const int single = f->internal && uses[f - fn] == 1u && !keeps_objects;
    U64 objects = 0;
    limit = SHORT_BODY;
    copied = bodies + nbodies;
    *copied = (FunctionBody){.root = nkept,
                             .signature = f->signature,
                             .first_local = nkept_locals,
                             .parameters = f->nparam,
                             .locals = (U8)nlocals};
    for (U32 i = 0; i < nlocals; i++) {
        const Local *local = locals + i;
        if (local->flags & (LOCAL_DYNAMIC | LOCAL_ALIGNED) ||
            local->qualifiers & (QUAL_ATOMIC | QUAL_VOLATILE))
            return 0;
        if (!plain_scalar(local->ty)) {
            objects += object_size(local->ty);
            if (!single || i < f->nparam || objects > LIM_BODY_OBJECTS) return 0;
        }
        if (local->flags & LOCAL_ADDRESSED) copied->written |= 1u << i;
        kept_locals[nkept_locals + i] =
            (BodyLocal){local->ty, local->qualifiers, local->alignment, local->flags};
    }
    const U32 mark = na, first = started = nkept;
    refused = 0;
    keeping = 1;
    const Meaning whole = meaning(statements, f->ty, 1);
    if (!whole.returns && f->ty != TY_VOID) refused = 1;
    if (!refused)
        copied->root = copy(f->ty == TY_VOID ? without_value(whole.value, f->name) : whole.value);
    na = mark;
    if (refused) {
        nkept = first;
        if (!single) return 0;
        limit = LIM_BODY;
        refused = 0;
        copied->labels = nlabels;
        copied->moves = 1;
        depth = 0;
        copied->root = copy_list(statements);
        if (refused) {
            nkept = first;
            return 0;
        }
    }
    nkept_locals += nlocals;
    body_of[f - fn] = (U16)nbodies++;
    return single;
}

/* An argument that the parameter can stand for: nothing changes it
 * while the body runs. */
static int constant_argument(U32 id, U32 type) {
    const Node *n = ast + id;
    if (n->ty != type) return 0;
    if (n->kind == A_CONST) return 1;
    return n->kind == A_VAR && !(locals[n->value].flags & LOCAL_ADDRESSED) &&
           !(n->op & (QUAL_VOLATILE | QUAL_ATOMIC));
}
/* Makes the variables of a body and returns what sets its parameters. */
static U32 enter(const Node *call, FunctionBody *body) {
    copied = body;
    keeping = refused = 0;
    placed.room = nlocals;
    for (U32 i = 0; i < body->locals; i++) {
        const BodyLocal *local = kept_locals + body->first_local + i;
        locals[add_local(local->type, local->qualifiers, local->alignment, pos)].flags =
            local->flags;
        placed.stands_for[i] = 0;
    }
    U32 value = 0, i = 0;
    for (U32 arg = call->b, next; arg; arg = next, i++) {
        const U32 type = kept_locals[body->first_local + i].type;
        next = ast[arg].next;
        ast[arg].next = 0;
        if (ast[arg].kind == A_CONST && value_integer(type) && value_integer(ast[arg].ty)) {
            const U32 cast = add_node(A_CAST, type, 0, arg, 0, 0, 0, call->site);
            arg = fold_constant(cast);
        }
        if (!(body->written >> i & 1u) && constant_argument(arg, type))
            placed.stands_for[i] = arg;
        else
            value = in_order(value, assign(placed.room + i, type, arg, call->site));
    }
    return value;
}
static void expand(U32 id, FunctionBody *body) {
    const Node call = ast[id];
    U32 value = enter(&call, body);
    const U32 result = copy(body->root);
    const Node *n = ast + result;
    if (n->kind == A_BINARY && n->op == ',' && n->ty != TY_VOID && ast[n->b].kind != A_CONST) {
        /* Read what the effects left before another call can change it. */
        const U32 held = add_local(call.ty, 0, 0, pos);
        value = in_order(value, n->a);
        value = in_order(value, assign(held, call.ty, n->b, call.site));
        value = in_order(value, leaf_at(A_VAR, call.ty, held, 0, call.site));
    } else
        value = in_order(value, result);
    if (ast[value].ty != call.ty) value = add_node(A_CAST, call.ty, 0, value, 0, 0, 0, call.site);
    if (errmsg) return;
    ast[id] = ast[value];
    ast[id].next = call.next;
}

/* Registers are chosen by the statement. What a statement always does
 * before the rest of it becomes a statement of its own, and a choice
 * between effects becomes an if. */
static void append(StatementList *out, U32 id) {
    ast[id].next = 0;
    if (out->last)
        ast[out->last].next = id;
    else
        out->first = id;
    out->last = id;
}
static void append_new(StatementList *out, U32 kind, U32 a, U32 b, U32 c, U32 site) {
    append(out, add_node(kind, TY_VOID, 0, a, b, c, 0, site));
}
static void append_effect(StatementList *out, U32 id, U32 site);
static void append_assignment(StatementList *out, U32 local, U32 type, U32 value, U32 site);
static int callable(const Node *n) {
    const FunctionBody *body = bodies + body_of[n->value];
    return body_of[n->value] && n->c == body->signature && n->op == body->parameters;
}
static int space_left(void) {
    return na + 2u * LIM_GROWTH < LIM_AST && nlocals + 2u * LIM_BODY_LOCALS < LIM_LOCALS / 2u &&
           nlabels + LIM_BODY < LIM_LABELS / 2u;
}
/* The kept statements, with each return as an assignment to the result
 * and, unless it ends the body, a jump to the end. */
typedef struct {
    U32 result, type, end;
} Exit;
static void move_list(StatementList *out, U32 list, Exit *leave, int last) {
    for (U32 id = list; id && !errmsg; id = kept[id].next) {
        const Node n = kept[id];
        const int ends = last && !n.next;
        if (n.kind == S_RETURN) {
            if (n.a) append_assignment(out, leave->result, leave->type, copy(n.a), n.site);
            if (ends) return;
            if (!leave->end) leave->end = ++nlabels;
            append_new(out, S_GOTO, 0, 0, 0, n.site);
            ast[out->last].value = leave->end;
            continue;
        }
        if (n.kind != S_IF && n.kind != S_WHILE && n.kind != S_DO && n.kind != S_SWITCH) {
            append(out, copy(id));
            continue;
        }
        /* The parts of the statement in the order of evaluation. */
        const U32 test = copy(n.a);
        StatementList b = {0}, c = {0};
        move_list(&b, n.b, leave, ends && n.kind == S_IF);
        if (n.kind != S_SWITCH) move_list(&c, n.c, leave, ends && n.kind == S_IF);
        append_new(out, n.kind, test, b.first, n.kind == S_SWITCH ? copy(n.c) : c.first, n.site);
        Node *made = ast + out->last;
        made->ty = n.ty; /* of what a switch selects by */
        if (n.kind == S_WHILE || n.kind == S_DO) made->value = n.value + placed.room;
        if (n.kind == S_SWITCH && n.op) made->op = n.op + placed.label_room;
    }
}
static int move_in(StatementList *out, U32 id) {
    const Node call = ast[id];
    FunctionBody *body = bodies + body_of[call.value];
    if (!space_left() || depth + body->depth >= LIM_STATEMENT_DEPTH) return 0;
    /* An argument or a returned value may take in a body in turn. */
    const Placement outer = placed;
    const U32 before = nlocals;
    const U32 entry = enter(&call, body);
    placed.label_room = nlabels;
    nlabels += body->labels;
    if (entry) append_effect(out, entry, call.site);
    Exit leave = {.type = call.ty};
    if (call.ty != TY_VOID) leave.result = add_local(call.ty, 0, 0, pos);
    move_list(out, body->root, &leave, 1);
    placed = outer;
    if (leave.end) {
        append_new(out, S_LABEL, 0, 0, before, call.site);
        ast[out->last].value = leave.end;
    }
    if (errmsg) return 0;
    ast[id] = ast[call.ty == TY_VOID ? nothing(call.site)
                                     : leaf_at(A_VAR, call.ty, leave.result, 0, call.site)];
    ast[id].next = call.next;
    return 1;
}
/* Whether a tree does more than compute a value from variables. */
static int acts(U32 id, U32 depth) {
    if (!id) return 0;
    const Node *n = ast + id;
    if (depth > 8u) return 1;
    switch (n->kind) {
    case A_CONST:
    case A_REAL:
    case A_STRING:
    case A_VAR:
    case A_DATA:
    case A_FUNCTION: return 0;
    case A_BINARY:
        if (n->op == ',') return 1; /* fall through */
    case A_POINTER_OP: return acts(n->a, depth + 1u) || acts(n->b, depth + 1u);
    case A_DEREF:
    case A_MEMBER:
    case A_ADDRESS:
    case A_CAST:
    case A_UNARY: return acts(n->a, depth + 1u);
    default: return 1;
    }
}
/* Moves out of a tree the left sides of the commas that are reached
 * whenever the tree is evaluated. Effects keep their order from left to
 * right, so this stops at the first one that stays. Returns whether none
 * did. */
static int lift(StatementList *out, U32 id, U32 site) {
    if (!id) return 1;
    Node *n = ast + id;
    switch (n->kind) {
    case A_BINARY:
        if (n->op == ',') {
            append_effect(out, n->a, site);
            const int pure = lift(out, n->b, site);
            const U32 next = n->next;
            if (ast[n->b].ty == n->ty)
                *n = ast[n->b];
            else
                *n = (Node){.kind = A_CAST, .ty = n->ty, .a = n->b, .site = n->site};
            n->next = next;
            return pure;
        }
        if (!lift(out, n->a, site)) return 0;
        if (n->op == T_LOG_AND || n->op == T_LOG_OR) return !acts(n->b, 0);
        return lift(out, n->b, site);
    case A_COMPLEX:
    case A_POINTER_OP: return lift(out, n->a, site) && lift(out, n->b, site);
    case A_ASSIGN:
        if (lift(out, n->b, site)) (void)lift(out, n->a, site);
        return 0;
    case A_CHANGE: (void)lift(out, n->a, site); return 0;
    case A_DEREF:
    case A_MEMBER:
    case A_BIT_FIELD:
    case A_ADDRESS:
    case A_CAST:
    case A_UNARY:
    case A_BIT_COUNT: return lift(out, n->a, site);
    case A_CHOICE: return lift(out, n->a, site) && !acts(n->b, 0) && !acts(n->c, 0);
    case A_INDIRECT_CALL:
        if (!lift(out, n->value, site)) return 0; /* fall through */
    case A_CALL:
        for (U32 arg = n->b; arg; arg = ast[arg].next)
            if (!lift(out, arg, site)) return 0;
        return n->kind == A_CALL && callable(n) && bodies[body_of[n->value]].moves &&
               move_in(out, id);
    case A_CONST:
    case A_REAL:
    case A_STRING:
    case A_VAR:
    case A_DATA:
    case A_FUNCTION: return 1;
    default: return 0;
    }
}
/* A choice whose ways are better taken as statements. */
static int splits(U32 id) {
    const Node *n = ast + id;
    return n->kind == A_CHOICE && ast[n->b].ty == n->ty && ast[n->c].ty == n->ty &&
           plain_scalar(n->ty) && (acts(n->b, 0) || acts(n->c, 0));
}
static void append_assignment(StatementList *out, U32 local, U32 type, U32 value, U32 site) {
    lift(out, value, site);
    if (!splits(value)) {
        append_new(out, S_EXPRESSION, assign(local, type, value, site), 0, 0, site);
        return;
    }
    const Node n = ast[value];
    StatementList yes = {0}, no = {0};
    append_assignment(&yes, local, type, n.b, site);
    append_assignment(&no, local, type, n.c, site);
    append_new(out, S_IF, n.a, yes.first, no.first, site);
}
static void append_return(StatementList *out, U32 value, U32 site) {
    lift(out, value, site);
    if (!splits(value)) {
        append_new(out, S_RETURN, value, 0, 0, site);
        return;
    }
    const Node n = ast[value];
    StatementList yes = {0}, no = {0};
    append_return(&yes, n.b, site);
    append_return(&no, n.c, site);
    append_new(out, S_IF, n.a, yes.first, no.first, site);
}
static void append_effect(StatementList *out, U32 id, U32 site) {
    const Node n = ast[id];
    if (n.kind == A_CONST) return;
    if (n.kind == A_CAST) {
        append_effect(out, n.a, site);
    } else if (n.kind == A_BINARY && n.op == ',') {
        append_effect(out, n.a, site);
        append_effect(out, n.b, site);
    } else if (n.kind == A_CHOICE ||
               (n.kind == A_BINARY && (n.op == T_LOG_AND || n.op == T_LOG_OR))) {
        lift(out, n.a, site);
        StatementList yes = {0}, no = {0};
        if (n.kind == A_CHOICE) append_effect(&no, n.c, site);
        append_effect(n.kind == A_BINARY && n.op == T_LOG_OR ? &no : &yes, n.b, site);
        append_new(out, S_IF, n.a, yes.first, no.first, site);
    } else if (n.kind == A_ASSIGN && n.op == '=' && ast[n.a].kind == A_VAR &&
               !((ast[n.a].op | locals[ast[n.a].value].qualifiers) &
                 (QUAL_VOLATILE | QUAL_ATOMIC)) &&
               plain_scalar(n.ty) && n.value == n.ty) {
        append_assignment(out, ast[n.a].value, n.ty, n.b, site);
    } else {
        lift(out, id, site);
        append_new(out, S_EXPRESSION, id, 0, 0, site);
    }
}
static U32 spread(U32 list) {
    StatementList out = {0};
    for (U32 id = list, next; id && !errmsg; id = next) {
        Node *n = ast + id;
        next = n->next;
        switch (n->kind) {
        case S_EXPRESSION: append_effect(&out, n->a, n->site); continue;
        case S_RETURN:
            if (!n->a || !plain_scalar(value_type(n->a))) break;
            append_return(&out, n->a, n->site);
            continue;
        case S_INITIALIZE: {
            const Initializer *entry = initializers + n->a - 1u;
            const Local *local = locals + n->value;
            if (!n->a || entry->kind != INIT_EXPRESSION || entry->next) break;
            lift(&out, entry->node, n->site);
            if (!splits(entry->node) || !plain_scalar(local->ty) ||
                local->qualifiers & (QUAL_VOLATILE | QUAL_ATOMIC))
                break;
            append_assignment(&out, n->value, local->ty, entry->node, n->site);
            continue;
        }
        case S_IF:
        case S_SWITCH: lift(&out, n->a, n->site); /* fall through */
        case S_WHILE:
        case S_DO:
            ++depth;
            n->b = spread(n->b);
            if (n->kind != S_SWITCH) n->c = spread(n->c);
            --depth;
            break;
        default: break;
        }
        append(&out, id);
    }
    return out.first;
}
U32 inline_calls(U32 statements) {
    const U32 before = na;
    int found = 0;
    for (U32 id = 1; id <= before && !errmsg; id++) {
        const Node *n = ast + id;
        if (n->kind != A_CALL || !callable(n)) continue;
        found = 1;
        FunctionBody *body = bodies + body_of[n->value];
        if (body->moves) continue;
        if (na - before > LIM_GROWTH || !space_left()) break;
        expand(id, body);
    }
    depth = 0;
    return found ? spread(statements) : statements;
}
