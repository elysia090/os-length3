int printf(const char *, ...);
int m, n;
static int put(int *p, int v) {
    *p = v;
    n = v + 10;
    return *p + n;
}
static int one(void) {
    m = 1;
    return m;
}
static int two(void) {
    m = 2;
    return m;
}
static int get(void) { return m; }
static int big(int a) {
    int r = 0;
    for (int i = 0; i < a; i++) {
        if (i == 5) return r;
        m += i;
        r += m;
    }
    m = 100;
    return m + r;
}
static int cnt;
static int tick(void) { return ++cnt; }
static const char *name(int k) { return k ? "one" : "zero"; }
static void both(void) {
    if (m) return;
    n++;
}
static long pick(int c, long a, long b) {
    if (c) return a;
    return b;
}
struct P {
    int x, y;
};
static int px(struct P *p) { return p->x; }
static double half(double d) { return d / 2; }
static unsigned char nar(int v) { return v; }
int main(void) {
    printf("%d\n", one() + two());
    printf("%d\n", two() + one() + put(&m, 4) + put(&m, 5));
    int x = big(3) + one();
    printf("%d %d\n", x, big(9) > 0 && one());
    struct P q = {3, 4};
    printf("%d %d\n", px(&q) + tick(), px(&(struct P){9, 1}));
    for (int i = 0; tick() < 9 && i < 20; i++) both();
    printf("%d %d %d\n", cnt, n, get());
    printf("%s %s %s\n", name(0), name(1), name(0));
    int z = 5;
    z = pick(z > 3, z + 1, z - 1) + z;
    printf("%d\n", z);
    printf("%g %d\n", half(3), nar(300) + nar(-1));
    int a = 1;
    int b = (a = 2, pick(a == 2, a, 7));
    printf("%d %d\n", a, b);
    int (*fp)(void) = tick;
    printf("%d\n", fp());
    return 0;
}
