#include "allocate.h"
#include "atomic.h"
#include "encode.h"
#include "operand.h"
#include "ranges.h"
#include "call.h"
#include "../builtin.h"
#include "../initializer.h"
#include "../source.h"
#include "../statement.h"
#include "../symbol.h"
#include "../token.h"
#include "../tree.h"

FunctionShape shape;

/* The walk visits nodes in the order in which code is emitted. */
/* `weight` is a guess of how often the code at hand runs, in units of 1/ONCE
 * for each entry of the function: a loop makes 8 laps, the ways of a branch
 * share its runs evenly. */
enum { ONCE = 1u << 10, LOOP_LAPS = 8, HEAVIEST = 1u << 25 };
static U32 weight;
static U32 sometimes; /* inside an operand that may not be evaluated */
static int crowded;   /* the statement may need every temporary */
static U32 label_blocks[LIM_LABELS], leave_blocks[LIM_STATEMENT_DEPTH + 1u],
    again_blocks[LIM_STATEMENT_DEPTH + 1u], ncontrols;

/* Who lives where: one row of positions for each register that can hold a
 * variable. A call, or an instruction with fixed operands, takes rsi to r9
 * for its own statement, so the rows from LIVING on repeat them with
 * variables alone. */
enum { LIM_POSITIONS = 3 * LIM_AST, WORD = 64, VECTORS = 16, LIVING = 24, CLAIMED = 28, ROWS = 29 };
static U64 taken[ROWS][LIM_POSITIONS / WORD + 1];
static void reserve(U32 row, U32 at) { taken[row][at / WORD] |= 1ull << at % WORD; }
static int is_taken(U32 row, U32 at) { return taken[row][at / WORD] >> at % WORD & 1u; }

