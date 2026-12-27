#include "old.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "elf/object.h"
#include "symbol.h"
#include "expression.h"
#include "literal.h"
#include "scope.h"
#include "tree.h"
#include "builtin.h"
#include "initializer.h"
#include "statement.h"

Buf compiled_code;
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
U32 tls_model;
U32 runtime_called;
_Static_assert((COZAIC_WIDE_HOST || sizeof(Rel) == 6) && LIM_TOKENS <= TOKEN_INDEX_MAX &&
                   LIM_CODE < (1u << 24),
               "ELF relocation rows fit the bounded symbol and literal identities");
Rel rel[LIM_RELOC];
U32 nr, local_tail;
/* Reserve a whole little-endian field or publish its short prefix.
 * See test/perf/elf.md for the artifact and resident timings. */
inline void write32(U8 *p, U32 x) {
    p[0] = (U8)x;
    p[1] = (U8)(x >> 8);
    p[2] = (U8)(x >> 16);
    p[3] = (U8)(x >> 24);
}
void le16(Buf *b, U32 word) {
    if (b->cap - b->n < 2u) {
        short_field(b, word);
        return;
    }
    U8 *p = b->p + b->n;
    p[0] = (U8)word;
    p[1] = (U8)(word >> 8);
    b->n += 2;
}
void le64(Buf *b, U64 word) {
    if (b->cap - b->n < 8u) {
        short_field(b, word);
        return;
    }
    U8 *p = b->p + b->n;
    write32(p, (U32)word);
    write32(p + 4, (U32)(word >> 32));
    b->n += 8;
}
void op3(Buf *b, U32 a, U32 c, U32 d) {
    const U32 word = (a & 255u) | ((c & 255u) << 8) | (d << 16);
    if (b->cap - b->n < 3u) {
        short_field(b, word);
        return;
    }
    U8 *p = b->p + b->n;
    p[0] = (U8)word;
    p[1] = (U8)(word >> 8);
    p[2] = (U8)(word >> 16);
    b->n += 3;
}
static void word_op(Buf *b, U32 opcode, U32 operands, int wide) {
    if (wide) put(b, 0x48);
    op2(b, opcode, operands);
}
void patch32(Buf *b, U32 where, U32 a) {
    if (errmsg) return;
    if (where > b->n || b->n - where < 4u) {
        fail(0, "invalid internal patch");
        return;
    }
    for (U32 i = 0; i < 4; i++) b->p[where + i] = (U8)(a >> (8u * i));
}
void align(Buf *b, U32 alignment) {
    if (errmsg) return;
    const U32 padding = (0u - b->n) & (alignment - 1u), available = b->cap - b->n;
    const U32 fill = padding < available ? padding : available;
    HOST_FILL(b->p + b->n, 0, fill);
    b->n += fill;
    if (fill != padding) fail(0, "module exceeds output capacity");
}
/* Truth observes the operand's own width, not a common arithmetic type. */
static void complex_test_zero(Buf *, U32);
void test_zero(Buf *b, U32 ty) {
    if (complex_type(ty)) {
        complex_test_zero(b, ty);
        return;
    }
    if (!floating_type(ty)) {
        word_op(b, 0x85, 0xc0, wide_integer(ty) || opaque_pointer(ty) || ty >= TY_DERIVED);
        return;
    }
    if (ty == TY_FLOAT) {
        put(b, 0xa9);
        le32(b, 0x7fffffffu);
    } else if (ty == TY_DOUBLE) {
        op3(b, 0x48, 0x89, 0xc1);
        op3(b, 0x48, 0xd1, 0xe1);
    } else {
        op4(b, 0x0f, 0xb7, 0x48, 8);
        op2(b, 0x81, 0xe1);
        le32(b, 0x7fffu);
        op3(b, 0x48, 0x0b, 0x08);
    }
}
static void push(Body *x, Buf *b, U32 r) {
    put(b, 0x50 + r);
    ++x->sp;
}
static void pop(Body *x, Buf *b, U32 r) {
    if (r >= 8u) put(b, 0x41);
    put(b, 0x58 + (r & 7u));
    if (!x->sp)
        fail(0, "unbalanced internal stack");
    else
        --x->sp;
}
/* Loads and stores observe the declared width. Narrow value loads
 * extend into EAX, and byte register stores select the low registers
 * rather than the legacy high-byte encodings. */
void scalar_store(Buf *b, U32 r, U32 operand, U32 width) {
    if (width == 2u) put(b, 0x66);
    if (width == 8u || r >= 8u || (width == 1u && r >= 4u))
        put(b, 0x40u | (width == 8u ? 8u : 0u) | (r >= 8u ? 4u : 0u));
    op2(b, width == 1u ? 0x88 : 0x89, operand | ((r & 7u) << 3));
}
void accumulator_load(Buf *b, U32 operand, U32 width, int sign) {
    if (width < 4u) {
        op3(b, 0x0f, 0xb5u + width + (sign ? 8u : 0u), operand);
        return;
    }
    if (width == 8u || sign) put(b, 0x48);
    op2(b, sign ? 0x63 : 0x8b, operand);
}
/* A home beyond the sign-extended disp8 range uses disp32. */
static int compact_frame_home(U32 disp) { return disp >= 0u - 128u; }
U32 abi_reg(U32 i) {
    static const U8 regs[] = {7, 6, 2, 1, 8, 9};
    return regs[i];
}
static void boolcc(Buf *b, U32 k) {
    op3(b, 0x0f, k, 0xc0);
    op3(b, 0x0f, 0xb6, 0xc0);
}
static U32 compound(U32 k) {
    switch (k) {
    case T_ADD_EQ: return '+';
    case T_SUB_EQ: return '-';
    case T_MUL_EQ: return '*';
    case T_DIV_EQ: return '/';
    case T_REM_EQ: return '%';
    case T_AND_EQ: return '&';
    case T_OR_EQ: return '|';
    case T_XOR_EQ: return '^';
    case T_SHL_EQ: return T_SHL;
    case T_SHR_EQ: return T_SHR;
    default: return 0;
    }
}
static U32 shift_operand(U32 k, int uns) { return k == T_SHL ? 0xe0 : uns ? 0xe8 : 0xf8; }
/* Input ECX/EAX or RCX/RAX. A wide value result is RAX; a
 * comparison always yields EAX. Preserves an already spilled lvalue. */
static void binop(Buf *b, U32 k, int uns, int wide) {
    U32 condition = 0;
    switch (k) {
    case '+': word_op(b, 0x01, 0xc8, wide); return;
    case '-':
        word_op(b, 0x29, 0xc1, wide);
        word_op(b, 0x89, 0xc8, wide);
        return;
    case '*':
        if (wide) put(b, 0x48); /* only the low word is observed, for either sign */
        op3(b, 0x0f, 0xaf, 0xc1);
        return;
    case '&': word_op(b, 0x21, 0xc8, wide); return;
    case '|': word_op(b, 0x09, 0xc8, wide); return;
    case '^': word_op(b, 0x31, 0xc8, wide); return;
    case '/':
    case '%':
        if (wide)
            op2(b, 0x48, 0x91); /* dividend -> rax, divisor -> rcx */
        else {
            op3(b, 0x41, 0x89, 0xc0); /* divisor -> r8d */
            op2(b, 0x89, 0xc8);       /* dividend -> eax */
        }
        if (uns)
            op2(b, 0x31, 0xd2); /* zero entire rdx */
        else {
            if (wide) put(b, 0x48);
            put(b, 0x99); /* cqo or cdq */
        }
        op3(b, wide ? 0x48 : 0x41, 0xf7, (uns ? 0xf0 : 0xf8) + (wide ? 1u : 0u));
        if (k == '%') word_op(b, 0x89, 0xd0, wide);
        return;
    case T_SHL:
    case T_SHR:
        if (wide) put(b, 0x48);
        put(b, 0x91); /* exchange at left width, so CL is shift count */
        word_op(b, 0xd3, shift_operand(k, uns), wide);
        return;
    case T_EQ: condition = 0x94; break;
    case T_NE: condition = 0x95; break;
    case '<': condition = uns ? 0x92 : 0x9c; break;
    case '>': condition = uns ? 0x97 : 0x9f; break;
    case T_LE: condition = uns ? 0x96 : 0x9e; break;
    case T_GE: condition = uns ? 0x93 : 0x9d; break;
    default: fail(0, "invalid internal binary operation"); return;
    }
    word_op(b, 0x39, 0xc1, wide);
    boolcc(b, condition);
}
static void call(Body *, Buf *, const Node *, U32);
static void convert_real(Body *, Buf *, U32, U32, int);
static void convert_complex(Body *, Buf *, U32, U32, int);
static void canonical_narrow(Buf *b, U32 ty) {
    accumulator_load(b, 0xc0, object_bytes(ty), !unsigned_integer(ty));
}
static void project_integer(Buf *b, U32 from, U32 to, int want_value) {
    if (from == to) return;
    if (to == TY_BOOL) {
        test_zero(b, from);
        boolcc(b, 0x95);
    } else if (want_value && narrow_integer(to))
        canonical_narrow(b, to);
    else if (want_value && wide_integer(from) && !wide_integer(to))
        op2(b, 0x89, 0xc0);
}
/* A store or a fixed call slot uses only the low bits of a narrow
 * argument. A value used inside another expression is canonical EAX
 * (or RAX for a wide integer). _Bool uses truth of the entire source. */
void emit_as(Body *x, Buf *b, U32 id, U32 to, U32 depth, int want_value) {
    if (errmsg) return;
    if (!id || depth > LIM_DEPTH) {
        emit(x, b, id, depth);
        return;
    }
    const Node *n = ast + id;
    const U32 from = value_type(id);
    if (from == to && !narrow_integer(to)) {
        emit(x, b, id, depth);
        return;
    }
    if (floating_operands(from, to)) {
        emit(x, b, id, depth);
        if (!errmsg) {
            if (complex_type(from) || complex_type(to))
                convert_complex(x, b, from, to, want_value);
            else
                convert_real(x, b, from, to, want_value);
        }
        return;
    }
    const int from_integer = value_integer(from), to_integer = value_integer(to);
    if (!from_integer || !to_integer) {
        if (from_integer && pointer_type(to)) {
            emit_as(x, b, id, TY_ULONG, depth, want_value);
            return;
        }
        emit(x, b, id, depth);
        if (to_integer && pointer_type(from)) {
            if (to == TY_BOOL) {
                test_zero(b, from);
                boolcc(b, 0x95);
            } else if (want_value && narrow_integer(to))
                canonical_narrow(b, to);
            else if (want_value && !wide_integer(to))
                op2(b, 0x89, 0xc0);
        }
        return;
    }
    if (!want_value && from == to && narrow_integer(to) &&
        (n->kind == A_CALL || n->kind == A_INDIRECT_CALL)) {
        call(x, b, n, depth);
        return;
    }
    const int widen = wide_integer(to) && !wide_integer(from);
    const int narrow = wide_integer(from) && !wide_integer(to) && to != TY_BOOL;
    /* Only a direct frame slot contains the scalar; an aligned slot holds its address. */
    if (n->kind == A_VAR && x->v[n->value].mode == VAR_OBJECT &&
        ((widen && !narrow_integer(from)) || narrow)) {
        frame_load(b, x->v[n->value].offset, 4, widen && !unsigned_integer(from));
        if (want_value && narrow_integer(to)) canonical_narrow(b, to);
        return;
    }
    if (widen && n->kind == A_CONST) {
        if (!unsigned_integer(from) && (n->value >> 31)) {
            op3(b, 0x48, 0xc7, 0xc0);
            le32(b, n->value);
        } else
            imm(b, n->value);
        return;
    }
    if (narrow && n->kind == A_CONST64) {
        imm(b, n->value);
        if (want_value && narrow_integer(to)) canonical_narrow(b, to);
        return;
    }
    emit(x, b, id, depth);
    if (errmsg) return;
    if (widen) {
        if (!unsigned_integer(from))
            op3(b, 0x48, 0x63, 0xc0); /* movsxd rax,eax */
        else if (!narrow_integer(from) && !establishes_eax(n) &&
                 !(n->kind == A_ASSIGN && n->op == '=' && wide_integer(ast[n->b].ty)))
            op2(b, 0x89, 0xc0);
    } else {
        const int canonical = want_value && !(narrow && n->kind == A_CONST && !narrow_integer(to));
        project_integer(b, from, to, canonical);
    }
}
static void emit_ref(Buf *b, U32 index, U32 kind) {
    /* Outgoing rows grow from the front, private CALL fixes from the
     * back. Share the old cap and never compact retained rows.
     * LOWER-BOUND.md, File-scope static inline definitions. */
    if (nr >= local_tail) {
        fail(tok[pos].offset, "text relocation capacity exceeded");
        return;
    }
    const Rel row = {(U16)b->n, (TokenIndex)index, (U8)(b->n >> 16), (U8)kind};
    if (kind == REF_LOCAL_CALL)
        rel[--local_tail] = row;
    else
        rel[nr++] = row;
    le32(b, 0);
}
static void runtime_call_site(Buf *b, U32 symbol) {
    emit_ref(b, symbol, REF_RUNTIME_CALL);
    runtime_called = 1;
}
static void literal_address(Buf *b, U32 index) {
    if (b->cap - b->n < 7u) {
        fail(0, "module exceeds output capacity");
        return;
    }
    op3(b, 0x48, 0x8d, 0x05);
    emit_ref(b, index, REL_PC32_LITERAL);
    if (!errmsg) register_literal(index);
}
static void frame_address(Buf *b, U32 reg, U32 offset) {
    op3(b, 0x48, 0x8d, 0x85 | (reg << 3));
    le32(b, offset); /* LEA reg,[rbp+disp32] */
}
static void function_address(Buf *b, U32 index) {
    Fn *target = fn + index;
    op3(b, 0x48, target->definition == FN_LOCAL_DEF ? 0x8d : 0x8b, 0x05);
    emit_ref(b, index, REF_FUNCTION_ADDRESS);
    target->used = 1;
}
/* RDX carries a place and RAX a value or its address. */
static int address_value(U32 type) {
    return type - TY_LDOUBLE <= TY_LDOUBLE_COMPLEX - TY_LDOUBLE ||
           (type >= TY_DERIVED && (array_type(type) || composite_value(type)));
}
static void add_member_offset(Buf *b, U64 offset) {
    if (!offset) return;
    if (offset <= 127u)
        op4(b, 0x48, 0x83, 0xc2, (U32)offset);
    else if (offset <= INT32_MAX) {
        op3(b, 0x48, 0x81, 0xc2);
        le32(b, (U32)offset);
    } else {
        op2(b, 0x49, 0xb8);
        le64(b, offset);
        op3(b, 0x4c, 0x01, 0xc2); /* add rdx,r8 */
    }
}
static void copy_record(Buf *b, U64 size) {
    if (size == 1 || size == 2 || size == 4 || size == 8) {
        accumulator_load(b, 0x00, (U32)size, 0);
        scalar_store(b, 0, 0x02, (U32)size);
        op3(b, 0x48, 0x89, 0xd0);
        return;
    }
    op3(b, 0x48, 0x89, 0xc6); /* source in RSI */
    op3(b, 0x48, 0x89, 0xd7); /* destination in RDI */
    op3(b, 0x48, 0x89, 0xd0); /* assignment value uses the destination */
    if (size <= UINT32_MAX) {
        put(b, 0xb9);
        le32(b, (U32)size);
    } else {
        op2(b, 0x48, 0xb9);
        le64(b, size);
    }
    op2(b, 0xf3, 0xa4);
}
static void extract_field(Buf *b, U32 type, U32 bits, U32 shift, int uns) {
    const int wide = wide_integer(type) || bits + shift > 32u;
    const U32 carrier = wide ? 64u : 32u;
    const U32 left = carrier - bits - shift, right = carrier - bits;
    if (left) {
        word_op(b, 0xc1, 0xe0, wide);
        put(b, left);
    }
    if (right) {
        word_op(b, 0xc1, uns ? 0xe8 : 0xf8, wide);
        put(b, right);
    }
    if (wide && !wide_integer(type)) op2(b, 0x89, 0xc0);
}
static void load_field(Buf *b, const Node *n) {
    const U32 bits = (n->c >> 8) & 127u, shift = n->c & 7u;
    const U32 bytes = (bits + shift + 7u) / 8u;
    const U32 whole = bytes == 8 ? 8u : bytes >= 4 ? 4u : bytes >= 2 ? 2u : 1u;
    accumulator_load(b, 0x02, whole, 0);
    for (U32 i = whole; i < bytes; i++) {
        op4(b, 0x44, 0x0f, 0xb6, 0x42);
        put(b, i); /* movzx r8d,[rdx+i] */
        op4(b, 0x49, 0xc1, 0xe0, 8u * i);
        op3(b, 0x4c, 0x09, 0xc0);
    }
    extract_field(b, n->ty, bits, shift, (n->c & UNSIGNED_BIT_FIELD) != 0);
}
/* Visit exactly the field's bytes. Preserve the other bits in either
 * partial byte and keep the value in RAX for the assignment or update. */
