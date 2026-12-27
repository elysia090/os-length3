#include "laps.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "scope.h"
#include "tree.h"
#include "constant.h"
#include "initializer.h"

/* One lap is executed on symbols. Every variable is a sum of terms over
 * the values that the variables had when the lap began. If each lap adds
 * the same amount to a variable, or an amount that itself grows evenly or
 * as such a sum does, n laps are one formula (sods/proof/Execution.lean:
 * tower_run, up to its third floor). The tests of the loop then give a number of laps that all
 * of them surely pass. A statement before the loop advances that many, and
 * the loop itself, unchanged, runs what is left (interval_correct). So the
 * formula never has to describe how the loop ends, or arithmetic that
 * wraps around. */
enum { LIM_PLACES = 16, LIM_TERMS = 6, LIM_GUARDS = 12, LIM_WORK = 4096, NODE_RESERVE = 4096 };
typedef struct {
    U64 factor;
    U32 place; /* one more than the index of a place, or zero */
    U32 node;  /* an unsigned long that no lap changes, or zero for one */
    U32 pairs; /* the place's value x counts as x (x - 1) / 2 */
} Term;        /* their product */
typedef struct {
    U64 constant;
    U32 count;
    int exact; /* equal to the C value, not only in the bits of its type */
    Term terms[LIM_TERMS];
} Form;
/* A scalar that the loop writes, or memory that it reads. */
typedef struct {
    U32 node, type;
    U8 written, private; /* private: no pointer can reach it */
    U8 whole;            /* its value was used in a wider type */
    U8 counted;          /* a formula holds only while it does not wrap around */
    U8 motion;
    Form now;  /* at this point of the lap */
    Form step; /* what one lap adds, for STEADY; the value for SET */
} Location;
enum { STILL, STEADY, GROWING, SET };
/* The lap goes on while `left op right`. */
typedef struct {
    U32 op, type;
    Form left, right;
} Guard;
/* One run of words, stored one after the other. */
typedef struct {
    U32 size;
    int copy;
    Form target, source; /* source: an address to copy from, or the word to store */
} Transfer;

static Location places[LIM_PLACES];
static Guard guards[LIM_GUARDS];
static Transfer transfer;
static U32 nplaces, nguards, work, site;
static int transfers, writes_memory;
/* The outer laps around the inner loops being evaluated. */
enum { LIM_NESTS = 4 };
static Location around[LIM_NESTS][LIM_PLACES];
static U32 nests;
static int perhaps; /* inside a loop that may run no lap: nothing may fail */

/* x (x - 1) / 2 of a signed number. */
static U64 pairs_of(U64 x) {
    const U64 even = x & 1u ? x - 1u : x, odd = x & 1u ? x : x - 1u;
    return (even >> 1 | (even & 1ull << 63)) * odd;
}
static U32 bits_of(U32 type) { return (U32)object_size(type) * 8u; }
static int word_type(U32 type) {
    return (value_integer(type) && type != TY_BOOL) || pointer_type(type);
}
static int signed_word(U32 type) { return !pointer_type(type) && !unsigned_integer(type); }
static U64 extended(U64 value, U32 bits, int sign) {
    if (bits == 64u) return value;
    value &= (1ull << bits) - 1u;
    return sign && value >> (bits - 1u) ? value | ~0ull << bits : value;
}

/* ---- Building trees ---- */

static U32 word(U64 value) { return integer_leaf(TY_ULONG, value, site); }
/* Folding may reuse the rows of the operands just before the node. Here
 * operands are shared, so something else goes between. */
static U32 folded(U32 kind, U32 type, U32 op, U32 a, U32 b, U32 value) {
    if (integer_atom(ast + a) && (!b || integer_atom(ast + b))) (void)word(0);
    return fold_constant(add_node(kind, type, op, a, b, 0, value, site));
}
static U32 cast(U32 node, U32 type) {
    if (value_type(node) == type) return node;
    return folded(A_CAST, type, 0, node, 0, 0);
}
static U32 binary(U32 op, U32 type, U32 a, U32 b) {
    const int compares = op == '<' || op == '>' || op == T_LE || op == T_GE || op == T_NE;
    return folded(A_BINARY, compares ? TY_INT : type, op, a, b, type);
}
static U32 sum(U32 a, U32 b) {
    if (!a || !b) return a | b;
    return binary('+', TY_ULONG, a, b);
}
static U32 product(U32 a, U64 factor) {
    if (factor == 1) return a;
    if (factor == ~0ull) return add_node(A_UNARY, TY_ULONG, '-', a, 0, 0, 0, site);
    return binary('*', TY_ULONG, a, word(factor));
}
static U32 variable(U32 local) { return leaf_at(A_VAR, locals[local].ty, local, 0, site); }
static U32 statement(U32 kind, U32 a, U32 b) {
    return add_node(kind, TY_VOID, 0, a, b, 0, 0, site);
}
static U32 set(U32 place, U32 value) {
    const U32 type = ast[place].ty;
    return statement(S_EXPRESSION,
                     add_node(A_ASSIGN, type, '=', place, cast(value, type), 0, type, site), 0);
}

/* ---- Forms ---- */

