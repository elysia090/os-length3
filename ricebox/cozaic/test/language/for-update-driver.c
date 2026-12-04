#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
typedef unsigned int u32;
typedef unsigned char u8;
_Static_assert(CHAR_BIT==8 && sizeof(unsigned int)==4 && sizeof(void*)==8,
               "x86-64 LP64 byte and pointer sizes");
int eq_entry(const u8 *,const u8 *,u32);
int eqi_entry(const u8 *,const u8 *,u32);
int step_trace(const u8 *,u32,u32),step_cap(const u8 *,u32),step_single(const u8 *,u32);
int step_shadow(const u8 *);
int step_slot16(unsigned long,unsigned long,unsigned long,unsigned long,
                unsigned long,unsigned long,unsigned long,unsigned long,
                unsigned long,unsigned long,unsigned long,unsigned long,
                unsigned long,unsigned long,unsigned long,const u8 *);
static struct Entry {u32 index,stage;const u8 *place;} got[32],want[32];
static unsigned got_count,want_count;
static int fold_start;
int eq_record(u32 index,u32 stage,const u8 *place) {
    if(got_count>=32u)return -1;
    got[got_count++]=(struct Entry){index,stage,place};
    return (int)(index*10u+stage);
}
static int trace(u32 index,u32 stage,const u8 *place) {
    if(want_count>=32u)return -1;
    want[want_count++]=(struct Entry){index,stage,place};
    return (int)(index*10u+stage);
}
static int check_trace(void) {
    if(got_count!=want_count)return 0;
    for(unsigned i=0;i<got_count;++i)
        if(got[i].index!=want[i].index||got[i].stage!=want[i].stage||got[i].place!=want[i].place)return 0;
    return 1;
}
static u8 fold(u8 x) {
    return x>=fold_start&&x<='Z'?(u8)(x+('a'-'A')):x;
}
static int oracle(const u8 *a,const u8 *b,u32 n,int ci) {
    for(u32 i=0;i<n;++i)if((ci?fold(a[i]):a[i])!=b[i])return 0;
    return 1;
}
static int check(const u8 *a,const u8 *b,u32 n,int ci) {
    return (ci?eqi_entry(a,b,n):eq_entry(a,b,n))==oracle(a,b,n,ci);
}
static int model_trace(const u8 *p,u32 limit,u32 mode) {
    /* Independent sequence over integer array positions, not a for
       update list nor a reimplementation of the compiler's branches. */
    u32 i=0,k=0;
    while(i<limit){
        if(i!=1u){
            if(i==3u&&mode)break;
            if(i==2u&&mode==2u)return trace(i,4u,p+k);
            trace(i,0u,p+k);
        }
        k+=2u;
        trace(i,1u,p+k);
        i+=1u;
        trace(i,2u,p+k+1u);
    }
    return trace(i,3u,p+k);
}
int main(int argc,char **argv) {
    if(argc>2||(argc==2&&strcmp(argv[1],"edited")!=0))return 64;
    fold_start=argc==2?'B':'A';
    _Alignas(64) u8 ra[160],rb[160];
    static const u8 sample[]={0u,0x7fu,0x80u,0xffu,0xc1u,'A','B','Z','[','a','z'};
    if(((uintptr_t)ra>>32)==0)return 4;
    unsigned comparisons=0,events=0,loop_frames=0;
    if(eqi_entry(0,0,0)!=1||eq_entry(0,0,0)!=1)return 5;
    comparisons+=2;
    for(u32 n=0;n<=64u;++n)for(unsigned oa=0;oa<8u;++oa){
        const unsigned ob=(n+3u*oa)%8u;
        u8 *a=ra+16+oa,*b=rb+16+ob;
        for(unsigned j=0;j<sizeof ra;++j){
            ra[j]=sample[(j+n+oa)%sizeof(sample)];rb[j]=0x99u;
        }
        for(int mode=0;mode<=1;++mode){
            for(u32 j=0;j<n;++j)b[j]=mode?fold(a[j]):a[j];
            /* Distinct padding, no truncation of the allocated extent.
               n=0 and multiples of eight use no padding in either peer. */
            const u32 rounded=(n+7u)&~7u;
            for(u32 j=n;j<rounded;++j)b[j]=(u8)((mode?fold(a[j]):a[j])^1u);
            u8 a0[160],b0[160];memcpy(a0,ra,sizeof(a0));memcpy(b0,rb,sizeof(b0));
            if(!check(a,b,n,mode)||memcmp(a0,ra,sizeof ra)||memcmp(b0,rb,sizeof rb))return 5;
            ++comparisons;
            for(u32 j=0;j<n;++j){
                const u8 old=b[j];b[j]^=1u;
                if(!check(a,b,n,mode))return 5;
                b[j]=old;
                ++comparisons;
            }
            if(!check(a,a,n,mode)||!check(a,a+1,n,mode))return 5;
            comparisons+=2;
        }
    }
    /* Exact spans: one-past after a full chunk, and a short tail whose
       same 8-byte object covers the last complete built-in load. */
    u8 a[8]={0x80u,'A',0xffu,'Z','[',0u,'a',0x7fu};
    u8 b[8]={0x80u,'a',0xffu,'z','[',0u,'a',0x7fu};
    for(u32 n=0;n<=8u;++n){
        if(!check(a,b,n,0)||!check(a,b,n,1))return 5;
        comparisons+=2;
    }
    for(u32 limit=0;limit<=7u;++limit)for(u32 mode=0;mode<3u;++mode){
        for(unsigned off=0;off<8u;++off){
            const u8 *p=ra+off;
            got_count=want_count=0;
            const int expected=model_trace(p,limit,mode);
            if(step_trace(p,limit,mode)!=expected||!check_trace())return 6;
            events+=got_count;++loop_frames;
        }
    }
    /* p+127 and p+1 can reach one-past exactly; the recorded observer
       compares identity but never dereferences the position. */
    got_count=want_count=0;
    const int m0=trace(0,5,ra+160);
    const int m1=trace(0,6,ra+160);
    const int m2=trace(3,7,ra+33);
    const int m3=trace(120,8,ra+160);
    _Alignas(256) u8 carry[272]={0};
    const int m4=trace(0,5,carry+263);
    if(step_cap(ra+33,1)!=m0||step_single(ra+159,1)!=m1||
       step_shadow(ra+33)!=m2||
       step_slot16(1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,ra+33)!=m3||
       step_cap(carry+136,1)!=m4||!check_trace())return 6;
    /* Low-byte wrap must carry into the rest of the pointer. */
    if(((uintptr_t)(carry+136)&255u)!=136u || ((uintptr_t)(carry+263)&255u)!=7u)return 6;
    events+=got_count;loop_frames+=5;
    printf("%u defined eq/eqi observations, %u loop traces, %u sequenced address events\n",comparisons,loop_frames,events);
    return 0;
}
