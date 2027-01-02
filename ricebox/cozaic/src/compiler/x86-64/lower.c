#include "lower.h"
#include "allocate.h"
#include "atomic.h"
#include "call.h"
#include "complex.h"
#include "integer.h"
#include "real.h"
#include "../elf/object.h"
#include "../builtin.h"
#include "../constant.h"
#include "../initializer.h"
#include "../literal.h"
#include "../name.h"
#include "../scope.h"
#include "../source.h"
#include "../statement.h"
#include "../token.h"
#include "../tree.h"

/* Four ways to translate an expression: for its value, as a place, for
 * its effects only, and as a condition that jumps. `want` names the
 * register where a result would be most useful. */
static Operand value(U32 id, U32 want);
static Operand place(U32 id);
static void effect(U32 id);
static void branch(U32 id, int sense, U32 label, const TemporaryState *state);

static Operand nothing(void) { return (Operand){.type = TY_VOID, .base = NO_REF, .index = NO_REF}; }
Operand convert(Operand o, U32 to, U32 want) {
    const U32 from = o.type;
    if (from == to) return o;
    if (to == TY_VOID) {
        release(&o);
        return nothing();
    }
    if (agg(from) || agg(to)) return o;
    if (complex_type(from)) {
        if (complex_type(to) || to == TY_BOOL) return complex_conversion(o, to);
        return convert(complex_conversion(o, complex_component(from)), to, want);
    }
    if (complex_type(to)) {
        const U32 real = complex_component(to);
        return complex_value(to, convert(o, real, NO_REGISTER), real_constant(real, (RealBits){0}));
    }
    if (floating_type(from))
        return floating_type(to) ? real_to_real(o, to, want) : real_to_integer(o, to, want);
    if (floating_type(to)) return integer_to_real(o, to, want);
    convert_integer(&o, to, want);
    return o;
}
static Operand value_as(U32 id, U32 to, U32 want) { return convert(value(id, want), to, want); }
/* An operand waits while the code for `later` runs. */
static void keep(Operand *o, U32 later) {
    if (ast[later].calls) hold(o);
}
Operand operate(U32 op, U32 type, Operand left, Operand right, U32 want) {
    if (complex_type(type)) return complex_operation(op, type, left, right);
    if (floating_type(type)) return real_operation(op, type, left, right, want);
    return integer_operation(op, type, left, right, want);
}

/* Conditions. */
static void conditional_jump(Test test, int sense, U32 label, const TemporaryState *state) {
    restore_temporaries(state);
    if (!test.parity) {
        jump_if(sense ? test.cc : test.cc ^ 1u, label);
        return;
    }
    if ((test.cc == CC_E) == !!sense) { /* equal and ordered */
        const U32 unordered = make_label();
        jump_if(CC_P, unordered);
        jump_if(CC_E, label);
        bind_label(unordered);
    } else {
        jump_if(CC_NE, label);
        jump_if(CC_P, label);
    }
}
static int constant_node(U32 id) { return ast[id].kind == A_CONST; }
static int plain_integer(U32 type) { return value_integer(type) || pointer_type(type); }
static int comparison_node(const Node *n) {
    return (n->kind == A_BINARY || n->kind == A_POINTER_OP) && comparison(n->op);
}
/* A constant that a narrow operand is compared with, or masked by, lets
 * the instruction read the operand at its own width. */
static int fits_type(const Operand *constant, U32 type, U32 common) {
    return constant->kind == O_IMM && object_bytes(type) < object_bytes(common) &&
           value_integer(type) && integer_bits(constant->bits, type) == constant->bits &&
           (unsigned_integer(type) || !unsigned_integer(common));
}
static Test compare(const Node *n) {
    const U32 a = n->a, b = n->b;
    if (n->kind == A_POINTER_OP) {
        Operand left = value(a, NO_REGISTER);
        left = convert(left, TY_ULONG, NO_REGISTER);
        keep(&left, b);
        const Operand right = value_as(b, TY_ULONG, NO_REGISTER);
        return (Test){compare_integers(n->op, TY_ULONG, left, right), 0};
    }
    const U32 common = n->value;
    Operand left = value(a, NO_REGISTER);
    keep(&left, b);
    Operand right = value(b, NO_REGISTER);
    if (complex_type(common)) {
        Operand result = complex_equality(
            n->op,
            convert(left, complex_type(left.type) ? common : complex_component(common),
                    NO_REGISTER),
            convert(right, complex_type(right.type) ? common : complex_component(common),
                    NO_REGISTER));
        return (Test){test_value(&result), 0};
    }
    if (floating_type(common)) {
        left = convert(left, common, NO_REGISTER);
        right = convert(right, common, NO_REGISTER);
        return compare_reals(n->op, common, left, right);
    }
    if (right.kind == O_IMM) right = convert(right, common, NO_REGISTER);
    if (left.kind == O_IMM) left = convert(left, common, NO_REGISTER);
    U32 type = common;
    if (fits_type(&right, left.type, common) ||
        (left.type == right.type && narrow_integer(left.type)))
        type = left.type;
    else if (fits_type(&left, right.type, common))
        type = right.type;
    left = convert(left, type, NO_REGISTER);
    right = convert(right, type, NO_REGISTER);
    return (Test){compare_integers(n->op, type, left, right), 0};
}
/* Whether two integers share a set bit. */
static Test test_bits(const Node *n) {
    const U32 type = n->value;
    Operand left = value(n->a, NO_REGISTER);
    keep(&left, n->b);
    Operand right = value_as(n->b, type, NO_REGISTER);
    /* Bits within a narrow operand can be tested where it is stored. */
    const int narrow = left.kind == O_MEMORY && right.kind == O_IMM && value_integer(left.type) &&
                       right.bits < (unsigned_integer(left.type) ? 256u : 128u);
    if (!narrow) left = convert(left, type, NO_REGISTER);
    unpin();
    if (left.kind == O_IMM || (right.kind == O_MEMORY && left.kind == O_REG)) {
        const Operand swapped = left;
        left = right;
        right = swapped;
    }
    U32 width = register_width(type);
    if (right.kind == O_IMM && width == 8u && !sign_extended_32(right.bits))
        load(&right, NO_REGISTER);
    if (left.kind != O_MEMORY) load(&left, NO_REGISTER);
    if (right.kind == O_IMM) {
        const U32 mask = (U32)right.bits;
        if (mask < 256u && (width == 4u || right.bits < 256u))
            op_place_imm(0xf6 | BYTE_PLACE, 0, place_of(&left), mask, 1);
        else
            op_place_imm(0xf7 | (width == 8u ? WIDE : 0u), 0, place_of(&left), mask, 4);
    } else {
        load(&right, NO_REGISTER);
        const U32 reg = physical(right.base);
        op_place(0x85 | (width == 8u ? WIDE : 0u), reg, place_of(&left));
    }
    release(&left);
    release(&right);
    return (Test){CC_NE, 0};
}
static Test test_operand(Operand o) {
    if (complex_type(o.type)) o = complex_conversion(o, TY_BOOL);
    if (floating_type(o.type)) return test_real(o);
    unpin();
    return (Test){test_value(&o), 0};
}
static Test condition(U32 id) {
    const Node *n = ast + id;
    if (comparison_node(n)) {
        const Node *l = ast + n->a;
        if (n->kind == A_BINARY && (n->op == T_EQ || n->op == T_NE) && constant_node(n->b) &&
            !atom_value(ast + n->b) && l->kind == A_BINARY && l->op == '&') {
            Test test = test_bits(l);
            if (n->op == T_EQ) test.cc = CC_E;
            return test;
        }
        return compare(n);
    }
    if (n->kind == A_BINARY && n->op == '&') return test_bits(n);
    return test_operand(value(id, NO_REGISTER));
}
static void branch(U32 id, int sense, U32 label, const TemporaryState *state) {
    const Node *n = ast + id;
    if (n->kind == A_CONST) {
        if ((atom_value(n) != 0) == !!sense) {
            restore_temporaries(state);
            jump(label);
        }
        return;
    }
    if (n->kind == A_UNARY && n->op == '!') {
        branch(n->a, !sense, label, state);
        return;
    }
    if (n->kind == A_BINARY && (n->op == T_LOG_AND || n->op == T_LOG_OR)) {
        const int decides = n->op == T_LOG_OR; /* the truth that skips the right operand */
        if (!!sense == decides) {
            branch(n->a, sense, label, state);
            branch(n->b, sense, label, state);
        } else {
            const U32 skip = make_label();
            branch(n->a, decides, skip, state);
            branch(n->b, sense, label, state);
            restore_temporaries(state);
            bind_label(skip);
        }
        return;
    }
    if (n->kind == A_BINARY && n->op == ',') {
        effect(n->a);
        branch(n->b, sense, label, state);
        return;
    }
    if (n->kind == A_CHOICE && !constant_node(n->a)) {
        const U32 other = make_label(), done = make_label();
        branch(n->a, 0, other, state);
        branch(n->b, sense, label, state);
        restore_temporaries(state);
        jump(done);
        bind_label(other);
        branch(n->c, sense, label, state);
        restore_temporaries(state);
        bind_label(done);
        return;
    }
    if (n->kind == A_CAST && plain_integer(n->ty) && plain_integer(value_type(n->a)) &&
        (n->ty == TY_BOOL || object_bytes(n->ty) >= object_bytes(value_type(n->a)))) {
        branch(n->a, sense, label, state);
        return;
    }
    conditional_jump(condition(id), sense, label, state);
}
/* Before control divides, every temporary gets a location that both
 * ways can restore. A call moves them to the frame in any case. */
