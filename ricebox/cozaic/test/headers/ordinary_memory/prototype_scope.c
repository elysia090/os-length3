typedef int Function(int);
static Function hidden;
extern int no_prototype();

int prototype_scope(int seed) {
    int peer(int);
    extern int only_here(int);
    int (*unprototyped)() = &peer;
    signed char small = -3;
    if (unprototyped(small) != 13 || no_prototype((short)seed) != seed + 3)
        return 1;
    if ((&peer)(seed) != seed + 16 || only_here(seed) != seed + 7)
        return 2;
    {
        typedef int (*Callback)(int);
        Callback peer = &hidden;
        if (peer(seed) != 2 * seed)
            return 3;
    }
    return peer(seed) != seed + 16;
}

static int hidden(int value) {
    return 2 * value;
}
