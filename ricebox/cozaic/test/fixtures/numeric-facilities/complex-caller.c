#include <complex.h>
#include <float.h>
#include <math.h>

float complex transform_float(float complex, float complex);
double complex transform_double(double complex, double complex);
long double complex transform_long(long double complex, long double complex);
struct Mixed { long tag; float complex value; };
struct Mixed transform_record(struct Mixed);
long double complex variadic_complex(int, ...);
long double complex saved_complex(int);

int main(void)
{
    const float complex z = CMPLXF(2.0f, 3.0f);
    const float complex w = 4.0f - I;
    if (transform_float(z, w) != CMPLXF(-9, -10))
        return 1;
    const double complex d = transform_double(CMPLX(DBL_MAX, 0), CMPLX(DBL_MAX, DBL_MAX));
    if (fabs(creal(d) - 0.5) > DBL_EPSILON || fabs(cimag(d) + 0.5) > DBL_EPSILON)
        return 2;
    const long double complex l = transform_long(CMPLXL(8, -4), CMPLXL(2, 1));
    if (l != CMPLXL(8, -4))
        return 3;
    const struct Mixed mixed = transform_record((struct Mixed){7, z});
    if (mixed.tag != 12 || mixed.value != CMPLXF(4, 6))
        return 4;
    if (variadic_complex(0, z, CMPLX(3, 4), CMPLXL(5, 6)) != CMPLXL(11, 11))
        return 5;
    if (saved_complex(1) != CMPLXL(11, 10) || saved_complex(2) != CMPLXL(0, 1))
        return 6;
    if (!signbit(cimag(CMPLX(0.0, -0.0))) || (_Bool)CMPLX(-0.0, -0.0))
        return 7;
    if (!(_Bool)CMPLX(0.0, 1.0) || (int)z != 2 || (0 ? z : w) != w)
        return 8;
    return 0;
}