static void store_field(Buf *b, const Node *n) {
    const U32 bits = (n->c >> 8) & 127u, shift = n->c & 7u;
    extract_field(b, n->ty, bits, 0, (n->c & UNSIGNED_BIT_FIELD) != 0);
    if (!shift && (bits == 8 || bits == 16 || bits == 32 || bits == 64)) {
        scalar_store(b, 0, 0x02, bits / 8u);
        return;
    }
    const U32 bytes = (bits + shift + 7u) / 8u;
    const U64 mask = (~0ull >> (64u - bits)) << shift;
    op3(b, 0x49, 0x89, 0xc0);
    if (shift) op4(b, 0x49, 0xc1, 0xe0, shift);
    for (U32 i = 0; i < bytes; i++) {
        const U32 part = (U32)(mask >> (8u * i)) & 0xffu;
        if (part != 0xffu) {
            op4(b, 0x44, 0x0f, 0xb6, 0x4a);
            put(b, i); /* movzx r9d,[rdx+i] */
            op4(b, 0x41, 0x80, 0xe0, part);
            op4(b, 0x41, 0x80, 0xe1, part ^ 0xffu);
            op3(b, 0x45, 0x08, 0xc8);
        }
        scalar_store(b, 8, 0x42, 1);
        put(b, i);
        if (i + 1u < bytes) op4(b, 0x49, 0xc1, 0xe8, 8);
    }
}
static void compound_address(Body *x, Buf *b, U32 id);
static void tls_address(Body *x, Buf *b, U32 symbol);
static void address(Body *x, Buf *b, U32 id, U32 depth) {
    const Node *n = &ast[id];
    if (depth > LIM_DEPTH) {
        fail(n->site, "lvalue nesting too deep");
        return;
    }
    if (n->kind == A_COMPOUND) {
        compound_address(x, b, id);
        return;
    }
    if (n->kind == A_DEREF || n->kind == A_STRING) {
        emit(x, b, n->kind == A_DEREF ? n->a : id, depth + 1);
        op3(b, 0x48, 0x89, 0xc2);
        return;
    }
    if (n->kind == A_BYTE_INDEX) {
        emit_as(x, b, n->a, TY_ULONG, depth + 1, 0);
        op3(b, 0x48, 0x8b, 0x95);
        le32(b, x->v[n->value].offset);
        op4(b, 0x48, 0x8d, 0x14, 0x02); /* lea rdx,[rdx+rax] */
        return;
    }
    if (member_place(n->kind)) {
        U64 offset = 0;
        U32 base = id;
        do {
            offset += member_offset(ast + base);
            base = ast[base].a;
        } while (member_place(ast[base].kind));
        if (object_place(ast[base].kind))
            address(x, b, base, depth + 1);
        else {
            emit(x, b, base, depth + 1);
            op3(b, 0x48, 0x89, 0xc2);
        }
        add_member_offset(b, offset);
        return;
    }
    if (n->kind == A_TLS_DATA) {
        tls_address(x, b, n->value);
        return;
    }
    if (n->kind == A_DATA) {
        Data *d = data + n->value;
        if (local_data(d)) {
            op3(b, 0x48, 0x8d, 0x15); /* lea rdx,[rip+disp32] in this object */
            emit_ref(b, n->value, REF_STATIC_DATA);
        } else {
            op3(b, 0x48, 0x8b, 0x15); /* mov rdx,[rip+disp32] to obtain global address */
            emit_ref(b, n->value, REL_GOTPCREL);
            d->used = 1;
        }
        return;
    }
    const Var *v = &x->v[n->value];
    if (indirect_storage(v)) {
        op3(b, 0x48, 0x8b, 0x95);
        le32(b, v->offset);
    } else if (n->kind == A_INDEX) {
        const U32 width = object_bytes(n->ty);
        const U32 scale = width == 8u ? 3u : width == 4u ? 2u : width == 2u ? 1u : 0u;
        emit(x, b, n->a, depth + 1);
        op4(b, 0x48, 0x8d, 0x94, 0x05 | (scale << 6));
        le32(b, v->offset); /* lea rdx,[rbp+rax*width+disp32] */
    } else
        frame_address(b, 2, v->offset);
}
/* AMD64 integer stack calls use eight-byte slots. Reserve once, evaluate
 * in the established order, and pop the register slots. A narrow result
 * forwarded as the same type needs only the specified low bits, even
 * when this carrier reserves a whole slot. */
static void call_stack(Body *x, Buf *b, U32 words, int reserve) {
    if (!words) return;
    U32 n = 8u * words;
    op2(b, 0x48, n <= 127u ? 0x83 : 0x81);
    put(b, reserve ? 0xec : 0xc4);
    if (n <= 127u)
        put(b, n);
    else
        le32(b, n);
    if (reserve)
        x->sp += words;
    else if (x->sp >= words)
        x->sp -= words;
    else
        fail(0, "unbalanced outgoing call frame");
}
/* GNU ld recognizes the AMD64 TLS instruction sequences during relaxation.
 * The prefixes on the global-dynamic pair reserve the required footprint. */
static void tls_address(Body *x, Buf *b, U32 symbol) {
    data[symbol].used = 1;
    if (tls_model == COZAIC_TLS_INITIAL_EXEC) {
        op3(b, 0x48, 0x8b, 0x15);
        emit_ref(b, symbol, REL_GOTTPOFF);
        op4(b, 0x64, 0x48, 0x03, 0x14);
        put(b, 0x25);
        le32(b, 0);
    } else if (tls_model == COZAIC_TLS_LOCAL_EXEC) {
        op4(b, 0x64, 0x48, 0x8b, 0x14);
        put(b, 0x25);
        le32(b, 0);
        op3(b, 0x48, 0x81, 0xc2);
        emit_ref(b, symbol, REL_TPOFF32);
    } else {
        const U32 pad = x->sp & 1u;
        call_stack(x, b, pad, 1);
        if (tls_model == COZAIC_TLS_GLOBAL_DYNAMIC) {
            op4(b, 0x66, 0x48, 0x8d, 0x3d);
            emit_ref(b, symbol, REL_TLSGD);
            op4(b, 0x66, 0x66, 0x48, 0xe8);
        } else {
            op3(b, 0x48, 0x8d, 0x3d);
            emit_ref(b, symbol, REL_TLSLD);
            put(b, 0xe8);
        }
        runtime_call_site(b, RUNTIME_TLS);
        if (tls_model == COZAIC_TLS_LOCAL_DYNAMIC) {
            /* Match the accumulator form used in the TLSLD relaxation. */
            op2(b, 0x48, 0x05);
            emit_ref(b, symbol, REL_DTPOFF32);
        }
        call_stack(x, b, pad, 0);
        op3(b, 0x48, 0x89, 0xc2);
    }
}
/* A call packet has the ABI stack arguments at its base, followed by
 * private homes for values which will be loaded into argument registers. */
static void automatic_address(Buf *, const Var *, U32, U32);
static void xmm_move(Buf *b, U32 opcode, U32 operand, U32 width) {
    put(b, 0x66);
    if (width == 8) put(b, 0x48);
    op3(b, 0x0f, opcode, operand);
}
static void stack_address(Buf *b, U32 reg, U32 offset) {
    op4(b, 0x48, 0x8d, 0x84 | (reg << 3), 0x24);
    le32(b, offset);
}
static void stack_store(Buf *b, U32 offset, U32 width) {
    scalar_store(b, 0, 0x84, width);
    put(b, 0x24);
    le32(b, offset);
}
static void stack_register(Buf *b, U32 reg, U32 offset) {
    op4(b, reg >= 8 ? 0x4c : 0x48, 0x8b, 0x84 | ((reg & 7u) << 3), 0x24);
    le32(b, offset);
}
static void stack_xmm(Buf *b, U32 reg, U32 offset) {
    xmm_move(b, 0x6e, 0x84 | (reg << 3), 8);
    put(b, 0x24);
    le32(b, offset);
}
static void xmm_frame_store(Buf *b, U32 reg, U32 offset, U32 width) {
    xmm_move(b, 0x7e, 0x85 | (reg << 3), width);
    le32(b, offset);
}
static void xmm_from_rax(Buf *b, U32 reg, U32 width) {
    xmm_move(b, 0x6e, 0xc0 | (reg << 3), width);
}
static void xmm_to_rax(Buf *b, U32 reg, U32 width) { xmm_move(b, 0x7e, 0xc0 | (reg << 3), width); }
/* Register lanes are stored whole, including the final partial lane.
 * Their private home is distinct from an ABI-visible return object. */
