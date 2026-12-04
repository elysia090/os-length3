int no_prototype(int value) { return value + 3; }
int peer(int value) { return value + 16; }
int only_here(int value) { return value + 7; }
int prototype_scope(int);
int main(void) { return prototype_scope(193); }
