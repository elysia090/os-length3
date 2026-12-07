typedef int Function(int);
static Function hidden;
extern int no_prototype();

_Static_assert(sizeof(int (([3]))) == 3 * sizeof(int), "grouped array");
_Static_assert(sizeof(int (*([2]))[3]) == 2 * sizeof(int (*)[3]), "array of pointers to arrays");

static int last_element(int ([static 3]));
static int last_element(int values[static 3]) {
    return values[2];
}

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
    int values[3] = {0, 0, seed};
    if (last_element(values) != seed) return 4;
    return peer(seed) != seed + 16;
}

static int hidden(int value) {
    return 2 * value;
}