static Form constant_form(U64 value) { return (Form){.constant = value, .exact = 1}; }
static int constant(const Form *f) { return !f->count; }
/* Whether no variable of the loop takes part. */
static int fixed(const Form *f) {
    for (U32 i = 0; i < f->count; i++)
        if (f->terms[i].place) return 0;
    return 1;
}
static int add_term(Form *f, Term t) {
    if (!t.place && !t.node) {
        f->constant += t.factor;
        return 1;
    }
    for (U32 i = 0; i < f->count; i++)
        if (f->terms[i].place == t.place && f->terms[i].node == t.node &&
            f->terms[i].pairs == t.pairs) {
            f->terms[i].factor += t.factor;
            if (!f->terms[i].factor) f->terms[i] = f->terms[--f->count];
            return 1;
        }
    if (!t.factor) return 1;
    if (f->count == LIM_TERMS) return 0;
    f->terms[f->count++] = t;
    return 1;
}
static int add_scaled(Form *f, const Form *g, U64 factor) {
    f->constant += g->constant * factor;
    for (U32 i = 0; i < g->count; i++) {
        Term t = g->terms[i];
        t.factor *= factor;
        if (!add_term(f, t)) return 0;
    }
    return 1;
}
static int multiply(Form *f, const Form *g) {
    if (na + NODE_RESERVE / 2 >= LIM_AST) return 0;
    Form result = {.exact = f->exact && g->exact};
    if (!add_scaled(&result, f, g->constant)) return 0;
    for (U32 i = 0; i < g->count; i++) {
        const Term *s = g->terms + i;
        Term alone = *s;
        alone.factor *= f->constant;
        if (!add_term(&result, alone)) return 0;
        for (U32 j = 0; j < f->count; j++) {
            const Term *o = f->terms + j;
            Term t = {s->factor * o->factor, s->place | o->place,
                      s->node && o->node ? binary('*', TY_ULONG, s->node, o->node)
                                         : s->node | o->node,
                      s->pairs | o->pairs};
            if (s->place && o->place) {
                /* x x = 2 (x (x - 1) / 2) + x */
                if (s->place != o->place || t.pairs || !add_term(&result, t)) return 0;
                t.place = s->place;
                t.factor *= 2u;
                t.pairs = 1;
            }
            if (!add_term(&result, t)) return 0;
        }
    }
    *f = result;
    return 1;
}
/* A value moves to another type. Bits above a type are not known unless
 * the form is exact, so only an exact one can be widened. */
static int convert(Form *f, U32 from, U32 to) {
    if (!word_type(from) || !word_type(to)) return 0;
    const U32 a = bits_of(from), b = bits_of(to);
    if (constant(f)) {
        f->constant = extended(f->constant, a, signed_word(from));
        f->constant = extended(f->constant, b, signed_word(to));
        f->exact = 1;
        return 1;
    }
    if (a < b) {
        if (!f->exact) return 0;
        for (U32 i = 0; i < f->count; i++)
            if (f->terms[i].place) places[f->terms[i].place - 1u].whole = 1;
        f->exact = b == 64u || signed_word(to) || !signed_word(from);
    } else if (a > b || signed_word(from) != signed_word(to))
        f->exact = b == 64u;
    return 1;
}
/* Signed arithmetic does not overflow in a program with a meaning. */
static void computed_in(Form *f, U32 type) {
    f->exact = bits_of(type) == 64u || (f->exact && signed_word(type));
    if (constant(f)) *f = constant_form(extended(f->constant, bits_of(type), signed_word(type)));
}
static int combine(U32 op, U32 type, Form *f, Form *g) {
    const int exact = f->exact && g->exact;
    switch (op) {
    case '+':
        if (!add_scaled(f, g, 1)) return 0;
        break;
    case '-':
        if (!add_scaled(f, g, ~0ull)) return 0;
        break;
    case '*':
        if (!multiply(f, g)) return 0;
        break;
    case T_SHL: {
        if (!constant(g) || g->constant >= bits_of(type)) return 0;
        const Form power = constant_form(1ull << g->constant);
        if (!multiply(f, &power)) return 0;
        break;
    }
    default: return 0;
    }
    f->exact = exact;
    computed_in(f, type);
    return 1;
}

/* ---- What a loop reads and writes ---- */

static int private_place(const Node *n) {
    return n->kind == A_VAR && !(locals[n->value].flags & (LOCAL_ADDRESSED | LOCAL_DYNAMIC));
}
static Location *find_place(U32 id) {
    for (U32 i = 0; i < nplaces; i++)
        if (same_tree(places[i].node, id)) return places + i;
    return 0;
}
/* The object that a place lies in, if the place names one. */
static const Node *named_object(U32 id) {
    const Node *n = ast + id;
    while (n->kind == A_MEMBER) n = ast + n->a;
    return n->kind == A_VAR || n->kind == A_DATA ? n : 0;
}
static int may_overlap(U32 a, U32 b) {
    const Node *x = named_object(a), *y = named_object(b);
    return !x || !y || (x->kind == y->kind && x->value == y->value);
}
static int invariant(U32 id);
static int note_place(U32 id, int written) {
    const Node *n = ast + id;
    if ((n->op | n->ty) & (QUAL_VOLATILE | QUAL_ATOMIC) || !storage(n) || !word_type(n->ty))
        return 0;
    Location *place = find_place(id);
    if (!place) {
        if (nplaces == LIM_PLACES) return 0;
        place = places + nplaces++;
        *place = (Location){.node = id, .type = n->ty, .private = (U8)private_place(n)};
    }
    place->written |= (U8)written;
    writes_memory |= written && !place->private;
    return 1;
}
static int scan(U32 id);
/* What finding a place evaluates, without reading it. */
static int scan_address(U32 id) {
    const Node *n = ast + id;
    if (n->kind == A_VAR) return !(locals[n->value].flags & LOCAL_DYNAMIC);
    if (n->kind == A_DATA) return 1;
    if (n->kind == A_DEREF) return scan(n->a);
    return n->kind == A_MEMBER && (storage(ast + n->a) ? scan_address(n->a) : scan(n->a));
}
static int moving_store(const Node *n) {
    return n->kind == A_ASSIGN && n->op == '=' && ast[n->a].kind == A_DEREF;
}
/* Collect the places; refuse a loop that does anything else. */
static int scan(U32 id) {
    if (!id) return 1;
    if (++work > LIM_WORK) return 0;
    const Node *n = ast + id;
    switch (n->kind) {
    case A_CONST: return 1;
    case A_VAR:
    case A_DATA:
    case A_DEREF:
    case A_MEMBER: return scan_address(id) && (only_address(n) || note_place(id, 0));
    case A_ADDRESS: return storage(ast + n->a) && scan_address(n->a);
    case A_CAST:
    case A_UNARY: return (n->ty == TY_VOID || word_type(value_type(id))) && scan(n->a);
    case A_BINARY: return (n->value == TY_VOID || word_type(n->value)) && scan(n->a) && scan(n->b);
    case A_POINTER_OP: return scan(n->a) && scan(n->b);
    case A_CHOICE: return word_type(n->ty) && scan(n->a) && scan(n->b) && scan(n->c);
    case A_ASSIGN: return scan_address(n->a) && note_place(n->a, 1) && scan(n->b);
    case A_CHANGE: return scan_address(n->a) && note_place(n->a, 1);
    default: return 0;
    }
}
/* A plain way out of the loop: some expressions and a jump. */
static int leaves(U32 list) {
    for (U32 id = list; id; id = ast[id].next) {
        const U32 kind = ast[id].kind;
        if (kind == S_BREAK || kind == S_GOTO || kind == S_RETURN) return !ast[id].next;
        if (kind != S_EXPRESSION) return 0;
    }
    return 0;
}
static int scan_statements(U32 list, int nested) {
    for (U32 id = list; id; id = ast[id].next) {
        const Node *n = ast + id;
        switch (n->kind) {
        case S_EXPRESSION:
            if (!scan(n->a)) return 0;
            break;
        case S_INITIALIZE: {
            const Initializer *entry = initializers + n->a - 1u;
            const Local *local = locals + n->value;
            if (!n->a || entry->kind != INIT_EXPRESSION || entry->next || entry->offset ||
                (local->flags | local->qualifiers) & (LOCAL_DYNAMIC | QUAL_VOLATILE | QUAL_ATOMIC))
                return 0;
            if (!scan(entry->node) || !note_place(variable(n->value), 1)) return 0;
            break;
        }
        case S_IF: {
            if (!scan(n->a)) return 0;
            const U32 out = leaves(n->b) ? n->b : leaves(n->c) ? n->c : 0;
            for (U32 e = out; e && nested; e = ast[e].next)
                if (ast[e].kind == S_BREAK) return 0;
            if (out != n->b && !scan_statements(n->b, nested)) return 0;
            if (out != n->c && !scan_statements(n->c, nested)) return 0;
            break;
        }
        case S_WHILE:
        case S_DO:
            if (!scan(n->a) || !scan_statements(n->b, 1) || !scan_statements(n->c, 1)) return 0;
            break;
        default: return 0;
        }
    }
    return 1;
}
/* A value that is the same in every lap and has no effect. */
static int invariant(U32 id) {
    if (!id) return 1;
    if (++work > LIM_WORK) return 0;
    const Node *n = ast + id;
    switch (n->kind) {
    case A_CONST: return 1;
    case A_VAR:
    case A_DATA:
    case A_DEREF:
    case A_MEMBER: {
        if (!only_address(n)) {
            const Location *place = find_place(id);
            if (!place || place->written) return 0;
            if (!place->private && transfers) return 0;
        }
        if (n->kind == A_VAR || n->kind == A_DATA) return 1;
        const Node *base = ast + n->a;
        return n->kind == A_MEMBER && (base->kind == A_VAR || base->kind == A_DATA)
                   ? 1
                   : invariant(n->a);
    }
    case A_ADDRESS: {
        const Node *base = ast + n->a;
        while (base->kind == A_MEMBER) base = ast + base->a;
        return base->kind == A_DEREF ? invariant(base->a) : 1;
    }
    case A_CAST:
    case A_UNARY: return n->ty != TY_VOID && invariant(n->a);
    case A_BINARY: return n->op != ',' && invariant(n->a) && invariant(n->b);
    case A_POINTER_OP: return invariant(n->a) && invariant(n->b);
    case A_CHOICE: return invariant(n->a) && invariant(n->b) && invariant(n->c);
    default: return 0;
    }
}
/* Memory must stay where it is, and what the loop writes must be apart
 * from all other memory it uses (cells_run). */
