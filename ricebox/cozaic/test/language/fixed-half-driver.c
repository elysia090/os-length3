#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

typedef unsigned short u16;
typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;
_Static_assert(CHAR_BIT == 8 && USHRT_MAX == 65535 && INT_MAX == 2147483647 &&
               sizeof(u16) == 2 && _Alignof(u16) == 2 && sizeof(void *) == 8 &&
               sizeof(u32) == 4 && sizeof(u64) == 8, "x86-64 LP64 target");
u16 load16_entry(const u8 *p);
void store16_entry(u8 *p, u16 v);
u16 reg16(u64 a, u32 b, u16 c, u16 d, u16 e, u16 f);
u16 stack16(u64 a, u32 b, u64 c, u32 d, u64 e, u32 f,
            u16 g, u16 h, const u8 *p, u8 *q);
u16 locals16(const u8 *p, const u8 *q, u8 *r);

static unsigned calls, effects, reg_calls, reg_tags, stack_calls, stack_tags;
static u16 observed, reg_first, reg_second, stack_first, stack_second;
u16 peer16(u16 value) {
    ++calls;
    return (u16)(value ^ 0xa180u);
}
void peer_effect16(u16 value) {
    ++effects;
    observed = value;
}
void peer_reg16(u64 a,u32 b,u16 c,u16 d,u16 e,u16 f) {
    ++reg_calls;
    reg_tags += a==0x182367890UL && b==11u && c==0x3456u && d==0x7718u;
    reg_first=e;
    reg_second=f;
}
void peer_stack16(u64 a,u32 b,u64 c,u32 d,u64 e,u32 f,u16 g,u16 h) {
    ++stack_calls;
    stack_tags += a==0x162835492UL && b==19u && c==0x896732910UL &&
                  d==23u && e==0xf2a4b6c8dUL && f==29u;
    stack_first=g;
    stack_second=h;
}

enum { CAP = 128 };
_Alignas(64) static u8 input[CAP], output[CAP];
static u8 exact_in[2], exact_out[2];
static u16 caller_value;
static u8 noise(unsigned i) { return (u8)(149u + 29u*i); }
static unsigned decode(const u8 *p) { return p[0] | ((unsigned)p[1] << 8); }
static void encode(u8 *p, unsigned n) { p[0]=(u8)n; p[1]=(u8)(n>>8); }

static const char result[] =
    "65536 exact-value round trips, 288 offset pairs, 256 typed register/stack/frame/effect tuples; adjacent bytes, overlap and by-value alias OK";
int main(int argc,char **argv) {
    if(argc==2 && !strcmp(argv[1],"edited")) {
        encode(exact_in,0x908au);
        encode(exact_out,0xb3f1u);
        store16_entry(exact_out,0x4520u);
        if(load16_entry(exact_in)!=0x908au || decode(exact_out)!=0xb3f1u) return 11;
        return puts(result)<0;
    }
    if(argc!=1) return 11;
    /* All representations, two live byte extents, no exotic ABI inputs. */
    for (unsigned i=0;i<=USHRT_MAX;++i) {
        encode(exact_in,i);
        if (load16_entry(exact_in)!=i) return 1;
        store16_entry(exact_out,(u16)i);
        if (decode(exact_out)!=i) return 2;
    }
    /* Odd byte offsets and one cache-line crossing, fully allocated. */
    for (unsigned o=57;o<73;++o) {
        for (unsigned k=0;k<18;++k) {
            unsigned n=k==0?0:k==17?0xa57bu:1u<<(k-1);
            for (unsigned i=0;i<CAP;++i) input[i]=output[i]=noise(i);
            encode(input+o,n);
            if (load16_entry(input+o)!=n) return 3;
            store16_entry(output+o,(u16)n);
            if (decode(output+o)!=n) return 4;
            for (unsigned i=0;i<CAP;++i) {
                if (i==o||i==o+1) continue;
                if (input[i]!=noise(i)||output[i]!=noise(i)) return 5;
            }
        }
    }
    u8 paired[4]={0x61,0x37,0xad,0xc8};
    store16_entry(paired,0x217bu);
    store16_entry(paired+1,0x9826u);
    if (paired[0]!=0x7b||paired[1]!=0x26||paired[2]!=0x98||paired[3]!=0xc8) return 6;
    caller_value=0xe799u;
    store16_entry((u8*)&caller_value,(u16)(caller_value^0x8000u));
    if (caller_value!=0x6799u) return 7;
    /* Mixed typed calls, right-to-left link provider choices change no C
       declaration. ARG5/6/7 exercise R8W/R9W and low 16 of stack homes. */
    for (unsigned i=0;i<256;++i) {
        const u16 a=(u16)(0x8051u+i*0x127u), b=(u16)(0xff39u-i*0x21u);
        const u16 c=(u16)(0xa075u+i*0x6u), d=(u16)(0x79f1u+i*0x4u);
        encode(exact_in,a);
        const unsigned before=calls, prior_effects=effects,
                       prior_stack=stack_calls, prior_tags=stack_tags,
                       prior_reg=reg_calls, prior_reg_tags=reg_tags;
        if (reg16(0x182367890UL,11u,0x3456u,0x7718u,c,d)!=(u16)(d^0xa180u) ||
            calls!=before+1 || effects!=prior_effects+1 || observed!=c ||
            reg_calls!=prior_reg+1 || reg_tags!=prior_reg_tags+1 ||
            reg_first!=c || reg_second!=d) return 8;
        if (stack16(0x162835492UL,19u,0x896732910UL,23u,0xf2a4b6c8dUL,29u,
                    b,c,exact_in,exact_out)!=(u16)(a^0xa180u) ||
            decode(exact_out)!=(u16)(c^0xa180u) || observed!=b ||
            calls!=before+3 || effects!=prior_effects+2 ||
            stack_first!=b || stack_second!=c ||
            stack_calls!=prior_stack+1 || stack_tags!=prior_tags+1) return 9;
        encode(paired,b);
        if (locals16(exact_in,paired,exact_out)!=b ||
            decode(exact_out)!=b || observed!=a ||
            calls!=before+3 || effects!=prior_effects+3)
            return 10;
    }
    return puts(result)<0;
}
