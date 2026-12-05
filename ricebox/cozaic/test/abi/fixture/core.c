extern unsigned gcc_six(unsigned a, unsigned b, unsigned c, unsigned d, unsigned e, unsigned f);
extern unsigned abi_entry_mod16(void);
extern unsigned coz_peer(unsigned x);

unsigned coz_mix(unsigned a, unsigned b, unsigned c, unsigned d, unsigned e, unsigned f) {
    unsigned nested = gcc_six(a, gcc_six(b, c, d, e, f, a), c, d, e, f);
    return nested + coz_peer(a) + 71 * abi_entry_mod16();
}

unsigned coz_align_live(unsigned n) {
    return n + 19 * abi_entry_mod16() + gcc_six(n, 1, abi_entry_mod16(), 3, 4, 5);
}

int coz_logic(int gate) {
    int x = 7;
    int a = gate && (x = x + 1);
    int b = gate || (x = x + 2);
    int safe = gate && (60 / gate);
    int truth = 2 || 4;
    return x * 1000 + truth * 100 + b * 10 + a + safe * 10000;
}

int coz_array(int delta) {
    int a[2];
    a[0] = 11;
    a[1] = 20;
    int i = 0;
    a[i++] += delta % 29;
    return i * 10000 + a[0] * 100 + a[1];
}

unsigned coz_unsigned(unsigned x) {
    unsigned a = x;
    unsigned b = x;
    a /= 2;
    b %= 3;
    if (x > 2147483647) {
        return a * 2 + b;
    }
    return a + b;
}

int coz_control(int x) {
    int count = x % 29;
    int i = 0;
    int result = 3;
    while (i < count) {
        if (i % 3 == 0) {
            result += i;
        } else {
            result -= i;
        }
        i += 1;
    }
    return result;
}

void coz_void(int n) {
    if (n) {
        return;
    }
    return;
}
