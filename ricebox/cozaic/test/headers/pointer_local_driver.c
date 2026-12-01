typedef __UINTPTR_TYPE__ Bits;
_Static_assert(sizeof(Bits)==8&&sizeof(long)==8&&sizeof(int)==4,"LP64 Linux oracle");
extern int puts(const char *);
void warn_entry(const char *,long);
void warn_other(const char *,long);
void warn(const char *,long);
static const char *expected;
static long expected_e;
static int expected_named;
static unsigned hits,errors;
void warn_as(const char *p,long e,int named){
  ++hits;
  if(p!=expected||e!=expected_e||named!=expected_named)++errors;
}
void warn_as_stack(int a,unsigned b,long c,int d,unsigned long e,int f,const char *p){
  ++hits;
  if(a!=113||b!=0xfabc1234u||c!=expected_e||d!=-57||e!=0x9000000000000001UL||
     f!=31||p!=expected||expected_named!=2)++errors;
}
int main(int argc,char **argv){
  (void)argv;
  char a[]="same bytes",b[]="same bytes";
  const char *values[]={0,a,b,a+1};
  static const long tags[]={
    0L,-1L,0x100000001L,-0x100000005L,0x123456f001234567L,
    -0x7fffffffffffffffL-1L,0x7fffffffffffffffL,
  };
  _Static_assert(sizeof(a)==sizeof(b),"equal payload extent");
  if(values[1]==values[2]||(Bits)a<=0xffffffffu||(Bits)b<=0xffffffffu)return 9;
  for(unsigned i=0;i<sizeof(a);++i)if(a[i]!=b[i])return 9;
  for(unsigned i=0;i<sizeof(values)/sizeof(values[0]);++i)
    for(unsigned j=0;j<sizeof(tags)/sizeof(tags[0]);++j){
      expected=values[i];expected_e=tags[j];unsigned saved=hits;
      expected_named=argc>1?3:0;warn_entry(expected,expected_e);
      if(hits!=saved+1)++errors;
      expected_named=2;warn_other(expected,expected_e);
      if(hits!=saved+2)++errors;
      expected_named=1;warn(expected,expected_e);
      if(hits!=saved+3)++errors;
    }
  if(errors||hits!=84)return 5;
  return puts("28 original forwards, 28 local slot-seven forwards, 28 public-name collisions; high32, identities, tags and once OK")<0;
}