static int register_candidate(const Local *local) {
    return !object_type(local->ty) && !array_type(local->ty) && !(local->flags & LOCAL_ADDRESSED) &&
           !(local->qualifiers & (QUAL_VOLATILE | QUAL_ATOMIC));
}
static void refer(U32 node, int defines) {
    const U32 id = ast[node].value;
    if (register_candidate(locals + id))
        mention(id, node, weight, defines && !sometimes);
    else
        locals[id].weight += weight;
}
static U32 block_of_label(U32 label) {
    if (!label_blocks[label]) label_blocks[label] = new_block();
    return label_blocks[label];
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
/* The stack arguments of a call lie at the bottom of the frame. */
static void find_stack_arguments(const Node *n) {
    AbiArguments state = {.gp_used = classify_abi(n->ty).lane[0] == ABI_MEMORY,
                          .stack_alignment = 16};
    U32 count = 0;
    for (U32 arg = n->b; arg; arg = ast[arg].next)
        (void)assign_argument(&state, argument_type(n, arg, count++));
    if (state.stack_alignment > 16u) frame_pointer = 1;
    if (state.stack_bytes > shape.arguments) shape.arguments = state.stack_bytes;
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
    case A_VAR: refer(id, 0); break;
    case A_COMPOUND: calls = walk_initializers(n->a, depth); break;
    case A_INDIRECT_CALL: calls = walk(n->value, depth); /* fall through */
    case A_CALL:
        if (n->kind == A_CALL && fn[n->value].returns_twice) shape.twice = 1;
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
        calls = walk(n->b, depth);
        if (ast[n->a].kind == A_VAR) {
            if (n->op != '=') refer(n->a, 0);
            refer(n->a, 1);
        } else
            calls |= walk(n->a, depth);
        break;
    case A_CHANGE:
        calls = walk(n->a, depth);
        if (ast[n->a].kind == A_VAR) refer(n->a, 1);
        break;
    case A_CHOICE:
    case A_COMPLEX:
    case A_BINARY:
    case A_POINTER_OP:
    case A_COPY: {
        calls = walk(n->a, depth);
        const U32 perhaps = n->kind == A_CHOICE || n->op == T_LOG_AND || n->op == T_LOG_OR;
        sometimes += perhaps;
        calls |= walk(n->b, depth);
        if (n->kind == A_CHOICE) calls |= walk(n->c, depth);
        sometimes -= perhaps;
        break;
    }
    default:
        calls = walk(n->a, depth);
        if (n->kind == A_VA_COPY) calls |= walk(n->b, depth);
        break;
    }
    if (n->kind == A_ATOMIC || n->kind == A_VA_ARG) crowded = 1;
    if (makes_call(n)) {
        calls = 1;
        if (n->kind == A_CALL || n->kind == A_INDIRECT_CALL)
            find_stack_arguments(n);
        else if (n->kind != A_TLS_DATA)
            frame_pointer = 1;
        ++calls_made;
    }
    n->calls = (U16)calls;
    return calls;
}
/* How many registers an expression may hold at once, or MANY. */
enum { MANY = 9 };
static U32 larger(U32 a, U32 b) { return a > b ? a : b; }
static U32 demand(U32 id) {
    if (!id) return 0;
    const Node *n = ast + id;
    if (object_type(n->ty) && n->kind != A_DEREF && n->kind != A_MEMBER && n->kind != A_VAR)
        return MANY;
    switch (n->kind) {
    case A_CONST:
    case A_REAL:
    case A_STRING:
    case A_VAR:
    case A_FUNCTION: return 1;
    case A_DATA: return local_data(data + n->value) ? 1 : 2;
    case A_DEREF:
    case A_MEMBER:
    case A_ADDRESS:
    case A_CAST:
    case A_UNARY: return demand(n->a);
    case A_BIT_FIELD:
    case A_CHANGE: return demand(n->a) + 1u;
    case A_BINARY:
        if (n->op == '/' || n->op == '%' || object_type(ast[n->a].ty)) return MANY;
        if (n->op == T_SHL || n->op == T_SHR) return integer_atom(ast + n->b) ? demand(n->a) : MANY;
        return integer_atom(ast + n->b) ? demand(n->a) : larger(demand(n->a), demand(n->b) + 1u);
    case A_POINTER_OP:
        return integer_atom(ast + n->b) ? demand(n->a) : larger(demand(n->a), demand(n->b) + 1u);
    case A_ASSIGN:
        if (object_type(n->ty) || ast[n->a].kind == A_BIT_FIELD) return MANY;
        if (n->op == T_MUL_EQ || n->op == T_DIV_EQ || n->op == T_REM_EQ ||
            ((n->op == T_SHL_EQ || n->op == T_SHR_EQ) && !integer_atom(ast + n->b)))
            return MANY;
        return larger(demand(n->b), demand(n->a) + (n->op == '=' ? 1u : 2u));
    case A_CHOICE: return 1u + larger(demand(n->a), larger(demand(n->b), demand(n->c)));
    default: return MANY;
    }
}
static void reserve_all(void) {
    for (U32 reg = RSI; reg <= R9; reg++) reserve(reg, position);
}
/* A statement evaluates one expression, or something with fixed operands. */
static void evaluate(U32 id, U32 needs) {
    enum { FEW = 3 };
    const U32 calls = calls_made;
    crowded = 0;
    (void)walk(id, 0);
    if (needs != MANY) needs = demand(id);
    if (calls_made != calls || crowded)
        reserve_all();
    else if (needs > FEW) {
        reserve(RSI, position);
        reserve(RDI, position);
    }
}
static void walk_statements(U32 first);
static void open_control(U32 leave, U32 again) {
    ++ncontrols;
    leave_blocks[ncontrols] = leave;
    again_blocks[ncontrols] = again ? again : again_blocks[ncontrols - 1u];
}
static void walk_loop(Node *n) {
    const U32 top = new_block(), again = new_block(), test = new_block(), leave = new_block();
    const U32 outside = weight;
    if (weight < HEAVIEST) weight *= LOOP_LAPS;
    leads_to(n->kind == S_WHILE ? test : top);
    enter_block(top);
    open_control(leave, again);
    walk_statements(n->b);
    --ncontrols;
    leads_to(again);
    enter_block(again);
    walk_statements(n->c);
    leads_to(test);
    enter_block(test);
    n->site = position;
    evaluate(n->a, 0);
    leads_to(top);
    if (n->a && !(integer_atom(ast + n->a) && atom_value(ast + n->a))) leads_to(leave);
    enter_block(leave);
    weight = outside;
}
static void walk_way(U32 first, U32 ways) {
    const U32 whole = weight;
    weight = weight > ways ? weight / ways : 1u;
    walk_statements(first);
    weight = whole;
}
static void walk_statements(U32 first) {
    for (U32 id = first; id && !errmsg; id = ast[id].next) {
        Node *n = ast + id;
        n->site = ++position;
        switch (n->kind) {
        case S_EXPRESSION: evaluate(n->a, 0); break;
        case S_RETURN:
            evaluate(n->a, 0);
            enter_block(new_block());
            break;
        case S_INITIALIZE: {
            const U32 only = n->a && !object_type(locals[n->value].ty) &&
                                     !array_type(locals[n->value].ty) &&
                                     initializers[n->a - 1u].kind == INIT_EXPRESSION &&
                                     !initializers[n->a - 1u].next
                                 ? initializers[n->a - 1u].node
                                 : 0;
            if (!only) (void)walk_initializers(n->a, 0);
            evaluate(only, 0);
            if (!only) reserve_all();
            /* The statement names the variable as an A_VAR node does. */
            refer(id, 1);
            break;
        }
        case S_BOUNDS:
            (void)walk_bounds(n->b, n->c, 0, 0);
            reserve_all();
            break;
        case S_ALLOCATE:
            shape.dynamic = 1;
            reserve_all();
            break;
        case S_TRANSFER:
            (void)walk(n->a, 0);
            (void)walk(n->b, 0);
            evaluate(n->c, MANY);
            reserve_all();
            break;
        case S_IF: {
            const U32 yes = new_block(), no = new_block(), done = n->c ? new_block() : no;
            evaluate(n->a, 0);
            leads_to(yes);
            leads_to(no);
            enter_block(yes);
            walk_way(n->b, 2);
            leads_to(done);
            enter_block(no);
            if (n->c) {
                walk_way(n->c, 2);
                leads_to(done);
                enter_block(done);
            }
            break;
        }
        case S_WHILE:
        case S_DO: walk_loop(n); break;
        case S_SWITCH: {
            const U32 leave = new_block();
            U32 ways = 1;
            evaluate(n->a, MANY);
            for (U32 row = n->c; row; row = ast[row].c, ways++)
                leads_to(block_of_label(ast[row].op));
            leads_to(n->op ? block_of_label(n->op) : leave);
            enter_block(new_block());
            open_control(leave, 0);
            walk_way(n->b, ways);
            --ncontrols;
            leads_to(leave);
            enter_block(leave);
            break;
        }
        case S_LABEL: {
            const U32 at = block_of_label(n->value);
            leads_to(at);
            enter_block(at);
            break;
        }
        case S_GOTO:
        case S_BREAK:
        case S_CONTINUE:
            leads_to(n->kind == S_GOTO    ? block_of_label(n->value)
                     : n->kind == S_BREAK ? leave_blocks[ncontrols]
                                          : again_blocks[ncontrols]);
            enter_block(new_block());
            break;
        default: break;
        }
    }
}

