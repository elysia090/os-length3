int promoted();
int array_formal();
int adjusted(int (*)(int), int);

static int triple(int k) { return 3 * k; }

int main(void)
{
    short a = -11;
    signed char b = -2;
    short g = -7;
    float q = 0.25f;
    int (*invoke)() = promoted;
    if (!invoke(a, b, 3, 4, 5, 6, g, q, q + 1, q + 2, q + 3,
                q + 4, q + 5, q + 6, q + 7, q + 8))
        return 1;
    const int rows[1][3] = {{4, 8, 23}};
    if (!array_formal(rows, 3))
        return 2;
    return adjusted(triple, g) != -21;
}
