#include "records.h"

void write_flexible(struct Flexible *p) {
    p->tag=0x8a;
    p->len=0x123456789abcdef0UL;
    p->counts[0]=0x1357;
    p->counts[1]=0x2468;
    p->data[4]=0x19;
}
U64 read_flexible(const struct Flexible *p) {
    return p->tag+p->len+p->counts[0]+p->counts[1]+p->data[4];
}
void write_nested(struct Envelope *e,struct ArrayEnvelope *a) {
    e->marker=17; e->a=18; e->b=0x192a3b4cU;
    a->a[0].b=0x10203040U; a->a[1].b=0x50907080U;
}
U64 read_nested(const struct Envelope *e,const struct ArrayEnvelope *a) {
    return e->marker+e->a+e->b+a->a[0].b+a->a[1].b;
}
struct Memory stack_round_trip(U64 x,struct Memory p,U64 y) {
    p.a=(U8)(p.a+1); p.b^=(U32)x; p.c=(U16)(p.c+y);
    return p;
}
struct Register register_round_trip(U64 x,struct Register p,U64 y) {
    p.a+=(U32)x; p.b=(U16)(p.b^y); p.c=(U8)(p.c+1);
    return p;
}
struct TwoLanes two_lanes_round_trip(U64 x,struct TwoLanes p,U64 y) {
    p.a^=x; p.b=(U32)(p.b+y); p.c=(U8)(p.c+1);
    return p;
}
struct Large large_round_trip(U64 x,struct Large p,U64 y) {
    p.words[0]^=x; p.words[2]+=y; p.tag=(U8)(p.tag+1);
    return p;
}
union Mixed union_round_trip(U64 x,union Mixed p,U64 y) {
    p.shorts[1]=(U16)(p.shorts[1]+x);
    p.shorts[2]=(U16)(p.shorts[2]^y);
    return p;
}
U64 spilled_register(U64 a,U64 b,U64 c,U64 d,U64 e,U64 f,struct Register p,U64 tail) {
    return a+b+c+d+e+f+p.a+p.b+p.c+tail;
}
U64 variadic_round_trip(int prefix,...) {
    __builtin_va_list args;
    __builtin_va_start(args,prefix);
    struct Memory m=__builtin_va_arg(args,struct Memory);
    struct TwoLanes t=__builtin_va_arg(args,struct TwoLanes);
    U64 y=__builtin_va_arg(args,U64);
    __builtin_va_end(args);
    return (U64)prefix+m.a+m.b+m.c+t.a+t.b+t.c+y;
}
