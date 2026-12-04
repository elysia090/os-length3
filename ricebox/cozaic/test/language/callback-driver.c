#include <stdio.h>
#include <string.h>

typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;
typedef void (*observer)(const u8 *,u64,u32);
u32 dispatch_line(const u8 *,u32,u32,observer);
void otter_peer(const u8 *,u64,u32);

static const u8 *wanted;
static u64 length;
static u32 ordinal;
static unsigned wants_call,which,stage,errors;
static u64 wanted_sum,observed_sum;
static u8 record_marker='>';

static void bytes(const u8 *p,u64 n) {
    if(!wants_call||p!=wanted||n!=length){++errors;return;}
    u64 sum=0;
    for(u64 i=0;i<n;i++)sum=131u*sum+p[i];
    observed_sum=sum;
}
void say(const char *s) {
    static const unsigned char prefix[]="\n       ";
    if(!wants_call||which!=1u||!ordinal||stage++!=0u){++errors;return;}
    for(unsigned i=0;i<sizeof prefix;++i){
        const unsigned char b=(unsigned char)s[i];
        if(b!=prefix[i]){++errors;return;}
        if(!b)break;
    }
}
void say_n(const u8 *p,u64 n) {
    if(which!=1u||stage++!=(ordinal!=0u)){++errors;return;}
    bytes(p,n);
}
static void independent_peer(const u8 *p,u64 n,u32 k) {
    if(which||k!=ordinal||stage++!=0u){++errors;return;}
    bytes(p,n);
}
static int reference(const u8 *s,u32 n) {
    if(n<3u||n>64u||s[0]!=record_marker||s[1]!=' ')return 0;
    for(u32 i=2;i<n;i++)if(s[i]=='\n'||s[i]=='\r')return 0;
    return 1;
}
static int check(const u8 *p,u32 n,u32 k,observer target,unsigned which_target) {
    wants_call=(unsigned)reference(p,n);
    wanted=p+2; length=n>=2u?n-2u:0u; ordinal=k;which=which_target;
    if(wants_call){
        wanted_sum=0;
        for(u64 i=0;i<length;++i)wanted_sum=131u*wanted_sum+wanted[i];
    }else wanted_sum=0;
    stage=errors=0;observed_sum=0;
    const u32 got=dispatch_line(p,n,k,target);
    return got==wants_call&&!errors&&observed_sum==wanted_sum&&
           stage==wants_call*(1u+(which&&ordinal));
}
int main(int argc,char **argv) {
    unsigned pie=0;
    for(int i=1;i<argc;++i){
        if(!strcmp(argv[i],"pie")&&!pie)pie=1;
        else if(!strcmp(argv[i],"edited")&&record_marker=='>')record_marker='!';
        else return 2;
    }
    const observer cb[2]={independent_peer,otter_peer};
    _Static_assert(sizeof(observer)==sizeof(u64),"pinned 64-bit function carrier");
    if(pie){
        u64 a,b;
        memcpy(&a,cb,sizeof a);memcpy(&b,cb+1,sizeof b);
        if(!(a>>32)||!(b>>32))return 3;
    }
    static const u32 boundary[]={0u,1u,7u,0x80000000u,0xffffffffu};
    unsigned checked=0, admitted=0, skipped=0;
    for(u32 n=0;n<=66u;n++){
        for(unsigned f=0;f<8;f++){
            u8 s[80];
            for(unsigned j=0;j<sizeof s;j++)s[j]=(u8)('a'+j%26);
            s[0]=record_marker;s[1]=' ';
            switch(f){
              case 1:s[0]='<';break;
              case 2:s[1]='\t';break;
              case 3:s[2]='\r';break;
              case 4:if(n>=3u)s[n-1u]='\n';break;
              case 5:if(n>=2u)s[n]='\n';break; /* in allocation, outside requested extent */
              case 6:s[2]=0x80u;s[3]=0xffu;break;
              case 7:
                if(n>=3u)s[2u+n/2u-1u]='\r';
                break;
            }
            for(unsigned k=0;k<sizeof boundary/sizeof *boundary;k++){
                for(unsigned at=0;at<2;at++){
                    if(!check(s,n,boundary[k],cb[at],at))return 1;
                    ++checked;
                    if(wants_call)++admitted;else ++skipped;
                }
            }
        }
    }
    for(u32 n=3;n<=64;n++){
        for(u32 where=2;where<n+8u;where++){
            u8 s[80]; memset(s,'q',sizeof s);s[0]=record_marker;s[1]=' ';
            s[where]=(where%2)?'\r':'\n';
            for(unsigned at=0;at<2;at++){
                if(!check(s,n,0xffffffffu,cb[at],at))return 1;
                ++checked;
                if(wants_call)++admitted;else ++skipped;
            }
        }
    }
    printf("%u typed bounded dispatch cases; %u callbacks, %u skips, both target bodies\n",checked,admitted,skipped);
}