static U32 reserve_register_lanes(Body *x, U32 type) {
    const U32 alignment = object_alignment(type);
    return reserve_frame(x, layout_align(object_size(type), 8u), alignment < 8u ? 8u : alignment,
                         pos);
}
static Var reserve_return_object(Body *x, Buf *b, U32 type) {
    Var object = {.name = pos, .ty = type, .alignment = object_alignment(type)};
    place_object(x, &object);
    align_automatic(b, &object);
    return object;
}
static void named_call(Buf *b, U32 symbol) {
    put(b, 0xe8);
    emit_ref(b, symbol, fn[symbol].definition == FN_LOCAL_DEF ? REF_LOCAL_CALL : REL_PLT32);
    fn[symbol].used = 1;
}
static U32 argument_type(U32 formal, U32 arg) {
    return formal != NO_TYPE ? formal : default_argument_type(value_type(arg));
}
static void call_return_value(Body *x, Buf *b, U32 type, const AbiType *shape) {
    if (shape->lane[0] == ABI_COMPLEX_X87) {
        const U32 home = reserve_register_lanes(x, type);
        op2(b, 0xdb, 0xbd);
        le32(b, home);
        op2(b, 0xdb, 0xbd);
        le32(b, home + 16u);
        frame_address(b, 0, home);
    } else if (shape->lane[0] == ABI_X87) {
        const Var temp = reserve_return_object(x, b, type);
        automatic_address(b, &temp, 2, 0);
        op2(b, 0xdb, 0x3a); /* fstpt [rdx] */
        op3(b, 0x48, 0x89, 0xd0);
    } else if (floating_type(type)) {
        xmm_to_rax(b, 0, object_bytes(type));
    } else if (composite_value(type) && shape->lane[0] != ABI_MEMORY) {
        const U32 home = reserve_register_lanes(x, type);
        for (U32 i = 0; i < ABI_LANES; i++) {
            const U32 index = lane_register(shape, i, 0, 0), offset = home + 8u * i;
            if (shape->lane[i] == ABI_INTEGER)
                frame_store(b, index ? 2 : 0, offset, 8);
            else if (shape->lane[i] == ABI_SSE)
                xmm_frame_store(b, index, offset, 8);
        }
        frame_address(b, 0, home);
    }
}
static void sysv_call(Body *x, Buf *b, const Node *n, U32 depth) {
    const Signature *sig = signatures + n->c - SIGNATURE_BASE;
    const AbiType result = classify_abi(n->ty);
    const int hidden = result.lane[0] == ABI_MEMORY;
    const int indirect = n->kind == A_INDIRECT_CALL;
    AbiArguments state = {.gp_used = (U32)hidden, .stack_alignment = 16};
    /* Active packets reserve only their syntactic argument nodes, not
     * the maximum for every nested call. Each belongs to a distinct AST edge. */
    const U32 slots = n->narg ? n->narg : 1u;
    AbiArgument args[slots];
    U16 types[slots];
    const U16 *params = signature_params(sig);
    U32 arg = n->b;
    for (U32 i = 0; i < n->narg; i++, arg = ast[arg].next) {
        types[i] = (U16)argument_type(i < sig->count ? params[i] : NO_TYPE, arg);
        args[i] = assign_argument(&state, types[i]);
    }
    if (errmsg) return;
    U64 size = state.stack_bytes;
    for (U32 i = 0; i < n->narg; i++)
        if (!args[i].on_stack) {
            args[i].offset = (U32)size;
            size += layout_align(args[i].type.width, 8u);
        }
    const U32 callee = (U32)size;
    size += indirect ? 8u : 0;
    if (size > INT32_MAX - 32768) {
        fail(tok[pos].offset, "SysV call packet exceeds target capacity");
        return;
    }
    Var buffer = {0};
    if (hidden) buffer = reserve_return_object(x, b, n->ty);
    const U32 saved = x->sp;
    const U32 words = (U32)size / 8u;
    const U32 adjustment = words + ((saved + words) & 1u);
    U32 restore = 0;
    if (state.stack_alignment > 16) {
        restore = reserve_frame(x, 8, 8, pos);
        frame_store(b, 4, restore, 8);
        call_stack(x, b, adjustment, 1);
        op3(b, 0x48, 0x81, 0xe4);
        le32(b, 0u - state.stack_alignment);
        x->sp = 0;
    } else
        call_stack(x, b, adjustment, 1);
    if (indirect) {
        emit(x, b, n->value, depth + 1u);
        stack_store(b, callee, 8);
    }
    arg = n->b;
    for (U32 i = 0; i < n->narg && !errmsg; i++, arg = ast[arg].next) {
        const U32 type = types[i], offset = args[i].offset, width = args[i].type.width;
        emit_as(x, b, arg, type, depth + 1u, 0);
        if (composite_value(type) || type == TY_LDOUBLE) {
            stack_address(b, 2, offset);
            copy_record(b, width);
        } else
            stack_store(b, offset, width);
    }
    if (hidden) automatic_address(b, &buffer, 7, 0);
    for (U32 i = 0; i < n->narg; i++)
        if (!args[i].on_stack) {
            const AbiArgument *arg = args + i;
            for (U32 part = 0; part < ABI_LANES; part++) {
                const U32 index = lane_register(&arg->type, part, arg->first_gp, arg->first_sse);
                const U32 offset = arg->offset + 8u * part;
                if (arg->type.lane[part] == ABI_INTEGER)
                    stack_register(b, abi_reg(index), offset);
                else if (arg->type.lane[part] == ABI_SSE)
                    stack_xmm(b, index, offset);
            }
        }
    if (sig->style != SIG_PROTOTYPE) op2(b, 0xb0, state.sse_used);
    if (indirect) {
        op3(b, 0xff, 0x94, 0x24);
        le32(b, callee);
    } else
        named_call(b, n->value);
    if (restore) {
        op3(b, 0x48, 0x8b, 0xa5);
        le32(b, restore);
        x->sp = saved;
    } else
        call_stack(x, b, adjustment, 0);
    call_return_value(x, b, n->ty, &result);
    if (x->sp != saved) fail(0, "incorrect SysV call frame");
}
AbiArguments sysv_formals(Body *x, Buf *b, const U16 *carriers) {
    const Fn *f = x->f;
    const AbiType result = classify_abi(f->ty);
    AbiArguments state = {.gp_used = (U32)(result.lane[0] == ABI_MEMORY), .stack_alignment = 16};
    if (state.gp_used) {
        x->return_buffer = reserve_frame(x, 8, 8, f->name);
        frame_store(b, 7, x->return_buffer, 8);
    }
    for (U32 i = 0; i < f->nparam && !errmsg; i++) {
        const Formal *formal = formals + f->first_param + i;
        const U32 object = formal_object(formal), flags = object & (QUALIFIERS | OBJECT_REGISTER),
                  type = object & ~(QUALIFIERS | OBJECT_REGISTER);
        const U32 carrier = carriers ? carriers[i] : type;
        const AbiArgument arg = assign_argument(&state, carrier);
        const U32 name = formal->name, slot = x->vn++;
        const int lanes = agg(type) || complex_type(type);
        const int narrow_float = type == TY_FLOAT && carrier == TY_DOUBLE;
        const U32 width = carrier == type ? arg.type.width : object_bytes(type);
        const U32 alignment = carrier == type ? arg.type.alignment : object_alignment(type);
        const U32 home = arg.on_stack && !narrow_float
                             ? 16u + arg.offset
                             : reserve_frame(x, lanes ? layout_align(width, 8u) : width,
                                             lanes && alignment < 8u ? 8u : alignment, name);
        x->v[slot] = (Var){
            .name = name, .ty = type, .mode = VAR_OBJECT, .offset = home, .qualifiers = flags};
        index_local(x, slot);
        if (narrow_float) {
            if (arg.on_stack) {
                /* All eight SSE argument registers already have homes. */
                op4(b, 0xf2, 0x0f, 0x5a, 0x85);
                le32(b, 16u + arg.offset);
                xmm_frame_store(b, 0, home, 4);
            } else {
                const U32 reg = arg.first_sse;
                op4(b, 0xf2, 0x0f, 0x5a, 0xc0u | (reg << 3) | reg);
                xmm_frame_store(b, reg, home, 4);
            }
            continue;
        }
        if (arg.on_stack) continue;
        for (U32 part = 0; part < ABI_LANES; part++) {
            const U32 index = lane_register(&arg.type, part, arg.first_gp, arg.first_sse);
            const U32 offset = home + 8u * part, lane_width = lanes ? 8u : width;
            if (arg.type.lane[part] == ABI_INTEGER)
                frame_store(b, abi_reg(index), offset, lane_width);
            else if (arg.type.lane[part] == ABI_SSE)
                xmm_frame_store(b, index, offset, lane_width);
        }
    }
    return state;
}
void sysv_return(Body *x, Buf *b, U32 type) {
    const AbiType result = classify_abi(type);
    if (result.lane[0] == ABI_MEMORY) {
        op3(b, 0x48, 0x8b, 0x95);
        le32(b, x->return_buffer);
        copy_record(b, result.width);
    } else if (result.lane[0] == ABI_COMPLEX_X87) {
        op3(b, 0xdb, 0x68, 16); /* imag first, leaving real in ST(0) */
        op2(b, 0xdb, 0x28);
    } else if (result.lane[0] == ABI_X87)
        op2(b, 0xdb, 0x28); /* fldt [rax] */
    else if (floating_type(type))
        xmm_from_rax(b, 0, result.width);
    else if (composite_value(type)) {
        op3(b, 0x48, 0x89, 0xc1); /* source in RCX */
        for (U32 i = 0; i < ABI_LANES; i++) {
            if (result.lane[i] == ABI_EMPTY) continue;
            const U32 index = lane_register(&result, i, 0, 0);
            const U32 bytes = result.width - 8u * i;
            /* A tail can end at the last byte of a mapped object. */
            if (bytes < 8) {
                const U32 home = reserve_register_lanes(x, type);
                const U32 offset = home + 8u * i;
                push(x, b, 0);
                push(x, b, 1);
                frame_address(b, 2, offset);
                op4(b, 0x48, 0x8d, 0x41, 8u * i);
                copy_record(b, bytes);
                pop(x, b, 1);
                pop(x, b, 0);
                if (result.lane[i] == ABI_INTEGER) {
                    const U32 reg = index ? 2u : 0u;
                    op3(b, 0x48, 0x8b, 0x85 | (reg << 3));
                    le32(b, offset);
                } else {
                    xmm_move(b, 0x6e, 0x85 | (index << 3), 8);
                    le32(b, offset);
                }
            } else if (result.lane[i] == ABI_INTEGER)
                op4(b, 0x48, 0x8b, 0x41 | (index ? 16u : 0u), 8u * i);
            else {
                xmm_move(b, 0x6e, 0x41 | (index << 3), 8);
                put(b, 8u * i);
            }
        }
    }
}
/* Binary32/64 move through RAX as bits, as they do for spills and object
 * loads. Binary80 values use a memory address and leave x87 empty between
 * expressions. Only the ABI return boundary leaves a value in ST(0). */
