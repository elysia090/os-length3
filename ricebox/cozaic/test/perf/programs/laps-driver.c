/* Prints the time of one call at two sizes, the fastest of three. */
#include <stdio.h>
#include <time.h>
#include <stdlib.h>
typedef unsigned long U;
typedef unsigned u;
U sum(U);
U affine(U, U);
u nested(u);
U powers(U);
U deep(U);
U count(U);
U cell(U *, U);
U slice(U, U, U);
void fill(char *, U);
void copy(U *, const U *, U);
u total(const u *, U);
static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1e3 + t.tv_nsec / 1e6;
}
static U buf[1 << 22], b2[1 << 22];
#define T(name, N, e)                                                                              \
    {                                                                                              \
        double b = 1e9;                                                                            \
        U r = 0;                                                                                   \
        for (int rr = 0; rr < 3; rr++) {                                                           \
            double a = now();                                                                      \
            r = (U)(e);                                                                            \
            a = now() - a;                                                                         \
            if (a < b) b = a;                                                                      \
        }                                                                                          \
        printf("%-8s N=%-10lu %9.3f ms  %lx\n", name, (U)(N), b, r);                               \
    }
int main(void) {
    for (int k = 0; k < 2; k++) {
        U n = k ? 1UL << 26 : 1UL << 22;
        U x = 0;
        T("sum", n, sum(n))
        T("affine", n, affine(n, x + 3))
        T("nested", k ? 16384 : 4096, nested(k ? 16384 : 4096)) T("powers", n, powers(n))
            T("deep", k ? 200 : 100, deep(k ? 200 : 100)) T("count", n, count(n * 3))
                T("cell", n, (x = 0, cell(&x, n))) T("slice", n, slice(n, 99, 7))
    }
    U n = 1 << 22;
    T("fill", n * 8, (fill((char *)buf, n * 8), 0))
    T("copy", n, (copy(b2, buf, n), 0)) T("total", n * 2, total((u *)buf, n * 2))
}
