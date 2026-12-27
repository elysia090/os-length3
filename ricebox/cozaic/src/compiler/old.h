#ifndef COZAIC_OLD_H
#define COZAIC_OLD_H

#include "base.h"
#include "type.h"
#include "source.h"
#include "scope.h"
#include "tree.h"

/* Machine bytes emitted here are target x86-64, not compiler-host instructions.
 * Temporaries are words on the run-time stack, counted separately from fixed
 * frame bytes. Scalars use EAX or RAX by width; RDX is an lvalue address. */
enum {
    REF_LOCAL_CALL = 0,
    REF_STATIC_DATA = 1,
    REL_PC32_LITERAL = 2,
    REF_FUNCTION_ADDRESS = 3,
    REL_PLT32 = 4,
    REL_GOTPCREL = 9,
    REL_TLSGD = 19,
    REL_TLSLD = 20,
    REL_DTPOFF32 = 21,
    REL_GOTTPOFF = 22,
    REL_TPOFF32 = 23,
    REF_RUNTIME_CALL = 24
};
enum RuntimeSymbol {
    RUNTIME_TLS,
    RUNTIME_MULSC3,
    RUNTIME_MULDC3,
    RUNTIME_MULXC3,
    RUNTIME_DIVSC3,
    RUNTIME_DIVDC3,
    RUNTIME_DIVXC3,
    RUNTIME_ATOMIC_LOAD,
    RUNTIME_ATOMIC_STORE,
    RUNTIME_ATOMIC_EXCHANGE,
    RUNTIME_ATOMIC_COMPARE,
    RUNTIME_SYMBOLS
};
typedef struct {
    U16 address_lo;
    TokenIndex index;
    U8 address_hi, kind;
} Rel;

extern Buf compiled_code;
typedef struct {
    const U8 *text;
    U32 length;
} RuntimeName;
extern const RuntimeName runtime_names[RUNTIME_SYMBOLS];
extern U32 tls_model;
extern U32 runtime_called;
extern Rel rel[LIM_RELOC];
extern U32 nr, local_tail;
extern U32 ndynamic_scopes;

void write32(U8 *p, U32 x);
void le16(Buf *b, U32 word);
void le64(Buf *b, U64 word);
void op3(Buf *b, U32 a, U32 c, U32 d);
void patch32(Buf *b, U32 where, U32 a);
void align(Buf *b, U32 alignment);
void test_zero(Buf *b, U32 ty);
void scalar_store(Buf *b, U32 r, U32 operand, U32 width);
void accumulator_load(Buf *b, U32 operand, U32 width, int sign);
U32 abi_reg(U32 i);
void emit_as(Body *x, Buf *b, U32 id, U32 to, U32 depth, int want_value);
AbiArguments sysv_formals(Body *x, Buf *b, const U16 *carriers);
void sysv_return(Body *x, Buf *b, U32 type);
void save_variadic_registers(Body *x, Buf *b);
void runtime_bounds(Body *x, Buf *b, U32 first, U32 last, U32 group);
void dynamic_object(Buf *b, const Var *v);
void enter_dynamic_scope(Body *x, U32 checkpoint, U32 site);
U32 unwind_checkpoint(U32 from, U32 to, U32 site);
void leave_dynamic_scope(Body *x, Buf *b, U32 before);
void emit(Body *x, Buf *b, U32 id, U32 depth);
void align_automatic(Buf *b, const Var *v);
void emit_initializer(Body *x, Buf *b, const Var *v, U32 first);
U32 skip_nonnull_home(Body *x, Buf *b, U32 slot);
void emit_byte_step(Body *x, Buf *b, U32 slot, U32 stride);

static inline U32 relocation_address(const Rel *r) {
    return r->address_lo | ((U32)r->address_hi << 16);
}
static inline void short_field(Buf *b, U64 word) {
    while (b->n < b->cap) {
        b->p[b->n++] = (U8)word;
        word >>= 8;
    }
    fail(0, "module exceeds output capacity");
}
static inline void le32(Buf *b, U32 word) {
    if (b->cap - b->n < 4u) {
        short_field(b, word);
        return;
    }
    write32(b->p + b->n, word);
    b->n += 4;
}
static inline void op2(Buf *b, U32 a, U32 c) { le16(b, (a & 255u) | (c << 8)); }
static inline void op4(Buf *b, U32 a, U32 c, U32 d, U32 e) {
    le32(b, (a & 255u) | ((c & 255u) << 8) | ((d & 255u) << 16) | (e << 24));
}
static inline U32 read32(const U8 *p) {
    return (U32)p[0] | (U32)p[1] << 8 | (U32)p[2] << 16 | (U32)p[3] << 24;
}
static inline U32 hole(Buf *b) {
    U32 at = b->n;
    le32(b, 0);
    return at;
}
static inline void branch_to(Buf *b, U32 at, U32 target) { patch32(b, at, target - (at + 4u)); }
static inline U32 jump(Buf *b) {
    put(b, 0xe9);
    return hole(b);
}
static inline U32 jump_flags(Buf *b, U32 opcode) {
    op2(b, 0x0f, opcode);
    return hole(b);
}
static inline U32 jump_if(Buf *b, U32 opcode, U32 ty) {
    test_zero(b, ty);
    return jump_flags(b, opcode);
}
static inline void imm(Buf *b, U32 k) {
    put(b, 0xb8);
    le32(b, k);
}
static inline void frame_store(Buf *b, U32 r, U32 disp, U32 width) {
    scalar_store(b, r, 0x85, width);
    le32(b, disp);
}
static inline void frame_load(Buf *b, U32 disp, U32 width, int sign) {
    accumulator_load(b, 0x85, width, sign);
    le32(b, disp);
}
static inline void end_function(Buf *b) { op2(b, 0xc9, 0xc3); } /* leave; ret */
static inline U64 member_offset(const Node *n) { return (U64)n->b << 32 | n->value; }
static inline void restore_dynamic_stack(Buf *b, U32 checkpoint) {
    if (checkpoint) {
        op3(b, 0x48, 0x8b, 0xa5);
        le32(b, checkpoint);
    }
}

#endif