static U32 x87_home(Body *x) {
    if (!x->x87_scratch) x->x87_scratch = reserve_frame(x, 16, 16, pos);
    return x->x87_scratch;
}
static void x87_frame(Buf *b, U32 opcode, U32 operand, U32 home) {
    op2(b, opcode, 0x85 | (operand << 3));
    le32(b, home);
}
static void x87_result(Body *x, Buf *b) {
    const U32 home = reserve_frame(x, 16, 16, pos);
    x87_frame(b, 0xdb, 7, home); /* fstpt */
    frame_address(b, 0, home);
}
static void wide_immediate(Buf *b, U64 value) {
    if (value <= 0xffffffffULL)
        imm(b, (U32)value);
    else {
        op2(b, 0x48, 0xb8);
        le64(b, value);
    }
}
static void real_immediate(Body *x, Buf *b, U32 type, RealBits value) {
    wide_immediate(b, value.bits);
    if (type == TY_LDOUBLE) {
        const U32 home = reserve_frame(x, 16, 16, pos);
        frame_store(b, 0, home, 8);
        imm(b, value.exponent);
        frame_store(b, 0, home + 8u, 8);
        frame_address(b, 0, home);
    }
}
static void real_negate(Body *x, Buf *b, U32 type) {
    if (type == TY_FLOAT) {
        put(b, 0x35);
        le32(b, 0x80000000u);
    } else if (type == TY_DOUBLE) {
        op4(b, 0x48, 0x0f, 0xba, 0xf8);
        put(b, 63);
    } else {
        op4(b, 0xdb, 0x28, 0xd9, 0xe0);
        x87_result(x, b);
    } /* fldt; fchs */
}
static void real_sse(Buf *b, U32 type, U32 opcode, U32 operands) {
    op4(b, type == TY_FLOAT ? 0xf3 : 0xf2, 0x0f, opcode, operands);
}
static void compare_real(Buf *b, U32 op) {
    switch (op) {
    case '>': boolcc(b, 0x97); return;
    case T_GE: boolcc(b, 0x93); return;
    case T_NE:
        op3(b, 0x0f, 0x95, 0xc0);
        op3(b, 0x0f, 0x9a, 0xc1);
        op2(b, 0x08, 0xc8);
        break; /* not equal, including unordered */
    default:
        op3(b, 0x0f, op == T_EQ ? 0x94 : op == '<' ? 0x92 : 0x96, 0xc0);
        op3(b, 0x0f, 0x9b, 0xc1);
        op2(b, 0x20, 0xc8);
        break;
    }
    op3(b, 0x0f, 0xb6, 0xc0);
}
static void real_binary(Body *x, Buf *b, U32 type, U32 op) {
    const int arithmetic = op == '+' || op == '-' || op == '*' || op == '/';
    if (type == TY_LDOUBLE) {
        if (arithmetic) {
            op4(b, 0xdb, 0x29, 0xdb, 0x28); /* fldt [rcx]; fldt [rax] */
            op2(b, 0xde, op == '+' ? 0xc1 : op == '-' ? 0xe9 : op == '*' ? 0xc9 : 0xf9);
            x87_result(x, b);
            return;
        }
        op4(b, 0xdb, 0x28, 0xdb, 0x29);
        op4(b, 0xdf, 0xe9, 0xdd, 0xd8); /* fucomip st(1); fstp st(0) */
    } else {
        const U32 width = object_bytes(type);
        xmm_move(b, 0x6e, 0xc1, width); /* left in xmm0 */
        xmm_from_rax(b, 1, width);
        if (arithmetic) {
            real_sse(b, type, op == '+' ? 0x58 : op == '-' ? 0x5c : op == '*' ? 0x59 : 0x5e, 0xc1);
            xmm_to_rax(b, 0, width);
            return;
        }
        if (type == TY_DOUBLE) put(b, 0x66);
        op3(b, 0x0f, 0x2e, 0xc1); /* ucomis xmm0,xmm1 */
    }
    compare_real(b, op);
}
static void integer_to_sse(Buf *b, U32 from, U32 to) {
    const U32 prefix = to == TY_FLOAT ? 0xf3 : 0xf2;
    U32 small = 0, end = 0;
    if (!wide_integer(from)) {
        if (unsigned_integer(from))
            op2(b, 0x89, 0xc0);
        else
            op3(b, 0x48, 0x63, 0xc0);
    } else if (unsigned_integer(from)) {
        op3(b, 0x48, 0x85, 0xc0);
        small = jump_flags(b, 0x89);
        op3(b, 0x48, 0x89, 0xc1);
        op3(b, 0x48, 0xd1, 0xe8);
        op3(b, 0x83, 0xe1, 1);
        op3(b, 0x48, 0x09, 0xc8); /* sticky half */
        op4(b, prefix, 0x48, 0x0f, 0x2a);
        put(b, 0xc0);
        real_sse(b, to, 0x58, 0xc0);
        end = jump(b);
        branch_to(b, small, b->n);
    }
    op4(b, prefix, 0x48, 0x0f, 0x2a);
    put(b, 0xc0);
    if (end) branch_to(b, end, b->n);
    xmm_to_rax(b, 0, object_bytes(to));
}
static void sse_to_integer(Buf *b, U32 from, U32 to) {
    const U32 prefix = from == TY_FLOAT ? 0xf3 : 0xf2, width = object_bytes(from);
    xmm_from_rax(b, 0, width);
    U32 low = 0, end = 0;
    if (wide_integer(to) && unsigned_integer(to)) {
        wide_immediate(b, from == TY_FLOAT ? 0x5f000000u : 0x43e0000000000000ULL);
        xmm_from_rax(b, 1, width);
        if (from == TY_DOUBLE) put(b, 0x66);
        op3(b, 0x0f, 0x2e, 0xc1);
        low = jump_flags(b, 0x82);
        real_sse(b, from, 0x5c, 0xc1);
        op4(b, prefix, 0x48, 0x0f, 0x2c);
        put(b, 0xc0);
        op4(b, 0x48, 0x0f, 0xba, 0xe8);
        put(b, 63);
        end = jump(b);
        branch_to(b, low, b->n);
    }
    op4(b, prefix, 0x48, 0x0f, 0x2c);
    put(b, 0xc0);
    if (end) branch_to(b, end, b->n);
}
static void to_x87(Body *x, Buf *b, U32 from) {
    const U32 scratch = x87_home(x);
    if (floating_type(from)) {
        frame_store(b, 0, scratch, object_bytes(from));
        x87_frame(b, from == TY_FLOAT ? 0xd9 : 0xdd, 0, scratch); /* fld s/l */
    } else {
        if (!wide_integer(from)) {
            if (unsigned_integer(from))
                op2(b, 0x89, 0xc0);
            else
                op3(b, 0x48, 0x63, 0xc0);
        }
        frame_store(b, 0, scratch, 8);
        x87_frame(b, 0xdf, 5, scratch); /* fildq */
        if (wide_integer(from) && unsigned_integer(from)) {
            op3(b, 0x48, 0x85, 0xc0);
            const U32 done = jump_flags(b, 0x89);
            wide_immediate(b, 0x43f0000000000000ULL); /* 2^64 */
            frame_store(b, 0, scratch, 8);
            x87_frame(b, 0xdc, 0, scratch); /* faddl */
            branch_to(b, done, b->n);
        }
    }
    x87_result(x, b);
}
static void x87_to_integer(Body *x, Buf *b, U32 to) {
    const U32 scratch = x87_home(x);
    const int large_unsigned = wide_integer(to) && unsigned_integer(to);
    if (large_unsigned) {
        op2(b, 0x31, 0xc9);
        wide_immediate(b, 0x43e0000000000000ULL); /* 2^63 */
        frame_store(b, 0, scratch, 8);
        x87_frame(b, 0xdd, 0, scratch);
        op2(b, 0xdf, 0xe9); /* load threshold then compare & pop */
        const U32 low = jump_flags(b, 0x87);
        x87_frame(b, 0xdc, 4, scratch); /* fsubl */
        op2(b, 0x48, 0xb9);
        le64(b, 1ULL << 63);
        branch_to(b, low, b->n);
    }
    /* Preserve the caller's rounding/precision mode. FISTTP needs SSE3. */
    x87_frame(b, 0xd9, 7, scratch + 8u); /* fnstcw */
    frame_load(b, scratch + 8u, 2, 0);
    put(b, 0x0d);
    le32(b, 0x0c00);
    frame_store(b, 0, scratch + 10u, 2);
    x87_frame(b, 0xd9, 5, scratch + 10u); /* fldcw */
    x87_frame(b, 0xdf, 7, scratch);       /* fistpq */
    x87_frame(b, 0xd9, 5, scratch + 8u);
    frame_load(b, scratch, 8, 0);
    if (large_unsigned) op3(b, 0x48, 0x09, 0xc8);
}
static void convert_real(Body *x, Buf *b, U32 from, U32 to, int want_value) {
    if (from == to) return;
    if (to == TY_BOOL) {
        test_zero(b, from);
        boolcc(b, 0x95);
        return;
    }
    if (to == TY_LDOUBLE) {
        to_x87(x, b, from);
        return;
    }
    if (from == TY_LDOUBLE) {
        op2(b, 0xdb, 0x28);
        if (floating_type(to)) {
            const U32 home = x87_home(x);
            x87_frame(b, to == TY_FLOAT ? 0xd9 : 0xdd, 3, home); /* fstp s/l */
            frame_load(b, home, object_bytes(to), 0);
            return;
        }
        x87_to_integer(x, b, to);
    } else if (floating_type(from)) {
        if (floating_type(to)) {
            xmm_from_rax(b, 0, object_bytes(from));
            real_sse(b, from, 0x5a, 0xc0); /* cvtss2sd / cvtsd2ss */
            xmm_to_rax(b, 0, object_bytes(to));
            return;
        }
        sse_to_integer(b, from, to);
    } else {
        integer_to_sse(b, from, to);
        return;
    }
    project_integer(b, TY_LONG, to, want_value);
}
static void load_arithmetic_place(Buf *b, const Node *place) {
    if (address_value(place->ty))
        op3(b, 0x48, 0x89, 0xd0);
    else if (place->kind == A_BIT_FIELD)
        load_field(b, place);
    else
        accumulator_load(b, 0x02, object_bytes(place->ty),
                         narrow_integer(place->ty) && !unsigned_integer(place->ty));
}
static void store_arithmetic_place(Buf *b, const Node *place) {
    if (address_value(place->ty))
        copy_record(b, object_size(place->ty));
    else if (place->kind == A_BIT_FIELD)
        store_field(b, place);
    else
        scalar_store(b, 0, 0x02, object_bytes(place->ty));
}
static void emit_real_assignment(Body *x, Buf *b, const Node *n, U32 depth) {
    const Node *place = ast + n->a;
    const U32 common = n->value;
    load_arithmetic_place(b, place);
    convert_real(x, b, place->ty, common, 1);
    push(x, b, 0);
    emit_as(x, b, n->b, common, depth + 1u, 0);
    pop(x, b, 1);
    real_binary(x, b, common, compound(n->op));
    convert_real(x, b, common, place->ty, 1);
    pop(x, b, 2);
    store_arithmetic_place(b, place);
}
static void emit_real_change(Body *x, Buf *b, const Node *n) {
    const Node *place = ast + n->a;
    const U32 type = n->ty;
    push(x, b, 2);
    load_arithmetic_place(b, place);
    if (n->value && type == TY_LDOUBLE) {
        const U32 old = reserve_frame(x, 16, 16, pos);
        frame_address(b, 2, old);
        copy_record(b, 16);
    }
    if (n->value) push(x, b, 0);
    push(x, b, 0);
    const RealBits one = type == TY_FLOAT    ? (RealBits){0x3f800000u, 0}
                         : type == TY_DOUBLE ? (RealBits){0x3ff0000000000000ULL, 0}
                                             : (RealBits){1ULL << 63, 16383};
    real_immediate(x, b, type, one);
    pop(x, b, 1);
    real_binary(x, b, type, n->op == T_INC ? '+' : '-');
    if (n->value) pop(x, b, 8);
    pop(x, b, 2);
    store_arithmetic_place(b, place);
    if (n->value) op3(b, 0x4c, 0x89, 0xc0);
}
/* A complex expression carries the address of two consecutive real
 * components. Keep the scalar register convention for each operation. */
static void complex_component_load(Buf *b, U32 real, U32 offset) {
    if (real == TY_LDOUBLE) {
        if (offset) op4(b, 0x48, 0x83, 0xc0, offset);
    } else {
        accumulator_load(b, offset ? 0x40 : 0x00, object_bytes(real), 0);
        if (offset) put(b, offset);
    }
}
static void complex_component_store(Buf *b, U32 real, U32 home) {
    if (real == TY_LDOUBLE) {
        frame_address(b, 2, home);
        copy_record(b, 16);
    } else
        frame_store(b, 0, home, object_bytes(real));
}
static U32 complex_home(Body *x, U32 real) {
    const U32 width = object_bytes(real);
    return reserve_frame(x, 2u * width, width, pos);
}
static void complex_zero_component(Buf *b, U32 real, U32 home) {
    imm(b, 0);
    if (real == TY_LDOUBLE) {
        frame_store(b, 0, home, 8);
        frame_store(b, 0, home + 8u, 8);
    } else
        frame_store(b, 0, home, object_bytes(real));
}
static void complex_test_zero(Buf *b, U32 type) {
    if (type == TY_FLOAT_COMPLEX) {
        op3(b, 0x48, 0x8b, 0x00);
        op2(b, 0x48, 0xb9);
        le64(b, 0x7fffffff7fffffffULL);
        op3(b, 0x48, 0x85, 0xc8);
    } else if (type == TY_DOUBLE_COMPLEX) {
        op3(b, 0x48, 0x8b, 0x08);
        op4(b, 0x48, 0x0b, 0x48, 8);
        op3(b, 0x48, 0xd1, 0xe1);
    } else {
        op3(b, 0x48, 0x8b, 0x08);
        op4(b, 0x48, 0x0b, 0x48, 16);
        op4(b, 0x0f, 0xb7, 0x50, 8);
        op4(b, 0x66, 0x0b, 0x50, 24);
        op2(b, 0x81, 0xe2);
        le32(b, 0x7fffu);
        op3(b, 0x48, 0x09, 0xd1);
    }
}
static void convert_complex(Body *x, Buf *b, U32 from, U32 to, int want_value) {
    if (from == to) return;
    const int source_complex = complex_type(from), target_complex = complex_type(to);
    const U32 source = source_complex ? complex_component(from) : from;
    if (!target_complex) {
        if (to == TY_BOOL) {
            complex_test_zero(b, from);
            boolcc(b, 0x95);
            return;
        }
        complex_component_load(b, source, 0);
        convert_real(x, b, source, to, want_value);
        return;
    }
    const U32 real = complex_component(to), width = object_bytes(real),
              home = complex_home(x, real);
    if (source_complex) {
        push(x, b, 0);
        complex_component_load(b, source, 0);
    }
    convert_real(x, b, source, real, 1);
    complex_component_store(b, real, home);
    if (source_complex) {
        pop(x, b, 0);
        complex_component_load(b, source, object_bytes(source));
        convert_real(x, b, source, real, 1);
        complex_component_store(b, real, home + width);
    } else
        complex_zero_component(b, real, home + width);
    frame_address(b, 0, home);
}
static void emit_complex_literal(Body *x, Buf *b, const Node *n, U32 depth) {
    const U32 real = complex_component(n->ty), width = object_bytes(real),
              home = complex_home(x, real);
    if (n->a) {
        emit_as(x, b, n->a, real, depth + 1u, 0);
        complex_component_store(b, real, home);
    } else
        complex_zero_component(b, real, home);
    emit_as(x, b, n->b, real, depth + 1u, 0);
    complex_component_store(b, real, home + width);
    frame_address(b, 0, home);
}
static void negate_complex(Body *x, Buf *b, U32 type) {
    const U32 real = complex_component(type), width = object_bytes(real),
              home = complex_home(x, real);
    push(x, b, 0);
    complex_component_load(b, real, 0);
    real_negate(x, b, real);
    complex_component_store(b, real, home);
    pop(x, b, 0);
    complex_component_load(b, real, width);
    real_negate(x, b, real);
    complex_component_store(b, real, home + width);
    frame_address(b, 0, home);
}
/* The compiler runtime implements the full-range multiplication and
 * division ABI for four real components, including NaN recovery. */
