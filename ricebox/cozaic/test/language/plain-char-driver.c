#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
_Static_assert(CHAR_BIT==8 && CHAR_MIN==-128 && CHAR_MAX==127 && sizeof(int)==4 &&
               sizeof(long)==8 && sizeof(void*)==8,"pinned signed plain-char LP64 profile");
int same_entry(const char *,const char *);
int read_int(const char *),read_neg(const char *),read_truth(const char *),read_after_step(const char *);
long read_long(const char *);
unsigned long read_unsigned_view(const char *);
int step_if(const char *,const char *,unsigned),step_twice(const char *);
int step_loop(const char *,const char *,unsigned,unsigned);
int read_step_slot16(unsigned long,unsigned long,unsigned long,unsigned long,
                     unsigned long,unsigned long,unsigned long,unsigned long,
                     unsigned long,unsigned long,unsigned long,unsigned long,
                     unsigned long,unsigned long,unsigned long,const char *);
static const char *want_a,*want_b;
static unsigned want_kind,events;
int same_record(const char *a,const char *b,unsigned kind) {
    ++events;
    return a==want_a&&b==want_b&&kind==want_kind;
}
static void expect(const char *a,const char *b,unsigned kind) {
    want_a=a;want_b=b;want_kind=kind;events=0;
}
static int equal(const unsigned char *a,const unsigned char *b) {
    while(*a&&*b){
        if(*a!=*b)return 0;
        ++a;++b;
    }
    return *a==*b;
}
int main(int argc,char **argv) {
    if(argc>2||(argc==2&&strcmp(argv[1],"edited")!=0))return 64;
    const int complement=argc==2;
    _Alignas(256) unsigned char a[272],b[272];
    if(((uintptr_t)a>>32)==0)return 4;
    unsigned comparisons=0,promotions=0,steps=0;
    for(unsigned n=0;n<=64u;++n)for(unsigned j=0;j<=n;++j)for(unsigned mode=0;mode<3u;++mode){
        for(unsigned k=0;k<n;++k)a[1+k]=b[3+k]=(unsigned char)(1u+((k*71u+n*89u)%255u));
        a[1+n]=b[3+n]=0;
        if(j<n&&mode==1u)b[3+j]=(a[1+j]==128u?255u:128u);
        if(j<n&&mode==2u)b[3+j]=0;
        const int wanted=equal(a+1,b+3)^complement;
        if(same_entry((const char*)a+1,(const char*)b+3)!=wanted)return 5;
        ++comparisons;
    }
    /* Exact one-byte objects: zero and a valid one-byte string held
       in a separate two-byte array; no available source overread. */
    const char end[]={0},short_string[]={'a',0};
    if(same_entry(end,end)!=(1^complement)||same_entry(end,short_string)!=(0^complement)||
       same_entry(short_string,end)!=(0^complement))return 5;
    comparisons+=3;
    for(unsigned k=0;k<256u;++k){
        unsigned char v[2]={0,(unsigned char)k};
        const char *p=(const char*)v+1;
        const int want=k<128u?(int)k:(int)k-256;
        if(read_int(p)!=want||read_neg(p)!=(want<0)||read_long(p)!=(long)want||
           read_unsigned_view(p)!=(unsigned long)(unsigned int)want||read_truth(p)!=(want!=0)||
           read_after_step((const char*)v)!=want)return 6;
        promotions+=6;
    }
    const char *p=(const char*)a+255,*q=(const char*)b+3;
    for(unsigned sel=0;sel<2u;++sel){
        expect(p+sel,q+1,1);
        if(step_if(p,q,sel)!=1||events!=1u)return 7;
        ++steps;
    }
    expect((const char*)a+272,(const char*)a+272,2);
    if(step_twice((const char*)a+270)!=1||events!=1u)return 7;
    ++steps;
    for(unsigned n=0;n<=8u;++n)for(unsigned stop=0;stop<=1u;++stop){
        unsigned count=0;
        for(unsigned k=n;k>0;){
            --k;
            if(k==1u&&stop)break;
            if(k!=2u)++count;
        }
        expect(p+count,q+count,3);
        if(step_loop(p,q,n,stop)!=1||events!=1u)return 7;
        ++steps;
    }
    b[270]=1;b[271]=128;
    if(read_step_slot16(1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,(const char*)b+270)!=-128)return 7;
    ++steps;
    printf("%u defined NUL-string comparisons, %u signed value checks, %u private step traces\n",
           comparisons,promotions,steps);
    return 0;
}
