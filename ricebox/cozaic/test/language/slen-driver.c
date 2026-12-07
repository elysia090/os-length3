#include <limits.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

_Static_assert(CHAR_BIT==8 && sizeof(uintptr_t)==8 && sizeof(unsigned long)==8 &&
               _Generic((ptrdiff_t)0,long:1,default:0),"pinned LP64 byte-address model");

#ifndef CURSOR_BRIDGE
extern unsigned long slen_entry(const char *);
int main(int argc,char **argv) {
    const int edited=argc==2 && !strcmp(argv[1],"edited");
    if(argc!=1 && !edited)return 2;
    _Alignas(8) unsigned char b[128];
    unsigned count=0;
    for(unsigned align=0;align!=8;++align) {
        for(unsigned n=0;n<=104;++n) {
            for(unsigned fill=0;fill!=6;++fill) {
                const size_t start=8u+align;
                memset(b,fill==0?0:0xe3,sizeof b);
                for(size_t i=start;i<start+n;++i)
                    b[i]=(unsigned char)(1u+(i*17u+fill*31u)%255u);
                b[start+n]=0;
                if(fill%2 && start+n+1u<sizeof b)b[start+n+1u]=0;
                /* Both variants read only complete live aligned blocks.
                 * The alternate final shift changes lane k into 2*k+1. */
                const size_t want=n+(edited?((start+n)%8u)+1u:0u);
                if(slen_entry((const char *)(b+start))!=want)return 1;
                ++count;
            }
        }
    }
    printf("%u aligned in-allocation slen cases\n",count);
}
#else
typedef unsigned long u64;
typedef unsigned char u8;
u64 aligned_view(const char *);
u64 same_address_view(const char *);
long signed_diff(const u8 *, const char *);
unsigned long unsigned_diff(const u8 *, const char *);
int signed_negative(const u8 *, const char *, long);
u64 unsigned_shift(const u8 *, const char *);
u64 order_step(const u8 *, int);
u64 local_far(const u8 *, u64,u64,u64,u64,u64,u64,u64,u64,u64,u64,u64,u64,u64,u64,u64);
u64 sequential_while(const u8 *, int);
u64 mode_reuse(const u8 *, const u8 *);
u64 shadow_cursor(const u8 *, const u8 *);
int bit64(unsigned long long);

static const u8 *want,*peer_want;
static const char *want_char;
static unsigned calls,effects,order,stage,error;
u64 address_once(const char *p) {
   ++effects;
   if (p != want_char || order++) ++error;
   return (u64)(uintptr_t)p;
}
u64 observe(const u8 *p, unsigned tag) {
   ++calls;
   if (p != (tag==8u?peer_want:want)) ++error;
   if (tag==1u) { if (order!=1u) ++error; return 17; }
   if (tag==3u) { if (stage++) ++error; return 0; }
   if (tag==4u) { if (stage!=1u && order) ++error; return 43; }
   if (tag==5u) return 7;
   if (tag==6u) { if (order && stage!=1u) ++error; return 71; }
   return 29;
}
int order_mark(int n) {
   if (n!=11 || stage++) ++error;
   return 0;
}
static int floor_ctz(unsigned long long x) {
   int n=0; if (!x) return -1;
   while(!(x&1u)){++n;x>>=1;}
   return n;
}
int main(void) {
   _Alignas(8) u8 b[128]={0};
   _Alignas(8) u8 twin[128]={0};
   unsigned views=0,diffs=0,steps=0,scopes=0,counts=0;
   if (!((uintptr_t)b>>32) || b==&twin[0]) return 1;
   for (unsigned i=0;i<48;++i) {
      unsigned j=16+i;
      for (unsigned d=0;d<2;++d) {
         u8 *base=d?twin:b;
         want_char=(const char *)(base+j);
         want=base+(j&~7u);
         calls=effects=order=0;
         if(aligned_view(want_char)!=17u+(j&7u) || calls!=1u || effects!=1u || order!=1u) return 2;
         ++views; want=base+j; calls=effects=0;
         if(same_address_view(want_char)!=29u || calls!=1u || effects) return 3;
         ++views;
         for (int off=-9;off<=9;++off) {
            u8 *p=base+(int)j+off;
            if(signed_diff(p,want_char)!=off || unsigned_diff(p,want_char)!=(u64)(long)off ||
               signed_negative(p,want_char,0)!=(off<0) || unsigned_shift(p,want_char)!=((u64)(long)off>>1)) return 4;
            ++diffs;
         }
         for (int go=0;go<=1;++go) {
            want=base+j+(go?8:0); calls=stage=0; order=(unsigned)go;
            if(order_step(base+j,go)!=43u || stage!=(unsigned)go || calls!=1u+(unsigned)go) return 5;
            ++steps;
            want=base+j+8; calls=stage=0;
            if(sequential_while(base+j,go)!=71u || stage!=(unsigned)go || calls!=1u) return 6;
            ++steps;
         }
         want=base+j+8; calls=0;
         if (local_far(base+j,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15)!=127u || calls!=1u) return 7;
         ++steps;
         const u8 *other=d?b:twin;
         want=base+j+1; peer_want=other+j; calls=0;
         if(mode_reuse(base+j,other+j)!=65u || calls!=2u)return 10;
         want=other+j+1; peer_want=base+j; calls=0;
         if(shadow_cursor(base+j,other+j)!=58u || calls!=2u)return 11;
         scopes+=2;
      }
   }
   if(bit64(0)!=-1)return 9; /* Explicitly suppressed builtin. */
   for (int i=0;i<64;++i) {
      unsigned long long one=1ull<<i, many=~0ull<<i;
      if (bit64(one)!=i || bit64(many)!=floor_ctz(many)) return 8;
      counts+=2;
   }
   if(error)return 9;
   printf("%u address views, %u signed differences, %u sequenced home events, %u scope cases, %u nonzero ctz64 plus a skipped zero\n",
          views,diffs,steps,scopes,counts);
}
#endif
