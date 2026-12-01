#include "local/lp64_transport.h"

u64 lp_copy(int marker, u64 x) {
    int neighbor = marker;
    u64 v = x;
    u64 next;
    next = v;
    if (neighbor != marker) return 0u;
    return next;
}

i64 lp_signed_copy(i64 x) { i64 v = x; return v; }
i64 lp_widen_signed(int x) { return x; }
u64 lp_widen_unsigned(unsigned int x) { return x; }
u64 lp_signed_bits(i64 x) { return x; }
i64 lp_unsigned_bits(u64 x) { return x; }
unsigned int lp_project(u64 x) { return x; }
int lp_project_signed(i64 x) { return x; }
u64 lp_assignment(u64 x) { unsigned int v; return v = x; }
i64 lp_constant_negative(void) { return '\xff'; }
unsigned long int lp_stamp(void) { return LP_STAMP; }

u64 lp_receive(int select, u64 second, int a, i64 fourth, int b,
               unsigned int c, u64 seventh) {
    if (a != 17 || b != 19 || c != 23u) return 0u;
    if (select == 7) return seventh;
    if (select == 2) return second;
    return fourth;
}

extern u64 lp_peer(int select, u64, int, i64, int, unsigned int, u64);
extern unsigned int lp_peer_word(unsigned int);
extern int lp_peer_signed_word(int);

u64 lp_forward(int select, u64 x, i64 y, u64 z) {
    return lp_peer(select, x, 17, y, 19, 23u, z);
}
u64 lp_inject(int select, int s, unsigned int u) {
    return lp_peer(select, u, 17, s, 19, 23u, s);
}
unsigned int lp_project_call(u64 x) {
    return lp_peer(7, x, 17, 0, 19, 23u, x);
}
u64 lp_widen_call(unsigned int x) { return lp_peer_word(x); }
i64 lp_widen_signed_call(int x) { return lp_peer_signed_word(x); }