static void complex_runtime_operation(Body *x, Buf *b, U32 type, U32 op, U32 left, U32 right) {
    const U32 real = complex_component(type), width = object_bytes(real);
    const U32 adjust = (real == TY_LDOUBLE ? 8u : 0u) + (x->sp & 1u);
    call_stack(x, b, adjust, 1);
    for (U32 i = 0; i < 2; i++) {
        const U32 source = i ? right : left;
        if (real == TY_LDOUBLE) {
            frame_load(b, source, 8, 0);
            stack_address(b, 2, i * 32u);
            copy_record(b, 32);
        } else
            for (U32 j = 0; j < 2; j++) {
                frame_load(b, source, 8, 0);
                complex_component_load(b, real, j * width);
                xmm_from_rax(b, 2u * i + j, width);
            }
    }
    put(b, 0xe8);
    runtime_call_site(b, (op == '*' ? RUNTIME_MULSC3 : RUNTIME_DIVSC3) + real - TY_FLOAT);
    call_stack(x, b, adjust, 0);
    const AbiType shape = classify_abi(type);
    call_return_value(x, b, type, &shape);
}
/* RCX and RAX carry the converted operands. Retain the original
 * domains so real/complex addition leaves the imaginary part alone. */
static void complex_binary(Body *x, Buf *b, U32 type, U32 op, int lc, int rc) {
    const U32 real = complex_component(type), width = object_bytes(real);
    const U32 homes = reserve_frame(x, 16, 8, pos);
    const U32 left = homes, right = homes + 8u;
    frame_store(b, 1, left, 8);
    frame_store(b, 0, right, 8);
    if ((op == '*' && lc && rc) || (op == '/' && rc)) {
        complex_runtime_operation(x, b, type, op, left, right);
        return;
    }
    const int comparison = op == T_EQ || op == T_NE;
    const U32 home = comparison ? 0 : complex_home(x, real);
    for (U32 j = 0; j < 2; j++) {
        if (j && !comparison && (op == '+' || op == '-') && (!lc || !rc)) {
            frame_load(b, lc ? left : right, 8, 0);
            complex_component_load(b, real, width);
            if (!lc && op == '-') real_negate(x, b, real);
        } else {
            frame_load(b, left, 8, 0);
            complex_component_load(b, real, lc ? j * width : 0);
            if (j && !lc && comparison) {
                if (real == TY_LDOUBLE)
                    real_immediate(x, b, real, (RealBits){0});
                else
                    imm(b, 0);
            }
            push(x, b, 0);
            frame_load(b, right, 8, 0);
            complex_component_load(b, real, rc ? j * width : 0);
            if (j && !rc && comparison) {
                if (real == TY_LDOUBLE)
                    real_immediate(x, b, real, (RealBits){0});
                else
                    imm(b, 0);
            }
            pop(x, b, 1);
            real_binary(x, b, real, op);
        }
        if (!comparison)
            complex_component_store(b, real, home + j * width);
        else if (!j)
            push(x, b, 0);
        else {
            pop(x, b, 1);
            op2(b, op == T_EQ ? 0x21 : 0x09, 0xc8);
        }
    }
    if (!comparison) frame_address(b, 0, home);
}
static void emit_complex_assignment(Body *x, Buf *b, const Node *n, U32 depth) {
    const Node *place = ast + n->a;
    const U32 common = n->value;
    load_arithmetic_place(b, place);
    convert_complex(x, b, place->ty, common, 1);
    push(x, b, 0);
    emit_as(x, b, n->b, common, depth + 1u, 0);
    pop(x, b, 1);
    complex_binary(x, b, common, compound(n->op), complex_type(place->ty),
                   complex_type(ast[n->b].ty));
    convert_complex(x, b, common, place->ty, 1);
    pop(x, b, 2);
    store_arithmetic_place(b, place);
}
/* The va_list used by GCC and musl points to the next integer and SSE
 * register homes, the overflow stack area and the register save area. */
enum { VA_GP_END = ABI_GP_ARGS * 8, VA_SSE_END = VA_GP_END + ABI_SSE_ARGS * 16 };
void save_variadic_registers(Body *x, Buf *b) {
    const AbiArguments *named = &x->named_args;
    const U32 home = x->va_registers = reserve_frame(x, VA_SSE_END, 16, pos);
    for (U32 i = named->gp_used; i < ABI_GP_ARGS; i++) frame_store(b, abi_reg(i), home + 8u * i, 8);
    if (named->sse_used == ABI_SSE_ARGS) return;
    op2(b, 0x84, 0xc0); /* AL gives the caller's bound on live vector arguments. */
    const U32 no_sse = jump_flags(b, 0x84);
    for (U32 i = named->sse_used; i < ABI_SSE_ARGS; i++)
        xmm_frame_store(b, i, home + VA_GP_END + 16u * i, 8);
    branch_to(b, no_sse, b->n);
}
static void start_variadic(Body *x, Buf *b) {
    const AbiArguments *named = &x->named_args;
    op2(b, 0xc7, 0x00);
    le32(b, 8u * named->gp_used);
    op3(b, 0xc7, 0x40, 4);
    le32(b, VA_GP_END + 16u * named->sse_used);
    frame_address(b, 1, 16u + named->stack_bytes);
    op4(b, 0x48, 0x89, 0x48, 8);
    frame_address(b, 1, x->va_registers);
    op4(b, 0x48, 0x89, 0x48, 16);
}
static void advance_va_stack(Buf *b, const AbiType *shape) {
    const U32 align = shape->alignment, step = (U32)layout_align(shape->width, 8);
    op4(b, 0x48, 0x8b, 0x42, 8);
    if (align > 8) {
        op2(b, 0x48, 0x05);
        le32(b, align - 1u);
        op2(b, 0x48, 0x25);
        le32(b, 0u - align);
    }
    op3(b, 0x48, 0x8d, 0x88);
    le32(b, step);
    op4(b, 0x48, 0x89, 0x4a, 8);
}
static U32 check_va_gp(Buf *b, U32 gp) {
    op2(b, 0x8b, 0x0a);
    op3(b, 0x83, 0xf9, VA_GP_END - 8u * gp);
    return jump_flags(b, 0x87);
}
static U32 check_va_sse(Buf *b, U32 sse) {
    op4(b, 0x44, 0x8b, 0x42, 4);
    op3(b, 0x41, 0x81, 0xf8);
    le32(b, VA_SSE_END - 16u * sse);
    return jump_flags(b, 0x87);
}
static void va_register_address(Buf *b, int sse, U32 offset, int load) {
    /* r9 is the base, ecx and r8d hold the original GP and SSE offsets. */
    op4(b, sse ? 0x4b : 0x49, load ? 0x8b : 0x8d, 0x44, sse ? 0x01 : 0x09);
    put(b, offset);
}
static void next_variadic(Body *x, Buf *b, U32 type) {
    const AbiType shape = classify_abi(type);
    op3(b, 0x48, 0x89, 0xc2);
    U32 done = 0;
    if (shape.lane[0] < ABI_X87 && shape.lane[1] < ABI_X87) {
        const U32 gp_overflow = shape.gp_count ? check_va_gp(b, shape.gp_count) : 0;
        const U32 sse_overflow = shape.sse_count ? check_va_sse(b, shape.sse_count) : 0;
        op4(b, 0x4c, 0x8b, 0x4a, 16);
        if (shape.gp_count) op3(b, 0x83, 0x02, 8u * shape.gp_count);
        if (shape.sse_count) op4(b, 0x83, 0x42, 4, 16u * shape.sse_count);
        if (composite_value(type)) {
            const U32 home = reserve_register_lanes(x, type);
            for (U32 lane = 0; lane < ABI_LANES; lane++) {
                if (shape.lane[lane] == ABI_EMPTY) continue;
                const int vector = shape.lane[lane] == ABI_SSE;
                const U32 index = lane_register(&shape, lane, 0, 0);
                va_register_address(b, vector, (vector ? 16u : 8u) * index, 1);
                frame_store(b, 0, home + 8u * lane, 8);
            }
            frame_address(b, 0, home);
        } else
            va_register_address(b, shape.sse_count != 0, 0, 0);
        done = jump(b);
        if (gp_overflow) branch_to(b, gp_overflow, b->n);
        if (sse_overflow) branch_to(b, sse_overflow, b->n);
    }
    advance_va_stack(b, &shape);
    if (done) branch_to(b, done, b->n);
    if (!address_value(type))
        accumulator_load(b, 0x00, object_bytes(type),
                         narrow_integer(type) && !unsigned_integer(type));
}
static void emit_variadic(Body *x, Buf *b, const Node *n, U32 depth) {
    emit(x, b, n->a, depth + 1u);
    switch (n->kind) {
    case A_VA_START: start_variadic(x, b); break;
    case A_VA_ARG: next_variadic(x, b, n->ty); break;
    case A_VA_COPY:
        push(x, b, 0);
        emit(x, b, n->b, depth + 1u);
        pop(x, b, 2);
        copy_record(b, 24);
        break;
    default: break; /* va_end evaluates its operand and releases no allocation. */
    }
}
static void call(Body *x, Buf *b, const Node *n, U32 depth) {
    if (n->op & CALL_ABI_PLAN) {
        sysv_call(x, b, n, depth);
        return;
    }
    const int indirect = n->kind == A_INDIRECT_CALL;
    const Node *callee = indirect ? ast + n->value : 0;
    const int home = callee && callee->kind == A_VAR && x->v[callee->value].mode == VAR_OBJECT;
    const Signature *sig = signatures + n->c - SIGNATURE_BASE;
    const int unprototyped = sig->style == SIG_UNPROTOTYPED;
    const U16 *params = signature_params(sig);
    const U32 saved = x->sp;
    if (indirect && !home) {
        emit(x, b, n->value, depth + 1);
        push(x, b, 0);
    }
    const U32 in_reg = n->narg < ABI_GP_ARGS ? n->narg : ABI_GP_ARGS;
    const U32 on_stack = n->narg - in_reg;
    const U32 pad = (x->sp + on_stack) & 1u;
    call_stack(x, b, n->narg + pad, 1);
    U32 arg = n->b;
    for (U32 i = 0; i < n->narg; i++, arg = ast[arg].next) {
        U32 type = unprototyped ? value_type(arg) : params[i];
        if (unprototyped && value_integer(type)) type = promote(type);
        emit_as(x, b, arg, type, depth + 1, 0);
        const U32 offset = 8u * i;
        if (!offset)
            op4(b, 0x48, 0x89, 0x04, 0x24); /* mov [rsp],rax */
        else if (offset <= 127u) {
            op4(b, 0x48, 0x89, 0x44, 0x24);
            put(b, offset);
        } else
            stack_store(b, offset, 8);
    }
    for (U32 i = 0; i < in_reg; i++) pop(x, b, abi_reg(i));
    if (unprototyped) op2(b, 0x31, 0xc0); /* This call packet contains only integer registers. */
    if (home) {
        const U32 offset = x->v[callee->value].offset;
        if (compact_frame_home(offset))
            op3(b, 0xff, 0x55, offset);
        else {
            op2(b, 0xff, 0x95);
            le32(b, offset);
        }
    } else if (indirect) {
        const U32 offset = 8u * (on_stack + pad);
        if (!offset)
            op3(b, 0xff, 0x14, 0x24);
        else if (offset <= 127u)
            op4(b, 0xff, 0x54, 0x24, offset);
        else {
            op3(b, 0xff, 0x94, 0x24);
            le32(b, offset);
        }
    } else
        named_call(b, n->value);
    call_stack(x, b, on_stack + pad + (indirect && !home), 0);
    if (x->sp != saved) fail(0, "incorrect outgoing call frame");
}
static void step_accumulator(Buf *b, U64 bytes, int subtract) {
    if (bytes <= 127u)
        op4(b, 0x48, 0x83, subtract ? 0xe8 : 0xc0, (U32)bytes);
    else if (bytes <= INT32_MAX) {
        op2(b, 0x48, subtract ? 0x2d : 0x05);
        le32(b, (U32)bytes);
    } else {
        op2(b, 0x49, 0xb8);
        le64(b, bytes);
        op3(b, 0x4c, subtract ? 0x29 : 0x01, 0xc0); /* r8 is a temporary */
    }
}
static void scale_index(Buf *b, U64 stride) {
    if (stride == 1) return;
    if (stride <= 127u)
        op4(b, 0x48, 0x6b, 0xc0, (U32)stride);
    else if (stride <= INT32_MAX) {
        op3(b, 0x48, 0x69, 0xc0);
        le32(b, (U32)stride);
    } else {
        op2(b, 0x49, 0xb8);
        le64(b, stride);
        op4(b, 0x49, 0x0f, 0xaf, 0xc0);
    }
}
static void divide_pointer_distance(Buf *b, U64 stride) {
    if (stride == 1) return;
    if (!(stride & (stride - 1))) {
        U32 shift = 0;
        for (; stride > 1; stride >>= 1) ++shift;
        op4(b, 0x48, 0xc1, 0xf8, shift);
    } else {
        op2(b, 0x48, 0xb9);
        le64(b, stride);
        op2(b, 0x48, 0x99);
        op3(b, 0x48, 0xf7, 0xf9);
    }
}
/* Captured extents take fixed frame homes. Runtime objects use a
 * separately aligned stack span and save its entry stack pointer. */
