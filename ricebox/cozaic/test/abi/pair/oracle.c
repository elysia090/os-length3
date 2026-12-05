#include <assert.h>
#include <stdint.h>
#include <stdio.h>
typedef struct Pair { int x; unsigned y; } pair;
struct Words { unsigned low; int high; };
_Static_assert(sizeof(pair)==8 && _Alignof(pair)==4 && sizeof(struct Words)==8, "one eightbyte");
extern pair coz_transform(int,pair,unsigned);
extern pair coz_stack(unsigned,unsigned,unsigned,unsigned,unsigned,unsigned,pair,unsigned);
extern pair coz_to_gcc(pair,int,unsigned);
extern pair coz_probe(pair,unsigned);
extern unsigned coz_project(pair,unsigned);
extern unsigned coz_nested(pair,unsigned);
extern struct Words coz_tagged(struct Words);
extern int coz_field(int,unsigned);
pair gcc_transform(int a, pair p, unsigned mask){
    return (pair){p.x+a,p.y^mask};
}
pair gcc_stack(unsigned a, unsigned b, unsigned c, unsigned d, unsigned e,
               unsigned f, pair p, unsigned tail) {
    return (pair){p.x-7, p.y+3u*a+5u*b+7u*c+11u*d+13u*e+17u*f+19u*tail};
}
static void same(pair a,pair b) { assert(a.x==b.x&&a.y==b.y); }
int main(void) {
    const int xs[]={-2147483600,-1870000007,-1234,0,781,2147483600};
    const unsigned ks[]={0u,8u,0x80000000u,0x80000001u,0xdeadbeefu,0xffffffffu};
    for(unsigned i=0;i<6;i++)for(unsigned j=0;j<6;j++){
        const unsigned k=ks[j];
        const int a=(int)j-8;
        pair p={xs[i],ks[(i+j)%6]};
        same(coz_transform(a,p,k),gcc_transform(a,p,k));
        same(coz_stack(17u,23u,31u,47u,71u,181u,p,k),gcc_stack(17u,23u,31u,47u,71u,181u,p,k));
        same(coz_to_gcc(p,a,k),gcc_stack(1u,2u,3u,4u,5u,6u,gcc_transform(a,p,k),k));
        same(coz_probe(p,k),(pair){(int)((unsigned)p.x^k^(k+13u)),(p.y+(k^13u))^(k+13u)^8u});
        assert(coz_project(p,k)==(k^gcc_stack(1u,2u,3u,4u,5u,6u,p,k).y));
        assert(coz_nested(p,k)==(k^gcc_stack(1u,2u,3u,4u,5u,6u,gcc_transform(5,p,k),k).y));
        struct Words w=coz_tagged((struct Words){k,p.x});
        assert(w.low==k+3u && w.high==p.x-4);
        assert(coz_field(p.x,p.y)==p.x+1);
    }
    puts("288 tagged/typedef pair integer ABI, nested stack, field, and return comparisons passed");
}
