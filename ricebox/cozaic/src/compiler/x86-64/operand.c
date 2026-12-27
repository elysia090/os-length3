#include "operand.h"
#include "known.h"
#include "../source.h"
#include "../token.h"

typedef struct {
    U8 reg, vector, live, empty; /* reg: 0..15 of its bank, or none while in the frame */
    U32 slot, age;
} Temporary;
enum { LIM_TEMPORARIES = 256, NO_SLOT = 0 };
static Temporary temporaries[LIM_TEMPORARIES];
static U32 ntemporaries, age;
static U16 holder[32]; /* temporary in each register, plus one */
static U32 pinned;     /* one bit per register of both banks */
static U32 frame_floor;
static U32 turn; /* which register that holds something known goes next */
U32 frame_size, frame_limit;
int frame_pointer;

void begin_temporaries(void) {
    for (U32 i = 0; i < 32; i++) holder[i] = 0;
    ntemporaries = age = pinned = 0;
    turn = 0;
    frame_floor = frame_size;
    frame_limit = frame_size;
}
/* With a frame pointer the objects lie below it, else above the stack
 * pointer, which then never moves in the body. */
U32 frame_space(U64 size, U32 alignment) {
    const U32 limit = COZAIC_WIDE_HOST && hosted_language ? 256u * 1024u : 32768u;
    if (size > limit || layout_align(frame_size + size, alignment) > limit) {
        fail(tok[pos].offset, "automatic array frame exceeds capacity");
        return 0;
    }
    const U32 start = (U32)layout_align(frame_size, alignment);
    frame_size =
        frame_pointer ? (U32)layout_align(frame_size + size, alignment) : start + (U32)size;
    if (frame_size > frame_limit) frame_limit = frame_size;
    return frame_pointer ? 0u - frame_size : start;
}
void end_expression(void) {
    unpin();
    if (!errmsg)
        for (U32 i = 0; i < 32; i++)
            if (holder[i]) fail(tok[pos].offset, "a temporary outlives its expression");
    ntemporaries = age = 0;
    frame_size = frame_floor;
}
static U32 bank_slot(const Temporary *t) { return t->reg + (t->vector ? 16u : 0u); }
static Place frame_place(U32 offset) {
    Operand o = frame_object(offset, TY_ULONG);
    o.private = 1;
    return place_of(&o);
}
void unpin(void) { pinned = 0; }

