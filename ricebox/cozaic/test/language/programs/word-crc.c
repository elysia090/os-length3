int printf(const char *, ...);
typedef unsigned long W;
typedef unsigned U;
static const U tab[4][256] = {{1, 2, 3}, {7, 8, 9}};
static U bt[8][256];
static W bs(W w) {
    return (w & 0xff00000000000000UL) >> 56 | (w & 0xff000000000000UL) >> 40 |
           (w & 0xff0000000000UL) >> 24 | (w & 0xff00000000UL) >> 8 | (w & 0xff000000UL) << 8 |
           (w & 0xff0000UL) << 24 | (w & 0xff00UL) << 40 | (w & 0xffUL) << 56;
}
static U cw(W d) {
    for (int k = 0; k < 8; k++) d = (d >> 8) ^ bt[0][d & 0xff];
    return (U)d;
}
static W cb(W d) {
    for (int k = 0; k < 8; k++) d = (d << 8) ^ bt[1][(d >> 56) & 0xff];
    return d;
}
static U run(U crc, const unsigned char *buf, unsigned long len) {
    crc = (~crc) & 0xffffffff;
    while (len && ((unsigned long)buf & 7) != 0) {
        len--;
        crc = (crc >> 8) ^ bt[0][(crc ^ *buf++) & 0xff];
    }
    W const *w = (W const *)buf;
    unsigned long blks = len / 16;
    len -= blks * 16;
    W c0 = crc, c1 = 0, w0, w1;
    int k;
    while (--blks) {
        w0 = c0 ^ w[0];
        w1 = c1 ^ w[1];
        w += 2;
        c0 = bt[0][w0 & 0xff];
        c1 = bt[0][w1 & 0xff];
        for (k = 1; k < 8; k++) {
            c0 ^= bt[k][(w0 >> (k << 3)) & 0xff];
            c1 ^= bt[k][(w1 >> (k << 3)) & 0xff];
        }
    }
    crc = cw(c0 ^ w[0]);
    crc = cw(c1 ^ w[1] ^ crc);
    w += 2;
    buf = (unsigned char const *)w;
    while (len >= 8) {
        len -= 8;
        crc = (crc >> 8) ^ bt[0][(crc ^ *buf++) & 0xff];
        crc = (crc >> 8) ^ bt[0][(crc ^ *buf++) & 0xff];
    }
    while (len) {
        len--;
        crc = (crc >> 8) ^ bt[0][(crc ^ *buf++) & 0xff];
    }
    return crc ^ 0xffffffff;
}
int main(void) {
    static unsigned long dd[40];
    unsigned char *d = (unsigned char *)dd;
    U s = 1;
    for (int i = 0; i < 8; i++)
        for (int j = 0; j < 256; j++) {
            s = s * 1103515245 + 12345;
            bt[i][j] = s;
        }
    for (int i = 0; i < 300; i++) {
        s = s * 1103515245 + 12345;
        d[i] = s >> 16;
    }
    printf("%lx\n", bs(0x0123456789abcdefUL));
    printf("%x\n", cw(0x0123456789abcdefUL));
    printf("%lx\n", cb(0x0123456789abcdefUL));
    for (int i = 0; i < 20; i++) printf("%x\n", run(i, d + i, 100 + i * 3));
    printf("%u\n", tab[1][2]);
    return 0;
}
