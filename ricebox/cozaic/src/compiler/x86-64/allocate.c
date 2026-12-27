#include "allocate.h"
#include "atomic.h"
#include "encode.h"
#include "operand.h"
#include "call.h"
#include "../builtin.h"
#include "../initializer.h"
#include "../source.h"
#include "../statement.h"
#include "../symbol.h"
#include "../token.h"
#include "../tree.h"

FunctionShape shape;

/* The walk visits nodes in the order in which code is emitted. A live
 * range is an interval of statements, widened over every backward jump
 * that could carry a value from its end to its beginning. */
typedef struct {
    U32 begin, end, calls_begin, calls_end, locals;
} Region;
enum { LIM_REGIONS = 4096, LOOP_WEIGHT = 8, HEAVIEST = 1u << 18 };
static Region regions[LIM_REGIONS];
static U32 nregions, position, weight;
typedef struct {
    U32 position, calls, locals;
} LabelPlace;
static LabelPlace label_places[LIM_LABELS];

static void refer(U32 id) {
    Local *local = locals + id;
    if (!local->weight) {
        local->begin = position;
        local->calls_begin = shape.calls;
    }
    local->end = position;
    local->calls_end = shape.calls;
    local->weight += weight;
}
static void close_region(U32 begin, U32 calls, U32 count) {
    if (nregions == LIM_REGIONS) {
        fail(0, "too many loops in one function");
        return;
    }
    regions[nregions++] = (Region){begin, position, calls, shape.calls, count};
}
static int makes_call(const Node *n) {
    switch (n->kind) {
    case A_CALL:
    case A_INDIRECT_CALL: return 1;
    case A_TLS_DATA: return tls_model <= COZAIC_TLS_LOCAL_DYNAMIC;
    case A_BINARY:
        return complex_type(n->value) &&
               (n->op == '/'
                    ? complex_type(ast[n->b].ty) != 0
                    : n->op == '*' && complex_type(ast[n->a].ty) && complex_type(ast[n->b].ty));
    case A_ASSIGN:
        if (n->op != '=' && complex_type(n->value)) return 1;
        break;
    case A_ATOMIC: return n->op < ATOMIC_IS_LOCK_FREE && !atomic_lock_free(n->value);
    default: break;
    }
    /* Reading or writing an atomic object of an unusual size. */
    const U32 qualifiers =
        n->kind == A_ASSIGN || n->kind == A_CHANGE ? lvalue_type(n->a)
        : n->kind == A_VAR || n->kind == A_DATA || n->kind == A_DEREF || n->kind == A_MEMBER ? n->op
                                                                                             : 0;
    return (qualifiers & QUAL_ATOMIC) && !atomic_lock_free(n->ty);
}
static int walk(U32 id, U32 depth);
static int walk_initializers(U32 first, U32 depth) {
    int calls = 0;
    for (U32 i = first; i; i = initializers[i - 1u].next) {
        const Initializer *entry = initializers + i - 1u;
        if (entry->kind == INIT_EXPRESSION || entry->kind == INIT_BIT_FIELD)
            calls |= walk(entry->node, depth);
    }
    return calls;
}
static int walk_bounds(U32 first, U32 end, U32 group, U32 depth) {
    int calls = 0;
    for (U32 i = first; i < end; i++)
        if (runtime_extents[i].group == group && runtime_extents[i].node)
            calls |= walk(runtime_extents[i].node, depth);
    return calls;
}
/* Returns whether evaluating the node can reach a call instruction. */
static int walk(U32 id, U32 depth) {
    if (!id || errmsg) return 0;
    Node *n = ast + id;
    if (depth > LIM_TREE_DEPTH) {
        fail(n->site, "expression too complex");
        return 0;
    }
    ++depth;
    int calls = 0;
    switch (n->kind) {
    case A_CONST:
    case A_REAL:
    case A_STRING:
    case A_DATA:
    case A_FUNCTION:
    case A_FORMAL_BOUND: break;
    case A_VAR: refer(n->value); break;
    case A_COMPOUND: calls = walk_initializers(n->a, depth); break;
    case A_INDIRECT_CALL: calls = walk(n->value, depth); /* fall through */
    case A_CALL:
        for (U32 arg = n->b; arg; arg = ast[arg].next) calls |= walk(arg, depth);
        break;
    case A_ATOMIC:
        for (U32 arg = n->c; arg; arg = ast[arg].next) calls |= walk(arg, depth);
        for (U32 arg = n->a; arg; arg = ast[arg].next) calls |= walk(arg, depth);
        calls |= walk(n->b, depth);
        break;
    case A_RUNTIME_SIZE:
    case A_RUNTIME_CAST: calls = walk_bounds(n->b, n->c, n->op, depth) | walk(n->a, depth); break;
    case A_ASSIGN:
        /* The value comes first, so its registers are free for the place. */
        calls = walk(n->b, depth) | walk(n->a, depth);
        break;
    case A_CHOICE:
    case A_COMPLEX:
    case A_BINARY:
    case A_POINTER_OP:
    case A_COPY:
        calls = walk(n->a, depth);
        calls |= walk(n->b, depth);
        if (n->kind == A_CHOICE) calls |= walk(n->c, depth);
        break;
    default:
        calls = walk(n->a, depth);
        if (n->kind == A_VA_COPY) calls |= walk(n->b, depth);
        break;
    }
    if (n->kind == A_ATOMIC || n->kind == A_VA_ARG) shape.crowded = 1;
    if (makes_call(n)) {
        calls = 1;
        ++shape.calls;
    }
    n->calls = (U16)calls;
    return calls;
}
static void walk_statements(U32 first);
static void walk_loop(const Node *n) {
    const U32 begin = position, calls = shape.calls, outside = weight;
    if (weight < HEAVIEST) weight *= LOOP_WEIGHT;
    walk_statements(n->b);
    walk_statements(n->c);
    ++position;
    (void)walk(n->a, 0);
    close_region(begin, calls, n->value);
    weight = outside;
}
static void walk_statements(U32 first) {
    for (U32 id = first; id && !errmsg; id = ast[id].next) {
        const Node *n = ast + id;
        ++position;
        switch (n->kind) {
        case S_EXPRESSION:
        case S_RETURN: (void)walk(n->a, 0); break;
        case S_INITIALIZE:
            (void)walk_initializers(n->a, 0);
            refer(n->value);
            break;
        case S_BOUNDS: (void)walk_bounds(n->b, n->c, 0, 0); break;
        case S_ALLOCATE: shape.dynamic = 1; break;
        case S_TRANSFER:
            (void)walk(n->a, 0);
            (void)walk(n->b, 0);
            (void)walk(n->c, 0);
            break;
        case S_IF:
            (void)walk(n->a, 0);
            walk_statements(n->b);
            walk_statements(n->c);
            break;
        case S_WHILE:
        case S_DO: walk_loop(n); break;
        case S_SWITCH:
            (void)walk(n->a, 0);
            walk_statements(n->b);
            break;
        case S_LABEL: label_places[n->value] = (LabelPlace){position, shape.calls, n->c}; break;
        case S_GOTO: {
            const LabelPlace *at = label_places + n->value;
            if (at->position) close_region(at->position, at->calls, at->locals);
            break;
        }
        default: break;
        }
        ++position;
    }
}
/* A value declared outside a repeated region and used inside it may be
 * needed again after the jump back. */
