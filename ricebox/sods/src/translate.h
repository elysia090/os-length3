#ifndef SODS_TRANSLATE_H
#define SODS_TRANSLATE_H

#include <stdint.h>

/* Limits of the initial static-process profile, not limits of x86 or Wasm. */
enum {
    MAX_INPUT = 1 << 20,
    MAX_IMAGE = 16 << 20,
    MAX_OUTPUT = 8 << 20,
    MAX_LOADS = 32,
    MAX_INSNS = 32768
};

typedef struct {
    uint64_t va;
    uint32_t offset, filesz, memsz, flags;
} Segment;

typedef struct {
    const uint8_t *file;
    Segment load[MAX_LOADS];
    uint32_t count;
    uint8_t entry_segment;
    uint64_t entry, base, end;
} Elf;

/* Edge outcomes: a real fetch would fault here, or the translator exhausted
   its resource profile. Only the latter rejects the entire translation. */
#define FAULT_EDGE (UINT32_MAX - 1)
#define NO_SEGMENT UINT8_MAX

enum Operation {
    ILLEGAL,
    MOV_IMM,
    MOV_REG,
    LEA_RIP,
    XOR_REG,
    ADD_REG,
    SUB_REG,
    CMP_REG,
    ADD_IMM,
    SUB_IMM,
    CMP_IMM,
    INC_REG,
    DEC_REG,
    JMP,
    JZ,
    JNZ,
    SYSCALL,
    NOP
};

typedef struct {
    enum Operation op;
    uint8_t nbytes, dst, src, bits;
    uint64_t value;
} Insn;

typedef struct {
    uint64_t pc;
    Insn insn;
    uint32_t next, target, function;
    uint8_t segment, leader;
} Node;

/* A miss carries the page lookup to insertion; no intervening insert may
   invalidate that cursor. Each record is keyed by its guest address. */
typedef struct {
    uint32_t offset, page_id;
} StartCursor;
void starts_reset(void);
uint32_t starts_find(StartCursor *, const Node *, uint32_t count, uint64_t base, uint64_t pc);
int starts_insert(StartCursor, const Node *, uint32_t index, uint64_t base);

int elf_open(Elf *, const uint8_t *, uint32_t);
static inline int elf_contains_code(const Segment *s, uint64_t pc) {
    return (s->flags & 1) && pc >= s->va && pc - s->va < s->filesz;
}
uint8_t elf_code_segment(const Elf *, uint64_t);
Insn x86_decode(const uint8_t *, uint32_t, uint64_t);
uint32_t wasm_module(uint8_t *, uint32_t, const Elf *, const Node *, uint32_t, uint32_t,
                     uint32_t *emitted);

#endif
