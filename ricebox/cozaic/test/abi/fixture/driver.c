#include <limits.h>
#include <stdint.h>
#include <stdio.h>

unsigned coz_mix(unsigned, unsigned, unsigned, unsigned, unsigned, unsigned);
unsigned coz_align_live(unsigned);
unsigned coz_peer(unsigned);
int coz_logic(int);
int coz_array(int);
unsigned coz_unsigned(unsigned);
int coz_control(int);
void coz_void(int);
unsigned abi_entry_mod16(void);
int abi_check_saved(void);

typedef unsigned (*check_u)(unsigned);
typedef int (*check_i)(int);
typedef unsigned (*check_six)(unsigned, unsigned, unsigned, unsigned, unsigned, unsigned);

static unsigned six(unsigned a, unsigned b, unsigned c, unsigned d, unsigned e, unsigned f) {
    return a*3u + b*5u + c*7u + d*11u + e*13u + f*17u;
}
static unsigned peer(unsigned x) {
    return (x ^ UINT32_C(0x9e3779b9)) + (x >> 5) + 27u;
}
static unsigned mix(unsigned a, unsigned b, unsigned c, unsigned d, unsigned e, unsigned f) {
    return six(a, six(b,c,d,e,f,a), c,d,e,f) + peer(a) + 71u*8u;
}
static unsigned align(unsigned n) {
    return n + 19u*8u + six(n,1,8,3,4,5);
}
static int logic(int g) {
    if (g == 0) return 9110;
    return (g >= -60 && g <= 60) ? 18111 : 8111;
}
static int array(int x) { return 11120 + 100 * (x % 29); }
static unsigned divide(unsigned x) {
    unsigned b = x % 3;
    return x > INT_MAX ? (x & ~1u) + b : x/2 + b;
}
static int control(int x) {
    int y=x%29;
    int r=3;
    for(int i=0; i<y; i++) r+=(i%3==0)?i:-i;
    return r;
}
enum { N=12 };
static const unsigned ux[N]={0u,1u,2u,3u,7u,127u,INT_MAX,UINT32_C(0x80000000), UINT32_C(0x80000001),UINT32_C(0x89abcdef),UINT_MAX-1u,UINT_MAX};
static const int ix[N]={INT_MIN,-123,-61,-60,-7,-1,0,1,6,60,61,INT_MAX};
static int checku(const char *name, check_u a, check_u b) {
    for(int i=0;i<N;i++){
        unsigned x=ux[i],got=a(x),want=b(x);
        if(got!=want){fprintf(stderr,"%s(%u): got %u expected %u\n",name,x,got,want);return 1;}
    }
    return 0;
}
static int checki(const char *name, check_i a, check_i b) {
    for(int i=0;i<N;i++){
        int x=ix[i],got=a(x),want=b(x);
        if(got!=want){fprintf(stderr,"%s(%d): got %d expected %d\n",name,x,got,want);return 1;}
    }
    return 0;
}
static int checkmix(check_six a,check_six b) {
    for(int i=0;i<N;i++) {
        unsigned g[6];
        for(int j=0;j<6;j++)g[j]=ux[(i+j*2)%N];
        unsigned x=a(g[0],g[1],g[2],g[3],g[4],g[5]),y=b(g[0],g[1],g[2],g[3],g[4],g[5]);
        if(x!=y){fprintf(stderr,"mix input %d: got %u expected %u\n",i,x,y);return 1;}
    }
    return 0;
}
int main(void) {
    _Static_assert(sizeof(unsigned)==4 && sizeof(int)==4,"32-bit scalar ABI");
    if(abi_entry_mod16()!=8u){fputs("host SysV entry must be 8 mod 16\n",stderr);return 1;}
    if(abi_check_saved()){fputs("callee-saved register not preserved\n",stderr);return 1;}
    if(checkmix(coz_mix,mix)||checku("align",coz_align_live,align)||checku("peer",coz_peer,peer)||
       checku("unsigned",coz_unsigned,divide)||checki("logic",coz_logic,logic)||
       checki("array",coz_array,array)||checki("control",coz_control,control)) return 1;
    coz_void(0);coz_void(-1);
    puts("84 arithmetic vectors, SysV stack alignment, saved registers, and void calls OK");
    return 0;
}
