#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "zlib.h"
int main(int c, char **v) {
    int n = c > 1 ? atoi(v[1]) : 8;
    unsigned long len = 2000000, cl = compressBound(2000000), h = 0;
    unsigned char *a = malloc(len), *b = malloc(cl), *d = malloc(len);
    unsigned x = 1;
    for (unsigned long i = 0; i < len; i++) {
        x = x * 1103515245u + 12345u;
        a[i] = (x >> 16) & ((i >> 8) & 1 ? 15 : 63);
        if (i > 300 && (x >> 28) < 11) a[i] = a[i - 257];
    }
    for (int k = 0; k < n; k++) {
        unsigned long o = cl, q = len;
        if (compress2(b, &o, a, len, 6)) return 1;
        if (uncompress(d, &q, b, o) || memcmp(a, d, len)) return 2;
        h = adler32(crc32(h, b, o), b, o);
        printf("%lu %lx\n", o, h);
    }
    return 0;
}