static TemporaryState divide(int calls) {
    if (calls) save_values();
    return record_temporaries();
}
static Operand logical_value(U32 id, U32 want) {
    const U32 no = make_label(), done = make_label();
    unpin();
    const Ref result = variable_register(want) && want < REF_XMM ? want : fresh(0, want);
    const TemporaryState state = divide(ast[id].calls);
    branch(id, 0, no, &state);
    move_imm(written(result), 1);
    restore_temporaries(&state);
    jump(done);
    bind_label(no);
    move_imm(written(result), 0);
    restore_temporaries(&state);
    bind_label(done);
    return in_register(result, TY_INT);
}
/* Whether a value can be computed before it is known to be wanted: no
 * effect, no memory, at most `steps` instructions. */
static int spare(U32 id, U32 steps) {
    const Node *n = ast + id;
    if (!plain_integer(n->ty)) return 0;
    switch (n->kind) {
    case A_CONST: return 1;
    case A_VAR: return locals[n->value].reg != NO_HOME;
    case A_CAST: return n->ty != TY_BOOL && spare(n->a, steps);
    case A_BINARY:
        return steps && plain_integer(n->value) &&
               (n->op == '+' || n->op == '-' || n->op == '&' || n->op == '|' || n->op == '^') &&
               spare(n->a, 0) && spare(n->b, 0);
    default: return 0;
    }
}
/* Whether evaluating an integer changes nothing. */
static int silent(U32 id, U32 depth) {
    const Node *n = ast + id;
    if (depth > 6u || !plain_integer(value_type(id))) return 0;
    switch (n->kind) {
    case A_CONST:
    case A_VAR:
    case A_DATA: return 1;
    case A_MEMBER: return ast[n->a].kind == A_DEREF && silent(ast[n->a].a, depth + 1u);
    case A_DEREF:
    case A_CAST:
    case A_UNARY: return silent(n->a, depth + 1u);
    case A_BINARY:
    case A_POINTER_OP:
        return n->op != T_LOG_AND && n->op != T_LOG_OR && silent(n->a, depth + 1u) &&
               silent(n->b, depth + 1u);
    default: return 0;
    }
}
/* Two cheap values need no branch that could be guessed wrong. */
static Operand select(const Node *n, U32 want) {
    const U32 type = n->ty;
    Operand yes = value_as(n->b, type, NO_REGISTER);
    unpin();
    own(&yes, variable_register(want) ? (U32)NO_REGISTER : want);
    canonical(&yes);
    Operand no = value_as(n->c, type, NO_REGISTER);
    unpin();
    load(&no, NO_REGISTER);
    canonical(&no);
    const Test test = condition(n->a);
    unpin();
    const U32 to = written(yes.base);
    op_place((0x0f40u + (test.cc ^ 1u)) | (register_width(type) == 8u ? WIDE : 0u), to,
             place_of(&no));
    release(&no);
    yes.small = 0;
    return yes;
}
/* Records and long doubles are chosen by address. */
static Operand choice(U32 id, U32 want) {
    const Node *n = ast + id;
    const U32 type = n->ty;
    if (constant_node(n->a)) return value_as(atom_value(ast + n->a) ? n->b : n->c, type, want);
    if (spare(n->b, 1) && spare(n->c, 1) && silent(n->a, 0)) return select(n, want);
    const int by_address = object_type(type), vector = vector_type(type);
    const U32 other = make_label(), done = make_label();
    unpin();
    const int into_variable = variable_register(want) && !by_address && (want >= REF_XMM) == vector;
    /* One register is made free before control divides, so that the result
     * never displaces a value on one of the two ways only. */
    if (type != TY_VOID && !into_variable) release_ref(fresh(vector, want));
    const TemporaryState state = divide(n->calls);
    U8 dirty = 0;
    U32 reg = want;
    Operand o = nothing();
    branch(n->a, 0, other, &state);
    for (U32 arm = 0; arm < 2; arm++) {
        const U32 chosen = arm ? n->c : n->b;
        if (type == TY_VOID)
            effect(chosen);
        else {
            o = value_as(chosen, type, reg);
            if (by_address) o = address_of_object(o, TY_ULONG);
            unpin();
            dirty |= o.kind == O_REG && o.dirty;
            if (into_variable)
                load_into(want, &o);
            else if (!arm)
                own(&o, reg);
        }
        restore_temporaries(&state);
        if (type != TY_VOID && !into_variable) {
            /* The second arm ends in the register that the first one chose. */
            unpin();
            if (arm) own_at(&o, reg);
            reg = physical(o.base);
            if (!arm) release(&o);
        }
        if (!arm) {
            jump(done);
            bind_label(other);
        }
    }
    bind_label(done);
    if (type == TY_VOID) return nothing();
    if (by_address) return dereferenced(o, type, 0);
    if (into_variable) o = in_register(want, type);
    o.dirty = dirty;
    o.small = 0;
    if (into_variable) canonical(&o);
    return o;
}