U32 gp_temporaries = GP_CLOBBERED;
static U32 free_register(int vector, U32 want) {
    const U32 bank = vector ? 16u : 0u, set = vector ? XMM_TEMPORARIES : gp_temporaries;
    /* A hint outside the bank's temporaries names a variable's register. */
    if (want < 32u && (set >> (want & 15u) & 1u) && !holder[bank + (want & 15u)] &&
        !(pinned >> (bank + (want & 15u)) & 1u))
        return want & 15u;
    /* Later argument and result registers first: rax, rcx and rdx are
     * the ones that shifts and divisions ask for. */
    static const U8 order[] = {RSI, RDI, R8, R9, RCX, RDX, RAX};
    U32 useful = NO_REGISTER, seen = 0;
    for (U32 i = 0; i < (vector ? 8u : sizeof order); i++) {
        const U32 reg = vector ? 7u - i : order[i];
        if (!(set >> reg & 1u) || holder[bank + reg] || pinned >> (bank + reg) & 1u) continue;
        if (vector || !holds_known(reg)) return reg;
        /* One that holds something known is taken last, each in turn. */
        if (useful == NO_REGISTER || seen <= turn) useful = reg;
        ++seen;
    }
    if (useful != NO_REGISTER) turn = turn + 1u < seen ? turn + 1u : 0;
    return useful;
}
static void spill(Temporary *t) {
    if (!t->slot) t->slot = frame_space(8, 8) + 1u; /* never zero */
    if (!t->empty) {
        if (t->vector)
            xmm_store(frame_place(t->slot - 1u), t->reg, 8);
        else
            store_place(frame_place(t->slot - 1u), t->reg, 8);
    }
    holder[bank_slot(t)] = 0;
    t->reg = NO_REGISTER;
}
static void occupy(Temporary *t, U32 reg) {
    t->reg = (U8)reg;
    holder[bank_slot(t)] = (U16)(t - temporaries + 1);
}
static void relocate(Temporary *t, U32 reg) {
    if (!t->empty) {
        if (t->vector)
            xmm_load(reg, direct(t->reg), 8);
        else
            move_reg(reg, t->reg, 8);
    }
    holder[bank_slot(t)] = 0;
    occupy(t, reg);
}
/* The oldest value waits longest for its use. */
static U32 make_room(int vector) {
    const U32 bank = vector ? 16u : 0u;
    Temporary *oldest = 0;
    for (U32 i = 0; i < ntemporaries; i++) {
        Temporary *t = temporaries + i;
        if (!t->live || t->vector != vector || t->reg == NO_REGISTER ||
            (pinned >> (bank + t->reg) & 1u))
            continue;
        if (!oldest || t->age < oldest->age) oldest = t;
    }
    if (!oldest) {
        fail(tok[pos].offset, "expression needs too many registers");
        return 0;
    }
    const U32 reg = oldest->reg;
    spill(oldest);
    return reg;
}
static Ref new_temporary(int vector) {
    U32 i = 0;
    while (i < ntemporaries && temporaries[i].live) i++;
    if (i == LIM_TEMPORARIES) {
        fail(tok[pos].offset, "expression keeps too many values");
        i = 0;
    }
    if (i == ntemporaries) ntemporaries++;
    temporaries[i] = (Temporary){.reg = NO_REGISTER,
                                 .vector = (U8)vector,
                                 .live = 1,
                                 .empty = 1,
                                 .slot = NO_SLOT,
                                 .age = ++age};
    return REF_TEMPORARY + i;
}
static void vacate(U32 slot) {
    if (!holder[slot]) return;
    Temporary *t = temporaries + holder[slot] - 1u;
    pinned |= 1u << slot;
    const U32 other = free_register(t->vector, NO_REGISTER);
    if (other == NO_REGISTER)
        spill(t);
    else
        relocate(t, other);
}
Ref fresh(int vector, U32 want) {
    const Ref ref = new_temporary(vector);
    U32 reg = free_register(vector, want);
    if (reg == NO_REGISTER) reg = make_room(vector);
    Temporary *t = temporaries + ref - REF_TEMPORARY;
    occupy(t, reg);
    pinned |= 1u << bank_slot(t);
    return ref;
}
Ref claim(int vector, U32 reg) {
    const U32 slot = (vector ? 16u : 0u) + reg;
    vacate(slot);
    const Ref ref = new_temporary(vector);
    occupy(temporaries + ref - REF_TEMPORARY, reg);
    pinned |= 1u << slot;
    return ref;
}
U32 physical(Ref ref) {
    if (!temporary(ref)) return ref & 15u;
    Temporary *t = temporaries + ref - REF_TEMPORARY;
    if (t->reg == NO_REGISTER) {
        U32 reg = free_register(t->vector, NO_REGISTER);
        if (reg == NO_REGISTER) reg = make_room(t->vector);
        if (!t->empty) {
            if (t->vector)
                xmm_load(reg, frame_place(t->slot - 1u), 8);
            else
                load_place(reg, frame_place(t->slot - 1u), 8, 0, 8);
        }
        occupy(t, reg);
    }
    pinned |= 1u << bank_slot(t);
    return t->reg;
}
/* A register about to be written holds a value from then on. */
U32 written(Ref ref) {
    const U32 reg = physical(ref);
    if (temporary(ref)) temporaries[ref - REF_TEMPORARY].empty = 0;
    return reg;
}
void release_ref(Ref ref) {
    if (!temporary(ref)) return;
    Temporary *t = temporaries + ref - REF_TEMPORARY;
    if (t->reg != NO_REGISTER) {
        holder[bank_slot(t)] = 0;
        pinned &= ~(1u << bank_slot(t));
    }
    t->live = 0;
}
void release(Operand *o) {
    if (o->kind >= O_REG) release_ref(o->base);
    if (o->kind >= O_ADDRESS) release_ref(o->index);
    o->kind = O_NONE;
    o->base = o->index = NO_REF;
}
/* One that holds nothing yet keeps its register, which costs nothing
 * to give up later. */
