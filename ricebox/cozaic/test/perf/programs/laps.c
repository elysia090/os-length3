/* Loops whose cost per lap can disappear, and one (total) that must read
 * every word. laps-driver.c times them. */
typedef unsigned long U;
typedef unsigned u;
U sum(U n) {
    U s = 0;
    for (U i = 0; i < n; i++) s += i;
    return s;
}
U affine(U n, U a) {
    U s = 1;
    for (U i = 0; i < n; i++) s += a * 3 + i * 5;
    return s;
}
u nested(u n) {
    u s = 0;
    for (u i = 0; i < n; i++)
        for (u j = 0; j < i; j++) s += j;
    return s;
}
U powers(U n) {
    U s = 0;
    for (U i = 0; i < n; i++) s += i * i * i * i;
    return s;
}
U deep(U n) {
    U s = 0;
    for (U i = 0; i < n; i++)
        for (U j = 0; j < i; j++)
            for (U k = 0; k < j; k++)
                for (U l = 0; l < k; l++) s += l;
    return s;
}
U count(U n) {
    U c = 0;
    while (n >= 3) {
        n -= 3;
        c++;
    }
    return c;
}
U cell(U *p, U n) {
    for (U i = 0; i < n; i++) *p += i;
    return *p;
}
U slice(U n, U a, U b) {
    U s = 0;
    for (U i = 0; i < n; i++) s ^= i + a / b;
    return s;
}
void fill(char *p, U n) {
    for (U i = 0; i < n; i++) p[i] = 7;
}
void copy(U *restrict d, const U *s, U n) {
    for (U i = 0; i < n; i++) d[i] = s[i];
}
u total(const u *p, U n) {
    u s = 0;
    for (U i = 0; i < n; i++) s += p[i];
    return s;
}