/* Addresses. */
static void evaluate_bounds(U32 first, U32 end, U32 group);
static Operand runtime_size(U32 type) {
    const U64 extent = array_type(type) ? array_extent(type) : 0;
    if (!(extent & ARRAY_RUNTIME) || extent == ARRAY_PROTOTYPE || (U32)extent >= nruntime_extents) {
        fail(tok[pos].offset, "variable array bound is unavailable");
        return immediate(0, TY_LONG);
    }
    return frame_object(runtime_extents[(U32)extent].home, TY_LONG);
}
static Operand symbol_object(U32 reference, U32 symbol, U32 type, U32 flags) {
    Operand o = frame_object(0, type);
    o.base = NO_REF;
    o.reference = (U8)reference;
    o.symbol = symbol;
    o.flags = flags;
    return o;
}
static Operand local_object(U32 id, U32 flags) {
    const Local *local = locals + id;
    if (local->reg != NO_HOME) return in_register(local->reg, local->ty);
    Operand o;
    if (local->flags & (LOCAL_DYNAMIC | LOCAL_ALIGNED))
        o = dereferenced(frame_object(local->home, TY_ULONG), local->ty, flags);
    else {
        o = frame_object(local->home, local->ty);
        o.flags = flags;
        o.private =
            !(local->flags & LOCAL_ADDRESSED) && !object_type(local->ty) && !array_type(local->ty);
    }
    return o;
}
static void initialize(U32 id, U32 first);
static Operand place(U32 id) {
    const Node *n = ast + id;
    if (errmsg) return immediate(0, TY_INT);
    switch (n->kind) {
    case A_VAR: {
        Operand o = local_object(n->value, n->op & QUALIFIERS);
        o.type = n->ty;
        return o;
    }
    case A_COMPOUND: initialize(n->value, n->a); return local_object(n->value, n->op & QUALIFIERS);
    case A_DATA: {
        Data *d = data + n->value;
        if (local_data(d)) return symbol_object(REF_STATIC_DATA, n->value, n->ty, n->op);
        d->used = 1;
        Operand address = symbol_object(REL_REX_GOTPCRELX, n->value, TY_ULONG, 0);
        unpin();
        own(&address, NO_REGISTER);
        return dereferenced(address, n->ty, n->op);
    }
    case A_TLS_DATA: return dereferenced(thread_local_address(n->value), n->ty, n->op);
    case A_STRING:
        register_literal(n->value);
        return symbol_object(REL_PC32_LITERAL, n->value, n->ty, 0);
    case A_DEREF: return dereferenced(value(n->a, NO_REGISTER), n->ty, n->op);
    case A_MEMBER:
    case A_BIT_FIELD: {
        Operand o = object_place(ast[n->a].kind) ? place(n->a) : value(n->a, NO_REGISTER);
        offset_address(&o, member_offset(n));
        o.type = n->ty;
        o.flags = n->op;
        return o;
    }
    default: return value(id, NO_REGISTER);
    }
}
/* An index i * factor + constant, taken apart: signed arithmetic may not
 * overflow, so it can be done after widening as well as before. */
typedef struct {
    U32 index;
    U64 stride, constant; /* both in bytes */
} Index;
static Index split_index(U32 id, U64 stride) {
    Index at = {id, stride, 0};
    for (;;) {
        const Node *n = ast + at.index;
        if (n->kind == A_CAST && plain_integer(n->ty) && !unsigned_integer(n->ty) &&
            object_bytes(n->ty) == 8u && value_type(n->a) == TY_INT) {
            at.index = n->a;
            continue;
        }
        const int factor = n->op == '*' || n->op == T_SHL;
        if (n->kind != A_BINARY || (n->op != '+' && n->op != '-' && !factor) ||
            unsigned_integer(n->value) || !value_integer(n->value))
            return at;
        const int swapped = constant_node(n->a) && (n->op == '+' || n->op == '*');
        const U32 other = swapped ? n->b : n->a, fixed = swapped ? n->a : n->b;
        if (!constant_node(fixed)) return at;
        const Node *left = ast + other;
        if (left->ty != n->value &&
            !(value_integer(left->ty) && object_bytes(left->ty) <= object_bytes(n->value)))
            return at;
        const U64 k = atom_value(ast + fixed);
        if (!factor)
            at.constant += at.stride * (n->op == '+' ? k : 0ull - k);
        else if (n->op == '*' ? k - 1u < 64u : k < 6u)
            at.stride *= n->op == '*' ? k : 1ull << k;
        else
            return at;
        at.index = other;
    }
}
static Operand scaled_index(U32 id, U64 stride, U32 pointer, U32 *scale) {
    Operand index = value_as(id, TY_LONG, NO_REGISTER);
    *scale = 1;
    if (!stride)
        return integer_operation('*', TY_LONG, index,
                                 runtime_size(unqualified(pointed_type(pointer))), NO_REGISTER);
    while (*scale < 8u && !(stride & 1u)) {
        stride >>= 1;
        *scale *= 2u;
    }
    return stride == 1u
               ? index
               : integer_operation('*', TY_LONG, index, immediate(stride, TY_LONG), NO_REGISTER);
}
static Operand pointer_sum(const Node *n) {
    const U64 size = element_size(n);
    Index at = {n->b, size, 0};
    Operand base = value(n->a, NO_REGISTER);
    U32 scale;
    if (size && constant_node(n->b))
        at = (Index){0, 0, atom_value(ast + n->b) * size};
    else if (size)
        at = split_index(n->b, size);
    if (n->op == '-') at.constant = 0ull - at.constant;
    if (at.index) keep(&base, at.index);
    if (at.index) {
        Operand scaled = scaled_index(at.index, at.stride, n->ty, &scale);
        if (n->op == '-') scaled = integer_unary('-', TY_LONG, scaled, NO_REGISTER);
        unpin();
        load(&scaled, NO_REGISTER);
        if (base.kind != O_ADDRESS || base.reference != REF_NONE || base.index != NO_REF)
            load(&base, NO_REGISTER);
        address_to_reference(&base);
        base.index = scaled.base;
        base.scale = (U8)scale;
    } else {
        unpin();
        address_to_reference(&base);
    }
    offset_address(&base, at.constant);
    base.type = n->ty;
    return base;
}
/* The distance is a multiple of the element size, so it can be divided
 * by shifting out the even part and multiplying by the inverse of the
 * odd part modulo 2^64. */
static Operand pointer_distance(const Node *n, U32 want) {
    U64 stride = element_size(n);
    Operand left = value_as(n->a, TY_LONG, NO_REGISTER);
    keep(&left, n->b);
    const Operand right = value_as(n->b, TY_LONG, NO_REGISTER);
    Operand bytes = integer_operation('-', TY_LONG, left, right, want);
    if (!stride)
        return integer_operation('/', TY_LONG, bytes,
                                 runtime_size(unqualified(pointed_type(value_type(n->a)))), want);
    U32 shift = 0;
    for (; !(stride & 1u); stride >>= 1) ++shift;
    if (shift) bytes = integer_operation(T_SHR, TY_LONG, bytes, immediate(shift, TY_INT), want);
    if (stride == 1u) return bytes;
    U64 inverse = stride; /* correct to 3 bits; each step doubles that */
    for (U32 i = 0; i < 5; i++) inverse *= 2u - stride * inverse;
    return integer_operation('*', TY_LONG, bytes, immediate(inverse, TY_LONG), want);
}

