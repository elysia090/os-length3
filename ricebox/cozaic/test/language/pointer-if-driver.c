#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

_Static_assert(sizeof(void *)==8 && sizeof(unsigned long)==8 && sizeof(unsigned int)==4,"LP64 oracle");
typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;

u32 watch_page(int,const char *,const u8 *,u32,u32,u64);
u32 tiny_if(u8 *);
u32 edge8(u8 *);
u32 edge32(u8 *);
u32 else_if_home(u32,u8 *,u8 *);

static const char *name;
static u8 *page_pointer;
static u64 logical_length, seen_length, mark;
static u32 lval;
static unsigned stage, page_calls, left_calls, right_calls, seen, high32, supplied;
static int yes;
u8 *page(const char *program,const char *language,u64 *n) {
  if(!supplied || stage || program!=name || strcmp(language,"ja") ||
      (uintptr_t)n%_Alignof(u64) || *n) _Exit(91);
  ++stage; ++page_calls;
  *n=logical_length;
  return page_pointer;
}
int lhs(u32 key) {
  if(page_pointer || stage!=supplied || key!=lval) _Exit(92);
  ++stage; ++left_calls;
  return (key&1u)!=0;
}
int rhs(u64 length) {
  if(page_pointer || stage!=supplied+1 || !(lval&1u) || length!=seen_length) _Exit(93);
  ++stage; ++right_calls;
  return yes;
}
void ready(u8 *p,u64 length,u64 tag) {
  if(!page_pointer || stage!=supplied || p!=page_pointer || length!=seen_length || tag!=mark)
    _Exit(94);
  ++stage; ++seen;
  if((uintptr_t)p>>32) high32=1;
}

static void plan(u8 *p,u64 len,u32 key,u64 tag,int select,int truth) {
  page_pointer=p; logical_length=len; supplied=(unsigned)select;
  seen_length=select ? len : 0;
  mark=tag; lval=key; yes=truth; stage=0;
}
enum { CAP=192 };
static void seed(u8 *p,unsigned salt) {
  for(unsigned j=0;j<CAP;++j)
    p[j]=(j+salt)%3u==0 ? (u8)('A'+(j+salt)%26u) : (u8)(13*j+65*salt);
}
static void want_lower(u8 *d,const u8 *s,u32 count) {
  for(u32 i=0;i<count;i+=8u) {
    u8 copy[8];
    for(u32 j=0;j<8u;++j) copy[j]=s[i+j];
    for(u32 j=0;j<8u;++j)
      d[i+j]=copy[j]>='A' && copy[j]<='Z' ? (u8)(copy[j]+32) : copy[j];
  }
}
int main(int argc,char **argv) {
  (void)argv;
  const u32 edit=(argc==2);
  name="input";
  unsigned lower=0,nil=0,identity=0;
  for(u32 n=0;n<=64u;++n) for(int overlap=0;overlap<2;++overlap) {
    u8 data[CAP],expected[CAP];
    u32 dest=overlap?17u:112u,src=16u;
    seed(data,n+(u32)overlap); memcpy(expected,data,CAP);
    want_lower(expected+dest,expected+src,n);
    plan(data+dest,n,n,0x8877665500000000UL+n,1,0);
    if(watch_page(overlap?-1:1,name,data+src,n,n,mark)!=109u+edit ||
       stage!=2u || memcmp(data,expected,CAP)) return 21;
    ++lower;
  }
  for(u32 i=0;i<64u;++i) for(int on=0;on<2;++on) {
    plan(0,0x9988776600000000UL+i,i,0x9234567800000000UL+i,on,(i&2u)!=0);
    if(watch_page(on,name,0,0,i,mark)!=((i&3u)==3u?103u:101u)+edit ||
       stage!=(unsigned)on+1+(i&1u)) return 22;
    ++nil;
  }
  u8 a[48]={135}, b[48]={135};
  assert(&a[0]!=&b[0] && !memcmp(a,b,sizeof a));
  for(u32 i=0;i<257u;++i) {
    u8 *v=i%7==0?0:i&1?a:b;
    if(tiny_if(v)!=(v?31u:11u) || edge8(v)!=(v?37u:17u) ||
       edge32(v)!=(v?39u:19u) || else_if_home(0,v,0)!=29u ||
       else_if_home(0,0,v)!=(v?41u:29u) || else_if_home(1,v,0)!=25u) return 23;
    ++identity;
  }
  if(!high32||page_calls!=194||left_calls!=128||right_calls!=64||seen!=130) return 24;
  printf("lower=%u nil=%u identity=%u page=%u lhs=%u rhs=%u high32=%u\n",
    lower,nil,identity,page_calls,left_calls,right_calls,high32);
  return 0;
}