static int separate_places(void) {
    for (U32 i = 0; i < nplaces; i++) {
        const Location *a = places + i;
        if (a->private) continue;
        const Node *n = ast + a->node;
        while (n->kind == A_MEMBER) n = ast + n->a;
        if (n->kind != A_VAR && n->kind != A_DATA && (n->kind != A_DEREF || !invariant(n->a)))
            return 0;
        for (U32 j = 0; j < nplaces && a->written; j++)
            if (j != i && !places[j].private && may_overlap(a->node, places[j].node)) return 0;
    }
    return 1;
}

/* ---- One lap on symbols ---- */

/* Whether computing a value cannot fail. */
static int harmless(U32 id) {
    const Node *n = ast + id;
    switch (n->kind) {
    case A_CONST:
    case A_VAR:
    case A_DATA: return 1;
    case A_MEMBER:
    case A_ADDRESS:
    case A_CAST:
    case A_UNARY: return harmless(n->a);
    case A_BINARY: return n->op != '/' && n->op != '%' && harmless(n->a) && harmless(n->b);
    case A_POINTER_OP: return harmless(n->a) && harmless(n->b);
    default: return 0;
    }
}
static Location *used_place(U32 id) { return perhaps && !harmless(id) ? 0 : find_place(id); }
static int evaluate(U32 id, Form *f);
static int evaluate_as(U32 id, U32 type, Form *f) {
    return evaluate(id, f) && convert(f, value_type(id), type);
}
static int evaluate_assignment(const Node *n, Form *f) {
    Location *place = used_place(n->a);
    if (!place) return 0;
    if (n->op == '=') {
        if (!evaluate_as(n->b, n->ty, f)) return 0;
    } else {
        const int pointer = pointer_type(n->ty);
        const U32 type = pointer ? TY_ULONG : n->value;
        U32 op;
        switch (n->op) {
        case T_ADD_EQ: op = '+'; break;
        case T_SUB_EQ: op = '-'; break;
        case T_MUL_EQ: op = '*'; break;
        case T_SHL_EQ: op = T_SHL; break;
        default: return 0;
        }
        Form right;
        const U32 right_type = op == T_SHL ? value_type(n->b) : type;
        if (!evaluate_as(n->b, right_type, &right)) return 0;
        const Form stride = constant_form(element_size(n));
        if (pointer && !multiply(&right, &stride)) return 0;
        *f = place->now;
        if (!convert(f, n->ty, type) || !combine(op, type, f, &right) || !convert(f, type, n->ty))
            return 0;
    }
    place->now = *f;
    return 1;
}
static int evaluate(U32 id, Form *f) {
    if (++work > LIM_WORK) return 0;
    const Node *n = ast + id;
    const U32 type = value_type(id);
    if (n->kind == A_CONST) {
        *f = constant_form(extended(atom_value(n), bits_of(type), signed_word(type)));
        return 1;
    }
    if (word_type(type) && invariant(id)) {
        if (perhaps && !harmless(id)) return 0;
        *f = (Form){.exact = 1};
        return add_term(f, (Term){1, 0, cast(id, TY_ULONG), 0});
    }
    Form right;
    switch (n->kind) {
    case A_VAR:
    case A_DATA:
    case A_DEREF:
    case A_MEMBER: {
        const Location *place = used_place(id);
        if (!place) return 0;
        *f = place->now;
        return 1;
    }
    case A_CAST: return evaluate_as(n->a, n->ty, f);
    case A_UNARY:
        if ((n->op != '-' && n->op != '~') || !evaluate_as(n->a, type, &right)) return 0;
        *f = constant_form(n->op == '~' ? ~0ull : 0);
        return combine('-', type, f, &right);
    case A_BINARY:
        if (n->op == ',') return evaluate(n->a, &right) && evaluate(n->b, f);
        if (!word_type(n->value) || n->ty != n->value) return 0;
        return evaluate_as(n->a, n->value, f) &&
               evaluate_as(n->b, n->op == T_SHL ? value_type(n->b) : n->value, &right) &&
               combine(n->op, n->value, f, &right);
    case A_POINTER_OP: {
        if (!pointer_type(n->ty) || !evaluate(n->a, f) || !evaluate_as(n->b, TY_ULONG, &right))
            return 0;
        const Form stride = constant_form(element_size(n));
        return multiply(&right, &stride) && combine(n->op, TY_ULONG, f, &right);
    }
    case A_ASSIGN: return evaluate_assignment(n, f);
    case A_CHANGE: {
        Location *place = used_place(n->a);
        if (!place) return 0;
        const Form old = place->now;
        const U32 wide = pointer_type(type) ? TY_ULONG : promote(type);
        right = constant_form((U64)n->c << 32 | n->b);
        *f = old;
        if (!convert(f, type, wide) || !combine(n->op == T_INC ? '+' : '-', wide, f, &right) ||
            !convert(f, wide, type))
            return 0;
        place->now = *f;
        if (n->value) *f = old;
        return 1;
    }
    default: return 0;
    }
}
/* Note that the lap goes on only if the condition has this truth. */
static int evaluate_guard(U32 id, int truth) {
    const Node *n = ast + id;
    if (n->kind == A_UNARY && n->op == '!') return evaluate_guard(n->a, !truth);
    if (n->kind == A_BINARY && n->op == (truth ? T_LOG_AND : T_LOG_OR))
        return evaluate_guard(n->a, truth) && evaluate_guard(n->b, truth);
    if (nguards == LIM_GUARDS) return 0;
    Guard g = {.op = T_NE, .type = value_type(id)};
    const U32 op = n->op;
    const int compares =
        (n->kind == A_BINARY || n->kind == A_POINTER_OP) &&
        (op == '<' || op == '>' || op == T_LE || op == T_GE || op == T_EQ || op == T_NE);
    if (compares) {
        g.type = n->kind == A_BINARY ? n->value : TY_ULONG;
        if (!word_type(g.type) || !evaluate_as(n->a, g.type, &g.left) ||
            !evaluate_as(n->b, g.type, &g.right))
            return 0;
        g.op = truth        ? op
               : op == '<'  ? T_GE
               : op == '>'  ? T_LE
               : op == T_LE ? '>'
               : op == T_GE ? '<'
               : op == T_EQ ? T_NE
                            : T_EQ;
    } else {
        if (!word_type(g.type) || !evaluate(id, &g.left)) return 0;
        if (narrow_integer(g.type)) {
            if (!convert(&g.left, g.type, TY_INT)) return 0;
            g.type = TY_INT;
        }
        g.right = constant_form(0);
        if (!truth) g.op = T_EQ;
    }
    guards[nguards++] = g;
    return 1;
}
/* Whether the last guard is a fact about constants, and which. */
enum { UNKNOWN, NEVER, ALWAYS };
static int settled(const Guard *g) {
    if (!constant(&g->left) || !constant(&g->right)) return UNKNOWN;
    const U64 flip = signed_word(g->type) ? 1ull << 63 : 0;
    const U64 a = g->left.constant ^ flip, b = g->right.constant ^ flip;
    const int holds = g->op == '<'    ? a < b
                      : g->op == '>'  ? a > b
                      : g->op == T_LE ? a <= b
                      : g->op == T_GE ? a >= b
                      : g->op == T_EQ ? a == b
                                      : a != b;
    return holds ? ALWAYS : NEVER;
}
/* A condition inside the lap whose outcome the constants decide. */
static int decided(U32 id) {
    const U32 before = nguards;
    if (!evaluate_guard(id, 1) || nguards != before + 1u) return UNKNOWN;
    const int outcome = settled(guards + before);
    if (outcome != UNKNOWN) nguards = before;
    return outcome;
}
static U32 without_casts(U32 id) {
    while (ast[id].kind == A_CAST && value_integer(ast[id].ty) &&
           value_integer(value_type(ast[id].a)) && ast[id].ty != TY_BOOL &&
           object_size(ast[id].ty) == object_size(value_type(ast[id].a)))
        id = ast[id].a;
    return id;
}
static int evaluate_effect(U32 id) {
    const Node *n = ast + id;
    Form f;
    if (n->kind == A_BINARY && n->op == ',') return evaluate_effect(n->a) && evaluate_effect(n->b);
    if (n->kind == A_CAST && n->ty == TY_VOID) return evaluate_effect(n->a);
    if (!transfers || !moving_store(n)) return evaluate(id, &f);
    /* The one store of the loop, to a place that moves. */
    if (transfer.size) return 0;
    const U32 from = without_casts(n->b);
    transfer.copy = ast[from].kind == A_DEREF && object_size(ast[from].ty) == object_size(n->ty);
    if (!evaluate(ast[n->a].a, &transfer.target)) return 0;
    if (transfer.copy ? !evaluate(ast[from].a, &transfer.source)
                      : !evaluate_as(n->b, n->ty, &transfer.source) || !fixed(&transfer.source))
        return 0;
    transfer.size = (U32)object_size(n->ty);
    return 1;
}
static int evaluate_loop(const Node *n);
static int evaluate_statements(U32 list) {
    for (U32 id = list; id; id = ast[id].next) {
        const Node *n = ast + id;
        if (++work > LIM_WORK) return 0;
        switch (n->kind) {
        case S_EXPRESSION:
            if (!evaluate_effect(n->a)) return 0;
            break;
        case S_INITIALIZE: {
            const Local *local = locals + n->value;
            Form f;
            if (!evaluate_as(initializers[n->a - 1u].node, local->ty, &f)) return 0;
            find_place(variable(n->value))->now = f;
            break;
        }
        case S_IF: {
            const int out_then = leaves(n->b), out_else = leaves(n->c);
            if (out_then && out_else) return 0;
            if (out_then || out_else) {
                if (!evaluate_guard(n->a, out_else)) return 0;
                if (settled(guards + nguards - 1u) == ALWAYS) --nguards;
                if (!evaluate_statements(out_then ? n->c : n->b)) return 0;
                break;
            }
            const int outcome = decided(n->a);
            if (outcome == UNKNOWN || !evaluate_statements(outcome == ALWAYS ? n->b : n->c))
                return 0;
            break;
        }
        case S_WHILE:
        case S_DO:
            if (!evaluate_loop(n)) return 0;
            break;
        default: return 0;
        }
    }
    return 1;
}
static int classify(void);
static int advance_of(const Form *f, U64 *step);
static U32 pairs_tree(U32 x, U32 type), form_tree(const Form *f);
static U32 places_in(const Form *f) {
    U32 set = 0;
    for (U32 i = 0; i < f->count; i++)
        if (f->terms[i].place) set |= 1u << (f->terms[i].place - 1u);
    return set;
}
/* A form over the start of an inner lap, over the start of the outer lap. */
static int substitute(Form *f, const Form *g, const Location *outer, U32 bits) {
    *f = constant_form(g->constant);
    for (U32 i = 0; i < g->count; i++) {
        const Term *t = g->terms + i;
        if (!t->place) {
            if (!add_term(f, *t)) return 0;
            continue;
        }
        Form value = outer[t->place - 1u].now, factor = {.exact = 1};
        const U32 own = bits_of(outer[t->place - 1u].type);
        if (t->pairs || (!value.exact && own < bits)) return 0;
        if (!add_term(&factor, (Term){t->factor, 0, t->node, 0}) || !multiply(&value, &factor) ||
            !add_scaled(f, &value, 1))
            return 0;
    }
    return 1;
}
/* The formula of pairs needs the numbers themselves, not numbers that differ
 * from them by 2^64. So a lap has to pass `form < 2^bits`. */
