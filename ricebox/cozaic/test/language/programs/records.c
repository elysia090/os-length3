/* A record around one long double comes back on the x87 stack, and the one
 * value of an initializer is that of a member, not of the whole record. */
int printf(const char *, ...);
struct Long { long double x; };
struct One { int a; };
struct Two { int a, b; };
struct Long halved(struct Long v, long double s) { v.x /= s; return v; }
static int only(int v) { struct One l = {5 + v}; return l.a; }
static int chosen(int v, struct One *p) { struct One l = {5 + v}; return p ? p->a : l.a; }
static int rest(int v) { struct Two l = {v}; return 10 * l.a + l.b; }
static int copied(struct Two *p) { struct Two l = *p; return 10 * l.a + l.b; }
int main(void) {
    struct Long three = {3.0L};
    struct One nine = {9};
    struct Two pair = {4, 2};
    printf("%.3Lf\n", halved(three, 2.0L).x);
    printf("%d %d %d %d %d\n", only(1), chosen(1, 0), chosen(1, &nine), rest(3), copied(&pair));
    return 0;
}
