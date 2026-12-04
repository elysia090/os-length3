/* Compile separately with the reference compiler, not Cozaic. */
typedef unsigned long u64;
typedef long i64;
_Static_assert(sizeof(u64) == 8 && sizeof(i64) == 8 && sizeof(int) == 4,
               "x86-64 Linux LP64 test driver");

u64 lp_copy(int, u64), lp_widen_unsigned(unsigned int), lp_signed_bits(i64);
i64 lp_signed_copy(i64), lp_widen_signed(int), lp_unsigned_bits(u64);
unsigned int lp_project(u64), lp_project_call(u64);
int lp_project_signed(i64);
u64 lp_stamp(void), lp_assignment(u64);
i64 lp_constant_negative(void);
u64 lp_receive(int, u64, int, i64, int, unsigned int, u64);
u64 lp_forward(int, u64, i64, u64);
u64 lp_inject(int, int, unsigned int);
u64 lp_widen_call(unsigned int);
i64 lp_widen_signed_call(int);

static unsigned int calls;
u64 lp_peer(int select, u64 second, int a, i64 fourth, int b,
            unsigned int c, u64 seventh) {
    ++calls;
    if (a != 17 || b != 19 || c != 23u) return 0;
    return select == 7 ? seventh : select == 2 ? second : (u64)fourth;
}
unsigned int lp_peer_word(unsigned int x) { ++calls; return x; }
int lp_peer_signed_word(int x) { ++calls; return x; }

int main(int argc, char **argv) {
    (void)argv;
    if (lp_stamp() != (argc == 2 ? 14u : 13u) ||
        lp_constant_negative() != -1L) return 1;
    const u64 wide[] = {
        0ul, 1ul, 0x100000000ul, 0x100000001ul,
        0x7fffffffdeadbeeful, 0x80000000deadbeeful,
        0xffffffff00000000ul, 0xfffffffffffffffful
    };
    const int small[] = {0, 1, -1, 17, -17, 2147483647, -2147483647-1};
    for (unsigned int j = 0; j < sizeof(wide)/sizeof(*wide); ++j) {
        const u64 u = wide[j], z = wide[(j+1) % (sizeof(wide)/sizeof(*wide))];
        const i64 s = (i64)u;
        if (lp_copy(-15, u) != u || lp_signed_copy(s) != s ||
            lp_signed_bits(s) != u || lp_unsigned_bits(u) != s ||
            lp_project(u) != (unsigned int)u ||
            lp_project_signed(s) != (int)s ||
            lp_assignment(u) != (unsigned int)u) return 2;
        if (lp_receive(2, u, 17, s, 19, 23u, z) != u ||
            lp_receive(4, u, 17, s, 19, 23u, z) != u ||
            lp_receive(7, u, 17, s, 19, 23u, z) != z) return 3;
        unsigned int before = calls;
        if (lp_forward(2, u, s, z) != u || lp_forward(4, u, s, z) != u ||
            lp_forward(7, u, s, z) != z ||
            lp_project_call(u) != (unsigned int)u || calls != before + 4) return 4;
    }
    for (unsigned int j = 0; j < sizeof(small)/sizeof(*small); ++j) {
        const int x = small[j];
        const unsigned int u = (unsigned int)x;
        unsigned int before = calls;
        if (lp_widen_signed(x) != (i64)x || lp_widen_unsigned(u) != (u64)u ||
            lp_widen_call(u) != (u64)u || lp_widen_signed_call(x) != (i64)x ||
            lp_inject(2, x, u) != (u64)u || lp_inject(4, x, u) != (u64)x ||
            lp_inject(7, x, u) != (u64)x || calls != before + 5) return 5;
    }
    return 0;
}
