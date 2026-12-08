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
    uint64_t entry, base, end;
} Elf;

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
    int leader;
} Node;

int elf_open(Elf *, const uint8_t *, uint32_t);
const uint8_t *elf_code(const Elf *, uint64_t, uint32_t *);
Insn x86_decode(const uint8_t *, uint32_t, uint64_t);
uint32_t wasm_module(uint8_t *, uint32_t, const Elf *, const Node *, uint32_t, uint32_t,
                     uint32_t *emitted);

#endif
