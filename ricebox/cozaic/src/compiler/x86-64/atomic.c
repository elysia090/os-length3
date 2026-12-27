#include "atomic.h"
#include "call.h"
#include "integer.h"
#include "known.h"
#include "lower.h"

enum { SEQUENTIALLY_CONSISTENT = 5 };

int atomic_lock_free(U32 type) {
    const U64 size = object_size(type);
    return size <= 8u && size && !(size & (size - 1u)) && object_alignment(type) >= size;
}
static U32 bits_type(U32 type) {
    const U64 size = object_size(type);
    return size == 1u ? TY_U8 : size == 2u ? TY_U16 : size == 4u ? TY_UINT : TY_ULONG;
}
static U32 integer_opcode(U32 opcode, U32 width) {
    return width == 1u   ? (opcode - 1u) | BYTE_REG | BYTE_PLACE
           : width == 2u ? opcode | PREFIX_66
           : width == 8u ? opcode | WIDE
                         : opcode;
}
static Operand in_frame(Operand value) {
    if (value.kind == O_MEMORY && value.base == REF_FRAME && value.index == NO_REF) return value;
    const Operand object = temporary_object(value.type);
    store(object, value);
    return object;
}
/* A value of any type as the integer with the same bytes, and back. */
static Operand as_bits(Operand value) {
    const U32 type = value.type;
    if (vector_type(type) || object_type(type)) value = in_frame(value);
    value.type = bits_type(type);
    return value;
}
static Operand from_bits(Operand bits, U32 type) {
    if (vector_type(type) || object_type(type)) {
        bits = in_frame(bits);
        bits.type = type;
        return bits;
    }
    bits.type = type;
    bits.dirty = 1;
    return bits;
}
static Operand size_argument(U32 type) { return immediate(object_size(type), TY_ULONG); }
static Operand order_argument(void) { return immediate(SEQUENTIALLY_CONSISTENT, TY_INT); }
Operand atomic_load(Operand object) {
    const U32 type = object.type;
    if (atomic_lock_free(type)) {
        object.type = bits_type(type);
        object.flags |= QUAL_ATOMIC;
        own(&object, NO_REGISTER);
        forget_known(); /* later reads must not come from before this one */
        object = from_bits(object, type);
        object.dirty = object_bytes(type) < 4u;
        return object;
    }
    const Operand result = temporary_object(type);
    Operand arguments[] = {size_argument(type), address_of_object(object, TY_ULONG),
                           address_of_object(result, TY_ULONG), order_argument()};
    (void)call_runtime(RUNTIME_ATOMIC_LOAD, TY_VOID, arguments, 4);
    return result;
}
Operand atomic_exchange(Operand object, Operand value) {
    const U32 type = object.type;
    if (atomic_lock_free(type)) {
        value = as_bits(value);
        own(&value, NO_REGISTER);
        unpin();
        const U32 reg = physical(value.base);
        op_place(integer_opcode(0x87, object_bytes(value.type)), reg, place_of(&object));
        release(&object);
        return from_bits(value, type);
    }
    value = in_frame(value);
    const Operand result = temporary_object(type);
    Operand arguments[] = {size_argument(type), address_of_object(object, TY_ULONG),
                           address_of_object(value, TY_ULONG), address_of_object(result, TY_ULONG),
                           order_argument()};
    (void)call_runtime(RUNTIME_ATOMIC_EXCHANGE, TY_VOID, arguments, 5);
    return result;
}
void atomic_store(Operand object, Operand value) {
    const U32 type = object.type;
    if (atomic_lock_free(type)) {
        Operand old = atomic_exchange(object, value);
        release(&old);
        return;
    }
    value = in_frame(value);
    Operand arguments[] = {size_argument(type), address_of_object(object, TY_ULONG),
                           address_of_object(value, TY_ULONG), order_argument()};
    (void)call_runtime(RUNTIME_ATOMIC_STORE, TY_VOID, arguments, 4);
}
Operand atomic_compare(Operand object, Operand expected, Operand desired) {
    const U32 type = object.type;
    if (!atomic_lock_free(type)) {
        desired = in_frame(desired);
        Operand arguments[] = {size_argument(type),
                               address_of_object(object, TY_ULONG),
                               address_of_object(expected, TY_ULONG),
                               address_of_object(desired, TY_ULONG),
                               order_argument(),
                               order_argument()};
        Operand equal = call_runtime(RUNTIME_ATOMIC_COMPARE, TY_INT, arguments, 6);
        equal.type = TY_BOOL;
        equal.dirty = 1;
        return equal;
    }
    const U32 width = object_bytes(bits_type(type)), equal = make_label();
    desired = as_bits(desired);
    unpin();
    const Ref result = claim(0, RAX);
    load(&desired, NO_REGISTER);
    const U32 reg = physical(desired.base);
    const Place at = place_of(&object), old = place_of(&expected);
    load_place(written(result), old, width, 0, 4);
    op_place(integer_opcode(0x0fb1, width) | LOCKED, reg, at);
    jump_if(CC_E, equal);
    store_place(old, RAX, width);
    bind_label(equal);
    release(&desired);
    release(&object);
    release(&expected);
    release_ref(result);
    return flag_value(CC_E, TY_BOOL, RAX);
}
Operand atomic_update(U32 op, U32 common, Operand object, Operand right, int previous) {
    const U32 type = object.type;
    const int integers = !vector_type(type) && !object_type(type) && type != TY_BOOL &&
                         !vector_type(common) && !object_type(common);
    if (integers && atomic_lock_free(type) && (op == '+' || op == '-')) {
        const U32 width = object_bytes(type);
        convert_integer(&right, bits_type(type), NO_REGISTER);
        if (op == '-') right = integer_unary('-', right.type, right, NO_REGISTER);
        own(&right, NO_REGISTER);
        Operand delta = immediate(0, TY_INT);
        if (!previous) {
            unpin();
            const U32 from = physical(right.base);
            const Ref copy = fresh(0, NO_REGISTER);
            move_reg(written(copy), from, 8);
            delta = in_register(copy, right.type);
        }
        unpin();
        const U32 reg = physical(right.base);
        op_place(integer_opcode(0x0fc1, width) | LOCKED, reg, place_of(&object));
        release(&object);
        if (!previous) {
            const U32 bits = right.type;
            right = integer_operation('+', bits, right, delta, NO_REGISTER);
        }
        return from_bits(right, type);
    }
    /* Everything the loop reads lives in the frame, so each attempt
     * starts from the same state. */
    const Operand address = in_frame(address_of_object(object, TY_ULONG));
    if (right.kind != O_IMM) right = in_frame(right);
    Operand before = in_frame(atomic_load(dereferenced(address, type, 0)));
    const Operand after = temporary_object(type);
    const U32 retry = make_label();
    save_temporaries();
    bind_backward_label(retry);
    const Operand value =
        operate(op, common, convert(before, common, NO_REGISTER), right, NO_REGISTER);
    store(after, convert(value, type, NO_REGISTER));
    Operand equal = atomic_compare(dereferenced(address, type, 0), before, after);
    jump_if(test_value(&equal) ^ 1u, retry);
    return previous ? before : after;
}