void save_values(void) {
    for (U32 i = 0; i < ntemporaries; i++) {
        Temporary *t = temporaries + i;
        if (t->live && t->reg != NO_REGISTER && !t->empty) spill(t);
    }
}
void save_temporaries(void) {
    for (U32 i = 0; i < ntemporaries; i++) {
        Temporary *t = temporaries + i;
        if (t->live && t->reg != NO_REGISTER && !(pinned >> bank_slot(t) & 1u)) spill(t);
    }
}
TemporaryState record_temporaries(void) {
    TemporaryState state = {.count = ntemporaries};
    for (U32 i = 0; i < ntemporaries; i++)
        state.at[i] = temporaries[i].live ? temporaries[i].reg : NO_REGISTER - 1u;
    return state;
}
/* Emits only moves, which leave the flags alone. */
void restore_temporaries(const TemporaryState *state) {
    const U32 kept = pinned;
    pinned = 0;
    for (U32 i = 0; i < state->count; i++) {
        Temporary *t = temporaries + i;
        const U32 reg = state->at[i];
        if (reg == NO_REGISTER - 1u || t->reg == reg) continue;
        if (reg == NO_REGISTER) {
            spill(t);
            continue;
        }
        const U32 bank = t->vector ? 16u : 0u;
        vacate(bank + reg);
        pinned |= 1u << (bank + reg);
        if (t->reg == NO_REGISTER) {
            if (!t->empty) {
                if (t->vector)
                    xmm_load(reg, frame_place(t->slot - 1u), 8);
                else
                    load_place(reg, frame_place(t->slot - 1u), 8, 0, 8);
            }
            occupy(t, reg);
        } else
            relocate(t, reg);
    }
    pinned = kept;
}

Operand immediate(U64 bits, U32 type) {
    return (Operand){.kind = O_IMM, .type = type, .bits = bits, .base = NO_REF, .index = NO_REF};
}
Operand in_register(Ref ref, U32 type) {
    return (Operand){
        .kind = vector_type(type) ? O_XMM : O_REG, .type = type, .base = (U16)ref, .index = NO_REF};
}
Operand frame_object(U32 offset, U32 type) {
    return (Operand){.kind = O_MEMORY,
                     .type = type,
                     .reference = REF_NONE,
                     .base = REF_FRAME,
                     .index = NO_REF,
                     .disp = (I32)offset};
}
Operand temporary_object(U32 type) {
    const U32 alignment = object_alignment(type);
    return frame_object(frame_space(layout_align(object_size(type), 8), alignment < 8u ? 8u
                                                                        : alignment > 16u
                                                                            ? 16u
                                                                            : alignment),
                        type);
}
Operand component(const Operand *o, U32 offset, U32 type) {
    Operand part = *o;
    part.disp += (I32)offset;
    part.type = type;
    return part;
}
int uses(const Operand *o, Ref ref) {
    return (o->kind >= O_REG && o->base == ref) || (o->kind >= O_ADDRESS && o->index == ref);
}
/* Pins the registers it names until the instruction is complete. */
Place place_of(const Operand *o) {
    if (o->kind == O_REG || o->kind == O_XMM) return direct(physical(o->base));
    Memory m = {.base = NO_REGISTER,
                .index = NO_REGISTER,
                .scale = o->scale,
                .reference = o->reference,
                .symbol = o->symbol,
                .disp = o->disp,
                .private = (U8)(o->private || o->reference == REL_REX_GOTPCRELX)};
    if (o->base == REF_FRAME) {
        m.base = frame_pointer ? RBP : RSP;
    } else if (o->base != NO_REF)
        m.base = (U8)physical(o->base);
    if (o->index != NO_REF) m.index = (U8)physical(o->index);
    return (Place){.memory = m};
}
static int observed(const Operand *o) { return (o->flags & (QUAL_VOLATILE | QUAL_ATOMIC)) != 0; }
Place source_place(const Operand *o) {
    const Place place = place_of(o);
    if (o->kind != O_MEMORY || observed(o) || object_type(o->type) || vector_type(o->type))
        return place;
    int low_only;
    const U32 known = known_register(&place, object_bytes(o->type), signed_narrow(o->type), 4,
                                     NO_REGISTER, &low_only);
    if (known == NO_REGISTER) return place;
    pinned |= 1u << known;
    return direct(known);
}
/* Free the operand's registers for the result of the instruction that
 * reads it. The place keeps naming them. */
static Place consume(Operand *o) {
    const Place place = place_of(o);
    release(o);
    return place;
}
/* Give a register what loading the place would give. An observed load
 * always happens. */
