#include "known.h"
#include "../statement.h"

typedef struct {
    Place place;
    U8 width, extended; /* extended: 4 or 8 if by sign, to that width, else 0 */
    U8 low_only;
} Fact;
typedef struct {
    U32 facts;                         /* one bit per register with a fact */
    U32 truth_reg, truth_width, truth; /* the flags tell whether truth_reg is zero */
    Fact fact[16];
} State;
static State now;

/* A label that jumps have left for holds the meet of their states. */
enum { LIM_STATES = 48, NOT_REACHED = 0, NOTHING_KNOWN = 255 };
static State states[LIM_STATES];
static U8 state_of[LIM_LABELS], state_used[LIM_STATES];

void forget_known(void) {
    now.facts = 0;
    now.truth_reg = NO_REGISTER;
}
void begin_known(void) {
    forget_known();
    for (U32 i = 0; i < LIM_STATES; i++) state_used[i] = 0;
}
void known_new_label(U32 label) { state_of[label] = NOT_REACHED; }
/* The registers of a set, one at a time. */
static U32 next_register(U32 *set) {
    const U32 reg = (U32)__builtin_ctz(*set);
    *set &= *set - 1u;
    return reg;
}
static int names(const Place *place, U32 reg) {
    return place->direct ? place->reg == reg
                         : place->memory.base == reg || place->memory.index == reg;
}
static void forget_register(U32 reg) {
    now.facts &= ~(1u << reg);
    for (U32 set = now.facts; set;) {
        const U32 r = next_register(&set);
        if (names(&now.fact[r].place, reg)) now.facts &= ~(1u << r);
    }
    if (now.truth_reg == reg) now.truth_reg = NO_REGISTER;
}
static int same_address(const Memory *a, const Memory *b) {
    return a->base == b->base && a->index == b->index && a->reference == b->reference &&
           (a->index == NO_REGISTER || a->scale == b->scale) &&
           (a->reference == REF_NONE || a->symbol == b->symbol);
}
static int same_place(const Place *a, const Place *b) {
    if (a->direct != b->direct) return 0;
    if (a->direct) return a->reg == b->reg;
    return same_address(&a->memory, &b->memory) && a->memory.disp == b->memory.disp;
}
/* A private object has no address that a pointer could hold. */
static int overlap(const Memory *a, U32 a_width, const Memory *b, U32 b_width) {
    if (same_address(a, b))
        return (long long)a->disp < (long long)b->disp + b_width &&
               (long long)b->disp < (long long)a->disp + a_width;
    return !a->private && !b->private;
}
static void forget_memory(const Memory *memory, U32 width) {
    for (U32 set = now.facts; set;) {
        const U32 r = next_register(&set);
        if (!now.fact[r].place.direct &&
            overlap(&now.fact[r].place.memory, now.fact[r].width, memory, width))
            now.facts &= ~(1u << r);
    }
}
static void write_place(const Place *place, U32 width) {
    if (place->direct)
        forget_register(place->reg);
    else
        forget_memory(&place->memory, width);
}
void known_call(void) {
    now.truth_reg = NO_REGISTER;
    for (U32 r = 0; r < 16u; r++) {
        const int preserved = r == RBX || r == RBP || r >= R12;
        if (!preserved) forget_register(r);
        if (now.facts >> r & 1u && !now.fact[r].place.direct && !now.fact[r].place.memory.private)
            now.facts &= ~(1u << r);
    }
}
static void know_truth(U32 reg, U32 width, U32 condition) {
    now.truth_reg = reg;
    now.truth_width = width;
    now.truth = condition;
}
/* Anything not listed here may have changed everything. */
void known_instruction(U32 opcode, U32 field, const Place *place) {
    const U32 op = opcode & 0xffffffu, low = op & 7u, group = field & 7u;
    U32 width = opcode & WIDE ? 8u : opcode & PREFIX_66 ? 2u : 4u;
    if (opcode & LOCKED) {
        forget_known();
        return;
    }
    if (op < 0x40u && low < 4u) {
        if (!(low & 1u)) width = 1;
        const U32 alu = op >> 3;
        now.truth_reg = NO_REGISTER;
        if (alu == ALU_CMP) return;
        if (low < 2u)
            write_place(place, width);
        else
            forget_register(field);
        if (alu != ALU_ADC && alu != ALU_SBB && (low >= 2u || place->direct)) {
            know_truth(low < 2u ? place->reg : field, width, CC_NE);
        }
        return;
    }
    if (op >= 0x0f40u && op < 0x0f50u) {
        forget_register(field);
        return;
    }
    if (op >= 0x0f90u && op < 0x0fa0u) {
        write_place(place, 1);
        if (place->direct) know_truth(place->reg, 1, op & 15u);
        return;
    }
    switch (op) {
    case 0x0fb6:
        if (place->direct && place->reg == field && now.truth_reg == field &&
            now.truth_width == 1u) {
            forget_register(field);
            know_truth(field, 4, now.truth);
            return;
        }
        forget_register(field);
        return;
    case 0x8b:
    case 0x8d:
    case 0x63:
    case 0x0fb7:
    case 0x0fbe:
    case 0x0fbf:
    case 0x0f2c: forget_register(field); return;
    case 0x0faf:
    case 0x69:
    case 0x6b:
    case 0x0fbc:
    case 0x0fbd:
        now.truth_reg = NO_REGISTER;
        forget_register(field);
        return;
    case 0x88:
    case 0xc6: write_place(place, 1); return;
    case 0x89:
    case 0xc7: write_place(place, width); return;
    case 0x84:
    case 0x85: now.truth_reg = NO_REGISTER; return;
    case 0x80: width = 1; /* fall through */
    case 0x81:
    case 0x83:
        now.truth_reg = NO_REGISTER;
        if (group == ALU_CMP) return;
        write_place(place, width);
        if (group != ALU_ADC && group != ALU_SBB && place->direct) {
            know_truth(place->reg, width, CC_NE);
        }
        return;
    case 0xc0:
    case 0xd0: width = 1; /* fall through */
    case 0xc1:
    case 0xd1:
    case 0xd3:
        now.truth_reg = NO_REGISTER;
        write_place(place, width);
        return;
    case 0xf6:
    case 0xf7:
        now.truth_reg = NO_REGISTER;
        if (group == 2u || group == 3u)
            write_place(place, op == 0xf6u ? 1u : width);
        else if (group) {
            forget_register(RAX);
            forget_register(RDX);
        }
        return;
    case 0xff: known_call(); return;
    /* Vector registers have no facts: loads, moves and arithmetic. */
    case 0x0f10:
    case 0x0f28:
    case 0x0f2a:
    case 0x0f57:
    case 0x0f58:
    case 0x0f59:
    case 0x0f5a:
    case 0x0f5c:
    case 0x0f5e: return;
    case 0x0f2e:
    case 0x0f2f: now.truth_reg = NO_REGISTER; return;
    case 0x0f11:
    case 0x0f29:
        if (!place->direct) forget_memory(&place->memory, 16);
        return;
    default: forget_known(); return;
    }
}

