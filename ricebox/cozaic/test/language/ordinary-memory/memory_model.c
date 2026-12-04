typedef int Row[3];
typedef long (*Action)(int *);
typedef signed char Narrow(signed char, unsigned short, int *, long, int, short, unsigned long);
typedef int *MakePointer(int *, long);
extern int external_cells[4];
extern long external_action(int *);
extern Narrow external_narrow;
extern MakePointer external_pointer;

Row rows[] = {1, 2, 3, [2][1] = 4, 5, 6, 7, 8};
extern int (*published_row)[];
Row *published_row = rows;
static long opposite(int *p) { return -*p; }
static Action handlers[3] = {external_action, 0, opposite};
static Action const selected[] = {[2] = external_action, [0] = opposite};
static Action const replacement[2][2] = {
    [1][0] = external_action, [1] = {0, opposite}, [0][1] = opposite, [0][1] = 0
};
static const int *const picked = &rows[2][1];
static int *const external = external_cells + 2;
static const char *const suffix = "begin" + 2;
static const unsigned short utf16[] = "a\u00e9" u"\U0001f642" "z";
static const unsigned char utf8[] = u8"\u03b1" "\x00" "z";
static const unsigned int utf32[] = U"x\U0001f642";
static const int wide[] = L"\x4321" "g";
static const char exact[] = "\101" "BC";
static _Bool addresses = rows;

static signed char local_narrow(signed char a, unsigned short b, int *c, long d,
                                int e, short f, unsigned long g) {
    return (signed char)(a + (int)b + *c + d + e + f + (long)g);
}

static int *local_pointer(int *base, long displacement) {
    return base + displacement;
}

static Narrow *get_narrow(int external_choice) {
    return external_choice ? external_narrow : local_narrow;
}

int memory_model(int seed) {
    _Static_assert(sizeof(Row) == 3 * sizeof(int), "row stride");
    _Static_assert(sizeof(int [0x40000000ULL]) == 0x100000000ULL, "wide type size");
    _Static_assert(_Alignof(int (* const)[3]) == 8, "pointer alignment");
    _Static_assert(sizeof("a\u00e9" u"\U0001f642" "z") == 12, "concatenation size");
    _Static_assert(sizeof rows == 4 * sizeof(Row), "inferred nested bound");
    int sparse[] = {[4] = seed, [1] = 7, 8};
    int overwritten[3][2] = {[1][0] = 99, [1] = {8}, [0][1] = 6};
    char text[3] = "abc";
    char slices[3][4] = {"a", [2] = "bc"};
    Row *row = rows;
    int *near = (*++row) + 1;
    if (near != &rows[1][1] || (*row++ != rows[1]) || row - rows != 2 ||
        rows - row != -2 || *picked != 4 || 2[3[rows]] != 8)
        return 1;
    if (sparse[0] || sparse[1] != 7 || sparse[2] != 8 || sparse[3] || sparse[4] != seed ||
        overwritten[0][1] != 6 || overwritten[1][0] != 8 || overwritten[1][1] ||
        text[2] != 'c' || slices[1][2] || slices[2][1] != 'c')
        return 2;
    if (!addresses || selected[1] || replacement[0][1] || replacement[1][0] ||
        replacement[1][1](external) != -13 || suffix[0] != 'g' || exact[3] ||
        utf8[0] != 206 || utf8[1] != 177 || utf8[2] || utf8[3] != 'z' || utf8[4] ||
        utf16[1] != 233 || utf16[2] != 0xd83d || utf16[3] != 0xde42 ||
        utf32[1] != 0x1f642 || wide[0] != 0x4321 || wide[1] != 'g')
        return 3;
    if (handlers[0](external) != 91 || handlers[2](external) != -13)
        return 4;
    handlers[1] = selected[seed != 0 ? 0 : 2];
    if (handlers[1](external) != (seed != 0 ? -13 : 91))
        return 5;
    {
        int Row = 7;
        typedef int *Address;
        Address item = rows[2] + 1;
        Address *home = &item;
        void *box = item;
        const volatile int *restrict view = box;
        *home -= 1;
        if (Row != 7 || item != &rows[2][0] || *view != 4 || !(_Bool)view ||
            (seed ? item : (void *)0) != (seed ? &rows[2][0] : 0))
            return 6;
    }
    MakePointer *make = seed ? external_pointer : local_pointer;
    if (make(external_cells, 2) != external)
        return 7;
    const signed char value = get_narrow(seed != 0)(-7, 60001, external, 5, -6, 3, 9);
    if ((long)value != (long)(signed char)60018)
        return 8;
    int (*open_row)[] = rows;
    void *erased = published_row;
    if (&(*erased) != rows || sizeof *published_row != sizeof(Row) ||
        sizeof *(seed ? open_row : published_row) != sizeof(Row))
        return 9;
    return 0;
}