static int bounded(Form form, U32 bits) {
    if (nguards == LIM_GUARDS) return 0;
    guards[nguards++] = (Guard){'<', TY_ULONG, form, constant_form(1ull << bits)};
    return 1;
}
/* n (n - 1) / 2 for a count n = a x + b, where no lap changes b:
 * a a pairs(x) + (pairs(a) + a b) x + pairs(b). */
static int pairs_form(Form *f, const Form *n) {
    enum { FACTOR_BITS = 20, PLACE_BITS = 40, FIXED_BITS = 60, COUNT_BITS = 62 };
    Form b = {.constant = n->constant, .exact = 1};
    Term x = {0};
    for (U32 i = 0; i < n->count; i++)
        if (!n->terms[i].place)
            (void)add_term(&b, n->terms[i]);
        else if (x.place || n->terms[i].node || n->terms[i].pairs)
            return 0;
        else
            x = n->terms[i];
    const U64 a = x.factor;
    if ((a + (1ull << FACTOR_BITS)) >> (FACTOR_BITS + 1)) return 0;
    *f = (Form){.exact = 1};
    if (constant(&b)) {
        if ((b.constant + (1ull << FIXED_BITS)) >> (FIXED_BITS + 1)) return 0;
        f->constant = pairs_of(b.constant);
    } else {
        Form moved = b;
        moved.constant += 1ull << FIXED_BITS;
        if (!bounded(moved, FIXED_BITS + 1) ||
            !add_term(f, (Term){1, 0, pairs_tree(form_tree(&b), TY_LONG), 0}))
            return 0;
    }
    if (!x.place) return 1;
    Form place = {.exact = 1}, line = b;
    x.factor = 1;
    (void)add_term(&place, x);
    if (bits_of(places[x.place - 1u].type) == 64u && !bounded(place, PLACE_BITS)) return 0;
    if (!bounded(*n, COUNT_BITS)) return 0;
    const Form scale = constant_form(a);
    if (!multiply(&line, &scale)) return 0;
    line.constant += pairs_of(a);
    if (!multiply(&line, &place) || !add_scaled(f, &line, 1)) return 0;
    x.factor = a * a;
    x.pairs = 1;
    return add_term(f, x);
}
/* An inner loop that counts to a bound which its own laps leave alone: its
 * laps are a formula too, and the bound may move from one outer lap to the
 * next. */
