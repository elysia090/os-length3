#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

_Static_assert(sizeof(void *)==8 && sizeof(unsigned long)==8 && sizeof(unsigned int)==4,"LP64");
typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;

u32 watch_page(int,const char *,const u8 *,u32,u64);
u8 *copy_assign(u8 *,u8 *);
u8 *call_assign(int,u8 *,u64);
u8 *shadow_assign(u8 *,u8 *,u8 *,u64);
u8 *two_assignments(u8 *,u8 *,u8 *,u64);
u8 *far_assign(u8 *,u8 *);

static const char *input;
static u8 *japanese, *english, *picked;
static int mode_on;
static u64 length_first, length_second, want_length, expected_tag;
static u64 *first_out;
static unsigned stage, j_calls, en_calls, ready_calls, high32;
u8 *page(const char *name,const char *language,u64 *n){
  if(name!=input || !n || (uintptr_t)n%_Alignof(u64)) _Exit(71);
  if(!strcmp(language,"ja")){
    if(!mode_on || stage || *n) _Exit(72);
    first_out=n; *n=length_first; ++j_calls; ++stage;
    return japanese;
  }
  if(strcmp(language,"en") || (mode_on && japanese) ||
     stage!=(unsigned)mode_on || (mode_on && first_out!=n) ||
     *n!=(mode_on?length_first:0ul)) _Exit(73);
  *n=length_second; ++en_calls; ++stage;
  return english;
}
void ready(u8 *p,u64 n,u64 tag){
  if(!picked || p!=picked || n!=want_length || tag!=expected_tag ||
     stage!=(unsigned)(mode_on+(mode_on && japanese?0:1))) _Exit(74);
  ++stage; ++ready_calls;
  if((uintptr_t)p>>32) high32=1;
}

static u8 *expected_arg, *result, *seen0, *seen1;
static u64 key_expected;
static unsigned calls,displays,generation;
static unsigned want_displays, did_select;
u8 *select_byte(u8 *arg,u64 key){
  if(did_select++ || arg!=expected_arg || key!=key_expected || generation || displays)
    _Exit(75);
  ++calls;
  /* Actual typed reentry with by-value arguments, not access to
     the caller's pointer home. Original save and current result
     must survive despite a different nearest automatic binding. */
  ++generation;
  if(copy_assign(result,arg)!=arg || copy_assign(arg,result)!=result) _Exit(76);
  --generation;
  return result;
}
void observe_byte(u8 *arg,u64 key){
  if(!did_select || displays>=want_displays ||
     arg!=(displays?seen1:seen0) ||
     key!=key_expected+(displays?1u:0u)) _Exit(77);
  ++displays;
}
enum { CAP=192 };
static void seed(u8 *p,unsigned salt){
  for(unsigned j=0;j<CAP;++j)
    p[j]=(j+salt)%3u==0 ? (u8)('A'+(j+salt)%26u) : (u8)(13*j+65*salt);
}
static void lowercase(u8 *d,const u8 *s,u32 count){
  for(u32 i=0;i<count;i+=8){
    u8 copy[8];
    for(u32 j=0;j<8;++j) copy[j]=s[i+j];
    for(u32 j=0;j<8;++j)
      d[i+j]=copy[j]>='A' && copy[j]<='Z' ? (u8)(copy[j]+32):copy[j];
  }
}
static void plan(u8 *arg,u8 *back,u8 *one,u8 *two,u64 key,unsigned want){
  expected_arg=arg;result=back;seen0=one;seen1=two;key_expected=key;
  did_select=displays=0;want_displays=want;
}

int main(int argc,char **argv){
  (void)argv;
  const u32 edit=(argc==2);
  input="topic";
  unsigned routes=0,found=0,none=0,identity=0;
  for(u32 n=0;n<=64u;++n) for(unsigned overlap=0;overlap<2;++overlap)
    for(unsigned choice=0;choice<6;++choice){
      u8 data[CAP],expected[CAP];
      const u32 dst=overlap?17u:112u,src=16u;
      seed(data,n+choice+overlap);memcpy(expected,data,sizeof data);
      const int mode=choice<2?0:choice==5?-31:1;
      mode_on=(mode!=0);
      japanese=(choice==0 || choice==1 || choice==2 || choice==5)?data+dst:0;
      english=(choice==0 || choice==3 || choice==5)?data+dst:0;
      picked=(mode_on && japanese)?japanese:english;
      length_first=0x8765000000000000UL+n;
      length_second=0xab43000000000000UL+n;
      want_length=(mode_on && japanese)?length_first:length_second;
      expected_tag=0xd234567800000000UL+n;
      stage=0;
      if(picked) lowercase(expected+dst,expected+src,n);
      unsigned demand=(unsigned)(mode_on+(mode_on&&japanese?0:1));
      if(watch_page(mode,input,data+src,n,expected_tag)!=(picked?101u+edit:0u) ||
         stage!=demand+(picked!=0) || memcmp(data,expected,sizeof data)) return 21;
      if(picked) ++found; else ++none;
      ++routes;
    }
  u8 a[48]={201,45,44},b[48]={201,45,44};
  if(&a[0]==&b[0] || memcmp(a,b,sizeof a)) return 22;
  u8 *choices[]={a,b,0};
  for(u32 i=0;i<257u;++i){
    u8 *v=choices[i%3u],*w=choices[(i+1u)%3u],*z=choices[(i+2u)%3u];
    u64 key=0xf123456780000000UL+i;
    if(copy_assign(v,w)!=w || far_assign(w,z)!=z || copy_assign(v,v)!=v) return 23;
    plan(v,w,0,0,key,0);
    if(call_assign(0,v,key)!=v || did_select || displays) return 24;
    if(call_assign(i&1u?-1:1,v,key)!=w || did_select!=1 || displays) return 25;
    plan(w,z,z,v,key,2);
    if(shadow_assign(v,w,w,key)!=v || did_select!=1 || displays!=2) return 26;
    plan(w,z,v,0,key,1);
    if(two_assignments(v,w,v,key)!=z || did_select!=1 || displays!=1) return 27;
    ++identity;
  }
  if(!high32 || routes!=780 || j_calls!=520 || en_calls!=520 || ready_calls!=520 ||
     found!=520 || none!=260 || calls!=771) return 28;
  printf("routes=%u found=%u none=%u identity=%u j=%u en=%u ready=%u select=%u high32=%u\n",
         routes,found,none,identity,j_calls,en_calls,ready_calls,calls,high32);
  return 0;
}
