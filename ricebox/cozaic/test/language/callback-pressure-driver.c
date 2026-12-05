#include <stdio.h>
#include <string.h>

typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;
typedef void (*observer)(const u8 *,u64,u32);
typedef void (*rank_observer)(const u8 *,unsigned long long,int);

void stack_seven(const u8 *,u64,u64,u64,u64,u64,observer);
void stack_sixteen(const u8 *,u64,u64,u64,u64,u64,u64,u64,u64,u64,u64,u64,u64,u64,u64,observer);
void shadow(const u8 *,observer);
void choose(int,const u8 *,rank_observer,observer);

static const u8 *wanted;
static u64 stamp;
static u32 ordinal;
static unsigned seen_long,seen_word,called,mode,errors;
u64 hook_long(void) { ++seen_long; return stamp; }
u32 hook_word(void) { ++seen_word; return ordinal; }

static void confirm(const u8 *s,u64 tag,u32 k,unsigned selected) {
    if(s!=wanted||tag!=stamp||k!=ordinal||seen_long!=1||seen_word!=1||mode!=selected)++errors;
    ++called;
}
static void one(const u8 *s,u64 t,u32 k) { confirm(s,t,k,0); }
static void two(const u8 *s,u64 t,u32 k) { confirm(s,t,k,1); }
static void by_rank(const u8 *s,unsigned long long t,int k) {
    if(s!=wanted||t!=stamp||k!=-1||seen_long!=1||seen_word||mode!=2)++errors;
    ++called;
}
static int after(unsigned lng,unsigned word,unsigned cnt) {
    int ok=!errors&&seen_long==lng&&seen_word==word&&called==cnt;
    seen_long=seen_word=called=errors=0;
    return ok;
}
int main(int argc,char **argv) {
    const observer choices[2]={one,two};
    const rank_observer rank=by_rank;
    if(argc==2&&!strcmp(argv[1],"pie")){
        u64 a,b,c;
        _Static_assert(sizeof a==sizeof(observer) && sizeof c==sizeof(rank_observer), "pinned function-pointer carrier");
        memcpy(&a,choices,sizeof a);memcpy(&b,choices+1,sizeof b);memcpy(&c,&rank,sizeof c);
        if(!(a>>32)||!(b>>32)||!(c>>32))return 3;
    }else if(argc!=1)return 2;
    static const u8 views[2][8]={{1,2,3,4,5,6,7,8},{1,2,3,4,5,6,7,8}};
    for(unsigned i=0;i<128;++i) {
        mode=i&1u; wanted=views[mode];
        if(i<64)stamp=1ul<<i;else stamp=0xfedcba9876543210ul^i;
        ordinal=0x80000000u+i;
        observer call=choices[mode];
        stack_seven(wanted,1,2,3,4,5,call);
        if(!after(1,1,1))return 1;
        stack_seven(wanted,0,2,3,4,5,call);
        if(!after(0,0,0))return 1;
        stack_sixteen(wanted,1,2,3,4,5,6,7,8,9,10,11,12,13,14,call);
        if(!after(1,1,1))return 1;
        stack_sixteen(wanted,0,2,3,4,5,6,7,8,9,10,11,12,13,14,call);
        if(!after(0,0,0))return 1;
        shadow(wanted,call);
        if(!after(1,1,1))return 1;
        choose(0,wanted,rank,call);
        if(!after(1,1,1))return 1;
        mode=2;choose(1,wanted,rank,call);
        if(!after(1,0,1))return 1;
    }
    puts("896 typed stack, nominal rank, shadow and once-only callback checks");
}