static int evaluate_counted(const Node *n, const Location *outer) {
    const Location *inner = places;
    Form after[LIM_PLACES];
    const U32 before = nguards, moved = transfer.size;
    const int unsure = perhaps;
    for (U32 i = 0; i < nplaces; i++) {
        places[i].now = (Form){.exact = 1};
        places[i].whole = places[i].counted = 0;
        (void)add_term(&places[i].now, (Term){1, i + 1u, 0, 0});
    }
    if (!evaluate_guard(n->a, 1) || nguards != before + 1u) return 0;
    perhaps = 1;
    if (!evaluate_statements(n->b) || !evaluate_statements(n->c)) return 0;
    perhaps = unsure;
    if (nguards != before + 1u || transfer.size != moved || !classify()) return 0;
    nguards = before;
    Guard g = guards[before];
    if (g.op == '>' || g.op == T_GE) {
        const Form other = g.left;
        g.left = g.right;
        g.right = other;
        g.op = g.op == '>' ? '<' : T_LE;
    }
    /* The counter is one side and moves by one toward the other. */
    U64 left = 0, right = 0;
    if (!advance_of(&g.left, &left) || !advance_of(&g.right, &right)) return 0;
    if (g.op == T_EQ || left - right != 1u || (left && right)) return 0;
    const Form *moving = left ? &g.left : &g.right;
    if (moving->count != 1u || !g.left.exact || !g.right.exact) return 0;
    const U32 counter = moving->terms[0].place - 1u;
    for (U32 i = 0; i < nplaces; i++) {
        const int moves =
            inner[i].motion == GROWING ||
            (inner[i].motion == STEADY && (inner[i].step.count || inner[i].step.constant));
        if (inner[i].motion == SET) return 0;
        if (i != counter && moves && (inner[i].whole || inner[i].counted)) return 0;
        /* A wide use of a value needs all of it. */
        if (inner[i].whole && !outer[i].now.exact) return 0;
        if (inner[i].counted) return 0;
    }
    Form low, high;
    if (!substitute(&low, &g.left, outer, 64) || !substitute(&high, &g.right, outer, 64)) return 0;
    if (!low.exact || !high.exact) return 0;
    /* The count is a distance only while the bound is not behind. */
    if (!constant(&low) || low.constant || signed_word(g.type))
        guards[nguards++] = (Guard){.op = T_LE, .type = g.type, .left = low, .right = high};
    if (nguards > before && settled(guards + before) == ALWAYS) nguards = before;
    Form laps = high, pairs;
    if (!add_scaled(&laps, &low, ~0ull)) return 0;
    if (g.op == T_LE) laps.constant++;
    for (U32 i = 0; i < nplaces; i++) {
        const Location *p = inner + i;
        const U32 bits = bits_of(p->type);
        Form change, *now = after + i;
        *now = outer[i].now;
        if (!p->written || (!p->step.count && !p->step.constant)) continue;
        if (!substitute(&change, &p->step, outer, bits) || !multiply(&change, &laps)) return 0;
        for (U32 t = 0; t < p->step.count; t++) {
            const Term *term = p->step.terms + t;
            if (!term->place) continue;
            Form growth = inner[term->place - 1u].step;
            Form factor = {.exact = 1};
            if (constant(&growth) && !growth.constant) continue;
            if (!add_term(&factor, (Term){term->factor, 0, term->node, 0}) ||
                !multiply(&growth, &factor) || !pairs_form(&pairs, &laps) ||
                !multiply(&growth, &pairs) || !add_scaled(&change, &growth, 1))
                return 0;
        }
        if (!add_scaled(now, &change, 1)) return 0;
        /* The counter ends at the bound; of the others only the bits count. */
        now->exact = bits == 64u || i == counter;
        if (constant(now))
            *now = constant_form(extended(now->constant, bits, signed_word(p->type)));
    }
    U32 whole = 0;
    for (U32 i = 0; i < nplaces; i++)
        if (inner[i].whole) whole |= places_in(&outer[i].now);
    whole |= places_in(&low) | places_in(&high);
    for (U32 i = 0; i < nplaces; i++) {
        places[i] = outer[i];
        places[i].now = after[i];
        places[i].whole |= whole >> i & 1u;
    }
    return 1;
}
/* An inner loop whose count the constants decide is just more of the lap
 * (composed_run). */