/* Bit-fields. Only the bytes that hold the field are read or written. */
typedef struct {
    U32 width, shift, bytes;
    int is_unsigned;
} Field;
static Field field_of(const Node *n) {
    const U32 width = n->c >> 8 & 255u, shift = n->c & 255u;
    return (Field){width, shift, (shift + width + 7u) / 8u, (n->c & UNSIGNED_BIT_FIELD) != 0};
}
static U32 piece_width(U32 bytes) {
    return bytes >= 8u ? 8u : bytes >= 4u ? 4u : bytes >= 2u ? 2u : 1u;
}
static void read_field_bytes(U32 reg, const Operand *object, U32 bytes) {
    U32 at = piece_width(bytes);
    load_place(reg, place_of(object), at, 0, 4);
    if (at == bytes) return;
    const Ref piece = fresh(0, NO_REGISTER);
    const U32 part = written(piece);
    while (at < bytes) {
        const U32 width = piece_width(bytes - at);
        const Operand rest = component(object, at, TY_ULONG);
        load_place(part, place_of(&rest), width, 0, 4);
        shift_imm(4, 8, direct(part), 8u * at);
        alu_place_reg(ALU_OR, 8, direct(reg), part);
        at += width;
    }
    release_ref(piece);
}
static void write_field_bytes(U32 reg, const Operand *object, U32 bytes) {
    for (U32 at = 0; at < bytes;) {
        const U32 width = piece_width(bytes - at);
        const Operand part = component(object, at, TY_ULONG);
        store_place(place_of(&part), reg, width);
        at += width;
        if (at < bytes) shift_imm(5, 8, direct(reg), 8u * width);
    }
}
static void extract_field(U32 reg, const Field *f, U32 shift) {
    const U32 width = f->bytes > 4u ? 8u : 4u, bits = 8u * width, above = bits - shift - f->width;
    if (above) shift_imm(4, width, direct(reg), above);
    if (bits != f->width) shift_imm(f->is_unsigned ? 5 : 7, width, direct(reg), bits - f->width);
}
static Operand load_field(Operand object, const Node *n, U32 want) {
    const Field f = field_of(n);
    unpin();
    const Ref result = fresh(0, want);
    const U32 reg = written(result);
    read_field_bytes(reg, &object, f.bytes);
    release(&object);
    if (!(f.is_unsigned && !f.shift && f.width == 8u * f.bytes)) extract_field(reg, &f, f.shift);
    Operand o = in_register(result, n->ty);
    if (object_bytes(n->ty) == 8u && f.bytes <= 4u && !f.is_unsigned)
        load_place(reg, direct(reg), 4, 1, 8);
    return o;
}
static Operand store_field(Operand object, const Node *n, Operand o, int used) {
    const Field f = field_of(n);
    const U32 width = f.bytes > 4u ? 8u : 4u;
    unpin();
    own(&o, NO_REGISTER);
    Operand result = nothing();
    if (used) {
        result = duplicate(&o);
        extract_field(written(result.base), &f, 0);
        if (object_bytes(n->ty) == 8u && width == 4u && !f.is_unsigned)
            load_place(physical(result.base), direct(physical(result.base)), 4, 1, 8);
        result.dirty = result.small = 0;
    }
    unpin();
    const U32 reg = written(o.base);
    if (f.shift || f.width != 8u * f.bytes) {
        const U64 mask = (~0ull >> (64u - f.width)) << f.shift;
        const Ref old = fresh(0, NO_REGISTER);
        const U32 word = written(old);
        (void)place_of(&object);
        /* Bring the new bits to the field's place, clear on both sides. */
        shift_imm(4, width, direct(reg), 8u * width - f.width);
        if (8u * width - f.width != f.shift)
            shift_imm(5, width, direct(reg), 8u * width - f.width - f.shift);
        read_field_bytes(word, &object, f.bytes);
        if (width == 8u && !sign_extended_32(~mask)) {
            const Ref clear = fresh(0, NO_REGISTER);
            move_imm(written(clear), ~mask);
            alu_place_reg(ALU_AND, 8, direct(word), physical(clear));
            release_ref(clear);
        } else
            alu_place_imm(ALU_AND, width, direct(word), (I32)(U32)~mask);
        alu_place_reg(ALU_OR, width, direct(reg), word);
        release_ref(old);
    }
    write_field_bytes(reg, &object, f.bytes);
    release(&o);
    release(&object);
    return result;
}

/* Assignment. */
static Operand assigned(Operand object, Operand *result, int used) {
    if (object.kind != O_MEMORY) {
        store(object, *result);
        return used ? object : nothing();
    }
    if (!used) {
        store(object, *result);
        return nothing();
    }
    store_and_keep(object, result);
    return *result;
}
static Operand simple_assignment(const Node *n, int used) {
    const U32 type = n->ty, left = n->a;
    const Node *l = ast + left;
    /* A variable in a register can receive the result directly. */
    const U32 want = l->kind == A_VAR && locals[l->value].reg != NO_HOME ? locals[l->value].reg
                                                                         : (U32)NO_REGISTER;
    Operand o = value_as(n->b, type, want);
    keep(&o, left);
    if (l->kind == A_BIT_FIELD) {
        const Operand object = place(left);
        return store_field(object, l, o, used);
    }
    Operand object = place(left);
    if (object.flags & QUAL_ATOMIC) {
        object.type = type;
        Operand result = used ? duplicate(&o) : nothing();
        hold(&result);
        atomic_store(object, o);
        return result;
    }
    if (!object_type(type)) return assigned(object, &o, used);
    Operand result = nothing();
    if (used) {
        Operand address = address_of_object(object, TY_ULONG);
        if (address.base != REF_FRAME && address.reference == REF_NONE) own(&address, NO_REGISTER);
        result = dereferenced(duplicate(&address), type, 0);
        object = dereferenced(address, type, 0);
    }
    store(object, o);
    return result;
}
static Operand step_operand(const Node *n, U32 pointer) {
    const U64 size = element_size(n);
    if (size && constant_node(n->b)) return immediate(atom_value(ast + n->b) * size, TY_LONG);
    U32 scale;
    const Operand scaled = scaled_index(n->b, size, pointer, &scale);
    return scale == 1u
               ? scaled
               : integer_operation('*', TY_LONG, scaled, immediate(scale, TY_LONG), NO_REGISTER);
}
/* Read, compute in the common type, write back. */
static Operand update(U32 op, U32 left, U32 common, Operand right, int used, int previous) {
    const Node *l = ast + left;
    const U32 type = l->ty;
    Operand object = place(left);
    if (object.flags & QUAL_ATOMIC && l->kind != A_BIT_FIELD) {
        object.type = type;
        Operand result = atomic_update(op, common, object, right, previous);
        if (used) return result;
        release(&result);
        return nothing();
    }
    if (l->kind == A_BIT_FIELD) {
        Operand old = load_field(duplicate(&object), l, NO_REGISTER);
        Operand before = used && previous ? duplicate(&old) : nothing();
        old = convert(old, common, NO_REGISTER);
        const Operand o = convert(operate(op, common, old, right, NO_REGISTER), type, NO_REGISTER);
        const Operand result = store_field(object, l, o, used && !previous);
        return previous ? before : result;
    }
    if (complex_type(common) || complex_type(type)) {
        hold(&object);
        hold(&right);
    }
    if (plain_integer(type) && type != TY_BOOL && plain_integer(common) &&
        modifies_in_place(op, &right) && (object.kind == O_REG || !used || previous)) {
        Operand before = nothing();
        if (used && previous) {
            before = duplicate(&object);
            own(&before, NO_REGISTER);
        }
        if (op != T_SHL && op != T_SHR && object_bytes(type) < object_bytes(right.type))
            convert_integer(&right, type, NO_REGISTER);
        modify_integer(op, &object, right);
        if (used && !previous) return object;
        release(&object);
        return before;
    }
    Operand old = duplicate(&object);
    old.type = type;
    settle(&old);
    Operand before = nothing();
    if (used && previous) {
        before = duplicate(&old);
        if (object_type(type)) {
            const Operand saved = temporary_object(type);
            copy_object(saved, before, object_size(type));
            before = saved;
        } else
            own(&before, NO_REGISTER);
    }
    const U32 want = object.kind == O_REG || object.kind == O_XMM ? object.base : (U32)NO_REGISTER;
    old = convert(old, common, NO_REGISTER);
    Operand o = operate(op, common, old, right, want);
    o = convert(o, type, want);
    if (object_type(type)) {
        /* The value is a separate object already. */
        const Operand result = o;
        store(object, o);
        return used ? previous ? before : result : nothing();
    }
    const Operand result = assigned(object, &o, used && !previous);
    return previous ? before : result;
}
static Operand assignment(const Node *n, int used) {
    if (n->op == '=') return simple_assignment(n, used);
    const U32 op = base_operator(n->op), type = n->ty;
    if (pointer_type(type)) {
        Operand step = step_operand(n, type);
        keep(&step, n->a);
        return update(op, n->a, TY_ULONG, step, used, 0);
    }
    const U32 common = n->value, own_type = value_type(n->b);
    /* A real operand of a complex operation stays real. */
    const U32 to = op == T_SHL || op == T_SHR                        ? promote(own_type)
                   : complex_type(common) && !complex_type(own_type) ? complex_component(common)
                                                                     : common;
    Operand right = value_as(n->b, to, NO_REGISTER);
    keep(&right, n->a);
    if (complex_type(common) && !complex_type(type)) {
        /* real op= complex: the real part of the full result. */
        Operand object = place(n->a);
        hold(&object);
        Operand old = duplicate(&object);
        old.type = type;
        settle(&old);
        Operand o = operate(op, common, convert(old, complex_component(common), NO_REGISTER), right,
                            NO_REGISTER);
        o = convert(o, type, NO_REGISTER);
        return assigned(object, &o, used);
    }
    return update(op, n->a, common, right, used, 0);
}
static Operand change(const Node *n, int used) {
    const U32 type = n->ty, op = base_operator(n->op);
    const int previous = n->value != 0;
    const Node *l = ast + n->a;
    const U64 step = (U64)n->c << 32 | n->b;
    if (pointer_type(type) && !step) {
        const Operand size = runtime_size(unqualified(pointed_type(type)));
        return update(op, n->a, TY_ULONG, size, used, previous);
    }
    if (previous && used && pointer_type(type) && l->kind == A_VAR &&
        locals[l->value].reg != NO_HOME) {
        /* The old pointer is the new one less a step. */
        const Operand object = in_register(locals[l->value].reg, type);
        modify_integer(op, &object, immediate(step, TY_LONG));
        Operand before = object;
        address_to_reference(&before);
        offset_address(&before, op == '+' ? 0ull - step : step);
        return before;
    }
    if (plain_integer(type))
        return update(op, n->a, pointer_type(type) ? TY_ULONG : promote(type),
                      immediate(step, pointer_type(type) ? TY_LONG : promote(type)), used,
                      previous);
    const U32 real = complex_type(type) ? complex_component(type) : type;
    const Operand one = convert(immediate(1, TY_INT), real, NO_REGISTER);
    return update(op, n->a, type, one, used, previous);
}

