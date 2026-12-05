typedef struct { int x; int y; } Pair;
void wrong(void) { Pair a[3], b[3]; a = b; }
