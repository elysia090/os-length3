#include "records.h"

extern void *malloc(unsigned long);
extern void free(void *);
#define CHECK(C,N) if(!(C)) return N

int main(void) {
    U8 *raw=malloc(48);
    CHECK(raw,1);
    for(U32 i=0;i<48;++i)raw[i]=0xff;
    struct Flexible *p=(void *)(raw+1);
    CHECK(((U64)p&7)==1,2);
    write_flexible(p);
    CHECK(raw[0]==0xff && raw[1]==0x8a && raw[2]==0xf0 && raw[9]==0x12,3);
    CHECK(raw[10]==0x57 && raw[11]==0x13 && raw[12]==0x68 && raw[13]==0x24,4);
    CHECK(raw[14]==0xff && raw[18]==0x19 && raw[19]==0xff,5);
    p->tag=1; p->len=10; p->counts[0]=100; p->counts[1]=1000; p->data[4]=7;
    CHECK(read_flexible(p)==1118,6);
    free(raw);

    struct Envelope e={0};
    struct ArrayEnvelope a={0};
    write_nested(&e,&a);
    CHECK(e.marker==17 && e.a==18 && e.b==0x192a3b4cU,7);
    CHECK(a.a[0].b==0x10203040U && a.a[1].b==0x50907080U,8);
    a.a[0].b=200; a.a[1].b=700;
    CHECK(read_nested(&e,&a)==0x192a3b4cU+935,9);

    struct Memory mm={7,0x10203040U,0x1234};
    struct Memory m=stack_round_trip(0x55,mm,17);
    CHECK(m.a==8 && m.b==(0x10203040U^0x55) && m.c==0x1245,10);
    struct Memory (*indirect)(U64,struct Memory,U64)=stack_round_trip;
    m=indirect(1,m,12);
    CHECK(m.a==9 && m.b==(0x10203040U^0x54) && m.c==0x1251,11);
    struct Register r={111,0x2222,17};
    r=register_round_trip(47,r,0x80);
    CHECK(r.a==158 && r.b==0x22a2 && r.c==18,12);
    struct TwoLanes t={0x1122334455667788UL,5,99};
    t=two_lanes_round_trip(0x55,t,75);
    CHECK(t.a==(0x1122334455667788UL^0x55) && t.b==80 && t.c==100,13);
    struct Large big={{190,88,1900},77};
    big=large_round_trip(17,big,27);
    CHECK(big.words[0]==(190^17) && big.words[1]==88 && big.words[2]==1927 && big.tag==78,14);
    union Mixed u={.shorts={24,39,150}};
    u=union_round_trip(2,u,4);
    CHECK(u.shorts[0]==24 && u.shorts[1]==41 && u.shorts[2]==146,15);
    CHECK(spilled_register(1,2,3,4,5,6,r,10)==21U+158U+0x22a2U+18U+10U,16);
    CHECK(variadic_round_trip(3,mm,t,8UL)==3UL+7UL+0x10203040UL+0x1234UL+t.a+80UL+100UL+8UL,17);
    return 0;
}