static Operand call_expression(const Node *n) {
    /* Calls nest, so waiting arguments form a stack. */
    enum { WAITING = 1024 };
    static Operand waiting[WAITING];
    static U32 nwaiting;
    const Signature *signature = signatures + n->c - SIGNATURE_BASE;
    const U32 base = nwaiting, count = n->op;
    Callee callee = {.kind = CALL_FUNCTION, .symbol = n->value};
    if (base + count > WAITING) {
        fail(n->site, "too many nested arguments");
        return immediate(0, TY_INT);
    }
    int calls = 0;
    for (U32 arg = n->b; arg; arg = ast[arg].next) calls |= ast[arg].calls;
    if (n->kind == A_INDIRECT_CALL) {
        callee.kind = CALL_POINTER;
        callee.pointer = value(n->value, NO_REGISTER);
        callee.pointer.type = TY_ULONG;
        if (calls) hold(&callee.pointer);
    }
    U32 i = 0;
    for (U32 arg = n->b; arg; arg = ast[arg].next, i++) {
        static const U8 usual[] = {RDI, RSI, RDX, RCX, R8, R9};
        const U32 type = argument_type(n, arg, i);
        nwaiting = base + i;
        Operand o = value_as(arg, type, i < 6u ? usual[i] : (U32)NO_REGISTER);
        for (U32 later = ast[arg].next; later; later = ast[later].next)
            if (ast[later].calls) {
                hold(&o);
                break;
            }
        waiting[base + i] = o;
    }
    nwaiting = base + count;
    const Operand result =
        call(callee, n->ty, waiting + base, count, signature->style != SIG_PROTOTYPE);
    nwaiting = base;
    return result;
}
static Operand atomic_expression(const Node *n) {
    static const U8 operators[] = {'+', '-', '&', '|', '^'};
    const U32 op = n->op, type = n->value;
    for (U32 order = n->c; order; order = ast[order].next) effect(order);
    if (op >= ATOMIC_THREAD_FENCE) {
        if (op == ATOMIC_THREAD_FENCE) op_bytes("\x0f\xae\xf0", 3); /* mfence */
        return nothing();
    }
    Operand object = value(n->a, NO_REGISTER);
    if (op == ATOMIC_IS_LOCK_FREE) {
        release(&object);
        return immediate((U64)atomic_lock_free(type), TY_BOOL);
    }
    if (n->b) keep(&object, n->b);
    if (op == ATOMIC_COMPARE) {
        const U32 pointer = ast[n->a].next;
        keep(&object, pointer);
        Operand expected = value(pointer, NO_REGISTER);
        keep(&expected, n->b);
        const Operand desired = value_as(n->b, type, NO_REGISTER);
        unpin();
        expected = dereferenced(expected, type, 0);
        return atomic_compare(dereferenced(object, type, 0), expected, desired);
    }
    if (op == ATOMIC_LOAD) return atomic_load(dereferenced(object, type, 0));
    if (op >= ATOMIC_ADD && op <= ATOMIC_XOR) {
        Operand right;
        if (pointer_type(type)) {
            const U64 size = object_size(pointed_type(type));
            right = integer_operation('*', TY_LONG, value_as(n->b, TY_LONG, NO_REGISTER),
                                      size ? immediate(size, TY_LONG)
                                           : runtime_size(unqualified(pointed_type(type))),
                                      NO_REGISTER);
        } else
            right = value_as(n->b, type, NO_REGISTER);
        unpin();
        return atomic_update(operators[op - ATOMIC_ADD], pointer_type(type) ? TY_ULONG : type,
                             dereferenced(object, type, 0), right, 1);
    }
    const Operand o = value_as(n->b, type, NO_REGISTER);
    unpin();
    object = dereferenced(object, type, 0);
    if (op == ATOMIC_EXCHANGE) return atomic_exchange(object, o);
    atomic_store(object, o);
    return nothing();
}
/* Whether evaluating a node leaves a variable's register alone, as far
 * as a short look can tell. */