/* The bits of word w that lie in the stretch. */
static U64 covered(const Stretch *s, U32 w) {
    const U64 from = w == s->begin / WORD ? ~0ull << s->begin % WORD : ~0ull;
    return w == s->end / WORD ? from & ~0ull >> (WORD - 1u - s->end % WORD) : from;
}
static int available(U32 row, const Local *local) {
    for (U32 i = local->stretches; i; i = stretches[i].next)
        for (U32 w = stretches[i].begin / WORD; w <= stretches[i].end / WORD; w++)
            if (taken[row][w] & covered(stretches + i, w)) return 0;
    return 1;
}
static void occupy(U32 row, const Local *local) {
    for (U32 i = local->stretches; i; i = stretches[i].next)
        for (U32 w = stretches[i].begin / WORD; w <= stretches[i].end / WORD; w++)
            taken[row][w] |= covered(stretches + i, w);
}
static void leave(U32 row, const Local *local) {
    for (U32 i = local->stretches; i; i = stretches[i].next)
        for (U32 w = stretches[i].begin / WORD; w <= stretches[i].end / WORD; w++)
            taken[row][w] &= ~covered(stretches + i, w);
}
static const U8 preserved[] = {RBX, RBP, R12, R13, R14, R15};
enum { PRESERVED = 1u << RBX | 1u << RBP | 1u << R12 | 1u << R13 | 1u << R14 | 1u << R15 };
static U32 choose_register(const Local *local, int parameter, U32 arrival) {
    int crosses = 0;
    for (U32 i = local->stretches; i; i = stretches[i].next) crosses |= stretches[i].crosses;
    if (vector_type(local->ty)) {
        for (U32 reg = 24; reg < 32u && !crosses; reg++)
            if (available(VECTORS + reg - 24u, local)) return reg;
        return NO_HOME;
    }
    if (!crosses) {
        static const U8 order[] = {R10, R11, R8, R9, RSI, RDI};
        /* A parameter may stay in the register that brings it, but must not
         * overwrite another one. */
        if (arrival >= RSI && arrival <= R9 && available(arrival, local)) return arrival;
        for (U32 i = 0; i < (parameter ? 2u : sizeof order); i++)
            if (available(order[i], local)) return order[i];
    }
    for (U32 i = 0; i < sizeof preserved; i++) {
        const U32 reg = preserved[i];
        if (reg == RBP && frame_pointer) continue;
        if (available(reg, local)) return reg;
    }
    return NO_HOME;
}
void begin_statement(U32 at) {
    gp_temporaries = GP_CLOBBERED;
    for (U32 reg = RSI; reg <= R9; reg++)
        if (is_taken(LIVING + reg - RSI, at)) gp_temporaries &= ~(1u << reg);
}
/* A preserved register costs a store and a load, which the variables in it
 * must earn together. */
