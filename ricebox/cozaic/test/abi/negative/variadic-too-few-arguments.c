extern int external(int x, ...);
int probe(void) {
    return external();
}