static int spares(U32 id, U32 reg) {
    for (U32 step = 0; step < 8u; step++) {
        const Node *n = ast + id;
        switch (n->kind) {
        case A_CONST:
        case A_REAL:
        case A_DATA: return 1;
        case A_VAR: return locals[n->value].reg != reg;
        case A_BINARY:
        case A_POINTER_OP:
            if (n->op == ',' || n->op == T_LOG_AND || n->op == T_LOG_OR) return 0;
            if (!constant_node(n->b)) {
                const Node *right = ast + n->b;
                if (right->kind != A_VAR || locals[right->value].reg == reg) return 0;
            } /* fall through */
        case A_DEREF:
        case A_MEMBER:
        case A_CAST:
        case A_UNARY: id = n->a; break;
        default: return 0;
        }
    }
    return 0;
}
static Operand binary(const Node *n, U32 want) {
    const U32 op = n->op, common = n->value;
    const int shift = op == T_SHL || op == T_SHR;
    const U32 left_type = value_type(n->a), right_type = value_type(n->b);
    const int mixed = complex_type(common);
    const U32 real = mixed ? complex_component(common) : common;
    /* The right operand may still read the variable that will be replaced. */
    const U32 early = variable_register(want) && !spares(n->b, want) ? (U32)NO_REGISTER : want;
    Operand left = value_as(n->a, mixed && !complex_type(left_type) ? real : common, early);
    keep(&left, n->b);
    const Operand right = value_as(n->b,
                                   shift                                ? promote(right_type)
                                   : mixed && !complex_type(right_type) ? real
                                                                        : common,
                                   NO_REGISTER);
    return operate(op, common, left, right, want);
}
static Operand bit_count(const Node *n, U32 want) {
    Operand o = value(n->a, NO_REGISTER);
    const U32 width = register_width(o.type);
    unpin();
    if (o.kind != O_MEMORY) load(&o, NO_REGISTER);
    const Place from = place_of(&o);
    release(&o);
    const Ref result = fresh(0, want);
    const U32 reg = written(result);
    op_place((n->op == COUNT_LEADING ? 0x0fbd : 0x0fbc) | (width == 8u ? WIDE : 0u), reg, from);
    if (n->op == COUNT_LEADING) alu_place_imm(ALU_XOR, 4, direct(reg), (I32)(8u * width - 1u));
    return in_register(result, TY_INT);
}
static Operand object_value(U32 id) {
    const Node *n = ast + id;
    Operand o = place(id);
    if (array_type(n->ty)) return address_of_object(o, TY_ULONG);
    if (o.kind != O_MEMORY) return o;
    if ((o.flags & QUAL_ATOMIC) && object_place(n->kind)) return atomic_load(o);
    if (o.flags & QUAL_VOLATILE) {
        unpin();
        settle(&o);
    }
    return o;
}
static Operand compute(U32 id, U32 want) {
    const Node *n = ast + id;
    switch (n->kind) {
    case A_CONST: return immediate(atom_value(n), n->ty);
    case A_REAL: return real_constant(n->ty, real_node(n));
    case A_COMPLEX: {
        const U32 real = complex_component(n->ty);
        const RealBits zero = {0};
        Operand re = n->a ? value_as(n->a, real, NO_REGISTER) : real_constant(real, zero);
        if (n->b) keep(&re, n->b);
        const Operand im = n->b ? value_as(n->b, real, NO_REGISTER) : real_constant(real, zero);
        return complex_value(n->ty, re, im);
    }
    case A_FUNCTION: return function_address(n->value);
    case A_DEREF:
        if (function_type(n->ty)) return value(n->a, want); /* fall through */
    case A_VAR:
    case A_DATA:
    case A_TLS_DATA:
    case A_STRING:
    case A_COMPOUND:
    case A_MEMBER: return object_value(id);
    case A_BIT_FIELD: return load_field(place(id), n, want);
    case A_ADDRESS: {
        if (function_type(ast[n->a].ty)) return value(n->a, want);
        return address_of_object(place(n->a), n->ty);
    }
    case A_CAST:
        if (n->ty == TY_VOID) {
            effect(n->a);
            return nothing();
        }
        return value_as(n->a, n->ty, want);
    case A_UNARY: {
        if (n->op == '!') {
            Test test = condition(n->a);
            test.cc ^= 1u;
            return test_result(test, TY_INT, want);
        }
        const Operand o = value_as(n->a, n->ty, want);
        if (complex_type(n->ty)) return complex_negation(o);
        return floating_type(n->ty) ? real_negation(o, want) : integer_unary(n->op, n->ty, o, want);
    }
    case A_BINARY:
        if (n->op == ',') {
            effect(n->a);
            return value(n->b, want);
        }
        if (n->op == T_LOG_AND || n->op == T_LOG_OR) return logical_value(id, want);
        if (comparison(n->op)) return test_result(condition(id), TY_INT, want);
        return binary(n, want);
    case A_POINTER_OP:
        if (comparison(n->op)) return test_result(compare(n), TY_INT, want);
        return pointer_type(n->ty) ? pointer_sum(n) : pointer_distance(n, want);
    case A_ASSIGN: return assignment(n, 1);
    case A_CHANGE: return change(n, 1);
    case A_CHOICE: return choice(id, want);
    case A_CALL:
    case A_INDIRECT_CALL: return call_expression(n);
    case A_BIT_COUNT: return bit_count(n, want);
    case A_COPY: {
        Operand to = value(n->a, NO_REGISTER);
        keep(&to, n->b);
        const Operand from = value(n->b, NO_REGISTER);
        const Operand result = duplicate(&to);
        unpin();
        copy_object(dereferenced(to, TY_ULONG, 0), dereferenced(from, TY_ULONG, 0),
                    element_size(n));
        return result;
    }
    case A_ATOMIC: return atomic_expression(n);
    case A_VA_START: start_variadic(value(n->a, NO_REGISTER)); return nothing();
    case A_VA_ARG: return next_variadic(value(n->a, NO_REGISTER), n->ty);
    case A_VA_COPY: {
        Operand to = value(n->a, NO_REGISTER);
        keep(&to, n->b);
        const Operand from = value(n->b, NO_REGISTER);
        unpin();
        copy_object(dereferenced(to, TY_ULONG, 0), dereferenced(from, TY_ULONG, 0), 24);
        return nothing();
    }
    case A_VA_END: effect(n->a); return nothing();
    case A_RUNTIME_SIZE: {
        evaluate_bounds(n->b, n->c, n->op);
        if (n->a) effect(n->a);
        Operand size = frame_object(runtime_extents[n->value].home, TY_ULONG);
        return size;
    }
    case A_RUNTIME_CAST: evaluate_bounds(n->b, n->c, n->op); return value_as(n->a, n->ty, want);
    default: fail(n->site, "expression cannot be evaluated"); return immediate(0, TY_INT);
    }
}
static Operand value(U32 id, U32 want) {
    if (errmsg) return immediate(0, TY_INT);
    /* The variable that a conversion ends in may be of the other bank. */
    if (variable_register(want) && (want >= REF_XMM) != vector_type(ast[id].ty)) want = NO_REGISTER;
    Operand o = compute(id, want);
    if (o.kind == O_REG || o.kind == O_IMM || o.kind == O_ADDRESS) {
        /* Arrays and functions have become pointers. */
        const U32 type = ast[id].ty;
        if (plain_integer(type) && object_bytes(type) == object_bytes(o.type)) o.type = type;
    }
    return o;
}
static void effect(U32 id) {
    if (errmsg || !id) return;
    const Node *n = ast + id;
    Operand o = nothing();
    switch (n->kind) {
    case A_CONST:
    case A_REAL:
    case A_STRING:
    case A_FUNCTION: return;
    case A_CAST: effect(n->a); return;
    case A_ASSIGN: o = assignment(n, 0); break;
    case A_CHANGE: o = change(n, 0); break;
    case A_BINARY:
        if (n->op == ',') {
            effect(n->a);
            effect(n->b);
            return;
        }
        if (n->op == T_LOG_AND || n->op == T_LOG_OR) {
            const U32 done = make_label();
            const TemporaryState state = divide(n->calls);
            branch(n->a, n->op == T_LOG_OR, done, &state);
            effect(n->b);
            restore_temporaries(&state);
            bind_label(done);
            return;
        }
        o = value(id, NO_REGISTER);
        break;
    case A_CHOICE: {
        const U32 other = make_label(), done = make_label();
        const TemporaryState state = divide(n->calls);
        branch(n->a, 0, other, &state);
        effect(n->b);
        restore_temporaries(&state);
        jump(done);
        bind_label(other);
        effect(n->c);
        restore_temporaries(&state);
        bind_label(done);
        return;
    }
    default: o = value(id, NO_REGISTER); break;
    }
    release(&o);
}
static void evaluate_bounds(U32 first, U32 end, U32 group) {
    for (U32 i = first; i < end && !errmsg; i++) {
        const RuntimeExtent *bound = runtime_extents + i;
        if (bound->group != group) continue;
        Operand count = bound->node ? value_as(bound->node, TY_LONG, NO_REGISTER)
                                    : immediate(bound->count, TY_LONG);
        const U32 element = unqualified(bound->element), valid = make_label(), trap = make_label();
        unpin();
        own(&count, NO_REGISTER);
        const U32 reg = written(count.base);
        Operand size = runtime_array(element) ? runtime_size(element)
                                              : immediate(object_size(element), TY_LONG);
        load(&size, NO_REGISTER);
        const U32 bytes = physical(size.base);
        /* The size must be positive and representable. */
        alu_place_imm(ALU_CMP, 8, direct(reg), 0);
        jump_if(CC_LE, trap);
        op_place(0x0faf | WIDE, reg, direct(bytes));
        jump_if(CC_NO, valid);
        bind_label(trap);
        op_bytes("\x0f\x0b", 2); /* ud2 */
        bind_label(valid);
        release(&size);
        store(frame_object(bound->home, TY_LONG), count);
    }
}