static void save_registers_that_pay(void) {
    U64 earned[16] = {0};
    for (U32 i = 0; i < nlocals; i++)
        if (locals[i].reg < 16u) earned[locals[i].reg] += locals[i].weight;
    for (U32 i = 0; i < sizeof preserved; i++)
        if (earned[preserved[i]] >= 3u * ONCE) shape.saved |= 1u << preserved[i];
    for (U32 i = 0; i < nlocals; i++)
        if (locals[i].reg < 16u && PRESERVED >> locals[i].reg & 1u &&
            !(shape.saved >> locals[i].reg & 1u))
            locals[i].reg = NO_HOME;
}
static U16 tenants[16], next_tenant[LIM_LOCALS]; /* by register, each plus one */
static void settle_in(U32 id, U32 reg) {
    Local *local = locals + id;
    local->reg = (U8)reg;
    occupy(reg < 24u ? reg : VECTORS + reg - 24u, local);
    if (reg >= RSI && reg <= R9) occupy(LIVING + reg - RSI, local);
    if (reg >= 16u) return;
    next_tenant[id] = tenants[reg];
    tenants[reg] = (U16)(id + 1u);
}
/* A variable takes the preserved register whose tenants in its way weigh
 * least, if together they weigh less than it does. They look for another. */
static void displace(U32 id) {
    const Local *local = locals + id;
    U32 best = NO_HOME;
    U64 least = local->weight;
    occupy(CLAIMED, local);
    for (U32 i = 0; i < sizeof preserved; i++) {
        const U32 reg = preserved[i];
        U64 loss = 0;
        for (U32 t = tenants[reg]; t && loss < least; t = next_tenant[t - 1u])
            if (!available(CLAIMED, locals + t - 1u)) loss += locals[t - 1u].weight;
        if (loss >= least || (reg == RBP && frame_pointer)) continue;
        least = loss;
        best = reg;
    }
    U32 homeless = 0;
    if (best != NO_HOME) {
        U16 *link = tenants + best;
        while (*link) {
            const U32 t = *link - 1u;
            if (available(CLAIMED, locals + t)) {
                link = next_tenant + t;
                continue;
            }
            *link = next_tenant[t];
            leave(best, locals + t);
            locals[t].reg = NO_HOME;
            next_tenant[t] = (U16)homeless;
            homeless = t + 1u;
        }
        settle_in(id, best);
    }
    leave(CLAIMED, local);
    while (homeless) {
        const U32 t = homeless - 1u, reg = choose_register(locals + t, 1, 0);
        homeless = next_tenant[t];
        if (reg != NO_HOME) settle_in(t, reg);
    }
}
/* How much a register earns per position that the variable keeps it. */
static float density(const Local *local) {
    U32 length = 0;
    for (U32 i = local->stretches; i; i = stretches[i].next)
        length += stretches[i].end - stretches[i].begin + 1u;
    return (float)local->weight / (float)length;
}
/* Denser variables choose first. */
static void assign_registers(U32 parameters, const U8 *arrivals) {
    static U16 order[LIM_LOCALS];
    static float densities[LIM_LOCALS];
    U32 count = 0;
    for (U32 reg = 0; reg < 16u; reg++) tenants[reg] = 0;
    for (U32 i = 0; i < nlocals; i++) {
        locals[i].reg = NO_HOME;
        if (!locals[i].stretches || locals[i].weight <= (i < parameters ? ONCE : 0u)) continue;
        densities[i] = density(locals + i);
        order[count++] = (U16)i;
    }
    for (U32 gap = count / 2u; gap; gap /= 2u)
        for (U32 i = gap; i < count; i++) {
            const U16 row = order[i];
            U32 j = i;
            for (; j >= gap && densities[order[j - gap]] < densities[row]; j -= gap)
                order[j] = order[j - gap];
            order[j] = row;
        }
    for (U32 i = 0; i < count; i++) {
        const U32 id = order[i];
        const int parameter = id < parameters;
        const U32 reg = choose_register(locals + id, parameter, parameter ? arrivals[id] : 0);
        if (reg != NO_HOME)
            settle_in(id, reg);
        else if (!vector_type(locals[id].ty))
            displace(id);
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
/* Values that are never alive together share a place in the frame, as they
 * share a register. Those used most choose first, because places near the
 * marker have shorter addresses. A second return finds the values of the
 * first one, so nothing may have taken their place. */
static void place_values(U32 parameters) {
    static U16 order[LIM_LOCALS];
    U32 homes[LIVING], count = 0, nhomes = 0;
    for (U32 i = parameters; i < nlocals; i++)
        if (locals[i].reg == NO_HOME && locals[i].stretches) order[count++] = (U16)i;
    for (U32 gap = count / 2u; gap; gap /= 2u)
        for (U32 i = gap; i < count; i++) {
            const U16 row = order[i];
            U32 j = i;
            for (; j >= gap && locals[order[j - gap]].weight < locals[row].weight; j -= gap)
                order[j] = order[j - gap];
            order[j] = row;
        }
    for (U32 row = 0; row < LIVING; row++) /* the registers are settled */
        for (U32 w = 0; w <= position / WORD; w++) taken[row][w] = 0;
    for (U32 i = 0; i < count; i++) {
        Local *local = locals + order[i];
        U32 home = 0;
        while (home < nhomes && (shape.twice || !available(home, local))) ++home;
        if (home == nhomes) {
            const U32 place = frame_space(8, 8);
            if (nhomes == LIVING) {
                local->home = place;
                continue;
            }
            homes[nhomes++] = place;
        }
        local->home = homes[home];
        occupy(home, local);
    }
}
void allocate_locals(U32 statements, U32 parameters, const U8 *arrivals, int framed) {
    shape = (FunctionShape){0};
    for (U32 row = 0; row < ROWS; row++) /* what the last function used */
        for (U32 w = 0; w <= position / WORD; w++) taken[row][w] = 0;
    begin_ranges();
    frame_pointer = framed;
    weight = ONCE;
    sometimes = ncontrols = 0;
    for (U32 i = 0; i <= nlabels; i++) label_blocks[i] = 0;
    for (U32 i = 0; i < parameters; i++)
        if (register_candidate(locals + i))
            mention(i, 0, weight, 1);
        else
            locals[i].weight = weight;
    walk_statements(statements);
    shape.calls = calls_made;
    if (shape.dynamic) frame_pointer = 1;
    if (errmsg) return;
    for (U32 i = 0, count = nlocals; i < count; i++)
        if (locals[i].first_mention && !find_ranges(i)) locals[i].stretches = 0;
    assign_registers(parameters, arrivals);
    save_registers_that_pay();
    frame_size = frame_pointer ? 0 : (U32)layout_align(shape.arguments, 16);
    for (U32 set = frame_pointer ? shape.saved : 0; set; set &= set - 1u) (void)frame_space(8, 8);
    for (U32 i = 0; i < nlocals; i++) locals[i].home = 0;
    /* A parameter's frame home may be its argument slot. */
    place_values(parameters);
    for (U32 i = parameters; i < nlocals; i++)
        if (locals[i].reg == NO_HOME && !locals[i].stretches &&
            (locals[i].weight || !register_candidate(locals + i)))
            place_in_frame(locals + i);
    for (U32 i = 0; i < nruntime_extents; i++) runtime_extents[i].home = frame_space(8, 8);
}