enum { DYNAMIC_SCOPE_CAP = 384 };
typedef struct {
    U32 parent, checkpoint;
} DynamicScope;
static DynamicScope dynamic_scopes[DYNAMIC_SCOPE_CAP];
U32 ndynamic_scopes;
static U32 runtime_home(U32 type, U32 site) {
    const U64 extent = array_type(type) ? array_extent(type) : 0;
    if (!variable_extent(extent) || extent == ARRAY_PROTOTYPE || (U32)extent >= nruntime_extents) {
        fail(tok[site].offset, "variable array bound is unavailable");
        return 0;
    }
    return runtime_extents[(U32)extent].home;
}
static void require_runtime_flag(Buf *b, U32 opcode) {
    op4(b, opcode, 2, 0x0f, 0x0b); /* skip UD2 when the extent is valid */
}
void runtime_bounds(Body *x, Buf *b, U32 first, U32 last, U32 group) {
    for (U32 i = first; i < last && !errmsg; i++) {
        const RuntimeExtent *bound = runtime_extents + i;
        if (bound->group != group) continue;
        if (bound->node)
            emit_as(x, b, bound->node, TY_ULONG, 0, 0);
        else if (bound->count <= UINT32_MAX)
            imm(b, (U32)bound->count);
        else {
            op2(b, 0x48, 0xb8);
            le64(b, bound->count);
        }
        op3(b, 0x48, 0x85, 0xc0);
        require_runtime_flag(b, 0x7f); /* strictly positive */
        const U32 element = unqualified(bound->element);
        if (runtime_array(element)) {
            op4(b, 0x48, 0x0f, 0xaf, 0x85);
            le32(b, runtime_home(element, bound->site));
            require_runtime_flag(b, 0x71); /* fits signed LP64 */
        } else {
            const U64 width = object_size(element);
            if (width != 1) {
                scale_index(b, width);
                require_runtime_flag(b, 0x71);
            }
        }
        frame_store(b, 0, bound->home, 8);
    }
}
void dynamic_object(Buf *b, const Var *v) {
    frame_store(b, 4, v->area, 8); /* previous RSP */
    frame_load(b, runtime_home(v->ty, v->name), 8, 0);
    op4(b, 0x48, 0x83, 0xc0, 15);
    require_runtime_flag(b, 0x71);
    op4(b, 0x48, 0x83, 0xe0, 0xf0);
    op3(b, 0x48, 0x29, 0xc4); /* sub rsp,rax */
    if (v->alignment > 16) {
        op3(b, 0x48, 0x81, 0xe4);
        le32(b, 0u - v->alignment);
    }
    frame_store(b, 4, v->offset, 8); /* aligned start of the new object */
}
void enter_dynamic_scope(Body *x, U32 checkpoint, U32 site) {
    if (ndynamic_scopes == DYNAMIC_SCOPE_CAP) {
        fail(tok[site].offset, "too many variably modified declarations");
        return;
    }
    dynamic_scopes[ndynamic_scopes] = (DynamicScope){x->dynamic_scope, checkpoint};
    x->dynamic_scope = ++ndynamic_scopes;
}
U32 unwind_checkpoint(U32 from, U32 to, U32 site) {
    U32 checkpoint = 0;
    while (from != to) {
        if (!from) {
            fail(tok[site].offset, "jump enters a variably modified scope");
            return 0;
        }
        const DynamicScope *scope = dynamic_scopes + from - 1u;
        if (scope->checkpoint) checkpoint = scope->checkpoint;
        from = scope->parent;
    }
    return checkpoint;
}
void leave_dynamic_scope(Body *x, Buf *b, U32 before) {
    if (x->dynamic_scope != before && !errmsg)
        restore_dynamic_stack(b, unwind_checkpoint(x->dynamic_scope, before, pos));
    x->dynamic_scope = before;
}
static void multiply_runtime_stride(Buf *b, U32 pointer, U32 site) {
    op4(b, 0x48, 0x0f, 0xaf, 0x85);
    le32(b, runtime_home(unqualified(pointed_type(pointer)), site));
}
static void emit_pointer_operation(Body *x, Buf *b, const Node *n, U32 depth) {
    const U32 left = n->a, right = n->b;
    const U64 stride = (U64)n->c << 32 | n->value;
    if (pointer_type(n->ty)) {
        emit(x, b, left, depth + 1);
        if (stride && integer_atom(ast + right)) {
            const U64 offset = atom_value(ast + right) * stride;
            if (offset) {
                const U64 delta = n->op == '-' ? 0ull - offset : offset;
                const int negative = (delta >> 63) != 0;
                step_accumulator(b, negative ? 0ull - delta : delta, negative);
            }
            return;
        }
        push(x, b, 0);
        emit_as(x, b, right, TY_LONG, depth + 1, 0);
        if (n->op == '+' && (stride == 1 || stride == 2 || stride == 4 || stride == 8)) {
            pop(x, b, 1);
            const U32 scale = stride == 8 ? 3u : stride == 4 ? 2u : stride == 2 ? 1u : 0u;
            op4(b, 0x48, 0x8d, 0x04, 1u + (scale << 6)); /* lea rax,[rcx+rax*scale] */
        } else {
            if (stride)
                scale_index(b, stride);
            else
                multiply_runtime_stride(b, n->ty, pos);
            pop(x, b, 1);
            binop(b, n->op, 0, 1);
        }
    } else {
        /* Equality can compare a pointer with an integer null constant.
         * All comparisons and differences observe full-width addresses. */
        emit_as(x, b, left, TY_ULONG, depth + 1, 0);
        push(x, b, 0);
        emit_as(x, b, right, TY_ULONG, depth + 1, 0);
        pop(x, b, 1);
        binop(b, n->op, 1, 1);
        if (n->op == '-') {
            if (stride)
                divide_pointer_distance(b, stride);
            else {
                op2(b, 0x48, 0x99);
                op3(b, 0x48, 0xf7, 0xbd);
                le32(b, runtime_home(unqualified(pointed_type(value_type(left))), pos));
            }
        }
    }
}
/* Aligned 1-, 2-, 4- and 8-byte accesses are lock-free on AMD64.
 * XCHG and locked CMPXCHG supply sequentially consistent updates. */
static int atomic_lock_free(U32 type) {
    const U64 size = object_size(type);
    return size <= 8u && size && !(size & (size - 1u)) && object_alignment(type) >= size;
}
static U32 atomic_home(Body *x, U32 type) {
    const U32 alignment = object_alignment(type);
    return reserve_frame(x, object_size(type), alignment < 16u ? alignment : 16u, pos);
}
static void atomic_runtime_call(Body *x, Buf *b, U32 symbol) {
    const U32 pad = x->sp & 1u;
    call_stack(x, b, pad, 1);
    put(b, 0xe8);
    runtime_call_site(b, symbol);
    call_stack(x, b, pad, 0);
}
static void atomic_memory_value(Buf *b, U32 type) {
    if (!address_value(type))
        accumulator_load(b, 0x00, object_bytes(type),
                         narrow_integer(type) && !unsigned_integer(type));
}
static void atomic_bits_value(Body *x, Buf *b, U32 type) {
    if (address_value(type)) {
        const U32 home = atomic_home(x, type);
        frame_store(b, 0, home, object_bytes(type));
        frame_address(b, 0, home);
    } else if (narrow_integer(type))
        canonical_narrow(b, type);
}
static void atomic_value_home(Buf *b, U32 type, U32 home) {
    if (address_value(type)) {
        frame_address(b, 2, home);
        copy_record(b, object_size(type));
    } else
        frame_store(b, 0, home, object_bytes(type));
}
static void atomic_load_value(Body *x, Buf *b, U32 type) {
    if (atomic_lock_free(type)) {
        accumulator_load(b, 0x02, object_bytes(type), 0);
        atomic_bits_value(x, b, type);
    } else {
        const U32 output = atomic_home(x, type);
        op3(b, 0x48, 0x89, 0xd6);    /* object in RSI */
        frame_address(b, 2, output); /* result in RDX */
        put(b, 0xbf);
        le32(b, (U32)object_size(type));
        put(b, 0xb9);
        le32(b, 5); /* sequentially consistent */
        atomic_runtime_call(x, b, RUNTIME_ATOMIC_LOAD);
        frame_address(b, 0, output);
        atomic_memory_value(b, type);
    }
}
/* RDX is the destination and RAX the new value. Exchange returns the
 * old value, while assignment returns the converted new value. */
static void atomic_store_value(Body *x, Buf *b, U32 type, int exchange, int result) {
    if (atomic_lock_free(type)) {
        const U32 width = object_bytes(type);
        if (address_value(type)) accumulator_load(b, 0x00, width, 0);
        if (result && !exchange) op3(b, 0x48, 0x89, 0xc1);
        if (width == 2) put(b, 0x66);
        if (width == 8) put(b, 0x48);
        op2(b, width == 1 ? 0x86 : 0x87, 0x02); /* xchg [rdx], accumulator */
        if (result && !exchange) op3(b, 0x48, 0x89, 0xc8);
        if (result || exchange) atomic_bits_value(x, b, type);
        return;
    }
    if (!address_value(type)) {
        const U32 home = atomic_home(x, type);
        frame_store(b, 0, home, object_bytes(type));
        frame_address(b, 0, home);
    }
    op3(b, 0x48, 0x89, 0xd6);
    op3(b, 0x48, 0x89, 0xc2);
    put(b, 0xbf);
    le32(b, (U32)object_size(type));
    if (exchange) {
        const U32 out = atomic_home(x, type);
        frame_address(b, 1, out);
        op2(b, 0x41, 0xb8);
        le32(b, 5);
        atomic_runtime_call(x, b, RUNTIME_ATOMIC_EXCHANGE);
        frame_address(b, 0, out);
        atomic_memory_value(b, type);
    } else {
        if (result) push(x, b, 0);
        put(b, 0xb9);
        le32(b, 5);
        atomic_runtime_call(x, b, RUNTIME_ATOMIC_STORE);
        if (result) {
            pop(x, b, 0);
            atomic_memory_value(b, type);
        }
    }
}
/* RDI points to the atomic object, RSI to expected and RDX to desired. */
static void atomic_compare_values(Body *x, Buf *b, U32 type) {
    if (!atomic_lock_free(type)) {
        op3(b, 0x48, 0x89, 0xd1);
        op3(b, 0x48, 0x89, 0xf2);
        op3(b, 0x48, 0x89, 0xfe);
        put(b, 0xbf);
        le32(b, (U32)object_size(type));
        op2(b, 0x41, 0xb8);
        le32(b, 5);
        op2(b, 0x41, 0xb9);
        le32(b, 5);
        atomic_runtime_call(x, b, RUNTIME_ATOMIC_COMPARE);
        return;
    }
    const U32 width = object_bytes(type);
    accumulator_load(b, 0x06, width, 0);
    if (width < 4u)
        op4(b, 0x44, 0x0f, width == 1 ? 0xb6 : 0xb7, 0x02);
    else
        op3(b, width == 8 ? 0x4c : 0x44, 0x8b, 0x02); /* desired in R8 */
    put(b, 0xf0);
    if (width == 2) put(b, 0x66);
    op4(b, width == 8 ? 0x4c : 0x44, 0x0f, width == 1 ? 0xb0 : 0xb1, 0x07);
    const U32 success = jump_flags(b, 0x84);
    scalar_store(b, 0, 0x06, width);
    op2(b, 0x31, 0xc0);
    const U32 end = jump(b);
    branch_to(b, success, b->n);
    imm(b, 1);
    branch_to(b, end, b->n);
}
static void convert_atomic_value(Body *x, Buf *b, U32 from, U32 to) {
    if (floating_operands(from, to)) {
        if (complex_type(from) || complex_type(to))
            convert_complex(x, b, from, to, 1);
        else
            convert_real(x, b, from, to, 1);
    } else if (wide_integer(to) && !wide_integer(from) && !pointer_type(from) &&
               !unsigned_integer(from))
        op3(b, 0x48, 0x63, 0xc0);
    else
        project_integer(b, from, to, 1);
}
static void prepare_atomic_operand(Body *x, Buf *b, U32 type, U32 common, U32 right, U32 depth) {
    if (right)
        emit_as(x, b, right, pointer_type(type) ? TY_LONG : common, depth + 1u, 1);
    else {
        imm(b, 1);
        convert_atomic_value(x, b, TY_INT, common);
    }
    if (pointer_type(type)) {
        const U64 size = object_size(pointed_type(type));
        if (size)
            scale_index(b, size);
        else
            multiply_runtime_stride(b, type, pos);
    }
}
static void atomic_fetch_delta(Body *x, Buf *b, U32 type, U32 right, U32 op, int previous,
                               U32 depth) {
    const U32 width = object_bytes(type);
    push(x, b, 2);
    prepare_atomic_operand(x, b, type, type, right, depth);
    if (op == '-') word_op(b, 0xf7, 0xd8, width == 8);
    pop(x, b, 2);
    if (!previous) op3(b, 0x48, 0x89, 0xc1);
    put(b, 0xf0);
    if (width == 2) put(b, 0x66);
    if (width == 8) put(b, 0x48);
    op3(b, 0x0f, width == 1 ? 0xc0 : 0xc1, 0x02);
    if (!previous) word_op(b, 0x01, 0xc8, width == 8);
    if (narrow_integer(type)) canonical_narrow(b, type);
}
/* Preserve the address and RHS across retries. On failure CMPXCHG
 * replaces the saved expected value, so no separate reload is needed. */
