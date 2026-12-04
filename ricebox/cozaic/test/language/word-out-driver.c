#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

_Static_assert(sizeof(void *) == 8 && sizeof(unsigned long) == 8 &&
               sizeof(unsigned int) == 4, "pinned LP64");
typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;
u64 english_page(const char *, u64), japan_page(const char *, u64);
u8 *lower_with_length(u8 *, const u8 *, u32, u64 *);
u64 report_lower(u8 *, const u8 *, u32, u64);
void relay_english(const char *, u64 *, u64);
u64 nested_length(u32, u64);
u64 alias_shadow(u64), send_slots(u64);
void route_slots(u64,u64,u64,u64,u64,u64,u64 *,u64,u64,u64,u64,u64,u64,u64,u64,u64 *);

enum { CAP=160 };
static u8 *on_page[2], *want_page;
static const char *want_name;
static unsigned want_language, page_missing, lookups, views, written, recursions, alias_calls, slot_calls;
static u64 page_len, mark, initial_a, initial_b, initial_alias;
static uintptr_t outer_slot;
static const u64 bump_a = 0x10203040800UL, bump_b = 0x90203040600UL;
static u64 *want_slot7, *want_slot16;
static void high_word(const u64 *n) {
    assert(((uintptr_t)n >> 32) != 0);
    assert((uintptr_t)n % _Alignof(u64) == 0);
}
u8 *page(const char *name, const char *lang, u64 *len) {
    static const char *const languages[] = {"en", "ja"};
    assert(name == want_name && strcmp(lang,languages[want_language])==0);
    high_word(len);
    ++lookups;
    if (page_missing) {
        *len = 0; /* Determinate even on absence. */
        return NULL;
    }
    *len = page_len;
    return on_page[want_language];
}
void see_page(u8 *p, u64 tag) {
    assert(tag == mark && p == want_page);
    ++views; /* No read of NULL, nor any lifetime extension. */
}
void write_length(u64 *out, u64 len) {
    high_word(out);
    ++written;
    *out = len;
}
void reenter_word(u64 *out, u32 depth) {
    high_word(out);
    const u64 entry = *out;
    ++recursions;
    if (depth) {
        const u64 r = nested_length(depth-1,entry+3);
        assert(*out == entry); /* The outer home is still live. */
        *out = r+0x100000005UL;
    } else *out = entry+0x8000000000000000UL;
}
void observe_alias(u64 *p, u64 *q, u32 role) {
    high_word(p); high_word(q);
    assert(p==q && (role==1 || role==2));
    if(role==1) {
        assert(*p==initial_alias);
        outer_slot=(uintptr_t)p; /* Only compare while the outer binding is live. */
    } else {
        assert(*p==(initial_alias^0x0101010101010101UL));
        assert((uintptr_t)p!=outer_slot);
    }
    *p += bump_a;
    *q ^= bump_b;
    ++alias_calls;
}
void inspect_slots(u64 a,u64 b,u64 c,u64 d,u64 e,u64 f,u64 *g,u64 h,
                   u64 i,u64 j,u64 k,u64 l,u64 m,u64 n,u64 o,u64 *p) {
    const u64 tags[]={a,b,c,d,e,f,h,i,j,k,l,m,n,o};
    for(unsigned x=0;x<sizeof tags/sizeof tags[0];++x)
        assert(tags[x]==0x100000001UL+x+(x>=6));
    high_word(g); high_word(p);
    assert(g!=p && *g==initial_a && *p==initial_b);
    if(want_slot7) assert(g==want_slot7 && p==want_slot16);
    *g=initial_a+bump_a;
    *p=initial_b^bump_b;
    ++slot_calls;
}
static u8 lower_char(u8 x) { return x>='A' && x<='Z' ? (u8)(x+32) : x; }
static void expected_lower(u8 *p, u8 *q, u32 n) {
    for(u32 i=0;i<n;i+=8) {
        u8 saved[8];
        for(unsigned j=0;j<8;++j) saved[j]=q[i+j];
        for(unsigned j=0;j<8;++j) p[i+j]=lower_char(saved[j]);
    }
}
static void seed(u8 *buf,u32 n) {
    for(unsigned i=0;i<CAP;++i)
        buf[i]=(i+n)%3==0?(u8)('A'+(i+n)%26):(u8)(29*i+51*n);
}
int main(int argc,char **argv) {
    (void)argv;
    const u64 extra=argc==2;
    u8 en[80]={0},ja[80]={0};
    on_page[0]=en; on_page[1]=ja;
    assert(&en[0]!=&ja[0] && !memcmp(en,ja,sizeof en));
    want_name="tool";
    unsigned lower_n=0, pages=0, absent=0;
    for(u32 n=0;n<=64;++n) for(unsigned overlap=0;overlap<2;++overlap) {
        u8 buf[CAP],expected[CAP];
        const unsigned dst=overlap?17:96,src=16;
        seed(buf,n+overlap); memcpy(expected,buf,sizeof buf);
        expected_lower(expected+dst,expected+src,n);
        want_page=buf+dst; mark=0x1234567800000000UL+n;
        if(report_lower(buf+dst,buf+src,n,mark)!=n || memcmp(buf,expected,CAP)) return 11;
        ++lower_n;
        want_language=overlap; page_len=n;
        want_page=on_page[overlap]; mark=0x9876543200000000UL+n;
        u64 got=overlap?japan_page(want_name,mark):english_page(want_name,mark);
        if(got!=(u64)n+(overlap?0:extra) || memcmp(en,ja,sizeof en)) return 12;
        ++pages;
    }
    {u64 n=912; if(lower_with_length(NULL,NULL,0,&n)!=NULL || n!=0) return 13;}
    for(u32 i=0;i<=64;++i) {
        page_missing=1; want_language=0; want_page=NULL; mark=0xfedcba9800000000UL+i;
        if(english_page(want_name,mark)!=extra) return 14;
        ++absent;
    }
    page_missing=0;
    {u64 n=0; page_len=17; want_page=on_page[0]; mark=612;
     relay_english(want_name,&n,mark); if(n!=17)return 15;}
    for(u32 depth=0;depth<=16;++depth) {
        const u64 seedword=0xffffff0000001234UL;
        const u64 expected=seedword+(u64)depth*3+0x8000000000000000UL+(u64)depth*0x100000005UL;
        const unsigned prior=recursions;
        if(nested_length(depth,seedword)!=expected || recursions-prior!=depth+1) return 16;
    }
    for(u32 i=0;i<257;++i) {
        initial_alias=0xfedcba9800000000UL+i;
        if(alias_shadow(initial_alias)!=((initial_alias+bump_a)^bump_b))return 17;
        initial_a=0x9999000000000000UL+i;
        initial_b=initial_a^0x55aa55aa55aa55aaUL;
        want_slot7=NULL;
        if(send_slots(initial_a)!=((initial_a+bump_a)^(initial_b^bump_b)))return 18;
        u64 seven=initial_a,sixteen=initial_b;
        want_slot7=&seven; want_slot16=&sixteen;
        route_slots(0x100000001UL,0x100000002UL,0x100000003UL,0x100000004UL,0x100000005UL,0x100000006UL,
                    &seven,0x100000008UL,0x100000009UL,0x10000000aUL,0x10000000bUL,0x10000000cUL,
                    0x10000000dUL,0x10000000eUL,0x10000000fUL,&sixteen);
        if(seven!=initial_a+bump_a || sixteen!=(initial_b^bump_b))return 19;
        want_slot7=NULL;want_slot16=NULL;
    }
    if(lookups!=196 || views!=326 || written!=131 || recursions!=153 || alias_calls!=514 || slot_calls!=514)
        return 20;
    printf("lower=%u+1 pages=%u absent=%u reentry=17/%u alias=257/%u stack=%u\n",
           lower_n,pages,absent,recursions,alias_calls,slot_calls);
    return 0;
}