static int evaluate_loop(const Node *n) {
    if (!n->a) return 0;
    if (n->kind == S_WHILE) {
        if (nests == LIM_NESTS) return 0;
        Location *outer = around[nests++];
        const U32 before = nguards;
        for (U32 i = 0; i < nplaces; i++) outer[i] = places[i];
        const int counted = decided(n->a) == UNKNOWN;
        for (U32 i = 0; i < nplaces; i++) places[i] = outer[i];
        nguards = before;
        const int done = counted && evaluate_counted(n, outer);
        --nests;
        if (counted) return done;
    }
    for (int first = 1;; first = 0) {
        if (n->kind == S_WHILE || !first) {
            const int outcome = decided(n->a);
            if (outcome == UNKNOWN) return 0;
            if (outcome == NEVER) return 1;
        }
        if (!evaluate_statements(n->b) || !evaluate_statements(n->c)) return 0;
    }
}

/* ---- Many laps ---- */

static Location *place_of_term(const Term *t) { return places + t->place - 1u; }
/* Find how each variable moves from lap to lap. */
static int classify(void) {
    for (U32 i = 0; i < nplaces; i++) {
        Location *p = places + i;
        const Term self = {~0ull, i + 1u, 0, 0};
        p->step = p->now;
        p->motion = STILL;
        if (!p->written) continue;
        int keeps = 0;
        for (U32 t = 0; t < p->now.count; t++) keeps |= p->now.terms[t].place == i + 1u;
        if (!keeps) {
            p->motion = SET;
            continue;
        }
        if (!add_term(&p->step, self)) return 0;
        /* Of the numbers that change these bits alike, the one that is
         * right as long as the variable does not wrap around. */
        if (constant(&p->step)) p->step.constant = extended(p->step.constant, bits_of(p->type), 1);
        p->motion = fixed(&p->step) ? STEADY : GROWING;
    }
    for (U32 i = 0; i < nplaces; i++) {
        const Location *p = places + i;
        if (p->motion == STILL) continue;
        for (U32 t = 0; t < p->step.count; t++) {
            const Term *term = p->step.terms + t;
            if (!term->place) continue;
            Location *q = place_of_term(term);
            if (q->motion != STEADY) return 0;
            if (!term->pairs) continue;
            if (p->motion != GROWING || !constant(&q->step)) return 0;
            q->counted = 1;
        }
    }
    return 1;
}
/* x (x - 1) / 2, also when the product would wrap. */
static U32 pairs_tree(U32 x, U32 type) {
    const U32 half = binary(T_SHR, type, cast(x, type), word(1));
    return binary('*', TY_ULONG, cast(half, TY_ULONG),
                  binary('|', TY_ULONG, binary('-', TY_ULONG, x, word(1)), word(1)));
}
static U32 place_tree(const Term *t) {
    const Location *p = place_of_term(t);
    const U32 x = cast(p->node, TY_ULONG);
    return t->pairs ? pairs_tree(x, signed_word(p->type) ? TY_LONG : TY_ULONG) : x;
}
static U32 term_tree(const Term *t, U32 value) {
    U32 n = t->node;
    if (value) n = n ? binary('*', TY_ULONG, value, n) : value;
    return product(n, t->factor);
}
/* The value at the beginning of the first lap, as an unsigned long. */
static U32 form_tree(const Form *f) {
    U32 n = 0;
    for (U32 i = 0; i < f->count; i++) {
        const Term *t = f->terms + i;
        n = sum(n, term_tree(t, t->place ? place_tree(t) : 0));
    }
    return !n || f->constant ? sum(n, word(f->constant)) : n;
}
/* What one lap adds to a form, if that is a known number. */
static int advance_of(const Form *f, U64 *step) {
    *step = 0;
    for (U32 i = 0; i < f->count; i++) {
        const Term *t = f->terms + i;
        if (!t->place) continue;
        const Location *p = place_of_term(t);
        if (p->motion == STILL) continue;
        if (p->motion != STEADY) return 0;
        if (!constant(&p->step) || t->node || t->pairs) return 0;
        *step += t->factor * p->step.constant;
    }
    return 1;
}
static U32 choose(U32 test, U32 a, U32 b) {
    return add_node(A_CHOICE, TY_ULONG, '?', test, a, b, 0, site);
}
/* distance / step, where the step is known. */
static U32 whole_steps(U32 distance, U64 step) {
    return binary('/', TY_ULONG, distance, word(step));
}
/* How often a value can take a step before it leaves its type. */
static U32 laps_to_edge(U32 value, U32 type, U64 step) {
    const U32 bits = bits_of(type), now = cast(value, TY_ULONG);
    const int sign = signed_word(type);
    const U64 most = (~0ull >> (64u - bits)) >> sign, least = sign ? ~most : 0;
    return step >> 63 ? whole_steps(binary('-', TY_ULONG, now, word(least)), 0ull - step)
                      : whole_steps(binary('-', TY_ULONG, word(most), now), step);
}
/* A number of laps that surely pass the guard, or zero if none is known. */
static U32 laps_of_guard(const Guard *g, int *moves) {
    U64 left, right;
    if (!advance_of(&g->left, &left) || !advance_of(&g->right, &right)) return 0;
    const U32 bits = bits_of(g->type), plain = bits == 64u ? TY_ULONG : TY_UINT;
    left = extended(left, bits, 1);
    right = extended(right, bits, 1);
    const U32 a = cast(form_tree(&g->left), g->type), b = cast(form_tree(&g->right), g->type);
    if (!left && !right) {
        if (g->op == T_EQ)
            return choose(binary('-', plain, cast(a, plain), cast(b, plain)), word(0), word(~0ull));
        return choose(binary(g->op, g->type, a, b), word(~0ull), word(0));
    }
    if (g->op == T_EQ) return 0;
    *moves = 1;
    /* Let `low` be the side that is behind, at a distance that shrinks. */
    int swapped;
    U64 step;
    if (g->op == T_NE) {
        step = left - right;
        swapped = step >> 63 != 0;
        if (swapped) step = 0ull - step;
    } else {
        if (left && right) return 0;
        swapped = g->op == '>' || g->op == T_GE;
        step = swapped ? right - left : left - right;
        if (step >> 63) { /* the sides part, until one wraps around */
            const U32 side = left ? a : b;
            return choose(binary(g->op, g->type, a, b), laps_to_edge(side, g->type, left | right),
                          word(0));
        }
    }
    step = extended(step, bits, 0);
    if (!step) return 0;
    const U32 low = cast(swapped ? b : a, plain), high = cast(swapped ? a : b, plain);
    const U32 distance = cast(binary('-', plain, high, low), TY_ULONG);
    if (g->op == T_NE) return whole_steps(distance, step);
    const U32 test = binary(g->op, g->type, a, b);
    if (g->op == T_LE || g->op == T_GE) return choose(test, whole_steps(distance, step), word(0));
    return choose(test, sum(whole_steps(binary('-', TY_ULONG, distance, word(1)), step), word(1)),
                  word(0));
}
/* A narrow variable whose wide value was used must not wrap around. */
static int laps_before_wrap(const Location *p, U32 *laps) {
    *laps = 0;
    const U32 bits = bits_of(p->type);
    if (p->motion == STILL || (p->now.exact && bits < 64u)) return 1;
    if (!p->counted && (!p->whole || bits == 64u)) return 1;
    if (p->motion != STEADY || !constant(&p->step)) return 0;
    const U64 step = extended(p->step.constant, bits, 1);
    if (step) *laps = laps_to_edge(p->node, p->type, step);
    return 1;
}
typedef struct {
    U32 first, last;
} List;
static void append(List *list, U32 id) {
    if (list->last)
        ast[list->last].next = id;
    else
        list->first = id;
    list->last = id;
}
/* The variables after n laps, from those before them. Whatever reads a
 * steady variable comes before the change of that variable. */
