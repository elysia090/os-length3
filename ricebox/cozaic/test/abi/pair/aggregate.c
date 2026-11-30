typedef struct Pair { int x; unsigned y; } pair;
struct Words { unsigned low; int high; };
extern pair gcc_transform(int a, pair p, unsigned mask);
extern pair gcc_stack(unsigned a, unsigned b, unsigned c, unsigned d,
                      unsigned e, unsigned f, pair p, unsigned tail);
extern pair stack_probe_pair(unsigned a, unsigned b, unsigned c, unsigned d,
                             unsigned e, unsigned f, pair p, unsigned tail);
pair coz_transform(int a, pair p, unsigned mask) {
    pair q={p.x+a, p.y^mask};
    return q;
}
pair coz_stack(unsigned a, unsigned b, unsigned c, unsigned d,
               unsigned e, unsigned f, pair p, unsigned tail) {
    pair q=(pair){p.x, p.y + 3u*a+5u*b+7u*c+11u*d+13u*e+17u*f+19u*tail};
    q.x-=7;
    return q;
}
pair coz_to_gcc(pair p, int a, unsigned mask) {
    pair q=gcc_transform(a,p,mask);
    q=gcc_stack(1u,2u,3u,4u,5u,6u,q,mask);
    return q;
}
pair coz_probe(pair p, unsigned k) {
    return stack_probe_pair(k,2u,3u,4u,5u,k^13u,p,k+13u);
}
unsigned coz_project(pair p, unsigned k) {
    return k ^ gcc_stack(1u,2u,3u,4u,5u,6u,p,k).y;
}
unsigned coz_nested(pair p, unsigned k) {
    return k ^ gcc_stack(1u,2u,3u,4u,5u,6u,gcc_transform(5,p,k),k).y;
}
struct Words coz_tagged(struct Words p) {
    p.low+=3u;
    p.high-=4;
    return p;
}
int coz_field(int x, unsigned y) {
    pair a=(pair){x,y};
    pair b={4,5u};
    b=a;
    ++b.x;
    b.y-=1u;
    return b.x;
}