static void widen_ranges(void) {
    for (int changed = 1; changed;) {
        changed = 0;
        for (U32 r = 0; r < nregions; r++) {
            const Region *region = regions + r;
            for (U32 i = 0; i < region->locals; i++) {
                Local *local = locals + i;
                if (!local->weight || local->end < region->begin || local->begin > region->end)
                    continue;
                if (local->begin <= region->begin && local->end >= region->end &&
                    local->calls_begin <= region->calls_begin &&
                    local->calls_end >= region->calls_end)
                    continue;
                if (local->begin > region->begin) local->begin = region->begin;
                if (local->end < region->end) local->end = region->end;
                if (local->calls_begin > region->calls_begin)
                    local->calls_begin = region->calls_begin;
                if (local->calls_end < region->calls_end) local->calls_end = region->calls_end;
                changed = 1;
            }
        }
    }
}

static U32 occupants[32]; /* first local in each register, plus one */
static int available(U32 reg, const Local *local) {
    for (U32 i = occupants[reg]; i; i = locals[i - 1u].next_occupant) {
        const Local *other = locals + i - 1u;
        if (local->begin <= other->end && other->begin <= local->end) return 0;
    }
    return 1;
}
static U32 choose_register(const Local *local, int parameter) {
    static const U8 preserved[] = {RBX, R12, R13, R14, R15};
    const int crosses = local->calls_begin != local->calls_end;
    if (vector_type(local->ty)) {
        for (U32 reg = 24; reg < 32u && !crosses; reg++)
            if (available(reg, local)) return reg;
        return NO_HOME;
    }
    if (!crosses)
        for (U32 reg = R10; reg <= R11; reg++)
            if (available(reg, local)) return reg;
    /* Arguments arrive in r8 and r9, so no other parameter goes there. */
    if (!shape.calls && !shape.crowded && !parameter)
        for (U32 reg = R8; reg <= R9; reg++)
            if (available(reg, local)) {
                gp_temporaries &= ~(1u << reg);
                return reg;
            }
    for (U32 i = 0; i < sizeof preserved; i++) {
        const U32 reg = preserved[i];
        /* A new register costs a store and a load. */
        if (!(shape.saved >> reg & 1u) && local->weight < 3u) continue;
        if (available(reg, local)) {
            shape.saved |= 1u << reg;
            return reg;
        }
    }
    return NO_HOME;
}
static int register_candidate(const Local *local) {
    return local->weight && !object_type(local->ty) && !array_type(local->ty) &&
           !(local->flags & LOCAL_ADDRESSED) &&
           !(local->qualifiers & (QUAL_VOLATILE | QUAL_ATOMIC));
}
/* Heavier variables choose first. */
static void assign_registers(U32 parameters) {
    static U16 order[LIM_LOCALS];
    U32 count = 0;
    gp_temporaries = GP_CLOBBERED;
    for (U32 i = 0; i < 32; i++) occupants[i] = 0;
    for (U32 i = 0; i < nlocals; i++) {
        locals[i].reg = NO_HOME;
        if (register_candidate(locals + i)) order[count++] = (U16)i;
    }
    for (U32 gap = count / 2u; gap; gap /= 2u)
        for (U32 i = gap; i < count; i++) {
            const U16 row = order[i];
            U32 j = i;
            for (; j >= gap && locals[order[j - gap]].weight < locals[row].weight; j -= gap)
                order[j] = order[j - gap];
            order[j] = row;
        }
    for (U32 i = 0; i < count; i++) {
        Local *local = locals + order[i];
        const U32 reg = choose_register(local, order[i] < parameters);
        if (reg == NO_HOME) continue;
        local->reg = reg;
        local->next_occupant = occupants[reg];
        occupants[reg] = order[i] + 1u;
    }
}
static void place_in_frame(Local *local) {
    U32 alignment = object_alignment(local->ty);
    if (local->alignment > alignment) alignment = local->alignment;
    local->alignment = alignment;
    if (local->flags & LOCAL_DYNAMIC) {
        local->home = frame_space(8, 8);
        local->area = frame_space(8, 8); /* the stack pointer before it */
        return;
    }
    const U64 size = object_size(local->ty);
    if (alignment > 16u) {
        local->flags |= LOCAL_ALIGNED;
        local->area = frame_space(size + alignment, 16);
        local->home = frame_space(8, 8);
        return;
    }
    local->home = frame_space(size, alignment);
}
void allocate_locals(U32 statements, U32 parameters) {
    shape = (FunctionShape){0};
    nregions = position = 0;
    weight = 1;
    for (U32 i = 0; i <= nlabels; i++) label_places[i].position = 0;
    for (U32 i = 0; i < parameters; i++) refer(i);
    walk_statements(statements);
    if (errmsg) return;
    widen_ranges();
    assign_registers(parameters);
    frame_size = 0;
    for (U32 set = shape.saved; set; set &= set - 1u) (void)frame_space(8, 8);
    for (U32 i = 0; i < nlocals; i++) {
        locals[i].home = 0;
        /* A parameter's frame home may be its argument slot. */
        if (locals[i].reg == NO_HOME && i >= parameters) place_in_frame(locals + i);
    }
    for (U32 i = 0; i < nruntime_extents; i++) runtime_extents[i].home = frame_space(8, 8);
}
