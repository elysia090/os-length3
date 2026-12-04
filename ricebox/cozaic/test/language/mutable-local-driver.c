#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

_Static_assert(sizeof(void *)==8 && sizeof(unsigned long)==8 && sizeof(unsigned int)==4,"LP64 oracle");
typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;
u8 *lower_page(const char *, const u8 *, u32, u64);
u8 *forwarded_local(u8 *, u64);
u8 *nested_local(u8 *, u8 *, u32);
u8 *shadow_home(u8 *, u8 *, u64);
u8 *slot_home(u64,u64,u64,u64,u64,u64,u8 *,u64,u64,u64,u64,u64,u64,u64,u64,u8 *);

enum { CAP=160 };
static const char *name;
static u8 *page_buffer, *views[3], *stack7, *stack16;
static u64 length, tags[3];
static unsigned slot_calls, page_calls, reentered, seen, phase, view_max, bad_tag;
static int high32_seen;
static void high(const u8 *p) {
    if(p && (uintptr_t)p>>32) high32_seen=1;
}

u8 *page(const char *key, const char *language, u64 *n) {
    assert(key==name && strcmp(language,"en")==0);
    assert((uintptr_t)n%_Alignof(u64)==0);
    ++page_calls; *n=length;
    return page_buffer; /* NULL only on defined zero-length calls. */
}
void see_view(u8 *view, u64 n, u64 tag) {
    assert(phase<view_max && view==views[phase] && n==length);
    if(tag!=tags[phase]) bad_tag=1;
    high(view); ++phase; ++seen; /* No data access, even on NULL. */
}
void reenter_view(u8 *first,u8 *other,u32 depth) {
    assert(first!=other);
    high(first); high(other);
    ++reentered;
    if(depth) assert(nested_local(other,first,depth-1)==other);
}
void see_stack(u64 a,u64 b,u64 c,u64 d,u64 e,u64 f,u8 *g,u64 h,u64 i,u64 j,
               u64 k,u64 l,u64 m,u64 n,u64 o,u8 *p) {
    const u64 words[]={a,b,c,d,e,f,h,i,j,k,l,m,n,o};
    for(unsigned margin=0;margin<sizeof words/sizeof words[0];++margin)
        assert(words[margin]==0x100000001UL+margin+(margin>=6));
    assert(g==stack7 && p==stack16);
    high(g); high(p); ++slot_calls;
}
static void expect_views(u8 *first,u8 *second,u8 *third,u64 mark,u64 n,unsigned count,u64 delta) {
    views[0]=first; views[1]=second; views[2]=third;
    tags[0]=mark; tags[1]=mark+1+delta; tags[2]=mark+2;
    length=n; phase=0; view_max=count; bad_tag=0;
}
static u8 ascii_lower(u8 x) {return x>='A' && x<='Z' ? (u8)(x+32) : x;}
static void oracle(u8 *dest,const u8 *src,u32 n) {
    for(u32 i=0;i<n;i+=8) {
        u8 saved[8];
        for(unsigned j=0;j<8;++j)saved[j]=src[i+j];
        for(unsigned j=0;j<8;++j)dest[i+j]=ascii_lower(saved[j]);
    }
}
static void seed(u8 *buf,unsigned salt) {
    for(unsigned i=0;i<CAP;++i)
        buf[i]=(i+salt)%3==0 ? (u8)('A'+(i+salt)%26) : (u8)(37*i+53*salt);
}
int main(int argc,char **argv) {
    (void)argv;
    const u64 delta=argc==2;
    name="tool";
    unsigned lowered=0, absent=0;
    for(u32 n=0;n<=64;++n) for(unsigned overlap=0;overlap<2;++overlap) {
        u8 buf[CAP],expected[CAP];
        unsigned src=16,dst=overlap?17:96;
        seed(buf,n+overlap); memcpy(expected,buf,sizeof buf);
        oracle(expected+dst,expected+src,n);
        const u64 tag=0xfedcba9800000000UL+n;
        page_buffer=buf+dst;
        expect_views(page_buffer,page_buffer,NULL,tag,n,2,delta);
        if(lower_page(name,buf+src,n,tag)!=buf+dst || phase!=2 || memcmp(buf,expected,CAP))return 11;
        if(bad_tag)return 12;
        ++lowered;
    }
    for(unsigned i=0;i<65;++i) {
        const u64 tag=0x100000000UL+i;
        page_buffer=NULL;
        expect_views(NULL,NULL,NULL,tag,0,2,delta);
        if(lower_page(name,NULL,0,tag)!=NULL || phase!=2 || bad_tag)return 13;
        ++absent;
    }
    u8 a[40]={0},b[40]={0};
    assert(&a[0]!=&b[0] && !memcmp(a,b,sizeof a));
    assert(((uintptr_t)a>>32) && ((uintptr_t)b>>32));
    expect_views(a,NULL,NULL,73UL,0,1,0);
    if(forwarded_local(a,73UL)!=a || phase!=1 || bad_tag)return 14;
    for(u32 depth=0;depth<=16;++depth) {
        unsigned before=reentered;
        if(nested_local(a,b,depth)!=a || reentered-before!=depth+1)return 15;
    }
    for(unsigned i=0;i<257;++i) {
        u8 *first=i&1?b:a,*second=i&1?a:b;
        const u64 tag=0x1020304050600000UL+i;
        expect_views(first,second,first,tag,0,3,0);
        if(shadow_home(first,second,tag)!=first || phase!=3 || bad_tag)return 16;
        stack7=i%7?first:NULL; stack16=i%5?second:NULL;
        const unsigned before=slot_calls;
        u8 *res=slot_home(0x100000001UL,0x100000002UL,0x100000003UL,0x100000004UL,0x100000005UL,0x100000006UL,
                         stack7,0x100000008UL,0x100000009UL,0x10000000aUL,0x10000000bUL,0x10000000cUL,
                         0x10000000dUL,0x10000000eUL,0x10000000fUL,stack16);
        if(res!=stack16 || slot_calls!=before+1)return 17;
    }
    if(!high32_seen || page_calls!=195 || seen!=1162 || reentered!=153 || slot_calls!=257)return 18;
    printf("lower=%u absence=%u recursion=17/%u shadow=257 stack=%u high32=%d\n",
           lowered,absent,reentered,slot_calls,high32_seen);
    return 0;
}
