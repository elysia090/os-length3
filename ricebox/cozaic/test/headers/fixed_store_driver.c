#include <limits.h>
#include <stdint.h>
#include <stdio.h>
typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;
_Static_assert(CHAR_BIT==8 && UINT_MAX==UINT32_MAX && ULONG_MAX==UINT64_MAX &&
               sizeof(u32)==4 && _Alignof(u32)==4 && sizeof(u64)==8 &&
               _Alignof(u64)==8 && sizeof(uintptr_t)==8,"x86-64 target");
void store_entry(u8*,u64);
void store32_entry(u8*,u32);
void store_order(u8*,u8*,u64,u32);
void store_stack(unsigned,unsigned,unsigned,unsigned,unsigned,unsigned,u8*,u64);
void forward_mutable(u8*,u64);
static u8 *expected_p;
static u64 expected_tag;
static unsigned calls,errors;
void observe_mutable(u8 *p,u64 tag){
    ++calls;
    if(p!=expected_p||tag!=expected_tag)++errors;
}
enum { CAP=128 };
_Alignas(64) static u8 region[CAP];
static u8 exact8[8],exact4[4];
static u64 caller_scalar,edit;
static u8 fill(unsigned i){return (u8)(0x91u+7*i);}
static int check(const u8 *p,unsigned n,u64 v){
    for(unsigned i=0;i<n;++i)
        if(p[i]!=(u8)(v>>(i*8)))return 1;
    return 0;
}
static int slot(unsigned offset,int full,u64 value){
    for(unsigned i=0;i<CAP;++i)region[i]=fill(i);
    const unsigned n=full?8:4;
    if(full)store_entry(region+offset,value);
    else store32_entry(region+offset,(u32)value);
    if(check(region+offset,n,full?value^edit:value))return 1;
    for(unsigned i=0;i<CAP;++i)
        if((i<offset||i>=offset+n)&&region[i]!=fill(i))return 1;
    return 0;
}
int main(int argc,char **argv){
    (void)argv;
    edit=argc==2?0x8000000000000000UL:0;
    if((uintptr_t)region<=0xffffffffu)return 9;
    store_entry(exact8,0xefcdab8967452301UL);
    store32_entry(exact4,0xa7fe8012u);
    if(check(exact8,8,0xefcdab8967452301UL^edit)||check(exact4,4,0xa7fe8012u))return 5;
    unsigned count8=1,count4=1;
    for(unsigned offset=57;offset<73;++offset){
        if(slot(offset,1,0)||slot(offset,1,0xab89efcd21436587UL))return 5;
        count8+=2;
        for(unsigned bit=0;bit<64;++bit){
            if(slot(offset,1,1UL<<bit))return 5;
            ++count8;
        }
        if(slot(offset,0,0)||slot(offset,0,0xffa1bc02u))return 5;
        count4+=2;
        for(unsigned bit=0;bit<32;++bit){
            if(slot(offset,0,1u<<bit))return 5;
            ++count4;
        }
    }
    /* A valid destination may be the same object supplying the caller's
       by-value argument. The callee's scalar parameter is a different home. */
    caller_scalar=0x0123456789abcdefUL;
    store_entry((u8*)&caller_scalar,caller_scalar^0xff00000000000000UL);
    if(caller_scalar!=(0xfe23456789abcdefUL^edit)||count8!=1057||count4!=545)return 5;

    /* Two destination ranges may coincide or overlap. Each individual
       copy's by-value source is a separate callee object. */
    const u64 first=0x0123456789abcdefUL,delta=0x0102030405060708UL;
    const u32 later=0xa7fe8012u;
    const unsigned shifts[]={0,2,8};
    for(unsigned mode=0;mode<3;++mode){
        const unsigned second=57+shifts[mode];
        for(unsigned i=0;i<CAP;++i)region[i]=fill(i);
        store_order(region+57,region+second,first,later);
        for(unsigned i=0;i<CAP;++i){
            u8 byte=fill(i);
            if(i>=57&&i<65)byte=(u8)((first^delta)>>(8*(i-57)));
            if(i>=second&&i<second+4)byte=(u8)(later>>(8*(i-second)));
            if(region[i]!=byte)return 5;
        }
    }
    for(unsigned i=0;i<CAP;++i)region[i]=fill(i);
    store_stack(1,2,3,4,5,6,region+59,0xab89efcd21436587UL);
    if(check(region+59,8,0xab89efcd21436587UL))return 5;
    for(unsigned i=0;i<CAP;++i)
        if((i<59||i>=67)&&region[i]!=fill(i))return 5;
    store_stack(2,2,3,4,5,6,region+59,0);
    if(check(region+59,8,0xab89efcd21436587UL))return 5;
    static u8 equal_a[8],equal_b[8];
    if(&equal_a[0]==&equal_b[0])return 5;
    u8 *const identities[]={equal_a,equal_b,0};
    for(unsigned j=0;j<3;++j){
        expected_p=identities[j];
        expected_tag=0xfedcba1200000000UL+j;
        forward_mutable(expected_p,expected_tag);
    }
    if(calls!=3||errors)return 5;
    return puts("1057 eight-byte and 545 four-byte stores; sentinels, caller alias, overlap, slots and forwarding OK")<0;
}
