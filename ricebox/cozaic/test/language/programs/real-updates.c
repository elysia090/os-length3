int printf(const char *, ...);
struct S {
    long double v;
    float f;
    double _Complex c;
} s = {1.5, 2.5f, 3}, *p = &s;
long double up(long double a) {
    long double b = a++;
    return (a + 2) * b;
}
int main(void) {
    long double x = 3, y = x++ + --x;
    double d = 1;
    float f = 2;
    printf("%Lf %Lf %Lf\n", up(3), x, y);
    double e = d++ + d-- - ++d;
    f = f++;
    printf("%f %f %f\n", e, d, f);
    e = p->v-- + p->f++;
    printf("%f %Lf %f\n", e, p->v, p->f);
    double _Complex z = p->c += 1, w = p->c -= z;
    double *q = (double *)&z, *r = (double *)&w;
    printf("%f %f %f %f\n", q[0], q[1], r[0], r[1]);
    x += 1;
    x *= f;
    x /= 3;
    p->v += x;
    p->v -= 1;
    printf("%Lf %Lf\n", x, p->v);
    d += x;
    x += d;
    f -= x;
    printf("%f %Lf %f\n", d, x, f);
    int i = 5;
    i += 2.7;
    i *= 1.5L;
    unsigned char c = 200;
    c += 30.5;
    printf("%d %d\n", i, c);
    _Bool b = 0;
    b++;
    b++;
    int o = b--;
    printf("%d %d %d\n", o, b, b--);
    return 0;
}
