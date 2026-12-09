#include "wasm.h"

/* Explicit-destination IMUL. The common source is read once; an invalid
   address traps before any guest state changes. Both forms leave the low
   product on the Wasm stack and update only the architecturally defined CF/OF. */
enum { A, B, TEMP }; /* Three instruction-local, non-architectural i64 values. */
enum { MUL = 0x7e, SHR_S = 0x87, SHR_U = 0x88, NE = 0x52, TO_U64 = 0xad };
enum { FLAGS = 16, CF_OF = 0x801 };

static void signed_width(Writer *w, unsigned width) {
    if (width < 64) byte(w, width == 8 ? 0xc2 : width == 16 ? 0xc3 : 0xc4);
}
static void keep_other_flags(Writer *w) {
    op_index(w, GET, FLAGS); i64(w, ~(uint64_t)CF_OF); byte(w, I64_AND);
}
static void overflow_flags(Writer *w) {
    byte(w, I64_FROM_BOOL); i64(w, CF_OF); byte(w, MUL); byte(w, I64_OR);
}
/* For a constant multiplier, translate the signed-fit interval once. */
static void immediate(Writer *w, unsigned bits, int64_t c) {
    int64_t high = INT64_MAX >> (64-bits), low = -high-1;
    op_index(w, 0x22, A); i64(w, (uint64_t)c); byte(w, MUL);
    keep_other_flags(w);
    if (c != 0 && c != 1) {
        op_index(w, LOCAL_GET, A);
        if (c == -1) {
            i64(w, (uint64_t)low); byte(w, I64_EQ); /* never evaluate MIN/-1 */
        } else {
            int64_t first = c > 0 ? low/c : high/c, last = c > 0 ? high/c : low/c;
            i64(w, (uint64_t)first); byte(w, I64_SUB);
            i64(w, (uint64_t)last - (uint64_t)first); byte(w, 0x56); /* gt_u */
        }
        overflow_flags(w);
    }
    op_index(w, SET, FLAGS);
}
static void part(Writer *w, unsigned local, unsigned upper_shift) {
    op_index(w, LOCAL_GET, local);
    if (upper_shift) { i64(w, 32); byte(w, upper_shift); }
    else { byte(w, I32_WRAP); byte(w, TO_U64); } /* unsigned lower limb */
}
static void low_product(Writer *w) {
    op_index(w, LOCAL_GET, A); op_index(w, LOCAL_GET, B); byte(w, MUL);
}
/* In base Z=2^32, t=ah*bl+high_u(al*bl), m=al*bh+low_u(t).
   high(a*b)=ah*bh+high(t)+high(m). A signed product uses arithmetic
   shifts for the upper limbs/t/m; an unsigned product uses logical ones.
   In the unsigned case each intermediate multiply-plus-carry is < Z^2. */
static void high_product(Writer *w, unsigned upper_shift) {
    part(w,A,upper_shift); part(w,B,upper_shift); byte(w,MUL);
    part(w,A,upper_shift); part(w,B,0); byte(w,MUL);
    part(w,A,0); part(w,B,0); byte(w,MUL); i64(w,32); byte(w,SHR_U);
    byte(w,I64_ADD); op_index(w,0x22,TEMP); i64(w,32); byte(w,upper_shift); byte(w,I64_ADD);
    part(w,A,0); part(w,B,upper_shift); byte(w,MUL); part(w,TEMP,0); byte(w,I64_ADD);
    i64(w,32); byte(w,upper_shift); byte(w,I64_ADD);
}
static void differs_from_signed32(Writer *w, unsigned local) {
    op_index(w, LOCAL_GET, local); op_index(w, LOCAL_GET, local); byte(w,0xc4); byte(w,NE);
}
static void variable(Writer *w, unsigned bits, unsigned dst) {
    op_index(w, LOCAL_SET, B);
    op_index(w, GET, dst); signed_width(w, bits); op_index(w, LOCAL_SET, A);
    keep_other_flags(w);
    if (bits < 64) {
        low_product(w); op_index(w,0x22,TEMP);
        op_index(w,LOCAL_GET,TEMP); signed_width(w,bits); byte(w,NE);
    } else {
        differs_from_signed32(w,A); differs_from_signed32(w,B); byte(w,0x72); /* i32.or */
        byte(w,0x04); byte(w,W_I32);
        high_product(w, SHR_S); low_product(w); op_index(w,0x22,TEMP);
        i64(w,63); byte(w,SHR_S); byte(w,NE);
        byte(w,0x05);  /* Two signed 32-bit inputs always fit in a signed 64-bit product. */
        low_product(w); op_index(w,LOCAL_SET,TEMP); i32(w,0);
        byte(w,END);
    }
    overflow_flags(w); op_index(w, SET, FLAGS); op_index(w, LOCAL_GET, TEMP);
}
/* A one-operand multiply always retires both halves. Unsigned overflow
   means a nonzero high word; signed overflow means the high word differs
   from the sign extension of the low word. Tests need no value for the
   architecturally undefined flags. The qword path shares the limb proof
   used by the ordinary two-operand IMUL; small inputs need no limb work. */
void wasm_full_product(Writer *w,unsigned bits,int sign) {
    if(sign) signed_width(w,bits);
    op_index(w,LOCAL_SET,B);
    op_index(w,GET,0);
    if(sign) signed_width(w,bits); else narrow(w,bits);
    op_index(w,LOCAL_SET,A);
    low_product(w);
    if(bits<64){
        op_index(w,0x22,TEMP);op_index(w,LOCAL_GET,TEMP);i64(w,bits);byte(w,SHR_U);narrow(w,bits);
    }else if(sign){
        differs_from_signed32(w,A);differs_from_signed32(w,B);byte(w,0x72);
        byte(w,0x04);byte(w,W_I64);high_product(w,SHR_S);
        byte(w,0x05);low_product(w);i64(w,63);byte(w,SHR_S);byte(w,END);
    }else{
        op_index(w,LOCAL_GET,A);op_index(w,LOCAL_GET,B);byte(w,I64_OR);
        i64(w,32);byte(w,SHR_U);byte(w,I64_EQZ);
        byte(w,0x04);byte(w,W_I64);i64(w,0);
        byte(w,0x05);high_product(w,SHR_U);byte(w,END);
    }
    op_index(w,LOCAL_SET,B);op_index(w,LOCAL_SET,A);
    keep_other_flags(w);op_index(w,LOCAL_GET,B);
    if(sign){
        signed_width(w,bits);op_index(w,LOCAL_GET,A);signed_width(w,bits);
        i64(w,63);byte(w,SHR_S);byte(w,NE);
    }else{byte(w,I64_EQZ);byte(w,0x45);}
    overflow_flags(w);op_index(w,SET,FLAGS);
}
int wasm_multiply(Writer *w, const Elf *e, const Insn *x, uint64_t pc) {
    if (x->src == MEM_OPERAND) {
        if (!wasm_operand_offset(w, e, x, pc, x->bits/8, 4)) return 0;
        byte(w, x->bits == 16 ? 0x32 : x->bits == 32 ? 0x34 : 0x29);
        uleb(w, x->bits == 16 ? 1 : x->bits == 32 ? 2 : 3); uleb(w,0);
    } else {
        op_index(w, GET, x->src); signed_width(w, x->bits);
    }
    if (x->op == IMUL_IMM) immediate(w, x->bits, x->mem.imm);
    else variable(w, x->bits, x->dst);
    return 1;
}
