int memory_model(int);

int external_cells[4] = {2, 4, 13, 20};
long external_action(int *p) { return 7L * *p; }
int *external_pointer(int *base, long displacement) { return base + displacement; }

signed char external_narrow(signed char a, unsigned short b, int *c, long d,
                             int e, short f, unsigned long g) {
    return (signed char)(a + (int)b + *c + d + e + f + (long)g);
}

int main(void) {
    for (int seed = -100; seed <= 100; ++seed) {
        const int result = memory_model(seed);
        if (result) return result;
    }
    return 0;
}
