/* Defined inputs only: every passed pointer owns eight readable bytes. */
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
typedef unsigned long u64;
typedef unsigned char u8;
_Static_assert(CHAR_BIT==8 && sizeof(u64)==8 && _Alignof(u64)==8 &&
               ULONG_MAX==UINT64_MAX && sizeof(uintptr_t)==8,"x86-64 LP64 oracle");
u64 load_entry(const u8 *);
u64 copy_choose(const u8 *,const unsigned char *,int,u64);
u64 copy_scopes(const u8 *,const u8 *);
u64 copy_loop(const u8 *,int);
_Alignas(64) static u8 region[128];
static const u8 exact[8]={0x01,0x23,0x45,0x67,0x89,0xab,0xcd,0xef};
int main(int argc,char **argv){
    (void)argv;
    const u64 edit=argc==2?0x8000000000000000UL:0;
    if((uintptr_t)region<=0xffffffffu)return 9;
    if(load_entry(exact)!=(0xefcdab8967452301UL^edit))return 5;
    unsigned cases=1;
    /* Every alignment class mod 8; include a normal cache-line crossing
       without invalid memory or guard pages. Each comparison is causal. */
    for(unsigned offset=57;offset<73;++offset){
        u8 *p=region+offset;
        for(unsigned j=0;j<8;++j)p[j]=0;
        if(load_entry(p)!=edit)return 5;
        ++cases;
        for(unsigned bit=0;bit<64;++bit){
            p[bit/8]=(u8)(1u<<(bit%8));
            if(load_entry(p)!=((1UL<<bit)^edit))return 5;
            p[bit/8]=0;
            ++cases;
        }
        for(unsigned j=0;j<8;++j)p[j]=(u8)(0x80+j);
        if(load_entry(p)!=(0x8786858483828180UL^edit))return 5;
        ++cases;
    }
    if(cases!=1057)return 5;
    static const u8 other[8]={1,2,3,4,5,6,7,8};
    const u64 a=0xefcdab8967452301UL,b=0x0807060504030201UL,c=0xf00d112233445566UL;
    if(copy_choose(exact,other,0,c)!=c||copy_choose(exact,other,1,c)!=a||
       copy_choose(exact,other,2,c)!=b||copy_scopes(exact,other)!=(a^b)||
       copy_loop(exact,0)!=12||copy_loop(exact,3)!=a)return 5;
    return puts("1057 defined u64 results: all bits, sixteen offsets, full extent and high-address source; named branches and scopes")<0;
}
