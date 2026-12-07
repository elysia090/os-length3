int promoted(int, int, int, int, int, int, int,
             double, double, double, double, double, double, double, double, double);

int promoted(a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p)
    register short a;
    signed char b;
    int c, d, e, f;
    short g;
    float h, i, j, k, l, m, n, o, p;
{
    return a == -11 && b == -2 && c == 3 && d == 4 &&
           e == 5 && f == 6 && g == -7 &&
           h == 0.25f && i == 1.25f && j == 2.25f &&
           k == 3.25f && l == 4.25f && m == 5.25f &&
           n == 6.25f && o == 7.25f && p == 8.25f;
}

int array_formal(rows, count)
    int count;
    const int rows[1][count];
{
    return sizeof *rows == count * sizeof(int) && (*rows)[count - 1] == 23;
}

int adjusted(callback, value)
    int callback(int);
    short value;
{
    return callback(value);
}

int adjusted(int (*)(int), int);
