#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
typedef unsigned long u64;
typedef long i64;
typedef unsigned int u32;
typedef unsigned char u8;
_Static_assert(CHAR_BIT==8 && sizeof(u64)==8 && sizeof(i64)==8 &&
               sizeof(u32)==4 && sizeof(void*)==8 && sizeof(unsigned long long)==8,
               "x86-64 LP64 byte, pointer and scalar widths");
#define RESULT_TYPE(x) _Generic((x),int:1,unsigned int:2,long:3,unsigned long:4,long long:5,unsigned long long:6)
_Static_assert(RESULT_TYPE(1?(i64)0:0u)==3 &&
               RESULT_TYPE(1?(long long)0:(u64)0)==6 &&
               RESULT_TYPE(1?0u:(i64)0)==3 &&
               RESULT_TYPE(__builtin_clzll(1ULL))==1,"signedness, width and nominal rank");
u32 slash_entry(const u8 *,u32);
i64 slash_choose_signed(u64,int,i64);
i64 slash_choose_unsigned(u64,u32,i64);
u64 slash_choose_mod64(u64,int,unsigned long long);
u64 slash_choice_chain(u64,int,u64,u64,u64);
int slash_choose_rank(int,long long,u64);
int slash_choose_long(int,i64,u32);
int slash_offset_const(const u8 *,i64);
int slash_offset_mut(u8 *,i64);
int slash_clz64(u64);
int slash_clz64_signed(int);
int slash_clz64_unsigned(u32);
int slash_clz64_signed_result(u64);
u32 slash_clz64_view(u64);
int slash_clz64_guard(int,u64);