static void load_known(U32 reg, Place from, U32 width, int sign, U32 to_width, int observe) {
    int low_only = 0;
    const U32 known =
        observe ? (U32)NO_REGISTER : known_register(&from, width, sign, to_width, reg, &low_only);
    if (known == NO_REGISTER)
        load_place(reg, from, width, sign, to_width);
    else if (low_only)
        load_place(reg, direct(known), width, sign, to_width);
    else if (known != reg)
        move_reg(reg, known, 8);
    if (!observe) learn_load(reg, &from, width, sign, to_width);
}
/* The same for a new temporary, which may be the register that already
 * holds it. With `dirty`, only its low bytes need to. */
static Ref load_fresh(Place from, U32 width, int sign, U32 to_width, U32 want, int observe,
                      U8 *dirty) {
    int low_only = 0;
    const U32 known =
        observe ? (U32)NO_REGISTER : known_register(&from, width, sign, to_width, want, &low_only);
    if (known < REF_XMM && gp_temporaries >> known & 1u && !holder[known] &&
        !(pinned >> known & 1u) && (dirty || !low_only)) {
        const Ref ref = fresh(0, known);
        (void)written(ref);
        if (dirty) *dirty = (U8)low_only;
        return ref;
    }
    const Ref ref = fresh(0, want);
    load_known(written(ref), from, width, sign, to_width, observe);
    return ref;
}
/* Bring the value of a consumed operand into a general register. */
static void fill(U32 reg, const Operand *o, Place from) {
    const U32 width = register_width(o->type);
    if (o->kind == O_IMM)
        move_imm(reg, width == 8u ? o->bits : (U32)o->bits);
    else if (o->kind == O_REG) {
        if (from.reg == reg) return;
        move_reg(reg, from.reg, width);
        if (variable_register(reg)) learn_copy(reg, from.reg, width);
    } else if (o->kind == O_MEMORY)
        load_known(reg, from, object_bytes(o->type), signed_narrow(o->type), 4, observed(o));
    else if (from.memory.index == NO_REGISTER && from.memory.base != NO_REGISTER &&
             !from.memory.disp && from.memory.reference == REF_NONE)
        move_reg(reg, from.memory.base, 8);
    else if (from.memory.base == reg && from.memory.index == NO_REGISTER &&
             from.memory.reference == REF_NONE)
        alu_place_imm(ALU_ADD, 8, direct(reg), from.memory.disp);
    else
        lea(reg, from.memory, 8);
}
static int plain_register(const Operand *o) {
    return o->kind == O_ADDRESS && o->reference == REF_NONE && o->index == NO_REF && !o->disp &&
           o->base != REF_FRAME && o->base != NO_REF;
}
void load(Operand *o, U32 want) {
    if (o->kind == O_REG || o->kind == O_XMM) return;
    if (plain_register(o)) {
        *o = in_register(o->base, o->type);
        return;
    }
    own(o, want);
}
void own(Operand *o, U32 want) {
    const U32 type = o->type;
    if ((o->kind == O_REG || o->kind == O_XMM) && temporary(o->base)) return;
    if (vector_type(type)) {
        const U32 bytes = o->kind == O_XMM ? 8u : object_bytes(type);
        const Place from = consume(o);
        const Ref ref = fresh(1, want);
        xmm_load(written(ref), from, bytes);
        *o = in_register(ref, type);
        return;
    }
    /* Choose the result after the operand's own registers are free. */
    const Operand source = *o;
    const Place from = o->kind == O_IMM ? direct(0) : consume(o);
    if (source.kind == O_MEMORY) {
        U8 dirty = 0;
        const Ref ref = load_fresh(from, object_bytes(type), signed_narrow(type), 4, want,
                                   observed(&source), &dirty);
        *o = in_register(ref, type);
        o->dirty = dirty;
        return;
    }
    if (source.kind == O_REG) {
        const U32 width = register_width(type);
        U8 dirty = 0;
        *o = in_register(load_fresh(from, width, 0, width, want, 0, &dirty), type);
        o->dirty = dirty || (source.dirty && object_bytes(type) < 4u);
        return;
    }
    const Ref ref = fresh(0, want);
    fill(written(ref), &source, from);
    *o = in_register(ref, type);
}
void own_at(Operand *o, U32 reg) {
    const int vector = vector_type(o->type);
    const U32 slot = (vector ? 16u : 0u) + reg;
    if (holder[slot] && !uses(o, REF_TEMPORARY + holder[slot] - 1u)) {
        vacate(slot);
        pinned &= ~(1u << slot);
    }
    own(o, reg);
    if (physical(o->base) != reg) {
        pinned &= ~(1u << bank_slot(temporaries + o->base - REF_TEMPORARY));
        vacate(slot);
        relocate(temporaries + o->base - REF_TEMPORARY, reg);
        pinned |= 1u << slot;
    }
}
void load_into(Ref to, Operand *o) {
    const Operand source = *o;
    const Place from = o->kind == O_IMM ? direct(0) : consume(o);
    const U32 reg = written(to);
    if (!vector_type(source.type))
        fill(reg, &source, from);
    else if (!from.direct || from.reg != reg)
        xmm_load(reg, from, source.kind == O_XMM ? 8u : object_bytes(source.type));
}
/* Constants, frame addresses and symbols need no register, so they stay
 * as they are. A variable that keeps its register may change before the
 * operand is used, which the caller decides by asking `uses`. */
