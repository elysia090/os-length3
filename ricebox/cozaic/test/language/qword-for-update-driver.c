#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef unsigned char u8;
typedef unsigned long u64;
int has_link(u8 *,u64,u64);
u64 update_trace(u64,unsigned,unsigned,unsigned,unsigned);
u64 update128(u64);
u64 update136(u64);

static const u64 mask = 0xa6aa553300000000UL;
static struct { unsigned tag; u64 value; } expected[32];
static unsigned count, cursor, change, total_events;
static u64 *live_outer;

static void push(unsigned tag,u64 value) {
    if(count==sizeof expected/sizeof *expected) exit(61);
    expected[count].tag=tag;
    expected[count++].value=value;
}

void step_seen(unsigned tag,u64 *home,u64 value) {
    if(cursor==count||tag!=expected[cursor].tag||
       value!=expected[cursor++].value||*home!=value) exit(62);
    if(tag==2u) {
        if(home==live_outer) exit(63);
    } else {
        if(live_outer&&home!=live_outer) exit(64);
        live_outer=home;
    }
    if(tag==3u&&change) *home^=mask;
    /* Clear before the automatic's lifetime ends. */
    if(tag==6u||tag==7u) live_outer=NULL;
    ++total_events;
}

static void trace(u64 seed,unsigned n,unsigned skip,unsigned stop,unsigned flags) {
    u64 want=seed;
    const unsigned rounds=stop<n?stop:n;
    cursor=count=0;
    change=flags&1u;
    for(unsigned k=0;k<rounds;++k) {
        if(k!=skip) { push(1u,want); push(2u,23UL); }
        push(3u,want);
        if(change) want^=mask; /* a typed observer can write the very same home */
        push(4u,++want);
        ++want; /* the final update has no following item */
    }
    push(stop<n&&(flags&2u)?7u:6u,want);
    if(update_trace(seed,n,skip,stop,flags)!=want||cursor!=count||live_outer) exit(65);
}

int main(int argc,char **argv) {
    const int edited=argc==2&&!strcmp(argv[1],"edited");
    if(argc!=1&&!edited) return 16;
    unsigned prefixes=0,traces=0;
    for(unsigned e=0;e<=32u;++e)
      for(unsigned i=0;i<=e;++i)
        for(unsigned q=0;q<=e+1u;++q)
          for(unsigned form=0;form<3u;++form) {
            /* Exactly one possible start, in a live allocation. */
            u8 data[80];
            memset(data,'a',sizeof data);
            memcpy(data+q,"<http",5);
            if(form) data[q+form]='?';
            const int sees=!form&&q>=i&&q+5u<=e;
            if(has_link(data,i,e)!=sees+edited) return 51;
            ++prefixes;
          }
    const u64 endpoints[]={0,1,0xffUL,0xffffUL,0xffffffffUL,0x100000000UL,
                          0x1ffffffffUL,0x7fffffffffffffffUL,0x8000000000000000UL,
                          0xfffffffffffffffeUL,0xffffffffffffffffUL};
    const unsigned edges=(unsigned)(sizeof endpoints/sizeof *endpoints);
    for(unsigned i=0;i<edges+64u;++i) {
        const u64 x=i<edges?endpoints[i]:1UL<<(i-edges);
        if(update128(x)!=x+1UL||update136(x)!=x+1UL) return 66;
        for(unsigned n=0;n<=5u;++n)
          for(unsigned skip=0;skip<=n;++skip)
            for(unsigned stop=0;stop<=n;++stop)
              for(unsigned mode=0;mode<4u;++mode) {
                  trace(x,n,skip,stop,mode);
                  ++traces;
              }
    }
    printf("prefix_ranges=%u update_traces=%u home_events=%u frame_vectors=%u\n",
           prefixes,traces,total_events,edges+64u);
    return 0;
}
