#include "wasm.h"

/* Emit one private 128/64 unsigned quotient helper per module that uses it.
   Its callers already checked 0 < high < divisor. There are no imports, loops,
   guest writes or second quotient/remainder divisions in this helper. */
enum { HI, LO, D, S, V, V1, V0, U, L, Q, R, DIGIT, Q1, LOCALS };
enum { DIV_U=0x80, MUL=0x7e, SHL=0x86, SHR=0x88, CLZ=0x79, AND32=0x71 };
static const uint64_t B=UINT64_C(1)<<32;
static void get(Writer *w,unsigned x) { op_index(w,LOCAL_GET,x); }
static void set(Writer *w,unsigned x) { op_index(w,LOCAL_SET,x); }
static void low32(Writer *w) { i64(w,UINT32_MAX); byte(w,I64_AND); }
static void upper32(Writer *w) { i64(w,32); byte(w,SHR); }
static void shift32(Writer *w) { i64(w,32); byte(w,SHL); }
void wasm_quotient_type(Writer *w) {
    byte(w,0x60); uleb(w,3); byte(w,W_I64); byte(w,W_I64); byte(w,W_I64); uleb(w,1); byte(w,W_I64);
}
/* In base B=2^32, V=V1*B+V0 is normalized (V1>=B/2). Estimate the next
   quotient digit from U/V1. Writing U=qhat*V1+r shows qhat cannot
   underestimate the digit. Since U<V, qhat<=B+1; its product overshoots
   U*B+DIGIT by at most qhat*V0 <= (B+1)(B-1) < 2*V. Thus at most two
   decrements suffice. q<B and q*V0 <= r*B+DIGIT is the exact test.
   With r>=B the inequality is automatic after a decrement. */
static void quotient_digit(Writer *w) {
    get(w,U); get(w,V1); byte(w,DIV_U); set(w,Q);
    get(w,U); get(w,Q); get(w,V1); byte(w,MUL); byte(w,I64_SUB); set(w,R);
    byte(w,0x02); byte(w,0x40); /* block: the next digit is ready */
    for (unsigned i=0;i<2;++i) {
        get(w,Q); i64(w,B); byte(w,I64_LTU);
        get(w,Q); get(w,V0); byte(w,MUL);
        get(w,R); shift32(w); get(w,DIGIT); byte(w,I64_OR); byte(w,I64_LEU);
        byte(w,AND32); op_index(w,0x0d,0);
        get(w,Q); i64(w,1); byte(w,I64_SUB); set(w,Q);
        if (i==0) {
            get(w,R); get(w,V1); byte(w,I64_ADD); op_index(w,0x22,R);
            i64(w,B); byte(w,I64_GEU); op_index(w,0x0d,0);
        }
    }
    byte(w,END);
}
void wasm_wide_quotient(Writer *w) {
    uint32_t body=begin(w); uleb(w,1); uleb(w,LOCALS-3); byte(w,W_I64);
    get(w,D); byte(w,CLZ); set(w,S);
    get(w,D); get(w,S); byte(w,SHL); op_index(w,0x22,V); upper32(w); set(w,V1);
    get(w,V); low32(w); set(w,V0);
    get(w,HI); get(w,S); byte(w,SHL);
    /* Shifting by (63-S) then 1 avoids Wasm's masked shift-by-64 when S=0. */
    get(w,LO); i64(w,63); get(w,S); byte(w,I64_SUB); byte(w,SHR); i64(w,1); byte(w,SHR);
    byte(w,I64_OR); set(w,U);
    get(w,LO); get(w,S); byte(w,SHL); op_index(w,0x22,L); upper32(w); set(w,DIGIT);
    quotient_digit(w); get(w,Q); set(w,Q1);
    /* This mathematical remainder is below V, so its low 64 bits are exact. */
    get(w,U); shift32(w); get(w,DIGIT); byte(w,I64_OR);
    get(w,Q); get(w,V); byte(w,MUL); byte(w,I64_SUB); set(w,U);
    get(w,L); low32(w); set(w,DIGIT);
    quotient_digit(w); get(w,Q1); shift32(w); get(w,Q); byte(w,I64_OR);
    byte(w,END); close_size(w,body);
}