static unsigned trace;
static int needle;
static const u8 *want_pointer;
u64 slash_gate(u64 x){trace=trace*10u+1u;return x;}
int slash_i(int x){trace=trace*10u+2u;return x;}
u32 slash_u(u32 x){trace=trace*10u+3u;return x;}
i64 slash_l(i64 x){trace=trace*10u+4u;return x;}
u64 slash_w(u64 x){trace=trace*10u+5u;return x;}
int slash_inspect(u32 a,u32 b,u32 c,u32 d,u32 e,u32 f,const u8 *p){
    trace=trace*10u+6u;
    return a==31u&&b==32u&&c==33u&&d==34u&&e==35u&&f==36u&&p==want_pointer;
}
int slash_inspect_mut(u8 *p,u32 tag){
    trace=trace*10u+7u;
    return p==want_pointer&&tag==37u;
}
static int clz_oracle(u64 x){
    int n=0;
    for(u64 m=1UL<<63;m&&!(x&m);m>>=1)++n;
    return n;
}
static u32 slash_oracle(const u8 *p,u32 n){
    while(n){--n;if(p[n]==needle)return n;}
    return 0;
}
static int unchanged_and_correct(u8 *all,const u8 *p,u32 n){
    u8 before[144];
    memcpy(before,all,sizeof before);
    return slash_entry(p,n)==slash_oracle(p,n)&&memcmp(before,all,sizeof before)==0;
}
int main(int argc,char **argv){
    if(argc>2||(argc==2&&strcmp(argv[1],"edited")!=0))return 64;
    needle=argc==2?'?':'/';
    _Alignas(64) u8 all[144];
    if(((uintptr_t)all>>32)==0)return 4;
    if(slash_entry(0,0)!=0)return 5;
    unsigned slashes=1, choices=0, offsets=0, counts=0;
    for(u32 n=0;n<=96;++n)for(u32 off=0;off<8;++off){
        u8 *p=all+16+off;
        const u32 span=n<8u?8u:n;
        for(unsigned j=0;j<sizeof all;++j)all[j]=(u8)((j+n)%3==0?0xafu:(j+n)%3==1?0xffu:0u);
        p[-1]=(u8)needle;p[n]=(u8)needle;
        if(!unchanged_and_correct(all,p,n))return 5;
        ++slashes;
        for(u32 j=0;j<span;++j){
            const u8 saved=p[j];p[j]=(u8)needle;
            if(!unchanged_and_correct(all,p,n))return 5;
            ++slashes;p[j]=saved;
        }
        if(n>1){
            p[0]=(u8)needle;p[n-1]=(u8)needle;
            if(!unchanged_and_correct(all,p,n))return 5;
            ++slashes;
        }
    }
    u8 tail[8]={0xff,0xaf,0,0x31,(u8)needle,0x91,0x81,(u8)needle};
    for(u32 n=1;n<=8;++n){
        if(slash_entry(tail,n)!=slash_oracle(tail,n))return 5;
        ++slashes;
    }
    for(u32 i=0;i<256u;++i){
        u64 g=i&1u ? (1UL<<(32u+(i>>3)%32u)) : 0;
        int x=i&2u ? -((int)i*30119+1) : ((int)i*30017+17);
        u32 u=0x80000000u+i*131u;
        i64 y=i&4u ? (-0x7000000000010000L+(long)i) : (0x1234567800000000L+(long)i);
        trace=0;
        if(slash_choose_signed(g,x,y)!=(g?(i64)x:y)||trace!=(g?12u:14u))return 6;
        trace=0;
        if(slash_choose_unsigned(g,u,y)!=(g?(i64)u:y)||trace!=(g?13u:14u))return 6;
        trace=0;
        const unsigned long long q=0x98f07654abc12300ULL+i;
        if(slash_choose_mod64(g,x,q)!=(g?(u64)x:(u64)q)||trace!=(g?12u:1u))return 6;
        if(slash_choice_chain(g,x<0,0x100000000UL,0x300000000UL,0x700000000UL)
              !=(g?0x100000000UL:x<0?0x300000000UL:0x700000000UL))return 6;
        if(slash_choose_rank(1,-1LL,0x8000000000000000UL)!=0 ||
           slash_choose_rank(0,-1LL,0x8000000000000000UL)!=0 ||
           slash_choose_long(1,y,u)!=(y<0) || slash_choose_long(0,y,u)!=0)return 6;
        choices+=8;
    }
    for(i64 k=-32;k<=33;++k){
        /* A signed negative stays in the same live array. The last
         * positive offset reaches one-past, but no sink loads there. */
        want_pointer=all+(111+k);
        trace=0;
        if(!slash_offset_const(all+111,k)||trace!=46u)return 7;
        trace=0;
        if(!slash_offset_mut(all+111,k)||trace!=47u)return 7;
        offsets+=2;
    }
    /* The base itself may be one-past before a valid negative add. */
    want_pointer=all;trace=0;
    if(!slash_offset_const(all+144,-144L)||trace!=46u)return 7;
    want_pointer=all+144;trace=0;
    if(!slash_offset_mut(all+143,1L)||trace!=47u)return 7;
    offsets+=2;
    for(u32 i=0;i<64;++i){
        u64 a=1UL<<i,b=a|(a-1u);
        if(slash_clz64(a)!=(int)(63u-i)||slash_clz64(b)!=(int)(63u-i)||
           slash_clz64_signed_result(a)!=1||slash_clz64_view(a)!=63u-i)return 8;
        trace=0;
        if(slash_clz64_guard(1,b)!=(int)(63u-i)||trace!=5)return 8;
        counts+=5;
    }
    for(u32 i=0;i<256;++i){
        const int s=-(int)(i+1u);
        const u32 u=1u<<(i%32u);
        trace=0;
        if(slash_clz64_signed(s)!=clz_oracle((u64)s)||trace!=2u)return 8;
        trace=0;
        if(slash_clz64_unsigned(u)!=clz_oracle(u)||trace!=3u)return 8;
        trace=0;
        if(slash_clz64_guard(0,0)!=9||trace!=0u)return 8;
        counts+=3;
    }
    return printf("%u defined last-slash cases, %u typed choices, %u signed offsets, %u CLZ/effect cases\n",
                  slashes,choices,offsets,counts)<0;
}
