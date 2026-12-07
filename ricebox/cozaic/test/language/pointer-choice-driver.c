#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

_Static_assert(sizeof(unsigned long)==8 && sizeof(void *)==8 && sizeof(unsigned int)==4,"LP64 oracle");
typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;

u8 *choose_page(int, const char *, const u8 *, u32, u64);
u8 *reverse_choice(u64, const char *, u64);
u8 *variable_choice(int, u8 *);
u8 *quoted_zero(int, u8 *);

static const char *key;
static u8 *ret, *want;
static u64 initial, written, length, tag, choice_bits;
static unsigned stage, want_page, want_decide, page_calls, control_calls, notes, high;

u8 *page(const char *name, const char *lang, u64 *out) {
  if(!want_page || stage!=want_decide || name!=key || strcmp(lang,"ja") ||
     (uintptr_t)out%_Alignof(u64) || *out!=initial)
    _Exit(33);
  ++stage; ++page_calls;
  *out=written;
  return ret;
}

u64 decide(u64 b) {
  if(!want_decide || stage || b!=choice_bits) _Exit(32);
  ++stage; ++control_calls;
  return b;
}

void notice(u8 *p, u64 n, u64 mark) {
  if(stage!=want_page+want_decide || p!=want || n!=length || mark!=tag) _Exit(31);
  if(p && (uintptr_t)p>>32) high=1;
  ++stage; ++notes;
}

static void prepare(u8 *returned, int selected, int decision, u64 before, u64 after, u64 mark) {
  ret=returned; want=selected ? returned : 0;
  want_page=(unsigned)selected; want_decide=(unsigned)decision;
  initial=before; written=after; length=selected ? after : before;
  tag=mark; stage=0;
}

enum { CAP=192 };
static void fill(u8 *a,unsigned salt) {
  for(unsigned j=0;j<CAP;++j)
    a[j]=(j+salt)%3==0 ? (u8)('A'+(j+salt)%26) : (u8)(37*j+53*salt);
}
static void lower_expected(u8 *p,const u8 *s,u32 n) {
  for(u32 i=0;i<n;i+=8) {
    u8 snap[8];
    for(u32 j=0;j<8;++j) snap[j]=s[i+j];
    for(u32 j=0;j<8;++j)
      p[i+j]=snap[j]>='A' && snap[j]<='Z' ? (u8)(snap[j]+32) : snap[j];
  }
}

int main(int argc,char **argv) {
  (void)argv;
  const u64 delta=argc==2;
  key="choice";
  unsigned lower=0, skipped=0, missing=0, reversed=0, identity=0;
  for(u32 n=0;n<=64;++n) for(unsigned overlap=0;overlap<2;++overlap) {
    u8 buf[CAP],ref[CAP];
    const u32 src=16, dest=overlap ? 17 : 112;
    fill(buf,n+overlap); memcpy(ref,buf,sizeof buf);
    lower_expected(ref+dest,ref+src,n);
    const u64 mark=0x123456789abcdef0UL+n;
    prepare(buf+dest,1,0,0,n,mark+delta);
    if(choose_page(overlap ? -1 : 1,key,buf+src,n,mark)!=want ||
       stage!=2 || memcmp(buf,ref,sizeof buf)) return 11;
    ++lower;
  }
  for(u32 i=0;i<65;++i) {
    const u64 mark=0x3344556600000000UL+i;
    u8 unused[8]={0};
    prepare(unused,0,0,0,9UL,mark+delta);
    if(choose_page(0,key,0,0,mark)!=0 || stage!=1) return 12;
    ++skipped;
    /* This legitimate test provider records a distinct full-width
       length even when returning a typed NULL. No body reads NULL. */
    prepare(0,1,0,0,0xaabbccdd00000000UL+i,mark+delta);
    if(choose_page(1,key,0,0,mark)!=0 || stage!=2) return 13;
    ++missing;
  }
  u8 a[48]={1}, b[48]={1};
  assert((uintptr_t)a>>32 && (uintptr_t)b>>32 && &a[0]!=&b[0] && !memcmp(a,b,sizeof a));
  const u64 controls[]={0UL,1UL,0x100000000UL,0x8000000000000000UL};
  for(unsigned i=0;i<256;++i) {
    const u64 mark=0x8877665500000000UL+i;
    choice_bits=controls[i%4];
    u8 *chosen=(i%8)?a:b;
    prepare(chosen,!choice_bits,1,7,0xfa89abcd00000000UL+i,mark);
    if(reverse_choice(choice_bits,key,mark)!=want || stage!=2u+!choice_bits) return 14;
    ++reversed;
  }
  for(unsigned i=0;i<257;++i) {
    u8 *v=i%11==0 ? 0 : i%2 ? a : b;
    if(variable_choice(i%3?1:0,v)!=(i%3?v:0) ||
       quoted_zero(i%3?1:0,v)!=(i%3?0:v)) return 15;
    ++identity;
  }
  if(!high || notes!=516 || page_calls!=259 || control_calls!=256) return 16;
  printf("lower=%u skipped=%u selected-null=%u reverse=%u identity=%u page=%u control=%u high32=%u\n",
     lower,skipped,missing,reversed,identity,page_calls,control_calls,high);
  return 0;
}
