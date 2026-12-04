#include <stdint.h>
#include <stdio.h>
typedef unsigned char u8;
typedef unsigned long u64;
int index_first(u8 *,u8 *,u64,int);
int index_last(u8 *,u64);
u8 bytes[48] __attribute__((section(".proof_high")));
static const char *expected;
static u64 saved;
static unsigned visits;
int observe(const char *view,u64 n) {
    ++visits;
    return view==expected && n==saved;
}
int last(u64 a,u64 b,u64 c,u64 d,u64 e,u64 f,const char *view) {
    ++visits;
    return view==expected && a==1 && b==2 && c==3 && d==4 && e==5 && f==6;
}
int main(void) {
    /* All addresses are in the live array, including unsigned-char
       one-past carried by the observer but never dereferenced. */
    const char *base=(const char *)(const void *)&bytes;
    if((uintptr_t)(const void *)base!=0x100000000UL) return 80;
    for(unsigned j=0;j<=16;++j){
        saved=j;
        for(int change=0;change<=1;++change){
            expected=base+(change?32:0)+j;
            if(!index_first((u8 *)(void *)&bytes,(u8 *)(void *)&bytes+32,j,change))return 81;
        }
        expected=base+32+j;
        if(!index_last((u8 *)(void *)&bytes+32,j))return 82;
    }
    if(visits!=51)return 83;
    puts("high_base=0000000100000000 checked=51");
    return 0;
}
