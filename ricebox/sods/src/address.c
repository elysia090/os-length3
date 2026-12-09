#include "wasm.h"

/* Guest linear addresses are 64-bit; only proved memory spans become Wasm offsets. */
static int fixed_address(const Insn *x) {
    return x->base >= NO_REG && x->index == NO_REG;
}

static uint64_t address_constant(const Insn *x, uint64_t next_pc) {
    return (x->base == NEXT_PC ? next_pc : 0) + (uint64_t)(int64_t)x->mem.disp;
}

static void effective(Writer *w, const Insn *x, uint64_t next_pc, int extra) {
    if (fixed_address(x)) {
        i64(w, address_constant(x, next_pc));
        return;
    }
    if (x->base < NO_REG)
        op_index(w, GET, x->base);
    if (x->index != NO_REG) {
        op_index(w, GET, x->index);
        if (x->address_mode & SCALE_MASK) {
            i64(w, x->address_mode & SCALE_MASK);
            byte(w, 0x86); /* i64.shl */
        }
        if (x->base < NO_REG)
            byte(w, I64_ADD);
    }
    int64_t disp = (int64_t)x->mem.disp + extra; /* POP may address past the old RSP. */
    if (disp) {
        i64(w, (uint64_t)disp);
        byte(w, I64_ADD);
    }
}

void wasm_effective_address(Writer *w, const Insn *x, uint64_t next_pc) {
    effective(w, x, next_pc, 0);
}

/* Produce one physical address with one full-span permission check. A
   constant denial is terminal here. A dynamic denial returns -1 and the
   following non-wrapping Wasm access traps before changing guest state. */
static int offset(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc,
                  unsigned width, unsigned permission, int extra) {
    int align16 = x->address_mode & ALIGN_16;
    /* In a kernel-owned mapped VM every data address, even a constant,
       must pass the live mapping check. NULL denotes that explicit layout. */
    if (e && !(x->address_mode & USE_FS) && fixed_address(x)) {
        uint64_t address = address_constant(x, next_pc);
        if (align16 && (address & 15)) { byte(w, 0x00); return 0; }
        align16 = 0; /* Constant alignment stays known even for a future heap address. */
        uint32_t off = fixed_offset(e, address, width, permission);
        if (off != UINT32_MAX) {
            i32(w, off);
            return 1;
        }
        if (!may_map(address, width, heap_base(e), heap_limit(e)) &&
            !may_map(address, width, anon_base(e), anon_base(e)+MAX_ARENA)) {
            byte(w, 0x00);
            return 0;
        }
        /* A dynamic arena may admit or revoke this constant guest address. */
    }
    effective(w, x, next_pc, extra);
    if (x->address_mode & USE_FS) {
        op_index(w, GET, FS_BASE);
        byte(w, I64_ADD); /* Linear address is the 64-bit sum; mappings reject the hole. */
    }
    if (align16) {
        /* Check guest VA after segment addition, never a packed physical offset.
           Save the effective address once; LOCAL 0 is scratch in this XMM move. */
        op_index(w, 0x22, 0);
        byte(w, I32_WRAP); i32(w, 15); byte(w, 0x71);
        begin_if(w); byte(w, 0x00); byte(w, END);
        op_index(w, LOCAL_GET, 0);
    }
    i64(w, width);
    i32(w, permission);
    op_index(w, 0x10, ADDRESS);
    return 1;
}

int wasm_operand_offset(Writer *w, const Elf *e, const Insn *x, uint64_t next,
                        unsigned width, unsigned permission) {
    return offset(w, e, x, next, width, permission, 0);
}

int wasm_pop_destination(Writer *w, const Elf *e, const Insn *x, uint64_t next) {
    /* In 64-bit SIB, RSP can be the base but never the index (R12 can be
       either). Fold the post-pop +8 into the otherwise signed-32 displacement. */
    return offset(w, e, x, next, 8, 2, x->base == 4 ? 8 : 0);
}
