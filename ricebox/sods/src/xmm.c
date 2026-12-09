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
    } else if (x->op>=FP_BINARY && x->op<=FP_MXCSR) {
        unsigned csr=GLOBAL_COUNT+2*(unsigned)__builtin_popcount(mask);
        if (x->op==FP_MXCSR) {
            if (!wasm_operand_offset(w,e,x,pc,4,x->bits?2:4)) return;
            if (x->bits) { op_index(w,GET,csr);wasm_scalar_mem(w,2,1); }
            else {
                wasm_scalar_mem(w,2,0);op_index(w,0x22,0);i64(w,0xffff); byte(w,0x56);
                begin_if(w);byte(w,0);byte(w,END);
                op_index(w,LOCAL_GET,0);op_index(w,SET,csr);
            }
            return;
        }
        i32(w,x->bits);
        if (x->op==FP_BINARY || x->op==FP_COMPARE) op_index(w,GET,low_lane(mask,x->dst)); else i64(w,0);
        if (x->src==MEM_OPERAND) {
            unsigned width=x->op==FP_FROM_INT && x->bits==4 ? 4 : 8;
            if (!wasm_operand_offset(w,e,x,pc,width,4)) return;
            wasm_scalar_mem(w,width==4?2:3,0);
        } else if (x->op==FP_FROM_INT) op_index(w,GET,x->src);
        else op_index(w,GET,low_lane(mask,x->src));
        op_index(w,GET,csr); byte(w,I32_WRAP); op_index(w,0x10,w->fp_function);
        op_index(w,LOCAL_SET,0);
        op_index(w,0x10,w->fp_function+1); byte(w,I64_FROM_BOOL);op_index(w,0x22,1);
        op_index(w,GET,csr);byte(w,I64_OR);op_index(w,SET,csr);
        // Publish IEEE flags in this task. An unmasked exception cannot
        // commit the numerical destination or the integer condition flags.
        op_index(w,GET,csr);i64(w,7);byte(w,0x88);i64(w,63);byte(w,I64_XOR);
        op_index(w,LOCAL_GET,1);byte(w,I64_AND);byte(w,I64_EQZ);byte(w,0x45);
        begin_if(w);byte(w,0);byte(w,END);
        op_index(w,LOCAL_GET,0);
        if (x->op==FP_TO_INT) op_index(w,SET,x->dst);
        else if (x->op==FP_COMPARE) {
            op_index(w,GET,16); i64(w,~UINT64_C(0x8d5)); byte(w,I64_AND);byte(w,I64_OR);op_index(w,SET,16);
        } else op_index(w,SET,low_lane(mask,x->dst)); // legacy scalar preserves the high 64 bits.
    } else if (x->op==XMM_INSERT_WORD || x->op==XMM_EXTRACT_WORD) {
        unsigned index=(unsigned)x->mem.imm, shift=(index%4)*16;
        if(x->op==XMM_EXTRACT_WORD) {
            op_index(w,GET,low_lane(mask,x->src)+index/4);
            if(shift){i64(w,shift);byte(w,0x88);}narrow(w,16);op_index(w,SET,x->dst);
        } else {
            unsigned dst=low_lane(mask,x->dst)+index/4;
            if(x->src==MEM_OPERAND) {if(!wasm_operand_offset(w,e,x,pc,2,4))return; wasm_scalar_mem(w,1,0);}
            else {op_index(w,GET,x->src);narrow(w,16);}
            if(shift){i64(w,shift);byte(w,0x86);}
            op_index(w,GET,dst);i64(w,~(UINT64_C(0xffff)<<shift));byte(w,I64_AND);byte(w,I64_OR);op_index(w,SET,dst);
        }
    } else if (x->op==XMM_PACK_SAT) {
        unsigned dst=low_lane(mask,x->dst), narrow=x->bits==2?16:8, wide=2*narrow;
        unsigned count=64/narrow;
        int64_t min=x->bits==1 ? 0 : -(INT64_C(1)<<(narrow-1)), max=(INT64_C(1)<<(x->bits==1?narrow:narrow-1))-1;
        if (x->src==MEM_OPERAND) {
            if (!wasm_operand_offset(w,e,x,pc,16,4)) return;
            op_index(w,LOCAL_SET,3);
            for(unsigned j=0;j<2;j++){op_index(w,LOCAL_GET,3);lane_at(w,0,8*j);op_index(w,LOCAL_SET,j);}
        }
        for (unsigned side=0;side<2;side++) {
            i64(w,0);
            for(unsigned i=0;i<count;i++) {
                unsigned offset=(i*wide)%64, half=(i*wide)/64;
                if (side && x->src==MEM_OPERAND) op_index(w,LOCAL_GET,half);
                else op_index(w,GET,(side?low_lane(mask,x->src):dst)+half);
                unsigned left=64-wide-offset;
                if (left){i64(w,left);byte(w,0x86);}
                i64(w,64-wide);byte(w,0x87);op_index(w,LOCAL_SET,2);
                i64(w,min);op_index(w,LOCAL_GET,2);op_index(w,LOCAL_GET,2);i64(w,min);byte(w,0x53);byte(w,0x1b);
                op_index(w,LOCAL_SET,2);
                i64(w,max);op_index(w,LOCAL_GET,2);op_index(w,LOCAL_GET,2);i64(w,max);byte(w,0x55);byte(w,0x1b);
                i64(w,(UINT64_C(1)<<narrow)-1);byte(w,I64_AND);
                if(i){i64(w,i*narrow);byte(w,0x86);}byte(w,I64_OR);
            }
        }
        op_index(w,SET,dst+1);op_index(w,SET,dst);
    } else if (x->op==XMM_SHUFFLE_PD) {
        unsigned dst=low_lane(mask,x->dst), sel=(unsigned)x->mem.imm;
        // Finish both reads before setting either destination half, including
        // when source aliases the destination and its old high half is selected.
        if (x->src==MEM_OPERAND) {
            if (!wasm_operand_offset(w,e,x,pc,16,4)) return;
            op_index(w,LOCAL_SET,3);
        }
        op_index(w,GET,dst+(sel&1));
        if (x->src==MEM_OPERAND) { op_index(w,LOCAL_GET,3);lane_at(w,0,8*(sel>>1)); }
        else op_index(w,GET,low_lane(mask,x->src)+(sel>>1));
        op_index(w,SET,dst+1);op_index(w,SET,dst);
    } else if (x->op==XMM_SHUFFLE_WORDS) {
        unsigned dst=low_lane(mask,x->dst), half=x->lane, sel=(unsigned)x->mem.imm;
        if (x->src==MEM_OPERAND) {
            if (!wasm_operand_offset(w,e,x,pc,16,4)) return;
            op_index(w,LOCAL_SET,3);
            for (unsigned j=0;j<2;j++) {op_index(w,LOCAL_GET,3);lane_at(w,0,8*j);op_index(w,LOCAL_SET,j);}
        } else {
            unsigned src=low_lane(mask,x->src);
            for (unsigned j=0;j<2;j++){op_index(w,GET,src+j);op_index(w,LOCAL_SET,j);}
        }
        op_index(w,LOCAL_GET,1-half);op_index(w,SET,dst+1-half);
        i64(w,0);
        for (unsigned i=0;i<4;i++) {
            unsigned from=(sel>>(2*i))&3;
            op_index(w,LOCAL_GET,half);if(from){i64(w,16*from);byte(w,0x88);}
            i64(w,0xffff);byte(w,I64_AND);if(i){i64(w,16*i);byte(w,0x86);}byte(w,I64_OR);
        }
        op_index(w,SET,dst+half);
    } else if (x->op == XMM_SCALAR_MOVE) {
        unsigned width = x->bits/8, size = width==8 ? 3 : 2;
        if (x->dst == MEM_OPERAND) {
            if (!wasm_operand_offset(w,e,x,pc,width,2)) return;
            op_index(w,GET,low_lane(mask,x->src)); wasm_scalar_mem(w,size,1);
        } else {
            unsigned dst=low_lane(mask,x->dst);
            if (x->src == MEM_OPERAND) {
                if (!wasm_operand_offset(w,e,x,pc,width,4)) return;
                wasm_scalar_mem(w,size,0); op_index(w,SET,dst); const_register(w,dst+1,0);
            } else {
                op_index(w,GET,low_lane(mask,x->src));
                if (width==4) {
                    narrow(w,32); op_index(w,GET,dst); i64(w,UINT64_C(0xffffffff00000000)); byte(w,I64_AND); byte(w,I64_OR);
                }
                op_index(w,SET,dst);
            }
        }
    } else if (x->op == XMM_BYTE_MASK) {
        unsigned src=low_lane(mask,x->src);
        i64(w,0);
        for (unsigned i=0;i<16;++i) {
            op_index(w,GET,src+i/8); i64(w,8*(i%8)+7); byte(w,0x88); i64(w,1); byte(w,I64_AND);
            if (i) { i64(w,i); byte(w,0x86); }
            byte(w,I64_OR);
        }
        op_index(w,SET,x->dst);
    } else if (x->op == XMM_PACKED_EQ || x->op == XMM_PACKED_SUB) {
        unsigned dst=low_lane(mask,x->dst), bits=x->bits;
        uint64_t field = bits==64 ? UINT64_MAX : (UINT64_C(1)<<bits)-1;
        if (x->src == MEM_OPERAND) {
            if (!wasm_operand_offset(w,e,x,pc,16,4)) return;
            op_index(w,LOCAL_SET,3);
        }
        for (unsigned h=0;h<2;++h) {
            op_index(w,GET,dst+h); op_index(w,LOCAL_SET,0);
            if (x->src == MEM_OPERAND) { op_index(w,LOCAL_GET,3); lane_at(w,0,h*8); }
            else op_index(w,GET,low_lane(mask,x->src)+h);
            op_index(w,LOCAL_SET,1); i64(w,0);
            for (unsigned shift=0;shift<64;shift+=bits) {
                for (unsigned r=0;r<2;++r) {
                    op_index(w,LOCAL_GET,r); if (shift) { i64(w,shift); byte(w,0x88); } i64(w,(int64_t)field); byte(w,I64_AND);
                }
                if (x->op == XMM_PACKED_EQ) {
                    byte(w,I64_EQ); byte(w,I64_FROM_BOOL); i64(w,(int64_t)field); byte(w,0x7e);
                } else { byte(w,I64_SUB); i64(w,(int64_t)field); byte(w,I64_AND); }
                if (shift) { i64(w,shift); byte(w,0x86); }
                byte(w,I64_OR);
            }
            op_index(w,SET,dst+h);
        }
    } else if (x->op == XMM_BYTES) {
        unsigned count=(unsigned)x->value, dst=low_lane(mask,x->dst);
        if (!count) return;
        if (count >= 16) { const_register(w,dst,0); const_register(w,dst+1,0); return; }
        /* Write the half receiving cross-lane bits first. A count of eight
           copies a whole i64, not a Wasm shift by 64 (which wraps to zero). */
        unsigned upper=x->lane, into=dst+upper, other=dst+1-upper;
        unsigned shift=upper ? 0x86 : 0x88, complement=upper ? 0x88 : 0x86;
        if (count >= 8) {
            op_index(w,GET,other);
            if (count > 8) { i64(w,8*(count-8)); byte(w,shift); }
            op_index(w,SET,into); const_register(w,other,0);
        } else {
            op_index(w,GET,into); i64(w,8*count); byte(w,shift);
            op_index(w,GET,other); i64(w,64-8*count); byte(w,complement); byte(w,I64_OR); op_index(w,SET,into);
            op_index(w,GET,other); i64(w,8*count); byte(w,shift); op_index(w,SET,other);
        }
    } else if (x->op == XMM_ADDQ || x->op == XMM_AND || x->op == XMM_ANDN) {
        unsigned dst=low_lane(mask,x->dst);
        if (x->src == MEM_OPERAND) {
            if (!wasm_operand_offset(w,e,x,pc,16,4)) return;
            op_index(w,LOCAL_SET,3);
        }
        for (unsigned h=0;h<2;++h) {
            op_index(w,GET,dst+h);
            if (x->op == XMM_ANDN) { i64(w,UINT64_MAX); byte(w,I64_XOR); }
            if (x->src == MEM_OPERAND) { op_index(w,LOCAL_GET,3); lane_at(w,0,h*8); }
            else op_index(w,GET,low_lane(mask,x->src)+h);
            byte(w,x->op==XMM_ADDQ ? I64_ADD : I64_AND); op_index(w,SET,dst+h);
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
        unsigned dst=low_lane(mask,x->dst);
        if (x->src==MEM_OPERAND) {
            if(!wasm_operand_offset(w,e,x,pc,16,4))return;
            op_index(w,LOCAL_SET,3);
            for (unsigned i=0;i<2;i++) {
                op_index(w,LOCAL_GET,3);lane_at(w,0,i*8);op_index(w,GET,dst+i);
                byte(w,x->op==XMM_OR?I64_OR:I64_XOR);op_index(w,SET,dst+i);
            }
        } else {
            unsigned src=low_lane(mask,x->src);
            if(src==dst && x->op==XMM_OR) return;
            for(unsigned i=0;i<2;i++) {
                if(src==dst) i64(w,0);
                else {op_index(w,GET,src+i);op_index(w,GET,dst+i);byte(w,x->op==XMM_OR?I64_OR:I64_XOR);}
                op_index(w,SET,dst+i);
            }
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
