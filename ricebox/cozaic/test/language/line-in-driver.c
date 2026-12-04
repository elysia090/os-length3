#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
typedef unsigned long u64;
typedef unsigned int u32;
typedef unsigned char u8;
_Static_assert(CHAR_BIT==8 && sizeof(u64)==8 && sizeof(u32)==4 && sizeof(void*)==8,
               "x86-64 LP64 byte and integer widths");
int line_entry(const u8 *,u32);
u64 and_u32(u64,u32);
long long and_i32(long long,int);
int and_rank(long,unsigned long long,long long);
u64 and_nested(u64,u64,u32);
static unsigned calls;
u32 provided_mask(u32 x){++calls;return x^0x80018021u;}

static int oracle(const u8 *p,u32 n,int edited){
  if(edited)n=(n+7u)&~7u;
  for(u32 i=0;i<n;++i)if(p[i]=='\n'||p[i]=='\r')return 1;
  return 0;
}
static int check(u8 *full,u8 *p,u32 n,int edited){
  u8 before[128];
  memcpy(before,full,sizeof before);
  return line_entry(p,n)!=oracle(p,n,edited)||memcmp(before,full,sizeof before);
}
int main(int argc,char **argv){
  const int edited=argc==2&&!strcmp(argv[1],"edited");
  if(argc!=1&&!edited)return 7;
  _Alignas(64) u8 all[128];
  const u8 marks[]={'\n','\r',0x8au,0x8du};
  if(((uintptr_t)all>>32)==0)return 7;
  unsigned cases=0;
  for(u32 n=0;n<=64;++n)for(unsigned off=0;off<8;++off){
    u8 *p=all+16+off;
    const u32 rounded=(n+7u)&~7u;
    for(unsigned k=0;k<sizeof all;++k)all[k]=(u8)(0x80u+(k*17u+n)%0x7fu);
    p[-1]='\r';p[rounded+1]='\n';
    if(check(all,p,n,edited))return 5;
    ++cases;
    for(u32 j=0;j<=rounded;++j)for(unsigned m=0;m<sizeof marks;++m){
      const u8 saved=p[j];
      p[j]=marks[m];
      if(check(all,p,n,edited))return 5;
      ++cases;
      p[j]=saved;
    }
  }
  /* Exact eight accessible bytes for the short prefix, same live
     object seen through two const views with overlapping ranges. */
  u8 tail[8]={0x80,0x8a,0x8d,0xff,'\r',0x9f,'\n',0xb9};
  const u8 *a=tail,*b=tail;
  for(u32 n=1;n<8;++n){
    if(line_entry(a,n)!=oracle(a,n,edited)||line_entry(b,n+1)!=oracle(b,n+1,edited))return 5;
    cases+=2;
  }
  if(cases!=76342)return 5;
  for(u32 k=0;k<256;++k){
    const u64 x=0xf023456789abcde0UL ^ (0x0101000100010001UL*k);
    const u32 r=0x81234567u ^ (0x01102011u*k);
    const long long sx=(k&1u)?-(9223372036854775807LL-(long long)k):(long long)(x&0x7fffffffffffffffULL);
    const int si=(k&2u)?-(int)(k+1u):(int)(k*103281u);
    const long positive=(long)(x&0x7ffffffffffffffful);
    const unsigned long long wide=0xffff0012c89abcfeULL ^ (0x0000200010001000ULL*k);
    const long long probe=(k&1u)?-1LL:0x0007000000000000LL;
    if(and_u32(x,r)!=(x&(u64)r)||and_i32(sx,si)!=(sx&(long long)si)||
       and_rank(positive,wide,probe)!=((long long)((unsigned long long)positive&wide)<probe))return 6;
    const u64 y=0x192a3b4cdeadbeefUL^x;
    const u64 m=y^(u64)(r^0x80018021u);
    if(and_nested(x,y,r)!=((x&m)^m)||calls!=k+1u)return 6;
  }
  return puts("76342 defined line cases, 256 typed mask/effect tuples; all bytes and aliases OK")<0;
}
