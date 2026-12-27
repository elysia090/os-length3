int printf(const char *, ...);
typedef struct {
    int a;
    char b;
    long c;
} S;
typedef struct {
    double x, y;
} D;
typedef struct {
    char t[40];
} Big;
static S mk(int i) {
    S s = {i, (char)(i * 3), i * 100L};
    return s;
}
static D md(double x) {
    D d = {x, x * 2};
    return d;
}
static Big mb(int i) {
    Big b;
    for (int k = 0; k < 40; k++) b.t[k] = (char)(i + k);
    return b;
}
static int fib(int n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
static int sumv(int n, ...) {
    __builtin_va_list ap;
    __builtin_va_start(ap, n);
    int s = 0;
    for (int i = 0; i < n; i++) s += __builtin_va_arg(ap, int);
    __builtin_va_end(ap);
    return s;
}
static double sumd(int n, ...) {
    __builtin_va_list ap;
    __builtin_va_start(ap, n);
    double s = 0;
    for (int i = 0; i < n; i++) s += __builtin_va_arg(ap, double);
    __builtin_va_end(ap);
    return s;
}
struct F {
    unsigned a : 3;
    int b : 7;
    unsigned long c : 33;
    int d : 5;
} f;
int g[10] = {5, 3, 9, 1, 7, 2, 8, 0, 6, 4};
const char *names[] = {"zero", "one", "two"};
static int sw(int x) {
    switch (x) {
    case 1: return 10;
    case 2: return 20;
    case 3: x++;
    case 4: return x;
    case 5:
    case 6: return 60;
    case 1000: return 7;
    default: return -1;
    }
}
static void sort(int *a, int n) {
    for (int i = 1; i < n; i++) {
        int k = a[i], j = i - 1;
        while (j >= 0 && a[j] > k) {
            a[j + 1] = a[j];
            j--;
        }
        a[j + 1] = k;
    }
}
int main(void) {
    printf("%d %d\n", fib(20), sumv(8, 1, 2, 3, 4, 5, 6, 7, 8));
    printf("%f\n", sumd(10, 1., 2., 3., 4., 5., 6., 7., 8., 9., 10.));
    S s = mk(7);
    D d = md(1.5);
    Big b = mb(3);
    printf("%d %d %ld %f %f %d\n", s.a, s.b, s.c, d.x, d.y, b.t[39]);
    f.a = 5;
    f.b = -33;
    f.c = 0x1ffffffffUL;
    f.d = -3;
    f.b++;
    f.c -= 2;
    printf("%u %d %lu %d\n", f.a, f.b, (unsigned long)f.c, f.d);
    sort(g, 10);
    for (int i = 0; i < 10; i++) printf("%d ", g[i]);
    printf("%s\n", names[2]);
    for (int i = 0; i < 8; i++) printf("%d ", sw(i));
    printf("%d\n", sw(1000));
    unsigned long u = 0xfedcba9876543210UL;
    double q = (double)u;
    printf("%f %lu %f\n", q, (unsigned long)q, (double)(float)u);
    long double l = 1.25L;
    l = l * 3 + u;
    printf("%Lf %lu\n", l, (unsigned long)l);
    int i = -17;
    printf("%d %d %d %d %u\n", i / 4, i % 4, i / 5, i % 5, (unsigned)i / 7);
    const char *p = "hello";
    int n = 0;
    while (*p++) n++;
    printf("%d\n", n);
    char c = 127;
    c++;
    printf("%d %d\n", c, (unsigned char)c);
    int x = 3;
    x += x++ ? 1 : 2;
    double r = x ? 1.5 : 2;
    printf("%g %d\n", r, x > 2 && n == 5 || c);
    long diff = &g[7] - &g[2];
    S arr[5];
    printf("%ld %ld\n", diff, (long)(&arr[4] - &arr[1]));
    int m[3][4] = {{1, 2}, {3}, {4, 5, 6, 7}};
    int t = 0;
    for (int a = 0; a < 3; a++)
        for (int k = 0; k < 4; k++) t = t * 3 + m[a][k];
    printf("%d\n", t);
    {
        int n2 = n + 3;
        int v[n2];
        for (int k = 0; k < n2; k++) v[k] = k * k;
        printf("%d %lu\n", v[7], sizeof v);
    }
    return 0;
}
