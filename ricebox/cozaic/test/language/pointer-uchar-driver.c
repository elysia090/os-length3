typedef unsigned int U32;
typedef unsigned long U64;
typedef __UINTPTR_TYPE__ PtrBits;
_Static_assert(sizeof(U32)==4&&sizeof(U64)==8&&sizeof(PtrBits)==8,"LP64 oracle");
extern int puts(const char *);
void line_entry(const unsigned char *,U64,U32);
static const unsigned char *expected_p;
static U64 expected_n;
static U32 calls,errors;
void say_n(const unsigned char *s,U64 n){
  ++calls;
  if(s!=expected_p||n!=expected_n)++errors;
}
int main(int argc,char **argv){
  (void)argv;
  unsigned char a[]={0x72,0xfa,0},b[]={0x72,0xfa,0};
  const unsigned char *values[]={0,a,b,a+1};
  const U64 sizes[]={0UL,1UL,0xffffffffUL,0x100000000UL,0x100000001UL,0xf234abcdef054321UL,0xffffffffffffffffUL};
  const U32 tests[]={0u,1u,0x100u,0x80000000u,0xffffffffu};
  if(values[1]==values[2]||(PtrBits)values[1]<=0xffffffffu||(PtrBits)values[2]<=0xffffffffu)return 9;
  for(U32 i=0;i<sizeof(a);++i)if(a[i]!=b[i])return 9;
  for(U32 i=0;i<sizeof(values)/sizeof(values[0]);++i)
    for(U32 j=0;j<sizeof(sizes)/sizeof(sizes[0]);++j)
      for(U32 k=0;k<sizeof(tests)/sizeof(tests[0]);++k){
        expected_p=values[i];expected_n=sizes[j]+(argc>1?3UL:0UL);U32 previous=calls;
        line_entry(expected_p,sizes[j],tests[k]);
        if(calls!=previous+(tests[k]==0))++errors;
      }
  if(calls!=28||errors)return 5;
  return puts("28 calls and 112 skips; live high32 equal-byte distinct unsigned-char pointers, null, and full u64 tags OK")<0;
}
