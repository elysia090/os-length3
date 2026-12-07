#include <tgmath.h>

#define TYPE_IS(expression,type) _Generic((expression), type: 1, default: 0)
_Static_assert(TYPE_IS(sqrt(9.0f),float), "float result");
_Static_assert(TYPE_IS(sqrt(9),double), "integer promotes to double");
_Static_assert(TYPE_IS(sqrt(9.0L),long double), "long double result");
_Static_assert(TYPE_IS(pow(CMPLXF(2, 1),2),double complex), "combine domain and rank");
_Static_assert(TYPE_IS(pow(2.0L,CMPLXF(2, 1)),long double complex), "complex long double");
_Static_assert(TYPE_IS(fabs(CMPLXF(3, 4)),float), "complex absolute value has real result");
_Static_assert(TYPE_IS(creal(CMPLXL(3, 4)),long double), "complex projection");
_Static_assert(TYPE_IS(conj(3.0f),float complex), "real argument selects complex function");
_Static_assert(TYPE_IS(fma(1.0f,2.0L,3),long double), "three generic operands");
#ifdef __COZAIC_TGMATH_H
/* The pinned musl macro uses both operands to select a return type.
 * C17 7.25 treats only the first nexttoward operand as generic. */
_Static_assert(TYPE_IS(nexttoward(1.0f,2.0L),float), "second operand has fixed type");
#endif

int main(void)
{
    float a = 4.0f;
    int exponent;
    if (sqrt(a++) != 2.0f || a != 5.0f)
        return 1;
    const double complex p = pow(CMPLXF(0, 1), 2);
    if (fabs(creal(p) + 1) > 0x1p-50 || fabs(cimag(p)) > 0x1p-50)
        return 2;
    if (fabs(CMPLXL(3, 4)) != 5.0L || creal(conj(CMPLX(3, 4))) != 3.0)
        return 3;
    if (frexp(4.0f, &exponent) != 0.5f || exponent != 3)
        return 4;
    return (sqrt)(16.0) != 4.0;
}
