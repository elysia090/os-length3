#ifndef COZAIC_X86_64_OPERAND_H
#define COZAIC_X86_64_OPERAND_H

#include "../base.h"
#include "../type.h"
#include "encode.h"

/* A register reference is a machine register that belongs to a variable,
 * 0..15 general and 16..31 vector, or a temporary, whose location the
 * allocator is free to change until the instruction that uses it. */
typedef U32 Ref;
enum { REF_XMM = 16, REF_TEMPORARY = 32, REF_FRAME = 0xfffe, NO_REF = 0xffff };

/* Where a value is while the expression around it is still being
 * translated. Nothing is loaded or computed before an instruction needs
 * it, so one that takes a memory or immediate operand can absorb it. */
enum OperandKind {
    O_NONE,
    O_IMM,     /* bits */
    O_REG,     /* base */
    O_XMM,     /* base, a vector register */
    O_ADDRESS, /* the address base + index * scale + disp, or symbol + disp */
    O_MEMORY   /* the object at that address; records and long double stay so */
};
typedef struct {
    U8 kind, scale, reference;
    U8 dirty;   /* the upper half of a 32-bit register value is unknown */
    U8 private; /* no pointer leads to the object */
    U8 small;   /* a 32-bit register value below 2^31 with a clear upper half */
    U16 base, index;
    U32 type, symbol;
    U32 flags; /* QUAL_VOLATILE, QUAL_ATOMIC of the object */
    I32 disp;
    U64 bits;
} Operand;

/* Call-clobbered registers hold temporaries, r10, r11 and xmm8..15 also
 * hold variables that are never live across a call. A function without
 * calls may give r8 and r9 to variables as well. */
enum {
    GP_CLOBBERED = 1u << RAX | 1u << RCX | 1u << RDX | 1u << RSI | 1u << RDI | 1u << R8 | 1u << R9
};
extern U32 gp_temporaries;
enum { XMM_TEMPORARIES = 0xff };

void begin_temporaries(void);
void end_expression(void);
U32 frame_space(U64 size, U32 alignment);
extern int frame_used;              /* something was addressed from the frame pointer */
extern U32 frame_size, frame_limit; /* bytes below the frame pointer: now, and at most */

/* Temporaries. `want` is a preferred register or NO_REGISTER. */
Ref claim(int vector, U32 reg);  /* this register, for writing */
Ref fresh(int vector, U32 want); /* any register, for writing */
U32 physical(Ref ref);           /* its register now; stays there until unpin */
U32 written(Ref ref);            /* the same, about to receive a value */
void unpin(void);
void release_ref(Ref ref);
void release(Operand *o);
void save_values(void);      /* move every value to the frame */
void save_temporaries(void); /* move all that are not pinned to the frame */
static inline int temporary(Ref ref) { return ref >= REF_TEMPORARY && ref < REF_FRAME; }

/* r10, r11 and xmm8..15 hold variables, but not across a call. */
static inline int clobbered(Ref ref) {
    return ref == R10 || ref == R11 || (ref >= REF_XMM && ref < REF_TEMPORARY);
}
static inline int variable_register(U32 reg) {
    return reg < REF_TEMPORARY && !(reg < REF_XMM ? gp_temporaries >> reg & 1u : reg < 24u);
}

/* Paths that meet again must agree on the temporaries around them. */
typedef struct {
    U32 count;
    U8 at[256];
} TemporaryState;
TemporaryState record_temporaries(void);
void restore_temporaries(const TemporaryState *state);

/* Operands. */
Operand immediate(U64 bits, U32 type);
Operand in_register(Ref ref, U32 type);
Operand frame_object(U32 offset, U32 type);
Operand temporary_object(U32 type);
Operand component(const Operand *o, U32 offset, U32 type); /* a part of an object, borrowed */
Place place_of(const Operand *o);
Place source_place(const Operand *o); /* the same to read it, wherever it is known */
int uses(const Operand *o, Ref ref);
int uses_temporary(const Operand *o);
void load(Operand *o, U32 want);        /* into some register, maybe a variable's */
void own(Operand *o, U32 want);         /* into a temporary that may be overwritten */
void own_at(Operand *o, U32 reg);       /* into a temporary in exactly this register */
void load_into(Ref target, Operand *o); /* into a given register; releases o */
void own_result(Operand *o, const Operand *other, U32 want); /* for an operation to overwrite */
void hold(Operand *o);                                       /* survive a call */
void settle(Operand *o);                                     /* nothing left to read from memory */
void address_to_reference(Operand *o); /* simplify an address so an index can be added */
Operand dereferenced(Operand pointer, U32 type, U32 flags);
Operand address_of_object(Operand place, U32 type);
void copy_object(Operand to, Operand from, U64 size); /* releases both */
void clear_object(Operand to, U64 size);
void store(Operand place, Operand value);           /* releases both */
void store_and_keep(Operand place, Operand *value); /* value ends in a register */
Operand duplicate(const Operand *o);                /* an independent copy of its registers */
void offset_address(Operand *o, U64 delta);
/* Set the flags from an integer or pointer. Returns when it is not zero. */
enum Condition test_value(Operand *o);
Operand flag_value(enum Condition cc, U32 type, U32 want); /* zero or one from the flags */
void convert_integer(Operand *o, U32 to, U32 want);
void canonical_at(Operand *o, U32 reg);
void canonical(Operand *o); /* extend a narrow register value to its type */

static inline int sign_extended_32(U64 bits) { return bits + (1ull << 31) < 1ull << 32; }
static inline int vector_type(U32 type) { return type == TY_FLOAT || type == TY_DOUBLE; }
static inline int object_type(U32 type) {
    return type == TY_LDOUBLE || complex_type(type) || agg(type);
}
static inline int signed_narrow(U32 type) { return !pointer_type(type) && !unsigned_integer(type); }
/* Register arithmetic is 4 or 8 bytes wide. */
static inline U32 register_width(U32 type) { return qword_scalar(type) ? 8u : 4u; }

#endif