static void append_updates(List *list, U32 laps) {
    U32 pairs = 0, triples = 0;
    for (U32 i = 0; i < nplaces; i++) {
        const Location *p = places + i;
        if (p->motion != GROWING && p->motion != SET) continue;
        U32 value = p->step.constant ? word(p->step.constant) : 0, still = 0;
        for (U32 t = 0; t < p->step.count; t++)
            if (!p->step.terms[t].place) value = sum(value, term_tree(p->step.terms + t, 0));
        if (p->motion == GROWING) {
            if (!pairs) {
                pairs = variable(add_local(TY_ULONG, 0, 0, pos));
                append(list, set(pairs, pairs_tree(variable(laps), TY_ULONG)));
            }
            if (value) value = binary('*', TY_ULONG, variable(laps), value);
            still = cast(p->node, TY_ULONG);
        }
        for (U32 t = 0; t < p->step.count; t++) {
            const Term *term = p->step.terms + t;
            if (!term->place) continue;
            const Location *q = place_of_term(term);
            if (term->pairs) {
                /* The place moves by c, so its pairs grow by c x + c (c - 1) / 2
                 * and that by c c. */
                const U64 c = q->step.constant;
                const U32 x = cast(q->node, TY_ULONG);
                if (!triples) { /* 3 is a unit: 3 triples = (n - 2) pairs */
                    triples = variable(add_local(TY_ULONG, 0, 0, pos));
                    append(list, set(triples,
                                     product(binary('*', TY_ULONG, pairs,
                                                    binary('-', TY_ULONG, variable(laps), word(2))),
                                             0xaaaaaaaaaaaaaaabull)));
                }
                U32 total = binary('*', TY_ULONG, variable(laps), place_tree(term));
                total =
                    sum(total, binary('*', TY_ULONG, pairs, sum(product(x, c), word(pairs_of(c)))));
                total = sum(total, product(triples, c * c));
                value = sum(value, term_tree(term, total));
                continue;
            }
            const U32 start = cast(q->node, TY_ULONG), step = form_tree(&q->step);
            const U32 total =
                p->motion == GROWING
                    ? sum(binary('*', TY_ULONG, variable(laps), start),
                          binary('*', TY_ULONG, pairs, step))
                    : sum(start, binary('*', TY_ULONG,
                                        binary('-', TY_ULONG, variable(laps), word(1)), step));
            value = sum(value, term_tree(term, total));
        }
        append(list, set(p->node, sum(still, value ? value : word(0))));
    }
    for (U32 i = 0; i < nplaces; i++) {
        const Location *p = places + i;
        if (p->motion != STEADY || (!p->step.count && !p->step.constant)) continue;
        const U32 change = constant(&p->step)
                               ? product(variable(laps), p->step.constant)
                               : binary('*', TY_ULONG, variable(laps), form_tree(&p->step));
        append(list, set(p->node, sum(cast(p->node, TY_ULONG), change)));
    }
}
/* The words of all laps in one instruction. A copy whose target lies in
 * the source ahead of the reads would read what it wrote. */