void settle(Operand *o) {
    if (o->kind == O_MEMORY && !object_type(o->type) && o->reference != REF_LABEL)
        own(o, NO_REGISTER);
}
void address_to_reference(Operand *o) {
    if (o->kind == O_REG) {
        o->kind = O_ADDRESS;
        o->index = NO_REF;
        o->reference = REF_NONE;
        o->disp = 0;
        return;
    }
    if (o->kind == O_ADDRESS) return;
    load(o, NO_REGISTER);
    address_to_reference(o);
}
Operand dereferenced(Operand pointer, U32 type, U32 flags) {
    if (pointer.kind == O_IMM && sign_extended_32(pointer.bits)) {
        const I32 at = (I32)pointer.bits;
        pointer = frame_object(0, type);
        pointer.base = NO_REF;
        pointer.disp = at;
    } else
        address_to_reference(&pointer);
    pointer.kind = O_MEMORY;
    pointer.type = type;
    pointer.flags = flags;
    pointer.dirty = 0;
    return pointer;
}
Operand address_of_object(Operand place, U32 type) {
    place.kind = O_ADDRESS;
    place.type = type;
    place.flags = 0;
    return place;
}
void canonical(Operand *o) {
    const U32 width = object_bytes(o->type);
    if (o->kind != O_REG || width >= 4u || !o->dirty) return;
    const Place from = consume(o);
    const U32 type = o->type;
    const Ref ref = fresh(0, NO_REGISTER);
    load_place(written(ref), from, width, signed_narrow(type), 4);
    *o = in_register(ref, type);
}
/* Consume an operand into a wider register. */
static Ref extend(Operand *o, U32 width, int sign, U32 to_width, U32 want) {
    const int observe = observed(o);
    const Place from = consume(o);
    if (variable_register(want) && want < REF_XMM) {
        load_known(want, from, width, sign, to_width, observe);
        return want;
    }
    return load_fresh(from, width, sign, to_width, want, observe, 0);
}
void convert_integer(Operand *o, U32 to, U32 want) {
    unpin();
    const U32 from = o->type, narrow = object_bytes(from), wide = object_bytes(to);
    if (from == to) return;
    if (to == TY_BOOL) {
        if (o->kind == O_IMM) {
            *o = immediate(integer_bits(o->bits, from) != 0, to);
            return;
        }
        *o = flag_value(test_value(o), to, want);
        return;
    }
    if (o->kind == O_IMM) {
        *o = immediate(integer_bits(o->bits, to), to);
        return;
    }
    if (o->kind == O_ADDRESS && wide == 8u) {
        o->type = to;
        return;
    }
    if (o->kind == O_MEMORY && wide > narrow) {
        *o = in_register(extend(o, narrow, signed_narrow(from), wide, want), to);
        o->dirty = wide < 4u && signed_narrow(from) && !signed_narrow(to);
        o->small = narrow < 4u && !signed_narrow(from);
        return;
    }
    if (o->kind == O_MEMORY) { /* the low bytes of the object */
        o->type = to;
        return;
    }
    load(o, NO_REGISTER);
    if (wide > narrow) {
        const int same = narrow == 4u && o->small && !o->dirty;
        if (wide == 8u && !same && (signed_narrow(from) || (narrow == 4u && o->dirty))) {
            *o = in_register(extend(o, narrow, signed_narrow(from), 8, want), to);
        } else
            canonical(o);
        o->type = to;
        if (wide < 4u) o->dirty = signed_narrow(from) && !signed_narrow(to);
        return;
    }
    o->type = to;
    if (wide < narrow || (wide < 4u && signed_narrow(from) != signed_narrow(to))) o->dirty = 1;
}
Operand flag_value(enum Condition cc, U32 type, U32 want) {
    const Ref ref = variable_register(want) && want < REF_XMM ? want : fresh(0, want);
    const U32 reg = written(ref);
    op_place((0x0f90u + cc) | BYTE_PLACE, 0, direct(reg));
    load_place(reg, direct(reg), 1, 0, 4);
    Operand o = in_register(ref, type);
    o.small = 1;
    return o;
}
enum Condition test_value(Operand *o) {
    const U32 width = object_bytes(o->type);
    if (o->kind != O_MEMORY) load(o, NO_REGISTER);
    const Place from = source_place(o);
    release(o);
    const U32 truth = from.direct ? known_truth(from.reg, width) : (U32)NO_CONDITION;
    if (truth != NO_CONDITION) return truth;
    alu_place_imm(ALU_CMP, width, from, 0);
    return CC_NE;
}

