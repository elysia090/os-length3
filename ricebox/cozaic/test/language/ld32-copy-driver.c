#include <limits.h>
#include <stdint.h>
#include <stdio.h>
typedef unsigned int u32;
typedef unsigned char u8;
typedef unsigned long u64;
_Static_assert(CHAR_BIT==8 && sizeof(u32)==4 && _Alignof(u32)==4 &&
               UINT_MAX==UINT32_MAX && sizeof(uintptr_t)==8,"x86-64 target");
u32 load32_entry(const u8 *);
u64 load_entry(const u8 *);
u64 copy_both_widths(const u8 *,const u8 *);
_Alignas(64) static u8 region[128];
static const u8 exact[4]={0x12,0x80,0xfe,0xa7};
static const u8 wide[8]={0x01,0x23,0x45,0x67,0x89,0xab,0xcd,0xef};
int main(int argc,char **argv){
    (void)argv;
    const u32 edit=argc==2?0x80000000u:0;
    const u32 dword=0xa7fe8012u;
    const u64 qword=0xefcdab8967452301UL;
    if((uintptr_t)region<=0xffffffffu)return 9;
    if(load32_entry(exact)!=(dword^edit)||load_entry(wide)!=qword||
       copy_both_widths(exact,wide)!=(qword^dword^0xdecafbadu))return 5;
    unsigned cases=1;
    for(unsigned offset=57;offset<73;++offset){
        u8 *const p=region+offset;
        for(unsigned j=0;j<4;++j)p[j]=0;
        if(load32_entry(p)!=edit)return 5;
        ++cases;
        for(unsigned bit=0;bit<32;++bit){
            p[bit/8]=(u8)(1u<<(bit%8));
            if(load32_entry(p)!=((1u<<bit)^edit))return 5;
            p[bit/8]=0;
            ++cases;
        }
        for(unsigned j=0;j<4;++j)p[j]=(u8)(0x80+j);
        if(load32_entry(p)!=(0x83828180u^edit))return 5;
        ++cases;
        if(load_entry(wide)!=qword)return 5;
    }
    if(cases!=545)return 5;
    return puts("545 defined u32 results: all bits, sixteen offsets, four-byte extent; u64 and adjacent local unchanged")<0;
}
