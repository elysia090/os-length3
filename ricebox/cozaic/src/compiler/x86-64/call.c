#include "call.h"
#include "known.h"
#include "allocate.h"
#include "real.h"
#include "../scope.h"
#include "../token.h"

const RuntimeName runtime_names[RUNTIME_SYMBOLS] = {
#define RUNTIME_NAME(name)                                                                         \
    { (const U8 *)#name, sizeof #name }
    RUNTIME_NAME(__tls_get_addr),
    RUNTIME_NAME(__mulsc3),
    RUNTIME_NAME(__muldc3),
    RUNTIME_NAME(__mulxc3),
    RUNTIME_NAME(__divsc3),
    RUNTIME_NAME(__divdc3),
    RUNTIME_NAME(__divxc3),
    RUNTIME_NAME(__atomic_load),
    RUNTIME_NAME(__atomic_store),
    RUNTIME_NAME(__atomic_exchange),
    RUNTIME_NAME(__atomic_compare_exchange)
#undef RUNTIME_NAME
};
_Static_assert(RUNTIME_SYMBOLS <= 32, "runtime symbol use fits one word");
U32 tls_model, runtime_called, outgoing_bytes;

static const U8 argument_registers[ABI_GP_ARGS] = {RDI, RSI, RDX, RCX, R8, R9};
static const U8 result_registers[ABI_LANES] = {RAX, RDX};
/* A register save area holds the integer registers, then the vector ones. */
enum { SAVED_GP_END = 8 * ABI_GP_ARGS, SAVED_SSE_END = SAVED_GP_END + 16 * ABI_SSE_ARGS };
static AbiArguments named; /* registers and stack taken by the named parameters */
static U32 register_save_area, return_buffer;

static Operand stack_object(U32 base, U32 offset, U32 type) {
    Operand o = frame_object(offset, type);
    if (base == RSP) o.base = RSP;
    return o;
}
/* Load a record or complex value into its one or two registers. */
static void load_lanes(Operand *o, const AbiType *shape, const U8 *general, U32 first_gp,
                       U32 first_sse, Ref lanes[ABI_LANES]) {
    const U32 tail = shape->width % 8u;
    if (tail & (tail - 1u)) {
        /* The bytes after an odd-sized object may not exist. */
        const Operand whole = frame_object(frame_space(16, 8), o->type);
        copy_object(whole, *o, shape->width);
        *o = whole;
    }
    for (U32 i = 0; i < ABI_LANES; i++) {
        lanes[i] = NO_REF;
        if (shape->lane[i] == ABI_EMPTY) continue;
        const U32 index = lane_register(shape, i, first_gp, first_sse);
        const int vector = shape->lane[i] == ABI_SSE;
        lanes[i] = claim(vector, vector ? index : general[index]);
    }
    for (U32 i = 0; i < ABI_LANES; i++) {
        if (lanes[i] == NO_REF) continue;
        const U32 left = shape->width - 8u * i;
        const U32 width = left >= 8u || (left & (left - 1u)) ? 8u : left;
        const Operand part = component(o, 8u * i, TY_ULONG);
        const U32 reg = written(lanes[i]);
        if (shape->lane[i] == ABI_SSE)
            xmm_load(reg, place_of(&part), width);
        else
            load_place(reg, place_of(&part), width, 0, 4);
    }
    release(o);
}
static Operand collect_result(U32 type, const AbiType *shape) {
    unpin();
    if (type == TY_VOID) return (Operand){.type = type, .base = NO_REF, .index = NO_REF};
    if (shape->lane[0] == ABI_X87 || shape->lane[0] == ABI_COMPLEX_X87) {
        const Operand object = temporary_object(type);
        for (U32 i = 0; i < shape->width / 16u; i++) {
            const Operand part = component(&object, 16u * i, TY_LDOUBLE);
            pop_x87(&part);
        }
        return object;
    }
    if (!object_type(type)) {
        const int vector = vector_type(type);
        const Ref ref = claim(vector, vector ? 0 : RAX);
        (void)written(ref);
        Operand o = in_register(ref, type);
        o.dirty = !vector && object_bytes(type) < 8u;
        return o;
    }
    Operand object = frame_object(frame_space(16, 8), type);
    for (U32 i = 0; i < ABI_LANES; i++) {
        if (shape->lane[i] == ABI_EMPTY) continue;
        const U32 index = lane_register(shape, i, 0, 0);
        const Operand part = component(&object, 8u * i, TY_ULONG);
        if (shape->lane[i] == ABI_SSE)
            xmm_store(place_of(&part), index, 8);
        else
            store_place(place_of(&part), result_registers[index], 8);
    }
    return object;
}
static void pass_on_stack(Operand argument, const AbiArgument *where) {
    const U32 type = argument.type;
    unpin();
    if (object_type(type)) {
        copy_object(stack_object(RSP, where->offset, type), argument, where->type.width);
        return;
    }
    canonical(&argument);
    if (!vector_type(type) && object_bytes(type) < 8u) {
        /* The slot is eight bytes; its upper half means nothing. */
        load(&argument, NO_REGISTER);
        argument.type = TY_ULONG;
    }
    store(stack_object(RSP, where->offset, argument.type), argument);
}
U32 argument_type(const Node *call, U32 argument, U32 index) {
    const Signature *signature = signatures + call->c - SIGNATURE_BASE;
    return index < signature->count && signature->style != SIG_UNPROTOTYPED
               ? signature_params(signature)[index]
               : default_argument_type(value_type(argument));
}
static void emit_call(const Callee *callee, Operand *pointer) {
    if (callee->kind == CALL_POINTER) {
        op_place(0xff, 2, place_of(pointer));
        release(pointer);
        return;
    }
    known_call();
    put(&code, 0xe8);
    if (callee->kind == CALL_RUNTIME) {
        runtime_called = 1;
        relocation(REF_RUNTIME_CALL, callee->symbol, 0u - 4u);
        return;
    }
    Fn *target = fn + callee->symbol;
    target->used = 1;
    relocation(target->definition == FN_LOCAL_DEF ? REF_LOCAL_CALL : REL_PLT32, callee->symbol,
               0u - 4u);
}
Operand call(Callee callee, U32 result, Operand *arguments, U32 count, int counts_vectors) {
    const AbiType returned = classify_abi(result);
    const int hidden = returned.lane[0] == ABI_MEMORY;
    AbiArgument where[LIM_ARGS + 1u];
    AbiArguments state = {.gp_used = (U32)hidden, .stack_alignment = 16};
    if (count > LIM_ARGS) fail(tok[pos].offset, "too many arguments");
    if (errmsg) return immediate(0, TY_INT);
    for (U32 i = 0; i < count; i++) where[i] = assign_argument(&state, arguments[i].type);
    /* The argument area is part of the fixed frame, unless something
     * else moves the stack pointer or needs more alignment. */
    const int apart = state.stack_bytes && (shape.dynamic || state.stack_alignment > 16u);
    Operand saved_stack = immediate(0, TY_INT);
    if (apart) {
        saved_stack = temporary_object(TY_ULONG);
        store_place(place_of(&saved_stack), RSP, 8);
        alu_place_imm(ALU_SUB, 8, direct(RSP), (I32)layout_align(state.stack_bytes, 16));
        alu_place_imm(ALU_AND, 8, direct(RSP), -(I32)state.stack_alignment);
    } else if (state.stack_bytes > outgoing_bytes)
        outgoing_bytes = state.stack_bytes;
    for (U32 i = 0; i < count; i++)
        if (where[i].on_stack) pass_on_stack(arguments[i], where + i);
    unpin();
    /* From here on every register that receives an argument stays put. */
    Operand buffer = immediate(0, TY_INT);
    Ref held[ABI_GP_ARGS + ABI_SSE_ARGS];
    U32 nheld = 0;
    if (hidden) {
        buffer = temporary_object(result);
        const Ref ref = claim(0, RDI);
        lea(written(ref), place_of(&buffer).memory, 8);
        held[nheld++] = ref;
    }
    for (U32 i = 0; i < count; i++) {
        Operand *o = arguments + i;
        const AbiArgument *at = where + i;
        if (at->on_stack) continue;
        if (object_type(o->type)) {
            Ref lanes[ABI_LANES];
            load_lanes(o, &at->type, argument_registers, at->first_gp, at->first_sse, lanes);
            for (U32 lane = 0; lane < ABI_LANES; lane++)
                if (lanes[lane] != NO_REF) held[nheld++] = lanes[lane];
            continue;
        }
        const U32 reg = vector_type(o->type) ? at->first_sse : argument_registers[at->first_gp];
        canonical_at(o, reg);
        held[nheld++] = o->base;
    }
    /* No variable in r10 or r11 is needed any more, so the address can
     * use one while rax carries the number of vector registers. */
    Operand pointer = callee.pointer;
    if (callee.kind == CALL_POINTER && !(pointer.kind == O_REG && !temporary(pointer.base)) &&
        !(pointer.kind == O_MEMORY && !uses_temporary(&pointer))) {
        load_into(R11, &pointer);
        pointer = in_register(R11, TY_ULONG);
    }
    save_temporaries();
    if (counts_vectors) move_imm(RAX, state.sse_used);
    emit_call(&callee, &pointer);
    for (U32 i = 0; i < nheld; i++) release_ref(held[i]);
    if (apart) load_place(RSP, place_of(&saved_stack), 8, 0, 8);
    return hidden ? buffer : collect_result(result, &returned);
}
Operand call_runtime(U32 symbol, U32 result, Operand *arguments, U32 count) {
    return call((Callee){.kind = CALL_RUNTIME, .symbol = symbol}, result, arguments, count, 0);
}
Operand function_address(U32 symbol) {
    Operand o = frame_object(0, TY_ULONG);
    fn[symbol].used = 1;
    o.base = NO_REF;
    o.symbol = symbol;
    o.reference = REF_FUNCTION_ADDRESS;
    if (fn[symbol].definition == FN_LOCAL_DEF) return address_of_object(o, TY_ULONG);
    own(&o, NO_REGISTER); /* from the global offset table, in the form a linker can relax */
    return o;
}
/* The linker recognizes these exact sequences and rewrites them for a
 * cheaper model where it can. */
Operand thread_local_address(U32 symbol) {
    data[symbol].used = 1;
    unpin();
    if (tls_model <= COZAIC_TLS_LOCAL_DYNAMIC) {
        const int global = tls_model == COZAIC_TLS_GLOBAL_DYNAMIC;
        save_temporaries();
        op_bytes(global ? "\x66\x48\x8d\x3d" : "\x48\x8d\x3d", global ? 4 : 3);
        relocation(global ? REL_TLSGD : REL_TLSLD, symbol, 0u - 4u);
        op_bytes(global ? "\x66\x66\x48\xe8" : "\xe8", global ? 4 : 1);
        relocation(REF_RUNTIME_CALL, RUNTIME_TLS, 0u - 4u);
        runtime_called = 1;
        if (!global) {
            op_bytes("\x48\x05", 2); /* add rax, imm32 */
            relocation(REL_DTPOFF32, symbol, 0);
        }
        unpin();
        const Ref ref = claim(0, RAX);
        (void)written(ref);
        return in_register(ref, TY_ULONG);
    }
    const Ref ref = fresh(0, NO_REGISTER);
    const U32 reg = written(ref);
    const Place thread = {
        .memory = {.base = NO_REGISTER, .index = NO_REGISTER, .reference = REF_NONE}};
    if (tls_model == COZAIC_TLS_INITIAL_EXEC) {
        op_place(0x8b | WIDE, reg,
                 (Place){.memory = {.base = NO_REGISTER,
                                    .index = NO_REGISTER,
                                    .reference = REL_GOTTPOFF,
                                    .symbol = symbol}});
        put(&code, 0x64); /* fs: */
        op_place(0x03 | WIDE, reg, thread);
    } else {
        put(&code, 0x64);
        op_place(0x8b | WIDE, reg, thread);
        op_bytes(reg >= R8 ? "\x49\x81" : "\x48\x81", 2); /* add reg, imm32 */
        put(&code, 0xc0u | (reg & 7u));
        relocation(REL_TPOFF32, symbol, 0);
    }
    return in_register(ref, TY_ULONG);
}

/* Every incoming register is either a temporary or saved here, and a
 * variable's own register is neither, so no order can overwrite one. */
static void receive(Local *local, U32 carrier, const AbiArgument *arg) {
    const U32 type = local->ty, width = object_bytes(type);
    const int home = local->reg != NO_HOME;
    const int narrowed = type == TY_FLOAT && carrier == TY_DOUBLE;
    if (arg->on_stack) {
        Operand slot = frame_object(16u + arg->offset, narrowed ? TY_DOUBLE : type);
        if (narrowed)
            slot = real_to_real(slot, TY_FLOAT, 7);
        else if (!home) {
            local->home = 16u + arg->offset;
            return;
        }
        if (!home) local->home = frame_space(4, 4);
        store(home ? in_register(local->reg, type) : frame_object(local->home, type), slot);
        return;
    }
    if (object_type(type)) {
        local->home = frame_space(layout_align(arg->type.width, 8),
                                  arg->type.alignment < 8u ? 8u : arg->type.alignment);
        for (U32 i = 0; i < ABI_LANES; i++) {
            const U32 index = lane_register(&arg->type, i, arg->first_gp, arg->first_sse);
            const Operand part = frame_object(local->home + 8u * i, TY_ULONG);
            if (arg->type.lane[i] == ABI_SSE)
                xmm_store(place_of(&part), index, 8);
            else if (arg->type.lane[i] == ABI_INTEGER)
                store_place(place_of(&part), argument_registers[index], 8);
        }
        return;
    }
    if (!home) local->home = frame_space(width, object_alignment(type));
    const Operand object = frame_object(local->home, type);
    if (vector_type(type)) {
        const U32 from = arg->first_sse, to = home ? local->reg & 15u : from;
        if (narrowed)
            op_place(0x0f5a | PREFIX_F2, to, direct(from));
        else if (home)
            xmm_load(to, direct(from), width);
        if (!home) xmm_store(place_of(&object), to, width);
        return;
    }
    const U32 from = argument_registers[arg->first_gp];
    if (local->reg == from && width >= 4u) return;
    if (home) {
        load_place(local->reg, direct(from), width, signed_narrow(type), 4);
        if (width >= 4u) learn_copy(local->reg, from, width);
    } else {
        const Place at = place_of(&object);
        store_place(at, from, width);
        learn_store(from, &at, width);
    }
}
static void save_variadic_registers(void) {
    register_save_area = frame_space(SAVED_SSE_END, 16);
    for (U32 i = named.gp_used; i < ABI_GP_ARGS; i++) {
        const Operand slot = frame_object(register_save_area + 8u * i, TY_ULONG);
        store_place(place_of(&slot), argument_registers[i], 8);
    }
    if (named.sse_used == ABI_SSE_ARGS) return;
    /* al bounds the number of vector registers in use. */
    const U32 none = make_label();
    alu_place_imm(ALU_CMP, 1, direct(RAX), 0);
    jump_if(CC_E, none);
    for (U32 i = named.sse_used; i < ABI_SSE_ARGS; i++) {
        const Operand slot = frame_object(register_save_area + SAVED_GP_END + 16u * i, TY_LDOUBLE);
        op_place(0x0f29, i, place_of(&slot)); /* movaps */
    }
    bind_label(none);
}
/* Where the parameters are when the function begins. */
static const U16 *place_parameters(const Fn *f, const Signature *signature, AbiArgument *where) {
    const AbiType result = classify_abi(f->ty);
    const U16 *carriers = f->entry_signature ? signature_params(signature) : 0;
    named = (AbiArguments){.gp_used = (U32)(result.lane[0] == ABI_MEMORY), .stack_alignment = 16};
    for (U32 i = 0; i < f->nparam && !errmsg; i++)
        where[i] = assign_argument(&named, carriers ? carriers[i] : locals[i].ty);
    return carriers;
}
/* Returns whether the caller's stack holds some of them. */
int arrival_registers(const Fn *f, const Signature *signature, U8 *registers) {
    AbiArgument where[LIM_ARGS + 1u];
    (void)place_parameters(f, signature, where);
    for (U32 i = 0; i < f->nparam && !errmsg; i++)
        registers[i] =
            !where[i].on_stack && !object_type(locals[i].ty) && !vector_type(locals[i].ty)
                ? argument_registers[where[i].first_gp]
                : NO_HOME;
    return named.stack_bytes || signature->style == SIG_VARIADIC;
}
void receive_parameters(const Fn *f, const Signature *signature) {
    AbiArgument where[LIM_ARGS + 1u];
    const U16 *carriers = place_parameters(f, signature, where);
    if (classify_abi(f->ty).lane[0] == ABI_MEMORY) {
        return_buffer = frame_space(8, 8);
        const Operand slot = frame_object(return_buffer, TY_ULONG);
        store_place(place_of(&slot), RDI, 8);
    }
    if (errmsg) return;
    if (signature->style == SIG_VARIADIC) save_variadic_registers();
    /* Registers first: reading the stack may need a temporary. */
    for (int on_stack = 0; on_stack < 2; on_stack++)
        for (U32 i = 0; i < f->nparam; i++)
            if (where[i].on_stack == on_stack && locals[i].weight > 1u)
                receive(locals + i, carriers ? carriers[i] : locals[i].ty, where + i);
}
void leave_with(Operand value) {
    const U32 type = value.type;
    const AbiType result = classify_abi(type);
    unpin();
    if (type == TY_VOID) {
        release(&value);
        return;
    }
    if (result.lane[0] == ABI_MEMORY) {
        const Operand slot = frame_object(return_buffer, TY_ULONG);
        copy_object(dereferenced(slot, type, 0), value, result.width);
        load_place(RAX, place_of(&slot), 8, 0, 8);
    } else if (result.lane[0] == ABI_COMPLEX_X87) {
        const Operand imaginary = component(&value, 16, TY_LDOUBLE),
                      real = component(&value, 0, TY_LDOUBLE);
        push_x87(&imaginary);
        push_x87(&real);
        release(&value);
    } else if (result.lane[0] == ABI_X87) {
        /* Also of a record around one long double. */
        const Operand real = component(&value, 0, TY_LDOUBLE);
        push_x87(&real);
        release(&value);
    } else if (object_type(type)) {
        Ref lanes[ABI_LANES];
        load_lanes(&value, &result, result_registers, 0, 0, lanes);
        for (U32 i = 0; i < ABI_LANES; i++)
            if (lanes[i] != NO_REF) release_ref(lanes[i]);
    } else {
        own_at(&value, vector_type(type) ? 0 : RAX);
        release(&value);
    }
}

/* A va_list record: offsets of the next saved integer and vector
 * register, then the next stack argument and the save area. */
static Operand list_field(const Operand *list, U32 offset, U32 type) {
    return component(list, offset, type);
}
void start_variadic(Operand list) {
    unpin();
    list = dereferenced(list, TY_ULONG, 0);
    const Ref scratch = fresh(0, NO_REGISTER);
    const U32 reg = written(scratch);
    const Operand gp = list_field(&list, 0, TY_UINT), sse = list_field(&list, 4, TY_UINT),
                  stack = list_field(&list, 8, TY_ULONG), area = list_field(&list, 16, TY_ULONG),
                  first = frame_object(16u + named.stack_bytes, TY_ULONG),
                  registers = frame_object(register_save_area, TY_ULONG);
    store_imm(place_of(&gp), 8u * named.gp_used, 4);
    store_imm(place_of(&sse), SAVED_GP_END + 16u * named.sse_used, 4);
    lea(reg, place_of(&first).memory, 8);
    store_place(place_of(&stack), reg, 8);
    lea(reg, place_of(&registers).memory, 8);
    store_place(place_of(&area), reg, 8);
    release_ref(scratch);
    release(&list);
}
Operand next_variadic(Operand list, U32 type) {
    const AbiType kind = classify_abi(type);
    const U32 overflow = make_label(), done = make_label();
    const int lanes = object_type(type);
    unpin();
    list = dereferenced(list, TY_ULONG, 0);
    const Operand gp = list_field(&list, 0, TY_UINT), sse = list_field(&list, 4, TY_UINT),
                  stack = list_field(&list, 8, TY_ULONG), area = list_field(&list, 16, TY_ULONG);
    /* Every register is chosen before the first branch. */
    const Ref result = fresh(0, NO_REGISTER), one = fresh(0, NO_REGISTER),
              two = fresh(0, NO_REGISTER), three = fresh(0, NO_REGISTER);
    const U32 at = written(result), gp_offset = written(one), sse_offset = written(two),
              word = written(three);
    (void)place_of(&list);
    if (kind.gp_count + kind.sse_count) {
        if (kind.gp_count) {
            load_place(gp_offset, place_of(&gp), 4, 0, 4);
            alu_place_imm(ALU_CMP, 4, direct(gp_offset), (I32)(SAVED_GP_END - 8u * kind.gp_count));
            jump_if(CC_A, overflow);
        }
        if (kind.sse_count) {
            load_place(sse_offset, place_of(&sse), 4, 0, 4);
            alu_place_imm(ALU_CMP, 4, direct(sse_offset),
                          (I32)(SAVED_SSE_END - 16u * kind.sse_count));
            jump_if(CC_A, overflow);
        }
        load_place(at, place_of(&area), 8, 0, 8);
        if (kind.gp_count) alu_place_imm(ALU_ADD, 4, place_of(&gp), (I32)(8u * kind.gp_count));
        if (kind.sse_count) alu_place_imm(ALU_ADD, 4, place_of(&sse), (I32)(16u * kind.sse_count));
        if (lanes) {
            /* Gather the registers of one value into an object. */
            const Operand object = frame_object(frame_space(16, 8), type);
            for (U32 i = 0; i < ABI_LANES; i++) {
                if (kind.lane[i] == ABI_EMPTY) continue;
                const int vector = kind.lane[i] == ABI_SSE;
                const U32 index = lane_register(&kind, i, 0, 0);
                const Memory from = {.base = (U8)at,
                                     .index = (U8)(vector ? sse_offset : gp_offset),
                                     .scale = 1,
                                     .reference = REF_NONE,
                                     .disp = (I32)((vector ? 16u : 8u) * index)};
                const Operand part = component(&object, 8u * i, TY_ULONG);
                load_place(word, (Place){.memory = from}, 8, 0, 8);
                store_place(place_of(&part), word, 8);
            }
            lea(at, place_of(&object).memory, 8);
        } else
            alu_place_reg(ALU_ADD, 8, direct(at), kind.gp_count ? gp_offset : sse_offset);
        jump(done);
        bind_label(overflow);
    }
    load_place(at, place_of(&stack), 8, 0, 8);
    if (kind.alignment > 8u) {
        alu_place_imm(ALU_ADD, 8, direct(at), (I32)kind.alignment - 1);
        alu_place_imm(ALU_AND, 8, direct(at), -(I32)kind.alignment);
    }
    lea(word,
        (Memory){.base = (U8)at,
                 .index = NO_REGISTER,
                 .reference = REF_NONE,
                 .disp = (I32)layout_align(kind.width, 8)},
        8);
    store_place(place_of(&stack), word, 8);
    bind_label(done);
    release_ref(one);
    release_ref(two);
    release_ref(three);
    release(&list);
    return dereferenced(in_register(result, TY_ULONG), type, 0);
}