void store(Operand to, Operand value) {
    unpin();
    const U32 type = to.type, width = object_bytes(type);
    if (object_type(type)) {
        copy_object(to, value, object_size(type));
        return;
    }
    if (to.kind != O_MEMORY) { /* a variable's register keeps a canonical value */
        const U32 reg = physical(to.base);
        if (value.kind == O_REG && value.dirty) {
            const Place from = consume(&value);
            load_place(reg, from, width, signed_narrow(type), 4);
        } else
            load_into(to.base, &value);
        return;
    }
    if (value.kind == O_IMM && !vector_type(type) && (width < 8u || sign_extended_32(value.bits))) {
        store_imm(place_of(&to), (U32)value.bits, width);
        release(&to);
        return;
    }
    store_and_keep(to, &value);
    release(&value);
}
void store_and_keep(Operand to, Operand *value) {
    const U32 width = object_bytes(to.type);
    unpin();
    load(value, NO_REGISTER);
    const U32 reg = physical(value->base);
    if (vector_type(to.type))
        xmm_store(place_of(&to), reg, width);
    else {
        const Place at = place_of(&to);
        store_place(at, reg, width);
        if (!observed(&to)) learn_store(reg, &at, width);
    }
    release(&to);
}
static Ref copy_ref(Ref ref) {
    if (!temporary(ref)) return ref;
    const int vector = temporaries[ref - REF_TEMPORARY].vector;
    const U32 from = physical(ref);
    const Ref copy = fresh(vector, NO_REGISTER);
    if (vector)
        xmm_load(written(copy), direct(from), 8);
    else
        move_reg(written(copy), from, 8);
    return copy;
}
Operand duplicate(const Operand *o) {
    Operand copy = *o;
    unpin();
    if (o->kind >= O_REG) copy.base = (U16)copy_ref(o->base);
    if (o->kind >= O_ADDRESS) copy.index = (U16)copy_ref(o->index);
    return copy;
}
/* Move an address by any distance, keeping within a signed field. */
void offset_address(Operand *o, U64 delta) {
    const U64 disp = (U64)(long long)o->disp + delta;
    if (sign_extended_32(disp) && sign_extended_32(delta)) {
        o->disp = (I32)disp;
        return;
    }
    const U32 kind = o->kind, type = o->type, flags = o->flags;
    unpin();
    *o = address_of_object(*o, TY_ULONG);
    own(o, NO_REGISTER);
    const Ref far = fresh(0, NO_REGISTER);
    move_imm(written(far), delta);
    alu_reg_place(ALU_ADD, 8, written(o->base), direct(physical(far)));
    release_ref(far);
    address_to_reference(o);
    o->kind = (U8)kind;
    o->type = type;
    o->flags = flags;
}
/* Offsets beyond the operand's own displacement. */
static Place part_of(const Operand *o, U32 offset) {
    Operand part = *o;
    part.disp += (I32)offset;
    return place_of(&part);
}
void copy_object(Operand to, Operand from, U64 size) {
    if (size > 128u) {
        Operand count = immediate(size, TY_ULONG);
        Operand target = address_of_object(to, TY_ULONG),
                origin = address_of_object(from, TY_ULONG);
        own_at(&target, RDI);
        own_at(&origin, RSI);
        own_at(&count, RCX);
        op_bytes("\xf3\xa4", 2); /* rep movsb */
        release(&count);
        release(&target);
        release(&origin);
        return;
    }
    const U32 bytes = (U32)size;
    U32 at = 0;
    if (bytes >= 16u) {
        const Ref block = fresh(1, NO_REGISTER);
        const U32 reg = written(block);
        while (at < bytes) {
            /* The last block may overlap the one before it. */
            if (at + 16u > bytes) at = bytes - 16u;
            op_place(0x0f10, reg, part_of(&from, at));
            op_place(0x0f11, reg, part_of(&to, at));
            at += 16u;
        }
        release_ref(block);
    } else if (bytes) {
        const Ref word = fresh(0, NO_REGISTER);
        const U32 reg = written(word);
        for (U32 width = 8; width; width >>= 1)
            if (bytes - at >= width) {
                load_place(reg, part_of(&from, at), width, 0, 4);
                store_place(part_of(&to, at), reg, width);
                at += width;
            }
        release_ref(word);
    }
    release(&from);
    release(&to);
}
void clear_object(Operand to, U64 size) {
    if (size > 128u) {
        Operand count = immediate(size, TY_ULONG), zero = immediate(0, TY_INT);
        Operand target = address_of_object(to, TY_ULONG);
        own_at(&target, RDI);
        own_at(&zero, RAX);
        own_at(&count, RCX);
        op_bytes("\xf3\xaa", 2); /* rep stosb */
        release(&count);
        release(&target);
        release(&zero);
        return;
    }
    const U32 bytes = (U32)size;
    U32 at = 0;
    if (bytes >= 16u) {
        const Ref block = fresh(1, NO_REGISTER);
        const U32 reg = written(block);
        op_place(0x0f57, reg, direct(reg));
        while (at < bytes) {
            if (at + 16u > bytes) at = bytes - 16u;
            op_place(0x0f11, reg, part_of(&to, at));
            at += 16u;
        }
        release_ref(block);
    } else
        for (U32 width = 8; width; width >>= 1)
            if (bytes - at >= width) {
                store_imm(part_of(&to, at), 0, width);
                at += width;
            }
    release(&to);
}
/* The register an operation overwrites with its result. The caller is
 * about to replace the variable in `want`, so its register serves
 * directly unless the other operand still reads it. */
