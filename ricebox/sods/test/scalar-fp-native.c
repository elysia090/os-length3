#include <stdint.h>
#include <stdio.h>
#include <string.h>
static uint64_t ref(unsigned op,uint64_t a,uint64_t b,unsigned c,unsigned *flags) {
    double x,y;memcpy(&x,&a,8);memcpy(&y,&b,8);
    uint64_t out=0;unsigned f;
    __asm__ volatile("ldmxcsr %0"::"m"(c));
    switch(op) {
    case 0:__asm__ volatile("addsd %1,%0":"+x"(x):"x"(y));break;
    case 1:__asm__ volatile("subsd %1,%0":"+x"(x):"x"(y));break;
    case 2:__asm__ volatile("mulsd %1,%0":"+x"(x):"x"(y));break;
    case 3:__asm__ volatile("divsd %1,%0":"+x"(x):"x"(y));break;
    case 4:__asm__ volatile("cvtsi2sdl %1,%0":"=x"(x):"r"((int)b));break;
    case 5:__asm__ volatile("cvtsi2sdq %1,%0":"=x"(x):"r"(b));break;
    case 12:__asm__ volatile("minsd %1,%0":"+x"(x):"x"(y));break;
    case 13:__asm__ volatile("maxsd %1,%0":"+x"(x):"x"(y));break;
    case 6:{int v;__asm__ volatile("cvttsd2sil %1,%0":"=r"(v):"x"(y));out=(uint32_t)v;}break;
    case 7:__asm__ volatile("cvttsd2siq %1,%0":"=r"(out):"x"(y));break;
    case 8:case 9:{unsigned char p,z,k;
      if(op==8) __asm__ volatile("ucomisd %4,%3;setp %0;setz %1;setc %2":"=qm"(p),"=qm"(z),"=qm"(k):"x"(x),"x"(y):"cc");
      else __asm__ volatile("comisd %4,%3;setp %0;setz %1;setc %2":"=qm"(p),"=qm"(z),"=qm"(k):"x"(x),"x"(y):"cc");
      out=p*4+z*64+k; break;}
    case 10:{int v;__asm__ volatile("cvtsd2sil %1,%0":"=r"(v):"x"(y));out=(uint32_t)v;}break;
    case 11:__asm__ volatile("cvtsd2siq %1,%0":"=r"(out):"x"(y));break;
    }
    __asm__ volatile("stmxcsr %0":"=m"(f)::"memory");*flags=f&63;
    if(op<=5||op>=12)memcpy(&out,&x,8);return out;
}
static uint64_t seed=0x327489239a55bbcc;
static uint64_t rng(void){seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;return seed;}
int main(void){
    uint64_t v[]={0,1,2,0x000fffffffffffff,0x0010000000000000,0x0010000000000001,0x3fd0000000000000,0x3fe0000000000000,
      0x3ff0000000000000,0x3ff0000000000001,0x4000000000000000,0x4004000000000000,0x41dfffffffe00000,0x43e0000000000000,
      0x7fefffffffffffff,0x7ff0000000000000,0x7ff0000000001234,0x7ff8000000005678,0x8000000000000000,0x8000000000000001,
      0xbff0000000000000,0xfff0000000000000,0xfff8000000004321};
    unsigned n=sizeof(v)/sizeof(*v);
    for(unsigned m=0;m<16;m++)for(unsigned op=0;op<14;op++)for(unsigned i=0;i<n*n+5000;i++){
        uint64_t a=i<n*n?v[i/n]:rng(),b=i<n*n?v[i%n]:rng(); unsigned c=0x1f80|((m&3)<<13)|((m&4)?64:0)|((m&8)?0x8000:0), f;
        uint64_t want=ref(op,a,b,c,&f);
        uint32_t header=(op<<24)|(f<<16)|c;
        if (fwrite(&header,4,1,stdout)!=1 || fwrite(&a,8,1,stdout)!=1 ||
            fwrite(&b,8,1,stdout)!=1 || fwrite(&want,8,1,stdout)!=1) return 1;
    }
    return fflush(stdout)!=0;
}
