extern int external(int x, ...);
int probe(int x) {
    return external(x, 9);
}