/* Initialization of automatic objects. */
static Operand part_of_local(U32 id, U32 offset, U32 type) {
    Operand o = local_object(id, 0);
    offset_address(&o, offset);
    o.type = type;
    return o;
}
static void align_local(const Local *local) {
    if (!(local->flags & LOCAL_ALIGNED)) return;
    Operand area = address_of_object(frame_object(local->area, TY_ULONG), TY_ULONG);
    offset_address(&area, local->alignment - 1u);
    unpin();
    own(&area, NO_REGISTER);
    alu_place_imm(ALU_AND, 8, direct(written(area.base)), -(I32)local->alignment);
    store(frame_object(local->home, TY_ULONG), area);
}
static void initialize(U32 id, U32 first) {
    const Local *local = locals + id;
    const U32 type = local->ty;
    align_local(local);
    if (array_type(type) || agg(type)) {
        const U32 bytes = (U32)object_size(type);
        U32 covered = 0;
        for (U32 i = first; i && initializers[i - 1u].offset == covered &&
                            initializers[i - 1u].kind != INIT_BIT_FIELD;
             i = initializers[i - 1u].next)
            covered += initializers[i - 1u].bytes;
        unpin();
        if (covered != bytes) clear_object(part_of_local(id, 0, TY_ULONG), bytes);
    }
    for (U32 i = first; i && !errmsg; i = initializers[i - 1u].next) {
        const Initializer *entry = initializers + i - 1u;
        unpin();
        if (entry->kind == INIT_CLEAR)
            clear_object(part_of_local(id, entry->offset, TY_ULONG), entry->bytes);
        else if (entry->kind == INIT_STRING) {
            register_literal(entry->node);
            copy_object(part_of_local(id, entry->offset, TY_ULONG),
                        symbol_object(REL_PC32_LITERAL, entry->node, TY_ULONG, 0), entry->bytes);
        } else {
            const U32 want = local->reg != NO_HOME ? local->reg : (U32)NO_REGISTER;
            const Operand o = value_as(entry->node, entry->ty, want);
            if (entry->kind == INIT_BIT_FIELD) {
                const Member *member = members + entry->member - 1u;
                const Node field = {.ty = entry->ty,
                                    .c = (unsigned_integer(entry->ty) ? UNSIGNED_BIT_FIELD : 0) |
                                         (U32)member->width << 8 | member->shift};
                (void)store_field(part_of_local(id, entry->offset, entry->ty), &field, o, 0);
            } else if (local->reg != NO_HOME)
                store(in_register(local->reg, entry->ty), o);
            else
                store(part_of_local(id, entry->offset, entry->ty), o);
        }
    }
}

/* Statements. */
static void statements(U32 first);
static U32 break_labels[LIM_STATEMENT_DEPTH + 1u], continue_labels[LIM_STATEMENT_DEPTH + 1u],
    ncontrols, epilogue, return_type;
static void open_control(U32 leave, U32 again) {
    ++ncontrols;
    break_labels[ncontrols] = leave;
    continue_labels[ncontrols] = again ? again : continue_labels[ncontrols - 1u];
}
static void statement_branch(U32 test, int sense, U32 label) {
    const TemporaryState state = record_temporaries();
    branch(test, sense, label, &state);
    end_expression();
}
static void release_stack(U32 saved) {
    if (!saved) return;
    const Operand slot = frame_object(locals[saved - 1u].area, TY_ULONG);
    load_place(RSP, place_of(&slot), 8, 0, 8);
}
static void allocate_dynamic(const Local *local) {
    const Operand saved = frame_object(local->area, TY_ULONG);
    const U32 valid = make_label();
    Operand size = runtime_size(local->ty);
    store_place(place_of(&saved), RSP, 8);
    own(&size, NO_REGISTER);
    const U32 reg = written(size.base);
    alu_place_imm(ALU_ADD, 8, direct(reg), 15);
    jump_if(CC_NO, valid);
    op_bytes("\x0f\x0b", 2);
    bind_label(valid);
    alu_place_imm(ALU_AND, 8, direct(reg), -16);
    alu_place_reg(ALU_SUB, 8, direct(RSP), reg);
    release(&size);
    if (local->alignment > 16u) alu_place_imm(ALU_AND, 8, direct(RSP), -(I32)local->alignment);
    const Operand start = frame_object(local->home, TY_ULONG);
    store_place(place_of(&start), RSP, 8);
}
static void loop(const Node *n) {
    const U32 top = make_label(), again = make_label(), leave = make_label(), test = make_label();
    const int endless = !n->a || (constant_node(n->a) && atom_value(ast + n->a));
    /* The condition sits at the bottom, so a lap takes one jump. */
    if (n->kind == S_WHILE && !endless) jump(test);
    bind_backward_label(top);
    open_control(leave, again);
    statements(n->b);
    --ncontrols;
    bind_label(again);
    statements(n->c);
    bind_label(test);
    begin_statement(n->site);
    if (endless)
        jump(top);
    else
        statement_branch(n->a, 1, top);
    bind_label(leave);
}
/* Cases arrive sorted. Dense ranges use a table of distances, the rest
 * a binary search. */
