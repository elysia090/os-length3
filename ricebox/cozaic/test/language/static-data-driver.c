#include <stdio.h>
typedef unsigned long u64;
typedef long i64;
u64 lp_truth_left(int),lp_truth_next(void);
int lp_truth_left_word(int),lp_truth_right_word(int);
i64 lp_truth_right(int);
void lp_truth_note(int);
void set_trace(unsigned);
unsigned get_trace(void);
int lp_truth_and(int,int),lp_truth_or(int,int);
unsigned private_add(unsigned),with_public(void);
void named_literal(void);
unsigned otter_width(unsigned);
int otter_mode(int,int);
unsigned externally_visible=129u;
unsigned trace=911u;
static unsigned literal;
void take_literal(const char *p) {
    if(p[0]=='v'&&p[1]=='i'&&p[2]=='e'&&p[3]=='w'&&!p[4]) literal++;
}
int main(int argc,char **argv) {
    (void)argv;
    unsigned trace_checks=0,truth_checks=0,views=0;
    for(int i=0;i<257;++i){
        int k=i%3-1,tag=i-128;
        unsigned x=0u-(unsigned)i;
        set_trace(x);
        u64 u=k<0?0x8000000000000000UL:k>0?0x100000000UL:0;
        i64 v=k<0?-0x100000000L:k>0?0x100000000L:0;
        if(lp_truth_left(k)!=u||get_trace()!=(x=x*10u+1u))return 2;
        if(lp_truth_left_word(k)!=k||get_trace()!=(x=x*10u+1u))return 3;
        if(lp_truth_right(k)!=v||get_trace()!=(x=x*10u+2u))return 4;
        if(lp_truth_right_word(k)!=k||get_trace()!=(x=x*10u+2u))return 5;
        if(lp_truth_next()!=0x100000000UL||get_trace()!=(x=x*10u+4u))return 6;
        lp_truth_note(tag);
        if(get_trace()!=x*10u+(unsigned)tag)return 7;
        trace_checks+=6;
    }
    for(int a=0;a<4;++a)for(int b=0;b<4;++b){
        set_trace(0);
        if(lp_truth_and(a,b)!=(a&&b)||get_trace()!=(a?12u:1u))return 8;
        set_trace(0);
        if(lp_truth_or(a,b)!=(a||b)||get_trace()!=(a?1u:12u))return 9;
        truth_checks++;
    }
    set_trace(317u);
    unsigned state=42u;
    if(trace!=911u || with_public()!=externally_visible+state)return 10;
    if(private_add(3u)!=(state+=3u)+2u)return 11;
    named_literal();
    if(literal!=1||with_public()!=externally_visible+state+1u||trace!=911u)return 12;
    if(get_trace()!=317u)return 13; /* independently private same spelling */
    if(otter_mode(3,7)!=10)return 14;
    unsigned width=argc==2?81u:80u;
    if(otter_width(0)!=width)return 15;
    for(unsigned w=0;w<=800;++w){
        if(w>=40&&w<=400)width=w;
        if(otter_width(w)!=width)return 16;
        views++;
    }
    printf("%u trace producers, %u literal and private/public checks, %u Otter width transitions, %u truth rows\n",
           trace_checks,literal,views,truth_checks);
    return 0;
}
