extern int external(int a, int b, int c, int d, int e, int f, int g);
int probe(int n) {
    return external(n, 1, 2, 3, 4, 5, 6);
}
