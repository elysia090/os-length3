#ifndef COZAIC_X86_64_ENCODE_H
#define COZAIC_X86_64_ENCODE_H

#include "../base.h"
#include "../source.h"

/* The text section, its relocations and its labels. Everything here is
 * target bytes; no other file knows how an instruction is encoded. */
enum Register {
    RAX,
    RCX,
    RDX,
    RBX,
    RSP,
    RBP,
    RSI,
    RDI,
    R8,
    R9,
    R10,
    R11,
    R12,
    R13,
    R14,
    R15,
    NO_REGISTER = 255
};

/* Text relocations. The first group is resolved here or by the ELF
 * writer, the second uses the psABI numbers. */
enum {
    REF_LOCAL_CALL = 0,
    REF_STATIC_DATA = 1,
    REL_PC32_LITERAL = 2,
    REF_FUNCTION_ADDRESS = 3,
    REL_PLT32 = 4,
    REL_TLSGD = 19,
    REL_TLSLD = 20,
    REL_DTPOFF32 = 21,
    REL_GOTTPOFF = 22,
    REL_TPOFF32 = 23,
    REF_RUNTIME_CALL = 24,
    REL_REX_GOTPCRELX = 42,
    REF_LABEL = 254, /* a place inside the current function */
    REF_NONE = 255
};
/* The four bytes at the address hold the addend until the ELF writer
 * takes it. Outgoing rows grow from the front, calls between functions
 * of this file from the back. */
typedef struct {
    U32 address, kind : 8, index : 24;
} Rel;
extern Rel rel[LIM_RELOC];
extern U32 nr, local_tail;
extern Buf code;

/* Little-endian fields of any output buffer. */
void le16(Buf *b, U32 word);
void le32(Buf *b, U32 word);
void le64(Buf *b, U64 word);
void write32(U8 *p, U32 x);
U32 read32(const U8 *p);
void align(Buf *b, U32 alignment);

/* A memory operand: base + index * scale + disp, or a symbol + disp. */
typedef struct {
    U8 base, index, scale, reference;
    U8 private; /* no pointer leads here */
    U32 symbol;
    I32 disp;
} Memory;
/* The register-or-memory operand of an instruction. */
typedef struct {
    int direct;
    U32 reg;
    Memory memory;
} Place;
static inline Place direct(U32 reg) { return (Place){.direct = 1, .reg = reg & 15u}; }

/* Opcodes are written with their escape bytes, as 0x0faf, and combined
 * with the mandatory prefix and the operand size. */
enum {
    WIDE = 1u << 24, /* REX.W */
    PREFIX_66 = 1u << 25,
    PREFIX_F2 = 1u << 26,
    PREFIX_F3 = 1u << 27,
    BYTE_REG = 1u << 28,   /* the register field names a byte register */
    BYTE_PLACE = 1u << 29, /* the direct place names a byte register */
    LOCKED = 1u << 30
};
void op_place(U32 opcode, U32 field, Place place);
void op_place_imm(U32 opcode, U32 field, Place place, U32 imm, U32 imm_bytes);
void op_bytes(const char *bytes, U32 count);

/* ALU operations share one numbering across their encodings. */
enum Alu { ALU_ADD, ALU_OR, ALU_ADC, ALU_SBB, ALU_AND, ALU_SUB, ALU_XOR, ALU_CMP };
void alu_place_reg(enum Alu op, U32 width, Place place, U32 reg);
void alu_reg_place(enum Alu op, U32 width, U32 reg, Place place);
void alu_place_imm(enum Alu op, U32 width, Place place, I32 imm);
void push_reg(U32 reg);
void pop_reg(U32 reg);
void move_reg(U32 to, U32 from, U32 width);
void move_imm(U32 reg, U64 value);
void load_place(U32 reg, Place place, U32 width, int sign, U32 to_width);
void store_place(Place place, U32 reg, U32 width);
void store_imm(Place place, U32 imm, U32 width);
void lea(U32 reg, Memory memory, U32 width);
void shift_imm(U32 field, U32 width, Place place, U32 count);
void xmm_load(U32 reg, Place place, U32 width);
void xmm_store(Place place, U32 reg, U32 width);

/* Labels are bound once. Jumps take their short form where they reach,
 * decided for the whole function when it ends. */
enum Condition {
    CC_O,
    CC_NO,
    CC_B,
    CC_AE,
    CC_E,
    CC_NE,
    CC_BE,
    CC_A,
    CC_S,
    CC_NS,
    CC_P,
    CC_NP,
    CC_L,
    CC_GE,
    CC_LE,
    CC_G
};
U32 make_label(void);
void bind_label(U32 label);          /* reached by jumps that came before */
void bind_backward_label(U32 label); /* also by jumps still to come */
void jump(U32 label);
void jump_if(enum Condition cc, U32 label);
void table_entry(U32 label, U32 index);
/* The next `count` bytes can still be dropped when the function ends. */
U32 optional_bytes(U32 count);
void drop_optional(U32 id);
void begin_text(U32 labels);
void finish_text(U32 start);
void relocation(U32 kind, U32 index, U32 addend);
/* A place holding eight constant bytes, emitted after the function. */
Place pool_constant(U64 bits);

extern int reachable;

#endif
