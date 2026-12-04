#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

_Static_assert(sizeof(void *)==8 && sizeof(unsigned long)==8 && sizeof(unsigned int)==4,"LP64");
typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;

u32 inspect_page(int,const char *,const u8 *,u32,u64,u64);
u64 inspect(u8 *,u64);
int promoted(u8 *,u64);
u64 index_effect(u8 *,u64);
int lazy_index(u8 *,u64,u64);
u64 rebound_index(u8 *,u8 *,u64);
u64 shadow_index(u8 *,u8 *,u64);

static const char *topic;
static u8 *ja_bytes,*en_bytes;
static int want_ja;
static u64 length;
static unsigned stage,ja_calls,en_calls;
u8 *page(const char *name,const char *lang,u64 *n){
  if(name!=topic || !n || (uintptr_t)n%_Alignof(u64) || *n) _Exit(61);
  if(!strcmp(lang,"ja")){
    if(!want_ja || stage++) _Exit(62);
    ++ja_calls;
    if(ja_bytes) *n=length;
    return ja_bytes;
  }
  if(strcmp(lang,"en") || (want_ja && ja_bytes) || stage++!=(unsigned)want_ja) _Exit(63);
  ++en_calls;
  if(en_bytes) *n=length;
  return en_bytes;
}

static u8 *active;
static u8 other[8]={0,1,127,128,255,20,21,90};
static u64 expect_idx;
static unsigned index_calls,in_call;
static u8 next_byte;
u64 choose_wide(u64 i){
  if(in_call++ || i!=expect_idx || i>=8 || !active) _Exit(64);
  ++index_calls;
  if(inspect(other,i)!=other[i]) _Exit(65);
  active[i]=next_byte;
  return i;
}
static void plan(u8 *buffer,u64 i,u8 out){
  active=buffer;expect_idx=i;next_byte=out;in_call=0;
}

enum { CAP=192 };
static void seed(u8 *data,unsigned v) {
  for(unsigned j=0;j<CAP;++j)
    data[j]=(j+v)%3u==0 ? (u8)('A'+(j+v)%26u) : (u8)(13*j+65*v);
}
static void lower_want(u8 *d,const u8 *s,u32 count){
  for(u32 i=0;i<count;i+=8u){
    u8 copy[8];
    memcpy(copy,s+i,8);
    for(u32 j=0;j<8;++j)
      d[i+j]=copy[j]>='A'&&copy[j]<='Z'?(u8)(copy[j]+32):copy[j];
  }
}
int main(int argc,char **argv){
  (void)argv;
  const u32 edited=(argc==2);
  topic="page";
  unsigned routes=0,selected=0,missing=0,marks=0,newlines=0;
  for(u32 n=0;n<=64;++n) for(unsigned family=0;family<6;++family) for(unsigned shape=0;shape<6;++shape){
    u8 data[CAP],expected[CAP];
    const u32 src=16u,dst=(shape&1u)?24u:112u;
    const u64 e=(shape&2u)?n:(n?n-1u:0u);
    const u64 i=(shape&4u)&&e>=3?e-3u:0;
    seed(data,n+family+shape);
    if(i+1<e){data[src+i]='>';data[src+i+1]=' ';}
    if(e<n && (shape&1u)) data[src+e]='\n';
    memcpy(expected,data,CAP);
    const int mode=family<2?0:family==5?-1:1;
    want_ja=mode!=0;stage=0;length=n;
    ja_bytes=(family==0||family==1||family==2||family==5)?data+dst:0;
    en_bytes=(family==0||family==3||family==5)?data+dst:0;
    const int found=(want_ja && ja_bytes)||en_bytes;
    const unsigned demand=want_ja+(want_ja&&ja_bytes?0u:1u);
    u32 want=0;
    if(found){
      ++selected;
      lower_want(expected+dst,expected+src,n);
      if(e<n) {
        if(expected[dst+e]!='\n')want=1u+expected[dst+e];
        else ++newlines;
      }
      if(e-i>2 && expected[dst+i]=='>' && expected[dst+i+1]==' '){want+=512u;++marks;}
      want+=edited;
    }else ++missing;
    if(inspect_page(mode,topic,data+src,n,i,e)!=want ||
       stage!=demand || memcmp(expected,data,CAP)) return 21;
    ++routes;
  }
  u8 a[8],b[8];
  unsigned identities=0,skipped=0,selected_idx=0;
  for(unsigned raw=0;raw<256;++raw)for(u64 i=0;i<8;++i){
    memset(a,raw^17u,sizeof a); memset(b,raw^85u,sizeof b);
    a[i]=(u8)raw; b[i]=(u8)(raw^0xa5u);
    const unsigned va=a[i],vb=b[i];
    if(inspect(a,i)!=va || promoted(a,i)!=(va==0))return 22;
    if(rebound_index(a,b,i)!=vb || shadow_index(a,b,i)!=(5u*(3u*va+vb)+va))return 23;
    plan(a,i,(u8)raw);
    if(lazy_index(a,i,i)!=0 || in_call) return 24; /* equality excludes the read and callback */
    ++skipped;
    plan(a,i,(u8)(raw^0x80u));
    if(lazy_index(a,i,i+1u)!=(next_byte!='\n') || in_call!=1 || a[i]!=next_byte) return 25;
    ++selected_idx;
    plan(b,i,(u8)raw);
    if(index_effect(b,i)!=raw || in_call!=1 || b[i]!=raw) return 26;
    ++identities;
  }
  if(routes!=2340||selected!=1560||missing!=780||ja_calls!=1560||en_calls!=1560||
     identities!=2048||skipped!=2048||selected_idx!=2048||index_calls!=4096||
     !marks||!newlines) return 27;
  printf("routes=%u found=%u missing=%u ja=%u en=%u all_bytes=%u selected=%u skipped=%u effects=%u\n",
         routes,selected,missing,ja_calls,en_calls,identities,selected_idx,skipped,index_calls);
  return 0;
}
