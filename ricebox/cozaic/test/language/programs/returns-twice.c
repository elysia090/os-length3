int printf(const char *, ...);
typedef long Saved[64];
int _setjmp(Saved) __attribute__((__returns_twice__));
void longjmp(Saved, int);
static Saved saved;

__attribute__((noinline)) static int next(int x) { return x * 3 + 1; }
__attribute__((noinline)) static void leave(int sum) { longjmp(saved, sum & 1 ? 1 : 2); }

/* More values are alive across calls than there are registers for. Those of
 * the first way end before those that the second return reads. */
__attribute__((noinline)) static int both_ways(int x) {
    const int a = next(x), b = next(a), c = next(b), d = next(c), e = next(d), f = next(e),
              g = next(f), h = next(g), i = next(h), j = next(i);
    if (!_setjmp(saved)) {
        const int k = next(j + 1), l = next(k), m = next(l), n = next(m), o = next(n), p = next(o),
                  q = next(p), r = next(q), s = next(r), t = next(s);
        next(t);
        leave(k ^ l ^ m ^ n ^ o ^ p ^ q ^ r ^ s ^ t);
        return 0;
    }
    next(0);
    return a ^ b << 1 ^ c << 2 ^ d << 3 ^ e << 4 ^ f << 5 ^ g << 6 ^ h << 7 ^ i << 8 ^ j << 9;
}

int main(void) {
    for (int x = 0; x < 5; x++) printf("%d\n", both_ways(x));
    return 0;
}
