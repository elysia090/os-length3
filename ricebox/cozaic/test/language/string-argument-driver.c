#include <stddef.h>
#include <stdio.h>
#include <string.h>

typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;
#ifndef STRING_BRIDGE
void line_entry(const u8 *,u64,u32);

static const u8 *wanted;
static const char *stable;
static u64 want_n;
static unsigned want_prefix,phase,errors;
static unsigned char first;

void say(const char *p) {
    if(!want_prefix||phase++)++errors;
    if(stable&&stable!=p)++errors;
    stable=p;
    static const char suffix[8]="       ";
    if((unsigned char)p[0]!=first){++errors;return;}
    for(unsigned i=0;i<8;++i) {
        const char c=p[i+1];
        if(c!=suffix[i])++errors;
        if(!c)break;
    }
}
void say_n(const u8 *p,u64 n) {
    if(phase++!=want_prefix||n!=want_n||p!=wanted)++errors;
}
int main(int argc,char **argv) {
    const int edited=(argc==2&&!strcmp(argv[1],"edited"));
    if(argc!=1&&!edited)return 2;
    first=edited?'\t':'\n';
    static const u8 a[8]={0,0x80,0xfe,4,5,6,7,8};
    static const u8 b[8]={0,0x80,0xfe,4,5,6,7,8};
    static const u32 mode[]={0u,1u,31u,0x7fffffffu,0x80000000u,0xffffffffu};
    unsigned ncase=0;
    static const char suffix[8]="       ";
    for(unsigned i=0;i<2;++i) {
        for(u64 n=0;n<=sizeof a;++n) {
            for(unsigned k=0;k<sizeof mode/sizeof mode[0];++k) {
                wanted=i?b:a;want_n=n;want_prefix=mode[k]!=0u;
                phase=errors=0;
                line_entry(wanted,n,mode[k]);
                if(errors||phase!=(want_prefix+1))return 1;
                if(want_prefix&&((unsigned char)stable[0]!=first||memcmp(stable+1,suffix,8)))return 1;
                ++ncase;
            }
        }
    }
    printf("%u bounded line_described order, string and view checks\n",ncase);
}

#else
int string_bridge(int);
int literal_external=1;

static unsigned phase, selected, errors;
static const char *owners[9];
static const unsigned char *events[7];
static const unsigned char simple[] = {
    34,92,63,7,8,12,10,13,9,11,39,0
};

/* ELF inspection guarantees these object extents before the candidate
 * is linked. Stop on the first mismatch or NUL during a defined read. */
static void expect(const char *s,const unsigned char *bytes,unsigned site) {
    if(owners[site]&&owners[site]!=s)++errors;
    owners[site]=s;
    for(unsigned i=0;;++i) {
        unsigned char c=(unsigned char)s[i], b=bytes[i];
        if(c!=b){++errors;return;}
        if(!b)return;
    }
}
void note(const char *s) {
    if(phase>=7||!events[phase]){++errors;return;}
    expect(s,events[phase], phase==(selected?1u:0u) ? 2u : (phase-selected-1u)%2u+3u);
    ++phase;
}
void compare_strings(const char *a,const char *b) {
    static const unsigned char empty[]={0};
    if(!selected||phase!=0){++errors;return;}
    expect(a,empty,0);
    expect(b,simple,1);
    ++phase;
}
void seventh(int a,int b,int c,int d,int e,int f,const char *s) {
    static const unsigned char payload[]="stack";
    if(a!=11||b!=22||c!=33||d!=44||e!=55||f!=66||phase!=(selected?6u:5u))++errors;
    expect(s,payload,6);
    ++phase;
}
int measure(const char *s) {
    static const unsigned char payload[]="inner";
    if(phase++!=(selected?7u:6u))++errors;
    expect(s,payload,7);
    return 7;
}
void report(int n,const char *s) {
    static const unsigned char payload[]="outer";
    if(phase++!=(selected?8u:7u)||n!=7)++errors;
    expect(s,payload,8);
}
int main(void) {
    static const unsigned char hi[]="hi{)",lo[]="lo",body[]="body",update[]="loop";
    for(unsigned pass=0;pass<128;++pass) {
        selected=pass&1u;
        /* Separate identity table for the branch layouts, which
         * intentionally need not share the two static branch sites. */
        for(unsigned i=0;i<sizeof owners/sizeof *owners;++i)owners[i]=0;
        for(unsigned n=0;n<2;++n) {
            phase=errors=0;
            events[0]=selected?0:lo;
            events[1]=selected?hi:body;
            events[2]=selected?body:update;
            events[3]=selected?update:body;
            events[4]=selected?body:update;
            events[5]=selected?update:0;
            events[6]=0;
            if(string_bridge((int)selected)!=42||phase!=(selected?9u:8u)||errors)return 1;
        }
    }
    puts("256 read-only string lifetime, data-reloc and stack checks");
}
#endif
