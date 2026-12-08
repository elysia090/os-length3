#include "wasm.h"

/* Guest linear addresses are 64-bit; only proved memory spans become Wasm offsets. */
static int fixed_address(const Insn *x) {
    return x->base >= NO_REG && x->index == NO_REG;
}

static uint64_t address_constant(const Insn *x, uint64_t next_pc) {
    return (x->base == NEXT_PC ? next_pc : 0) + (uint64_t)(int64_t)x->mem.disp;
}

void wasm_effective_address(Writer *w, const Insn *x, uint64_t next_pc) {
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
    if (x->mem.disp) {
        i64(w, (uint64_t)(int64_t)x->mem.disp);
        byte(w, I64_ADD);
    }
}

/* Produce one physical address with one full-span permission check. A
   constant denial is terminal here. A dynamic denial returns -1 and the
   following non-wrapping Wasm access traps before changing guest state. */
int wasm_operand_offset(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc,
                   unsigned width, unsigned permission) {
    if (!(x->address_mode & USE_FS) && fixed_address(x)) {
        uint64_t address = address_constant(x, next_pc);
        uint32_t off = fixed_offset(e, address, width, permission);
        if (off != UINT32_MAX) {
            i32(w, off);
            return 1;
        }
        if (address < heap_base(e) || address >= heap_limit(e) || width > heap_limit(e) - address) {
            byte(w, 0x00);
            return 0;
        }
        /* Only a future heap span could contain this constant address. */
    }
    wasm_effective_address(w, x, next_pc);
    if (x->address_mode & USE_FS) {
        op_index(w, GET, FS_BASE);
        byte(w, I64_ADD); /* Linear address is the 64-bit sum; mappings reject the hole. */
    }
    i64(w, width);
    i32(w, permission);
    op_index(w, 0x10, ADDRESS);
    return 1;
}