static U32 transfer_statement(List updates, U32 laps) {
    enum { FEW_LAPS = 32 }; /* the instruction costs about as much to start */
    U64 target, source;
    if (!advance_of(&transfer.target, &target)) return 0;
    if (transfer.copy && (!advance_of(&transfer.source, &source) || source != target)) return 0;
    if (target != transfer.size) return 0;
    U32 rows[2];
    List list = {0};
    for (U32 i = 0; i < 2; i++) {
        rows[i] = variable(add_local(TY_ULONG, 0, 0, pos));
        append(&list, set(rows[i], form_tree(i ? &transfer.source : &transfer.target)));
    }
    const U32 move = add_node(S_TRANSFER, TY_VOID, transfer.size, rows[0], rows[1], variable(laps),
                              (U32)transfer.copy, site);
    ast[move].next = updates.first;
    U32 then = move;
    if (transfer.copy)
        then = statement(S_IF,
                         binary(T_GE, TY_ULONG, binary('-', TY_ULONG, rows[0], rows[1]),
                                product(variable(laps), transfer.size)),
                         move);
    append(&list, then);
    return statement(S_IF, binary('>', TY_ULONG, variable(laps), word(FEW_LAPS)), list.first);
}
static U32 smaller(U32 laps, U32 other) {
    return statement(S_IF, binary('<', TY_ULONG, other, variable(laps)),
                     set(variable(laps), other));
}
static int examine(const Node *loop, int with_transfer) {
    nplaces = nguards = work = nests = 0;
    perhaps = 0;
    writes_memory = 0;
    transfers = 0;
    transfer = (Transfer){0};
    if (!scan(loop->a) || !scan_statements(loop->b, 0) || !scan_statements(loop->c, 0)) return 0;
    if (with_transfer) {
        /* Its two moving places are the only memory of the loop. */
        U32 kept = 0, memory = 0;
        for (U32 i = 0; i < nplaces; i++) {
            if (places[i].private)
                places[kept++] = places[i];
            else
                ++memory;
        }
        nplaces = kept;
        transfers = 1;
        if (!writes_memory || memory > 2u) return 0;
    } else if (!separate_places())
        return 0;
    for (U32 i = 0; i < nplaces; i++) {
        places[i].now = (Form){.exact = 1};
        if (!add_term(&places[i].now, (Term){1, i + 1u, 0, 0})) return 0;
    }
    if (loop->kind == S_WHILE && loop->a && !evaluate_guard(loop->a, 1)) return 0;
    if (!evaluate_statements(loop->b) || !evaluate_statements(loop->c)) return 0;
    if (loop->kind == S_DO && loop->a && !evaluate_guard(loop->a, 1)) return 0;
    return nguards && classify() && (!with_transfer || transfer.size);
}
/* The statement that advances the loop, or zero. The tests are asked in
 * the order of the lap, each only if those before it pass, since a later
 * one may read what an earlier one protects. */
static U32 advance_loop(const Node *loop, int with_transfer) {
    if (!examine(loop, with_transfer)) return 0;
    U32 limits[LIM_GUARDS + LIM_PLACES], count = 0;
    int moves = 0;
    for (U32 i = 0; i < nguards; i++) {
        const U32 laps = laps_of_guard(guards + i, &moves);
        if (!laps) return 0;
        limits[count++] = laps;
    }
    if (!moves) return 0;
    for (U32 i = 0; i < nplaces; i++) {
        U32 laps;
        if (!laps_before_wrap(places + i, &laps)) return 0;
        if (laps) limits[count++] = laps;
    }
    const U32 laps = add_local(TY_ULONG, 0, 0, pos);
    List updates = {0};
    append_updates(&updates, laps);
    U32 inner = with_transfer ? transfer_statement(updates, laps) : updates.first;
    if (!inner) return 0;
    for (U32 i = count; i-- > 1u;) {
        const U32 other = variable(add_local(TY_ULONG, 0, 0, pos)), first = set(other, limits[i]);
        const U32 less = smaller(laps, other);
        ast[first].next = less;
        ast[less].next = statement(S_IF, variable(laps), inner);
        inner = first;
    }
    const U32 first = set(variable(laps), limits[0]);
    ast[first].next = statement(S_IF, variable(laps), inner);
    return first;
}
U32 advance_laps(U32 statements) {
    U32 first = statements, *link = &first;
    for (U32 id = statements; id && !errmsg; id = *link) {
        Node *n = ast + id;
        U32 before = 0;
        if (n->kind == S_WHILE || n->kind == S_DO) {
            site = n->site;
            for (int with_transfer = 0; with_transfer < 2 && !before; with_transfer++) {
                /* A large function is left as it is rather than refused. */
                if (na + NODE_RESERVE >= LIM_AST || nlocals + 32u >= LIM_LOCALS) break;
                const U32 nodes = na, objects = nlocals;
                before = advance_loop(n, with_transfer);
                if (!before) {
                    na = nodes;
                    nlocals = objects;
                }
            }
        }
        if (n->kind == S_IF || n->kind == S_WHILE || n->kind == S_DO || n->kind == S_SWITCH) {
            n->b = advance_laps(n->b);
            if (n->kind != S_SWITCH) n->c = advance_laps(n->c);
        }
        if (before) {
            *link = before;
            while (ast[before].next) before = ast[before].next;
            ast[before].next = id;
        }
        link = &n->next;
    }
    return first;
}
