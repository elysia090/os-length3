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

/* Build two dwords without a runtime selector. An unchanged input half
   needs one get; both complete halves can stay on the Wasm operand stack
   until every read is finished, even when source == destination. */
static void packed_pair(Writer *w,unsigned first,unsigned selectors) {
    unsigned lo=selectors&3, hi=(selectors>>2)&3;
    if(!(lo&1) && hi==lo+1) { op_index(w,GET,first+lo/2); return; }
    op_index(w,GET,first+lo/2);
    if(lo&1) { i64(w,32);byte(w,0x88); } else narrow(w,32);
    op_index(w,GET,first+hi/2);
    if(hi&1) { i64(w,UINT64_C(0xffffffff00000000));byte(w,I64_AND); }
    else { i64(w,32);byte(w,0x86); }
    byte(w,I64_OR);
}

/* Spread a selected original 32-bit half across alternating packed lanes.
   Each mask is fixed in translation. Two widened source halves make one
   result without ever exposing a partial overwrite of an aliased register. */
static void spread(Writer *w,unsigned input,unsigned top,unsigned bits) {
    op_index(w,GET,input);
    if(top){i64(w,32);byte(w,0x88);}else{byte(w,I32_WRAP);byte(w,I64_FROM_BOOL);}
    if(bits<=16){op_index(w,0x22,0);op_index(w,LOCAL_GET,0);i64(w,16);byte(w,0x86);
        byte(w,I64_OR);i64(w,UINT64_C(0x0000ffff0000ffff));byte(w,I64_AND);}
    if(bits==8){op_index(w,0x22,0);op_index(w,LOCAL_GET,0);i64(w,8);byte(w,0x86);
        byte(w,I64_OR);i64(w,UINT64_C(0x00ff00ff00ff00ff));byte(w,I64_AND);}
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
    } else if(x->op==XMM_UNPACK){
        unsigned dst=low_lane(mask,x->dst),src=low_lane(mask,x->src);
        if(x->bits==64){op_index(w,GET,dst+(unsigned)x->value);op_index(w,GET,src+(unsigned)x->value);}
        else for(unsigned half=0;half<2;++half){
            spread(w,dst+(unsigned)x->value,half,x->bits);spread(w,src+(unsigned)x->value,half,x->bits);
            i64(w,x->bits);byte(w,0x86);byte(w,I64_OR);
        }
        op_index(w,SET,dst+1);op_index(w,SET,dst);
    } else if (x->op == XMM_SHUFFLE) {
        unsigned src=low_lane(mask,x->src), dst=low_lane(mask,x->dst);
        packed_pair(w,x->lane?dst:src,x->mem.imm);
        packed_pair(w,src,(unsigned)x->mem.imm>>4);
        op_index(w,SET,dst+1);op_index(w,SET,dst);
    } else if (x->op == XMM_DWORD_SHIFT) {
        unsigned dst=low_lane(mask,x->dst), k=x->mem.imm;
        if(!k) return;
        if(k>=32) { const_register(w,dst,0);const_register(w,dst+1,0);return; }
        uint64_t m=x->lane?UINT32_MAX<<k:UINT32_MAX>>k;
        for(unsigned i=0;i<2;++i) {
            op_index(w,GET,dst+i);i64(w,k);byte(w,x->lane?0x86:0x88);
            i64(w,m|(m<<32));byte(w,I64_AND);op_index(w,SET,dst+i);
        }
    } else if (x->op == XMM_XOR || x->op==XMM_OR) {
        unsigned src = low_lane(mask, x->src), dst = low_lane(mask, x->dst);
        if(src==dst && x->op==XMM_OR) return;
        for (unsigned i = 0; i < 2; ++i) {
            if (src == dst) i64(w, 0);        /* Zero idiom reads no state. */
            else {
                op_index(w, GET, src + i);
                op_index(w, GET, dst + i);
                byte(w, x->op==XMM_OR ? I64_OR : I64_XOR);
            }
            op_index(w, SET, dst + i);
        }
    } else if (x->op != XMM_COPY) {
        /* A newly decoded vector operation may never retire as an implicit copy. */
        w->failed = 1;
        return;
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
