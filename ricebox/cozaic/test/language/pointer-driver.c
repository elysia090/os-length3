typedef unsigned U32;
typedef unsigned long U64;
typedef __UINTPTR_TYPE__ PtrBits;
_Static_assert(sizeof(U32)==4 && sizeof(U64)==8,"Linux LP64 scalar oracle");
_Static_assert(sizeof(PtrBits)==8 && sizeof(const char*)==8,"Linux LP64 pointer oracle");
extern int puts(const char *);
void pp_macro_error(U32,U32,const char *);
void pointer_stack(const char *,unsigned,unsigned long,int,unsigned,unsigned,const char *,unsigned long);
static U32 file_expect,off_expect;
static U32 v1,v4,v5;
static U64 v2,v7;
static int v3;
static const char *reason_expect,*reg_expect,*stack_expect;
static U32 bad,reg_calls,spilled_calls,effects;
void error(U32 file,U32 off,const char *msg){
  ++reg_calls;
  if(file!=file_expect||off!=off_expect||msg!=reason_expect)++bad;
}
unsigned next_scalar(unsigned x){++effects;return x^0x589aa55bu;}
void pointer_sink(const char *a,unsigned a1,unsigned long a2,int a3,unsigned a4,unsigned a5,const char *b,unsigned long a7){
  ++spilled_calls;
  if(a!=reg_expect||b!=stack_expect||a1!=(v5^0x589aa55bu)||a2!=v2||
     a3!=v3||a4!=v4||a5!=v1||a7!=v7||effects!=spilled_calls)++bad;
}
int main(int argc,char **argv){
  (void)argv;
  char automatic[]="fresh buffer";
  char duplicate[]="fresh buffer";
  const char *values[]={0,automatic,duplicate,automatic+1};
  _Static_assert(sizeof(automatic)==sizeof(duplicate),"identical bytes");
  if(values[1]==values[2])return 8;
  for(U32 i=0;i<sizeof(automatic);++i)if(automatic[i]!=duplicate[i])return 8;
  if((PtrBits)values[1]<=0xffffffffu||(PtrBits)values[2]<=0xffffffffu)return 9;
  for(U32 i=0;i<64u;++i){
    file_expect=0x91a70000u+i;
    U32 n=0xaea50100u+i;
    off_expect=n+(argc>1);
    reason_expect=values[i&3u];
    pp_macro_error(file_expect,n,reason_expect);
    v1=0x80000001u+i;v2=0xabcdef0123450000UL+i;v3=-(int)i-69;
    v4=0xfabc1234u^i;v5=123456789u-i;v7=0x987fedcba6540001UL-i;
    for(U32 j=0;j<4u;++j){
      stack_expect=values[i&3u];reg_expect=values[j];
      pointer_stack(stack_expect,v1,v2,v3,v4,v5,reg_expect,v7);
    }
  }
  if(bad||reg_calls!=64||spilled_calls!=256||effects!=256)return 5;
  return puts("64 RDX pointers, 256 register/stack swaps, 256 scalar effects, high distinct same-content buffers and null OK")<0;
}