static void learn(U32 reg, const Place *place, U32 width, U32 extended, int low_only) {
    if (reg >= 16u || reg == RSP || names(place, reg)) return;
    now.fact[reg] = (Fact){*place, (U8)width, (U8)extended, (U8)low_only};
    now.facts |= 1u << reg;
}
void learn_copy(U32 variable, U32 from, U32 width) {
    const Place place = direct(variable);
    if (now.facts >> from & 1u && width == 8u) {
        const Fact f = now.fact[from];
        learn(variable, &f.place, f.width, f.extended, f.low_only);
    }
    learn(from, &place, width, 0, width < 8u);
}
static U32 extension(U32 width, int sign, U32 to_width) {
    return !sign || width >= to_width ? 0u : to_width;
}
void learn_load(U32 reg, const Place *place, U32 width, int sign, U32 to_width) {
    learn(reg, place, width, extension(width, sign, to_width), 0);
}
void learn_store(U32 reg, const Place *place, U32 width) {
    /* What a register is known for already is worth as much. */
    if (!place->direct && !(now.facts >> reg & 1u)) learn(reg, place, width, 0, width < 8u);
}
U32 known_register(const Place *place, U32 width, int sign, U32 to_width, U32 want, int *low_only) {
    const U32 extended = extension(width, sign, to_width);
    U32 found = NO_REGISTER;
    int whole = 0;
    for (U32 set = now.facts; set;) {
        const U32 r = next_register(&set);
        const Fact *f = now.fact + r;
        if (f->width != width || !same_place(&f->place, place)) continue;
        if (f->low_only) {
            if (whole) continue;
            found = r;
            *low_only = 1;
        } else if (f->extended == extended) {
            *low_only = 0;
            found = r;
            if (r == want) return r;
            whole = 1;
        }
    }
    return found;
}
int holds_known(U32 reg) { return now.facts >> reg & 1u; }
U32 known_truth(U32 reg, U32 width) {
    return now.truth_reg == reg && now.truth_width == width ? now.truth : (U32)NO_CONDITION;
}

static int same_fact(const Fact *a, const Fact *b) {
    return a->width == b->width && a->extended == b->extended && a->low_only == b->low_only &&
           same_place(&a->place, &b->place);
}
static void meet(State *into, const State *other) {
    into->facts &= other->facts;
    for (U32 set = into->facts; set;) {
        const U32 r = next_register(&set);
        if (!same_fact(into->fact + r, other->fact + r)) into->facts &= ~(1u << r);
    }
    if (into->truth_reg != other->truth_reg || into->truth_width != other->truth_width ||
        into->truth != other->truth)
        into->truth_reg = NO_REGISTER;
}
void known_at_jump(U32 label) {
    U32 i = state_of[label];
    if (i == NOTHING_KNOWN) return;
    if (i != NOT_REACHED) {
        meet(states + i - 1u, &now);
        return;
    }
    while (i < LIM_STATES && state_used[i]) i++;
    if (i == LIM_STATES) {
        state_of[label] = NOTHING_KNOWN;
        return;
    }
    state_used[i] = 1;
    states[i] = now;
    state_of[label] = (U8)(i + 1u);
}
void known_at_unknown_label(U32 label) {
    const U32 i = state_of[label];
    if (i != NOT_REACHED && i != NOTHING_KNOWN) state_used[i - 1u] = 0;
    state_of[label] = NOTHING_KNOWN;
}
void known_at_label(U32 label, int falls) {
    const U32 i = state_of[label];
    if (i == NOT_REACHED) return;
    if (i == NOTHING_KNOWN)
        forget_known();
    else if (falls)
        meet(&now, states + i - 1u);
    else
        now = states[i - 1u];
    known_at_unknown_label(label);
}
