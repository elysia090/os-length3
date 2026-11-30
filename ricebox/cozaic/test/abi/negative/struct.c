struct Pair {
    int lhs;
    int rhs;
};
int probe(int x) {
    struct Pair s;
    s.lhs = x;
    s.rhs = 9;
    return s.lhs + s.rhs;
}