static void atomic_modify(Body *x, Buf *b, U32 type, U32 common, U32 right, U32 op, int previous,
                          U32 depth) {
    if (atomic_lock_free(type) &&
        (pointer_type(type) || (value_integer(type) && value_integer(common))) && type != TY_BOOL &&
        (op == '+' || op == '-')) {
        atomic_fetch_delta(x, b, type, right, op, previous, depth);
        return;
    }
    const U32 homes = reserve_frame(x, 16, 8, pos), rhs = homes + 8u;
    const U32 before = atomic_home(x, type), after = atomic_home(x, type);
    frame_store(b, 2, homes, 8);
    prepare_atomic_operand(x, b, type, common, right, depth);
    frame_store(b, 0, rhs, 8);
    frame_load(b, homes, 8, 0);
    op3(b, 0x48, 0x89, 0xc2);
    atomic_load_value(x, b, type);
    atomic_value_home(b, type, before);
    const U32 retry = b->n;
    frame_address(b, 0, before);
    atomic_memory_value(b, type);
    convert_atomic_value(x, b, type, common);
    push(x, b, 0);
    frame_load(b, rhs, 8, 0);
    pop(x, b, 1);
    if (complex_type(common))
        complex_binary(x, b, common, op, complex_type(type), right && complex_type(ast[right].ty));
    else if (floating_type(common))
        real_binary(x, b, common, op);
    else
        binop(b, op, unsigned_integer(common), qword_scalar(common));
    convert_atomic_value(x, b, common, type);
    atomic_value_home(b, type, after);
    frame_load(b, homes, 8, 0);
    op3(b, 0x48, 0x89, 0xc7);
    frame_address(b, 6, before);
    frame_address(b, 2, after);
    atomic_compare_values(x, b, type);
    op2(b, 0x85, 0xc0);
    branch_to(b, jump_flags(b, 0x84), retry);
    frame_address(b, 0, previous ? before : after);
    atomic_memory_value(b, type);
}
static void emit_atomic_builtin(Body *x, Buf *b, const Node *n, U32 depth) {
    const U32 op = n->op, type = n->value;
    for (U32 arg = n->c; arg; arg = ast[arg].next) emit(x, b, arg, depth + 1u);
    if (op >= ATOMIC_THREAD_FENCE) {
        if (op == ATOMIC_THREAD_FENCE) op3(b, 0x0f, 0xae, 0xf0);
        return;
    }
    emit(x, b, n->a, depth + 1u);
    if (op == ATOMIC_IS_LOCK_FREE) {
        imm(b, (U32)atomic_lock_free(type));
        return;
    }
    op3(b, 0x48, 0x89, 0xc2);
    if (op == ATOMIC_LOAD) {
        atomic_load_value(x, b, type);
        return;
    }
    if (op >= ATOMIC_ADD && op <= ATOMIC_XOR) {
        static const U8 ops[] = {'+', '-', '&', '|', '^'};
        atomic_modify(x, b, type, type, n->b, ops[op - ATOMIC_ADD], 1, depth);
        return;
    }
    push(x, b, 2);
    if (op == ATOMIC_COMPARE) {
        emit(x, b, ast[n->a].next, depth + 1u);
        push(x, b, 0);
        emit_as(x, b, n->b, type, depth + 1u, 1);
        if (!address_value(type)) {
            const U32 home = atomic_home(x, type);
            frame_store(b, 0, home, object_bytes(type));
            frame_address(b, 0, home);
        }
        op3(b, 0x48, 0x89, 0xc2);
        pop(x, b, 6);
        pop(x, b, 7);
        atomic_compare_values(x, b, type);
    } else {
        emit_as(x, b, n->b, type, depth + 1u, 1);
        pop(x, b, 2);
        atomic_store_value(x, b, type, op == ATOMIC_EXCHANGE, 0);
    }
}
void emit(Body *x, Buf *b, U32 id, U32 depth) {
    if (errmsg) return;
    if (!id || depth > LIM_DEPTH) {
        fail(tok[pos].offset, "empty or too deep expression");
        return;
    }
    const Node *n = &ast[id];
    const U32 a = n->a, c = n->b, k = n->op;
    if (HOST_UNLIKELY(k & (QUAL_ATOMIC | QUAL_VOLATILE)) && object_place(n->kind)) {
        if (k & QUAL_ATOMIC) {
            address(x, b, id, depth);
            if (!errmsg) atomic_load_value(x, b, n->ty);
            return;
        }
        if (composite_value(n->ty) || n->ty == TY_LDOUBLE) {
            const Var snapshot = reserve_return_object(x, b, n->ty);
            address(x, b, id, depth);
            op3(b, 0x48, 0x89, 0xd0);
            automatic_address(b, &snapshot, 2, 0);
            copy_record(b, object_size(n->ty));
            return;
        }
    }
    switch (n->kind) {
    case A_CONST: imm(b, n->value); return;
    case A_REAL: real_immediate(x, b, n->ty, (RealBits){(U64)a << 32 | n->value, (U16)c}); return;
    case A_COMPLEX: emit_complex_literal(x, b, n, depth); return;
    case A_ATOMIC: emit_atomic_builtin(x, b, n, depth); return;
    case A_STRING: literal_address(b, n->value); return;
    case A_CONST64:
        if (a == 0xffffffffu && (n->value >> 31)) {
            op3(b, 0x48, 0xc7, 0xc0);
            le32(b, n->value);
        } else {
            op2(b, 0x48, 0xb8);
            le64(b, (U64)a << 32 | n->value);
        }
        return;
    case A_CAST: emit(x, b, a, depth); return; /* representation-preserving view */
    case A_WIDTH_CAST:
        /* Interpret the child at its own type, exactly once. A
         * cross-width chain must retain each intermediate value.
         * LOWER-BOUND.md, Explicit integer width casts. */
        emit_as(x, b, a, n->ty, depth, 1);
        return;
    case A_VAR:
        if (indirect_storage(x->v + n->value)) {
            frame_load(b, x->v[n->value].offset, 8, 0);
            if (!address_value(n->ty))
                accumulator_load(b, 0x00, object_bytes(n->ty),
                                 narrow_integer(n->ty) && !unsigned_integer(n->ty));
        } else if (address_value(n->ty))
            frame_address(b, 0, x->v[n->value].offset);
        else
            frame_load(b, x->v[n->value].offset, object_bytes(n->ty),
                       narrow_integer(n->ty) && !unsigned_integer(n->ty));
        return;
    case A_ADDRESS:
        if (ast[a].kind == A_VAR && x->v[ast[a].value].mode == VAR_OBJECT)
            frame_address(b, 0, x->v[ast[a].value].offset);
        else if (ast[a].kind == A_FUNCTION)
            function_address(b, ast[a].value);
        else if (ast[a].kind == A_STRING)
            literal_address(b, ast[a].value);
        else {
            address(x, b, a, depth + 1);
            op3(b, 0x48, 0x89, 0xd0);
        }
        return;
    case A_FUNCTION: function_address(b, n->value); return;
    case A_RUNTIME_SIZE:
        runtime_bounds(x, b, n->b, n->c, n->op);
        if (a) emit(x, b, a, depth + 1u);
        frame_load(b, runtime_extents[n->value].home, 8, 0);
        return;
    case A_RUNTIME_CAST:
        runtime_bounds(x, b, n->b, n->c, n->op);
        emit(x, b, a, depth + 1u);
        return;
    case A_COMPOUND:
        if (word_pair(n->ty) && n->a) {
            const Initializer *v = initializers + n->a - 1u;
            if (!v->next && ast[v->node].kind == A_PAIR) {
                emit(x, b, v->node, depth + 1u);
                return;
            }
        }
        compound_address(x, b, id);
        if (address_value(n->ty))
            op3(b, 0x48, 0x89, 0xd0);
        else
            accumulator_load(b, 0x02, object_bytes(n->ty),
                             narrow_integer(n->ty) && !unsigned_integer(n->ty));
        return;
    case A_DEREF:
        if (n->ty == TY_CHAR && ast[a].kind == A_VAR && plain_char_param(x, ast[a].value)) {
            const U32 disp = x->v[ast[a].value].offset;
            if (compact_frame_home(disp))
                op4(b, 0x48, 0x8b, 0x45, disp);
            else
                frame_load(b, disp, 8, 0);
        } else
            emit(x, b, a, depth + 1);
        if (n->ty != TY_VOID && !address_value(n->ty) && !function_type(n->ty))
            accumulator_load(b, 0x00, object_bytes(n->ty),
                             narrow_integer(n->ty) && !unsigned_integer(n->ty));
        return;
    case A_POINTER_OP: emit_pointer_operation(x, b, n, depth); return;
    case A_MEMBER:
        if (!lvalue(a) && word_pair(ast[a].ty)) {
            emit(x, b, a, depth + 1);
            if (n->value)
                op4(b, 0x48, 0xc1, 0xe8, 32);
            else
                op2(b, 0x89, 0xc0);
        } else {
            address(x, b, id, depth);
            if (address_value(n->ty))
                op3(b, 0x48, 0x89, 0xd0);
            else
                accumulator_load(b, 0x02, object_bytes(n->ty),
                                 narrow_integer(n->ty) && !unsigned_integer(n->ty));
        }
        return;
    case A_BIT_FIELD:
        address(x, b, id, depth);
        load_field(b, n);
        return;
    case A_PAIR:
        emit(x, b, a, depth + 1);
        op2(b, 0x89, 0xc0);
        push(x, b, 0);
        emit(x, b, c, depth + 1);
        op4(b, 0x48, 0xc1, 0xe0, 32);
        pop(x, b, 1);
        op3(b, 0x48, 0x09, 0xc8);
        return;
    case A_TLS_DATA:
        tls_address(x, b, n->value);
        if (address_value(n->ty))
            op3(b, 0x48, 0x89, 0xd0);
        else
            accumulator_load(b, 0x02, object_bytes(n->ty),
                             narrow_integer(n->ty) && !unsigned_integer(n->ty));
        return;
    case A_DATA:
        if (address_value(n->ty)) {
            address(x, b, id, depth);
            op3(b, 0x48, 0x89, 0xd0);
            return;
        }
        if (local_data(data + n->value)) {
            accumulator_load(b, 0x05, object_bytes(n->ty),
                             narrow_integer(n->ty) && !unsigned_integer(n->ty));
            emit_ref(b, n->value, REF_STATIC_DATA);
            return;
        }
        /* fall through */
    case A_INDEX:
        address(x, b, id, depth);
        if (n->ty == TY_LDOUBLE)
            op3(b, 0x48, 0x89, 0xd0);
        else
            accumulator_load(b, 0x02, object_bytes(n->ty),
                             narrow_integer(n->ty) && !unsigned_integer(n->ty));
        return;
    case A_BYTE_INDEX:
        /* Canonicalize the unsigned index before addressing. Its
         * evaluation may call out, so load the base afterwards.
         * One byte operand, without an intermediate address.
         * LOWER-BOUND.md, Borrowed unsigned byte reads. */
        emit_as(x, b, a, TY_ULONG, depth + 1, 0);
        if (errmsg) return;
        op3(b, 0x48, 0x8b, 0x95);
        le32(b, x->v[n->value].offset); /* mov rdx,[rbp+disp32] */
        op4(b, 0x0f, 0xb6, 0x04, 0x02); /* movzx eax,byte [rdx+rax] */
        return;
    case A_BYTE_OFFSET:
        /* Use the current full home after index evaluation.
         * Only a separate discarded for-update item may change
         * it; the private binding cannot escape into the index.
         * LOWER-BOUND.md, Borrowed byte offsets at calls. */
        emit_as(x, b, a, TY_ULONG, depth + 1, 0);
        if (!errmsg) {
            op3(b, 0x48, 0x03, 0x85);
            le32(b, x->v[n->value].offset);
        }
        return;
    case A_VA_START:
    case A_VA_ARG:
    case A_VA_COPY:
    case A_VA_END: emit_variadic(x, b, n, depth); return;
    case A_COPY_FIXED: fail(tok[c].offset, copy_discard); return;
    case A_CALL:
    case A_INDIRECT_CALL:
        call(x, b, n, depth);
        if (!errmsg && narrow_integer(n->ty)) canonical_narrow(b, n->ty);
        return;
    case A_CTZ:
    case A_CLZLL:
    case A_CTZLL: {
        const int leading = n->kind == A_CLZLL;
        const int full = n->kind != A_CTZ;
        emit_as(x, b, a, full ? TY_ULLONG : TY_UINT, depth + 1, 0);
        if (errmsg) return;
        /* On nonzero inputs, BSF at its input width returns a canonical int.
         * BSR64 returns an index m in [0,63] in full RAX, so XOR AL
         * changes only the low six bits to 63-m. No LZCNT or helper.
         * LOWER-BOUND.md, Aligned byte cursors and Backward byte search. */
        if (leading) {
            op4(b, 0x48, 0x0f, 0xbd, 0xc0);
            op2(b, 0x34, 0x3f);
        } else {
            if (full) put(b, 0x48);
            op3(b, 0x0f, 0xbc, 0xc0);
        }
        return;
    }
    case A_UNARY:
        emit(x, b, a, depth + 1);
        if (k == '!') {
            test_zero(b, ast[a].ty);
            boolcc(b, 0x94);
        } else if (floating_type(n->ty))
            real_negate(x, b, n->ty);
        else if (complex_type(n->ty))
            negate_complex(x, b, n->ty);
        else
            word_op(b, 0xf7, k == '-' ? 0xd8 : 0xd0, wide_integer(n->ty));
        return;
    case A_CHOICE: {
        const int wide = qword_scalar(n->ty) || floating_or_complex(n->ty);
        emit(x, b, a, depth + 1);
        U32 otherwise = jump_if(b, 0x84, ast[a].ty);
        /* Convert in each selected edge, not before the fork or
         * after losing the source type at the merge. Keep dword
         * joins unchanged. LOWER-BOUND.md, Backward byte search and scalar operations. */
        if (wide)
            emit_as(x, b, c, n->ty, depth + 1, 0);
        else
            emit(x, b, c, depth + 1);
        U32 end = jump(b);
        branch_to(b, otherwise, b->n);
        if (wide)
            emit_as(x, b, n->c, n->ty, depth + 1, 0);
        else
            emit(x, b, n->c, depth + 1);
        branch_to(b, end, b->n);
        return;
    }
    case A_BINARY: {
        if (k == ',') {
            emit(x, b, a, depth + 1);
            emit(x, b, c, depth + 1);
            return;
        }
        const U32 common = n->value;
        if (floating_type(common)) {
            emit_as(x, b, a, common, depth + 1, 0);
            push(x, b, 0);
            emit_as(x, b, c, common, depth + 1, 0);
            pop(x, b, 1);
            real_binary(x, b, common, k);
            return;
        }
        if (complex_type(common)) {
            emit_as(x, b, a, common, depth + 1, 0);
            push(x, b, 0);
            emit_as(x, b, c, common, depth + 1, 0);
            pop(x, b, 1);
            complex_binary(x, b, common, k, complex_type(ast[a].ty), complex_type(ast[c].ty));
            return;
        }
        const int shift = k == T_SHL || k == T_SHR;
        const int wide = wide_integer(shift ? n->ty : common);
        const int reconcile = wide && !shift;
        if (reconcile)
            emit_as(x, b, a, common, depth + 1, 0);
        else
            emit(x, b, a, depth + 1);
        if (shift && wide && ast[c].kind == A_CONST && ast[c].value < 64u) {
            /* A pure, in-range count needs neither CL nor an LHS spill.
             * Substitute it with RAX still holding the left value. */
            const U32 count = ast[c].value;
            if (!errmsg && count) {
                word_op(b, count == 1u ? 0xd1 : 0xc1, shift_operand(k, unsigned_integer(n->ty)), 1);
                if (count != 1u) put(b, count);
            }
            return;
        }
        if (k == T_LOG_AND || k == T_LOG_OR) {
            U32 shorted = jump_if(b, k == T_LOG_AND ? 0x84 : 0x85, ast[a].ty);
            emit(x, b, c, depth + 1);
            test_zero(b, ast[c].ty);
            boolcc(b, 0x95);
            U32 end = jump(b);
            branch_to(b, shorted, b->n);
            imm(b, k == T_LOG_OR);
            branch_to(b, end, b->n);
            return;
        }
        push(x, b, 0);
        if (reconcile)
            emit_as(x, b, c, common, depth + 1, 0);
        else
            emit(x, b, c, depth + 1);
        if (wide && k == '-') {
            /* RHS is RAX; LHS is the already-owned top temporary.
             * Subtract into that slot and pop the result, not a copy. */
            op4(b, 0x48, 0x29, 0x04, 0x24); /* sub [rsp],rax */
            pop(x, b, 0);
            return;
        }
        pop(x, b, 1);
        const U32 ty = shift ? n->ty : common;
        binop(b, k, unsigned_integer(ty), wide);
        return;
    }
    case A_ASSIGN: {
        const U32 ty = n->ty, width = object_bytes(ty), common = n->value;
        const Node *place = ast + a;
        address(x, b, a, depth);
        if (place->op & QUAL_ATOMIC) {
            if (k == '=') {
                push(x, b, 2);
                emit_as(x, b, c, ty, depth + 1u, 1);
                pop(x, b, 2);
                atomic_store_value(x, b, ty, 0, 1);
            } else
                atomic_modify(x, b, ty, pointer_type(ty) ? ty : common, c, compound(k), 0, depth);
            return;
        }
        push(x, b, 2);
        if (k != '=' && floating_type(common)) {
            emit_real_assignment(x, b, n, depth);
            return;
        }
        if (k != '=' && complex_type(common)) {
            emit_complex_assignment(x, b, n, depth);
            return;
        }
        if (composite_value(ty) || ty == TY_LDOUBLE) {
            emit_as(x, b, c, ty, depth + 1, 0);
            pop(x, b, 2);
            copy_record(b, object_size(ty));
            return;
        }
        if (k == '=')
            emit_as(x, b, c, ty, depth + 1, 1);
        else if (pointer_type(ty)) {
            accumulator_load(b, 0x02, 8, 0);
            push(x, b, 0);
            emit_as(x, b, c, TY_LONG, depth + 1, 0);
            const U64 stride = (U64)n->c << 32 | common;
            if (stride)
                scale_index(b, stride);
            else
                multiply_runtime_stride(b, ty, pos);
            pop(x, b, 1);
            binop(b, compound(k), 0, 1);
        } else {
            const U32 op = compound(k);
            const int wide = wide_integer(common);
            const int signed_load = !unsigned_integer(ty) && (width < 4u || (width == 4u && wide));
            if (place->kind == A_BIT_FIELD) {
                load_field(b, place);
                if (wide && !wide_integer(ty) && signed_load) op3(b, 0x48, 0x63, 0xc0);
            } else {
                accumulator_load(b, 0x02, width, signed_load);
                if (wide && width < 4u && signed_load) op3(b, 0x48, 0x63, 0xc0);
            }
            push(x, b, 0);
            if (wide && op != T_SHL && op != T_SHR)
                emit_as(x, b, c, common, depth + 1, 0);
            else
                emit(x, b, c, depth + 1);
            pop(x, b, 1);
            binop(b, op, unsigned_integer(common), wide);
            project_integer(b, common, ty, 1);
        }
        pop(x, b, 2);
        if (place->kind == A_BIT_FIELD)
            store_field(b, place);
        else
            scalar_store(b, 0, 0x02, width);
        return;
    }
    case A_CHANGE: {
        const U32 ty = n->ty, width = object_bytes(ty);
        const int wide = qword_scalar(ty);
        if (ast[a].op & QUAL_ATOMIC) {
            address(x, b, a, depth);
            atomic_modify(x, b, ty, promote(ty), 0, k == T_INC ? '+' : '-', n->value != 0, depth);
            return;
        }
        const Node *place = ast + a;
        address(x, b, a, depth);
        if (floating_type(ty)) {
            emit_real_change(x, b, n);
            return;
        }
        if (place->kind == A_BIT_FIELD)
            load_field(b, place);
        else
            accumulator_load(b, 0x02, width, narrow_integer(ty) && !unsigned_integer(ty));
        if (n->value) word_op(b, 0x89, 0xc1, wide); /* postfix: save old value */
        if (pointer_type(ty)) {
            const U64 stride = (U64)n->c << 32 | c;
            if (stride)
                step_accumulator(b, stride, k == T_DEC);
            else {
                op3(b, 0x48, k == T_DEC ? 0x2b : 0x03, 0x85);
                le32(b, runtime_home(unqualified(pointed_type(ty)), pos));
            }
        } else {
            word_op(b, 0x83, k == T_INC ? 0xc0 : 0xe8, wide);
            put(b, 1);
            project_integer(b, promote(ty), ty, 1);
        }
        if (place->kind == A_BIT_FIELD)
            store_field(b, place);
        else
            scalar_store(b, 0, 0x02, width);
        if (n->value) word_op(b, 0x89, 0xc8, wide);
        return;
    }
    default: fail(0, "invalid internal expression"); return;
    }
}
static void frame_zero(Buf *b, U32 offset, U32 bytes) {
    if (bytes <= 8u) {
        /* Short runs cost a single zero carrier and at most four stores. */
        op2(b, 0x31, 0xc0);
        for (U32 width = 8; bytes; width >>= 1)
            if (bytes >= width) {
                frame_store(b, 0, offset, width);
                offset += width;
                bytes -= width;
            }
    } else {
        frame_address(b, 7, offset);
        op2(b, 0x31, 0xc0);
        put(b, 0xb9);
        le32(b, bytes);
        op2(b, 0xf3, 0xaa); /* rep stosb */
    }
}
static void automatic_address(Buf *b, const Var *v, U32 reg, U32 offset) {
    if (v->mode != VAR_ALIGNED) {
        frame_address(b, reg, v->offset + offset);
        return;
    }
    op3(b, 0x48, 0x8b, 0x85 | (reg << 3));
    le32(b, v->offset);
    if (offset) {
        op3(b, 0x48, 0x81, 0xc0 | reg);
        le32(b, offset);
    }
}
void align_automatic(Buf *b, const Var *v) {
    if (v->mode != VAR_ALIGNED) return;
    frame_address(b, 0, v->area);
    op2(b, 0x48, 0x05);
    le32(b, v->alignment - 1u);
    op2(b, 0x48, 0x25);
    le32(b, 0u - v->alignment);
    frame_store(b, 0, v->offset, 8);
}
static void zero_initializer_range(Buf *b, const Var *v, U32 offset, U32 bytes) {
    if (v->mode != VAR_ALIGNED) {
        frame_zero(b, v->offset + offset, bytes);
        return;
    }
    automatic_address(b, v, 7, offset);
    op2(b, 0x31, 0xc0);
    put(b, 0xb9);
    le32(b, bytes);
    op2(b, 0xf3, 0xaa);
}
void emit_initializer(Body *x, Buf *b, const Var *v, U32 first) {
    if (array_type(v->ty) || agg(v->ty)) {
        const U32 bytes = (U32)object_size(v->ty);
        U32 covered = 0;
        for (U32 i = first; i && initializers[i - 1u].offset == covered;
             i = initializers[i - 1u].next)
            covered += initializers[i - 1u].bytes;
        if (covered != bytes) zero_initializer_range(b, v, 0, bytes);
    }
    for (U32 i = first; i && !errmsg; i = initializers[i - 1u].next) {
        const Initializer *entry = initializers + i - 1u;
        const U32 offset = entry->offset;
        if (entry->kind == INIT_EXPRESSION) {
            emit_as(x, b, entry->node, entry->ty, 0, 0);
            if (composite_value(entry->ty) || entry->ty == TY_LDOUBLE) {
                automatic_address(b, v, 2, offset);
                copy_record(b, entry->bytes);
            } else if (v->mode == VAR_ALIGNED) {
                automatic_address(b, v, 2, offset);
                scalar_store(b, 0, 0x02, entry->bytes);
            } else
                frame_store(b, 0, v->offset + offset, entry->bytes);
        } else if (entry->kind == INIT_BIT_FIELD) {
            const Member *member = members + entry->member - 1u;
            emit_as(x, b, entry->node, entry->ty, 0, 0);
            automatic_address(b, v, 2, offset);
            const Node field = {.ty = entry->ty,
                                .c = (unsigned_integer(entry->ty) ? UNSIGNED_BIT_FIELD : 0) |
                                     (U32)member->width << 8 | member->shift};
            store_field(b, &field);
        } else if (entry->kind == INIT_CLEAR)
            zero_initializer_range(b, v, offset, entry->bytes);
        else {
            literal_address(b, entry->node);
            op3(b, 0x48, 0x89, 0xc6);
            automatic_address(b, v, 7, offset);
            put(b, 0xb9);
            le32(b, entry->bytes);
            op2(b, 0xf3, 0xa4); /* rep movsb */
        }
    }
}
static void compound_address(Body *x, Buf *b, U32 id) {
    Node *n = ast + id;
    const U32 alignment = object_alignment(n->ty);
    Var v = {.name = n->c,
             .ty = n->ty,
             .mode = alignment > 16u ? VAR_ALIGNED : VAR_OBJECT,
             .offset = n->value,
             .alignment = alignment,
             .area = n->b};
    if (!v.offset) {
        place_object(x, &v);
        n->value = v.offset;
        n->b = v.area;
    }
    if (errmsg) return;
    align_automatic(b, &v);
    emit_initializer(x, b, &v, n->a);
    automatic_address(b, &v, 2, 0);
}
U32 skip_nonnull_home(Body *x, Buf *b, U32 slot) {
    const U32 disp = x->v[slot].offset;
    const int compact = compact_frame_home(disp);
    /* Compare the full initialized home, not the pointee. Only
     * nonnull takes the false edge of the branch-only negation. */
    op3(b, 0x48, 0x83, compact ? 0x7d : 0xbd);
    if (compact)
        put(b, disp);
    else
        le32(b, disp);
    put(b, 0);
    return jump_flags(b, 0x85u);
}
void emit_byte_step(Body *x, Buf *b, U32 slot, U32 stride) {
    const U32 disp = x->v[slot].offset;
    /* Both formal and local homes use one RMW at their true offset.
     * LOWER-BOUND.md, Discarded unsigned-long increment. */
    const int increment = !stride || stride == STEP_ULONG_INC;
    const int compact = compact_frame_home(disp);
    op3(b, 0x48, increment ? 0xff : 0x83, compact ? 0x45 : 0x85);
    if (compact)
        put(b, disp);
    else
        le32(b, disp);
    if (!increment) put(b, stride);
}
