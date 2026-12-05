#include <complex.h>
#include <stdarg.h>

static const long double complex stored[] = {
    CMPLXL(1.0L, -2.0L),
    CMPLXL(2.0L, 3.0L) * CMPLXL(4.0L, -1.0L),
    (CMPLXL(1.0L, 1.0L) / CMPLXL(1.0L, -1.0L))
};
static const int projected = (int)(CMPLX(4.0, 7.0) + 1.0);

float complex transform_float(float complex a, float complex b)
{
    return -(a * b) + 2.0f;
}

double complex transform_double(double complex a, double complex b)
{
    a /= b;
    return a;
}

long double complex transform_long(long double complex a, long double complex b)
{
    a *= b;
    return a / b;
}

struct Mixed { long tag; float complex value; };
struct Mixed transform_record(struct Mixed a)
{
    a.tag += projected;
    a.value *= 2;
    return a;
}

long double complex variadic_complex(int tag, ...)
{
    va_list arguments;
    va_start(arguments, tag);
    const float complex a = va_arg(arguments, float complex);
    const double complex b = va_arg(arguments, double complex);
    const long double complex c = va_arg(arguments, long double complex);
    va_end(arguments);
    return a + b + c + stored[tag];
}

long double complex saved_complex(int index) { return stored[index]; }
