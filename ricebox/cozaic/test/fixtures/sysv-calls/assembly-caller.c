struct Split { double real; long word; };
long probe_registers(struct Split, long, long, long, long, long, long);
int vector_count(int, ...);

int main(void) {
    struct Split a = {1.25, 17L};
    if (probe_registers(a, 18L, 19L, 20L, 25L, 21L, 44L) != 123) return 1;
    if (vector_count(0, 1.5f, a, 3.0L, (unsigned char)9) != 2) return 2;
    if (vector_count(0, 1L, 2L) != 0) return 3;
    if (vector_count(0, 1., 2., 3., 4., 5., 6., 7., 8., a) != 8) return 4;
    return 0;
}
