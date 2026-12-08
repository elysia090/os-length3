#include "wasm.h"

/* Rank a register in the image's 16-bit use mask at translation time.
   A guest operation refers directly to its two i64 globals; no host SIMD,
   runtime register lookup, or guest-addressable backing store is required. */
static unsigned low_lane(unsigned mask, unsigned reg) {
    return GLOBAL_COUNT + 2u * (unsigned)__builtin_popcount(mask & ((1u << reg) - 1u));
}

static void lane_at(Writer *w, int store, unsigned offset) {
    byte(w, store ? 0x37 : 0x29); /* i64.store / i64.load; unaligned permitted */
    uleb(w, 3);
    uleb(w, offset);
}

void wasm_xmm(Writer *w, const Elf *e, const Insn *x, uint64_t pc, unsigned mask) {
    if (x->op == XMM_FROM_SCALAR) {
        unsigned lo = low_lane(mask, x->dst);
        if (x->src == MEM_OPERAND) {
            if (!wasm_operand_offset(w, e, x, pc, x->bits / 8, 4)) return;
            wasm_scalar_mem(w, x->bits == 64 ? 3 : 2, 0);
        } else {
            op_index(w, GET, x->src);
            narrow(w, x->bits);
        }
        op_index(w, SET, lo);
        const_register(w, lo + 1, 0);
    } else if (x->op == XMM_TO_SCALAR) {
        unsigned lo = low_lane(mask, x->src);
        if (x->dst == MEM_OPERAND) {
            if (!wasm_operand_offset(w, e, x, pc, x->bits / 8, 2)) return;
            op_index(w, GET, lo);
            wasm_scalar_mem(w, x->bits == 64 ? 3 : 2, 1);
        } else {
            op_index(w, GET, lo);
            narrow(w, x->bits);
            op_index(w, SET, x->dst);
        }
    } else if (x->op == XMM_LOW || x->op == XMM_LANE) {
        int movq = x->op == XMM_LOW;
        unsigned lane = movq ? 0 : x->lane;
        if (x->dst == MEM_OPERAND) {
            if (!wasm_operand_offset(w, e, x, pc, 8, 2)) return;
            op_index(w, GET, low_lane(mask, x->src) + lane);
            wasm_scalar_mem(w, 3, 1);
        } else {
            if (x->src == MEM_OPERAND) {
                if (!wasm_operand_offset(w, e, x, pc, 8, 4)) return;
                wasm_scalar_mem(w, 3, 0);
            } else {
                /* MOVQ reads low; register MOVHLPS/LHPS reads the opposite half. */
                op_index(w, GET, low_lane(mask, x->src) + (movq ? 0 : 1 - lane));
            }
            unsigned dst = low_lane(mask, x->dst);
            op_index(w, SET, dst + lane);
            if (movq) const_register(w, dst + 1, 0);
        }
    } else if (x->op == XMM_XOR) {
        unsigned src = low_lane(mask, x->src), dst = low_lane(mask, x->dst);
        for (unsigned i = 0; i < 2; ++i) {
            if (src == dst) i64(w, 0);        /* Zero idiom reads no state. */
            else {
                op_index(w, GET, src + i);
                op_index(w, GET, dst + i);
                byte(w, I64_XOR);
            }
            op_index(w, SET, dst + i);
        }
    } else if (x->src == MEM_OPERAND || x->dst == MEM_OPERAND) {
        int store = x->dst == MEM_OPERAND;
        unsigned lane = low_lane(mask, store ? x->src : x->dst);
        /* One check for the complete 16 bytes. No partial destination
           becomes visible if even the last byte is inaccessible. */
        if (!wasm_operand_offset(w, e, x, pc, 16, store ? 2 : 4)) return;
        op_index(w, LOCAL_SET, 3);
        for (unsigned half = 0; half < 2; ++half) {
            op_index(w, LOCAL_GET, 3);
            if (store) op_index(w, GET, lane + half);
            lane_at(w, store, half * 8);
            if (!store) op_index(w, SET, lane + half);
        }
    } else if (x->src != x->dst) {
        unsigned src = low_lane(mask, x->src), dst = low_lane(mask, x->dst);
        for (unsigned half = 0; half < 2; ++half) {
            op_index(w, GET, src + half);
            op_index(w, SET, dst + half);
        }
    }
}