void own_result(Operand *o, const Operand *other, U32 want) {
    const int vector = vector_type(o->type);
    if (o->kind == (vector ? O_XMM : O_REG) && temporary(o->base)) return;
    if (variable_register(want) && (want >= REF_XMM) == vector && !(other && uses(other, want))) {
        const U32 type = o->type;
        load_into(want, o);
        *o = in_register(want, type);
    } else
        own(o, want);
}
/* A call destroys the registers it does not save. */
void hold(Operand *o) {
    settle(o);
    if ((o->kind == O_REG || o->kind == O_XMM) && clobbered(o->base)) own(o, NO_REGISTER);
    if (o->kind >= O_ADDRESS && (clobbered(o->base) || clobbered(o->index))) {
        const U32 type = o->type, flags = o->flags, kind = o->kind;
        *o = address_of_object(*o, TY_ULONG);
        own(o, NO_REGISTER);
        if (kind == O_MEMORY) *o = dereferenced(*o, type, flags);
        o->type = type;
    }
}
/* An argument register receives a narrow value extended to 32 bits. */
void canonical_at(Operand *o, U32 reg) {
    const U32 width = object_bytes(o->type);
    const int extend = o->kind == O_REG && o->dirty && width < 4u;
    own_at(o, reg);
    if (!extend) return;
    load_place(reg, direct(reg), width, signed_narrow(o->type), 4);
    o->dirty = o->small = 0;
}
int uses_temporary(const Operand *o) {
    return (o->kind >= O_REG && temporary(o->base)) ||
           (o->kind >= O_ADDRESS && temporary(o->index));
}
