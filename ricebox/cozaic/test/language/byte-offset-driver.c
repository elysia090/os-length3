#include <stdio.h>
#include <string.h>
#include <stdint.h>
typedef unsigned char u8;
typedef unsigned int u32;
_Static_assert(sizeof(u32)==4 && sizeof(void*)==8,"x86-64 LP64 target");
void lower_entry(u8 *,const u8 *,u32);
void pass_offsets(u8 *,const u8 *,u32,u32);

static u8 dst[128],src[128];
static const u8 *seen_mut,*seen_const;
static u8 *seen_slot;
static u32 calls,mut,consts,slots,tags;
u32 step(u32 x){++calls;return x^7u;}
void saw_mut(u8 *p){++mut;seen_mut=p;}
void saw_const(const u8 *p){++consts;seen_const=p;}
void saw_slot(u32 a,u32 b,u32 c,u32 d,u32 e,u32 f,u8 *p) {
    tags+=(a==1u && b==2u && c==3u && d==4u && e==5u && f==6u);
    ++slots;seen_slot=p;
}
static void oracle(unsigned char *d,const unsigned char *s,unsigned n,int fold) {
  for(unsigned k=0;k<n;k+=8) {
    unsigned char v[8];
    for(unsigned j=0;j<8;++j){ unsigned x=s[k+j]; v[j]=(unsigned char)(fold&&x>='A'&&x<='Z'?x+32:x); }
    for(unsigned j=0;j<8;++j) d[k+j]=v[j];
  }
}
int main(int argc,char **argv) {
  const int edited=argc==2&&!strcmp(argv[1],"edited");
  if(argc!=1&&!edited) return 9;
  unsigned char a[192], b[192]; uintptr_t live=(uintptr_t)a;
  if((live >> 32)==0) return 7;
  unsigned count=0;
  const unsigned pairs[][2]={{96,0},{16,16},{17,16},{16,17},{23,16},{16,23},{24,16}};
  for(unsigned n=0;n<=64;++n)
    for(unsigned j=0;j<sizeof pairs/sizeof pairs[0];++j) {
      for(unsigned i=0;i<192;++i) a[i]=b[i]=(unsigned char)(i*73u+n*29u+j);
      oracle(b+pairs[j][0],b+pairs[j][1],n,!edited);
      lower_entry(a+pairs[j][0],a+pairs[j][1],n);
      if(memcmp(a,b,sizeof a)) return 5;
      count++;
    }
  if(count!=455 || (uintptr_t)src<=0xffffffffUL || (uintptr_t)dst<=0xffffffffUL) return 7;
  for(u32 i=0;i<64;++i){
    pass_offsets(dst+16,src+8,i,63-i);
    if(calls!=2*(i+1)||mut!=i+1||consts!=i+1||slots!=i+1||tags!=i+1||
       seen_mut!=dst+16+(i^7u)||seen_const!=src+8+((63-i)^7u)||
       seen_slot!=dst+16)
      return 6;
  }
  puts("455 defined lower cases, 64 typed address pairs, 128 index effects; complete bytes and slot seven OK");
  return 0;
}