enum { LIM_CASES = 4096, TABLE_CASES = 5, TABLE_DENSITY = 4 };
typedef struct {
    U64 value;
    U32 label;
} Case;
static Case cases[LIM_CASES];
static void search_cases(const Case *row, U32 count, Operand selector, U32 fallback) {
    const U32 type = selector.type;
    const U64 range = count ? row[count - 1u].value - row[0].value : 0;
    if (count <= 3u) {
        for (U32 i = 0; i < count; i++)
            jump_if(compare_integers(T_EQ, type, selector, immediate(row[i].value, type)),
                    row[i].label);
        jump(fallback);
        return;
    }
    if (count >= TABLE_CASES && range / TABLE_DENSITY < count) {
        const U32 table = make_label();
        unpin();
        /* No other test reads the selector on this path, but its variable
         * may be read again. */
        const U32 own = physical(selector.base);
        const Ref index = variable_register(own) ? fresh(0, NO_REGISTER) : own;
        const Ref start = fresh(0, NO_REGISTER);
        Operand first = immediate(0ull - row[0].value, type);
        const U32 i = written(index), t = written(start), width = register_width(type);
        if (i != own) move_reg(i, own, width);
        if (row[0].value) {
            if (sign_extended_32(first.bits) || width == 4u)
                alu_place_imm(ALU_ADD, width, direct(i), (I32)(U32)first.bits);
            else {
                move_imm(t, first.bits);
                alu_reg_place(ALU_ADD, width, i, direct(t));
            }
        }
        alu_place_imm(ALU_CMP, width, direct(i), (I32)range);
        jump_if(CC_A, fallback);
        lea(t,
            (Memory){
                .base = NO_REGISTER, .index = NO_REGISTER, .reference = REF_LABEL, .symbol = table},
            8);
        load_place(
            i,
            (Place){.memory = {.base = (U8)t, .index = (U8)i, .scale = 4, .reference = REF_NONE}},
            4, 1, 8);
        alu_place_reg(ALU_ADD, 8, direct(i), t);
        op_place(0xff, 4, direct(i)); /* jmp */
        release_ref(index);
        release_ref(start);
        bind_label(table);
        U32 at = 0;
        for (U32 k = 0; k <= (U32)range; k++) {
            const int hit = row[at].value - row[0].value == k;
            table_entry(hit ? row[at].label : fallback, k);
            at += (U32)hit;
        }
        reachable = 0;
        return;
    }
    const U32 half = count / 2u, below = make_label();
    jump_if(compare_integers('<', type, selector, immediate(row[half].value, type)), below);
    search_cases(row + half, count - half, selector, fallback);
    bind_label(below);
    search_cases(row, half, selector, fallback);
}
static void switch_statement(const Node *n) {
    const U32 leave = make_label();
    Operand selector = value_as(n->a, n->ty, NO_REGISTER);
    U32 count = 0;
    for (U32 id = n->c; id && count < LIM_CASES; id = ast[id].c)
        cases[count++] = (Case){atom_value(ast + id), ast[id].op};
    unpin();
    load(&selector, NO_REGISTER);
    /* Named as a plain register, the selector survives each comparison. */
    const Operand fixed = in_register(physical(selector.base), n->ty);
    search_cases(cases, count, fixed, n->op ? n->op : leave);
    release(&selector);
    end_expression();
    open_control(leave, 0);
    statements(n->b);
    --ncontrols;
    bind_label(leave);
}
static void transfer_words(const Node *n) {
    static const char *const instruction[] = {"\xf3\xa4", "\xf3\xaa", "\xf3\x66\xab", "\xf3\xab",
                                              "\xf3\x48\xab"};
    Operand target = value(n->a, NO_REGISTER), origin = value(n->b, NO_REGISTER);
    Operand count = value(n->c, NO_REGISTER);
    own_at(&target, RDI);
    own_at(&origin, n->value ? RSI : RAX);
    own_at(&count, RCX);
    if (n->value) {
        /* rep movsb, which the processor widens by itself */
        if (n->op > 1u) shift_imm(4, 8, direct(RCX), n->op == 8u ? 3u : n->op == 4u ? 2u : 1u);
        op_bytes(instruction[0], 2);
    } else {
        const U32 form = n->op == 8u ? 4u : n->op == 4u ? 3u : n->op;
        op_bytes(instruction[form], form == 2u || form == 4u ? 3u : 2u);
    }
    release(&target);
    release(&origin);
    release(&count);
}
static void statement(U32 id) {
    const Node *n = ast + id;
    /* Only a label makes code after a jump reachable again. */
    if (!reachable && n->kind != S_LABEL && n->kind != S_IF && n->kind != S_WHILE &&
        n->kind != S_DO && n->kind != S_SWITCH)
        return;
    begin_statement(n->site);
    switch (n->kind) {
    case S_EXPRESSION: effect(n->a); break;
    case S_INITIALIZE: initialize(n->value, n->a); break;
    case S_BOUNDS: evaluate_bounds(n->b, n->c, 0); break;
    case S_ALLOCATE: allocate_dynamic(locals + n->value); break;
    case S_RELEASE: release_stack(n->value); break;
    case S_IF: {
        const U32 other = make_label(), done = make_label();
        statement_branch(n->a, 0, other);
        statements(n->b);
        if (n->c) jump(done);
        bind_label(other);
        statements(n->c);
        if (n->c) bind_label(done);
        return;
    }
    case S_WHILE:
    case S_DO: loop(n); return;
    case S_SWITCH: switch_statement(n); return;
    case S_LABEL: bind_backward_label(n->value); return;
    case S_GOTO:
        release_stack(n->c);
        jump(n->value);
        return;
    case S_TRANSFER: transfer_words(n); break;
    case S_BREAK: jump(break_labels[ncontrols]); return;
    case S_CONTINUE: jump(continue_labels[ncontrols]); return;
    case S_RETURN:
        if (n->a) leave_with(value_as(n->a, return_type, RAX));
        end_expression();
        jump(epilogue);
        return;
    default: fail(n->site, "unknown statement"); return;
    }
    end_expression();
}
static void statements(U32 first) {
    for (U32 id = first; id && !errmsg; id = ast[id].next) statement(id);
}
/* Returns the size of what it pushed, in the first slots of a frame. */
static U32 save_registers(void) {
    U32 bytes = 0;
    for (U32 reg = 0; reg < 16u; reg++) {
        if (!(shape.saved >> reg & 1u)) continue;
        push_reg(reg);
        bytes += 8u;
    }
    return bytes;
}
static void restore_registers(void) {
    U32 offset = 0;
    for (U32 i = 0; i < 16u; i++) {
        const U32 reg = frame_pointer ? i : 15u - i;
        if (!(shape.saved >> reg & 1u)) continue;
        if (frame_pointer) {
            const Operand slot = frame_object(offset -= 8u, TY_ULONG);
            load_place(reg, place_of(&slot), 8, 0, 8);
        } else
            pop_reg(reg);
    }
}
/* Moves the stack pointer by a distance that is known only later. The
 * short form is for less than 128 bytes. */
typedef struct {
    U32 near, far, at;
} StackMove;
static StackMove move_stack(U32 field) {
    StackMove m = {.near = optional_bytes(4), .at = code.n + 3u};
    op_place_imm(0x83 | WIDE, field, direct(RSP), 0, 1);
    m.far = optional_bytes(7);
    op_place_imm(0x81 | WIDE, field, direct(RSP), 128, 4);
    return m;
}
static void settle_move(StackMove m, U32 distance) {
    if (!distance || distance > 127u) drop_optional(m.near);
    if (distance <= 127u) drop_optional(m.far);
    code.p[m.at] = (U8)distance;
    write32(code.p + m.at + 4u, distance);
}
void generate_function(Fn *f, U32 body) {
    const Signature *signature =
        signatures + (f->entry_signature ? f->entry_signature : f->signature) - SIGNATURE_BASE;
    pos = f->name;
    U8 arrivals[LIM_ARGS + 1u];
    const int from_stack = arrival_registers(f, signature, arrivals);
    allocate_locals(body, f->nparam, arrivals, from_stack);
    if (errmsg) return;
    begin_text(nlabels);
    const U32 start = f->start = code.n;
    epilogue = make_label();
    ncontrols = outgoing_bytes = 0;
    return_type = f->ty;
    if (frame_pointer) op_bytes("\x55\x48\x89\xe5", 4); /* push rbp; mov rbp, rsp */
    const U32 pushed = save_registers();
    const StackMove reserve = move_stack(5);
    begin_temporaries();
    begin_statement(0);
    receive_parameters(f, signature);
    begin_temporaries();
    statements(body);
    if (reachable && main_name(f->name)) move_imm(RAX, 0);
    bind_label(epilogue);
    if (frame_pointer) {
        restore_registers();
        op_bytes("\xc9\xc3", 2); /* leave; ret */
        settle_move(reserve, (U32)layout_align(frame_limit + outgoing_bytes, 16) - pushed);
    } else {
        /* The return address and the saved registers count toward the
         * alignment that a call or an aligned object needs. */
        const U32 above = pushed + 8u;
        const U32 below =
            frame_limit || shape.calls ? (U32)layout_align(frame_limit + above, 16) - above : 0;
        settle_move(reserve, below);
        settle_move(move_stack(0), below);
        restore_registers();
        op_bytes("\xc3", 1);
        if (outgoing_bytes > shape.arguments) fail(f->name, "stack arguments overlap the frame");
    }
    if (errmsg) return;
    finish_text(start);
    f->code_end = code.n;
}
