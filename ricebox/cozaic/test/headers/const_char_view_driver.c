#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef unsigned char u8;
typedef unsigned long u64;
_Static_assert(sizeof(u64)==8 && sizeof(void *)==8 && CHAR_MIN==-128, "pinned LP64 char model");
u8 *read_page_fragment(u64 *);
int has_http_prefix(u8 *,const u8 *,unsigned);
u64 view_first(u8 *,u8 *,int);
u64 view_stack(u8 *);

static u8 path_bytes[2][4096], page[2][32];
static u64 identity;
static unsigned calls, success, calls_view, calls_stack, step;
static u8 *wanted[3], *stack_wanted;

u8 *grab(u64 n) {
    if (n != sizeof path_bytes[0] || (calls & 1u)) exit(31);
    ++calls;
    return path_bytes[identity];
}
u8 *slurp(const char *path, u64 most, u64 *size) {
    if (most != 4096 || (const void *)path != (const void *)path_bytes[identity] ||
        !(calls & 1u) || !size || path[0] != '<' || path[1] != -128 || path[2] != -1)
        exit(32);
    ++calls;
    if (!success) return NULL;
    *size = 7UL+identity;
    return page[identity];
}
u64 char_seen(const char *p,u64 tag) {
    static const u64 tags[]={11UL,22UL,33UL};
    if (step>=3u || (const void *)p!=(const void *)wanted[step] || tag!=tags[step]) exit(45);
    ++step; ++calls_view;
    return tag;
}
u64 char_seventh(u64 a,u64 b,u64 c,u64 d,u64 e,u64 f,const char *p) {
    if (a!=0x100000000UL || b!=3UL || c!=5UL || d!=7UL || e!=9UL || f!=11UL ||
        (const void *)p!=(const void *)stack_wanted) exit(46);
    ++calls_stack;
    return 109UL;
}
int main(int argc,char **argv) {
    const int edited=argc==2 && !strcmp(argv[1],"edited");
    if (argc!=1 && !edited) return 30;
    for (unsigned i=0;i<2;++i) {
        path_bytes[i][0]='<'; path_bytes[i][1]=128; path_bytes[i][2]=255;
        path_bytes[i][3]=0;
    }
    for (unsigned i=0;i<64;++i) {
        identity=i&1u; success=(i>>1)&1u;
        u64 n=17UL;
        u8 *got=read_page_fragment(&n);
        if (success ? got!=page[identity]||n!=7UL+identity : got||n!=17UL) return 33;
    }
    for (unsigned n=0;n<=64;++n) for (unsigned k=0;k<8;++k) {
        u8 src[80],dst[80];
        memset(src, 'z', sizeof src); memset(dst, 0xfc, sizeof dst);
        memcpy(src, "<HTTP", 5);
        if (k<5) src[k]=k==0?0u:k==1?128u:255u;
        if (k==5) src[5]=0;
        if (k==6) src[5]=255;
        int want=n>=(edited ? 6u : 5u) && k>=5;
        if (has_http_prefix(dst,src,n)!=want) return 34;
        for (unsigned j=(n+7u)&~7u;j<sizeof dst;++j) if (dst[j]!=0xfc) return 35;
    }
    for (unsigned i=0;i<128;++i) {
        u8 *a=path_bytes[i&1u], *b=path_bytes[(i&1u)^1u];
        const int change=(i&2u)!=0;
        if(i&4u) a=NULL;
        if(i&8u) b=NULL;
        wanted[0]=a;wanted[1]=b;wanted[2]=change?b:a;step=0;
        if(view_first(a,b,change)!=66UL || step!=3u) return 47;
        stack_wanted=a;
        if(view_stack(a)!=109UL) return 48;
    }
    if(calls!=128u || calls_view!=384u || calls_stack!=128u) return 49;
    printf("page_routes=64 calls=128 prefixes=520 identities=%u stack=%u\n",calls_view,calls_stack);
    return 0;
}
