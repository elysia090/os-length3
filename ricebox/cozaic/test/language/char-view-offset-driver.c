#include <limits.h>
#include <stdio.h>
#include <string.h>
typedef unsigned char u8;
typedef unsigned long u64;
_Static_assert(sizeof(u64)==8 && CHAR_MIN==-128,"pinned LP64 character oracle");
int marker_at(u8 *,const u8 *,unsigned,u64);
static int trial(unsigned n,u64 j,unsigned mutation) {
    u8 src[80],dst[80];
    memset(src,'z',sizeof src);memset(dst,0xc7,sizeof dst);
    if(j<=65UL){
        memcpy(src+j,"<HTTP",5);
        if(mutation<5u) src[j+mutation]=mutation==0?0u:mutation==1?128u:255u;
        if(mutation==5u) src[j+5UL]=0;
        if(mutation==6u) src[j+5UL]=255;
    }
    const int active=j<=n && n-j>=5UL;
    const int want=active && mutation>=5u;
    /* The initial pointer is a byte representation view of the
       entire live array, and all active addresses stay in it. */
    u8 *d=(u8 *)(void *)&dst;
    const u8 *s=(const u8 *)(const void *)&src;
    if(marker_at(d,s,n,j)!=want) return 51;
    const unsigned committed=active?(n+7u)&~7u:0;
    for(unsigned k=committed;k<sizeof dst;++k) if(dst[k]!=0xc7) return 52;
    return 0;
}
int main(void) {
    unsigned total=0;
    for(unsigned n=0;n<=64u;++n) {
        for(unsigned j=0;j<=n+1u;++j)
          for(unsigned k=0;k<8u;++k) {
            int r=trial(n,j,k); if(r) return r; ++total;
          }
        int r=trial(n,ULONG_MAX,7u); if(r) return r;
        r=trial(n,0x8000000000000000UL,7u); if(r) return r;
        total+=2u;
    }
    printf("defined_offset_prefix_cases=%u\n",total);
    return 0;
}
