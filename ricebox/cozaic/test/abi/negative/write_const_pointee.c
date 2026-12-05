int probe(int x) {
    const int *pointer = &x;
    *pointer = 7;
    return *pointer;
}
