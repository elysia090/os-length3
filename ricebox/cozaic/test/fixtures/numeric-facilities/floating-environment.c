#include <fenv.h>

#pragma STDC FENV_ACCESS ON
#pragma STDC FP_CONTRACT OFF

int main(void)
{
    volatile double numerator = 1.0, divisor = 10.0;
    if (fesetround(FE_DOWNWARD))
        return 1;
    const double lower = numerator / divisor;
    if (fesetround(FE_UPWARD))
        return 2;
    const double upper = numerator / divisor;
    if (!(lower < upper) || feclearexcept(FE_ALL_EXCEPT))
        return 3;
    divisor = 0.0;
    volatile double result = numerator / divisor;
    return !result || !(fetestexcept(FE_DIVBYZERO) & FE_DIVBYZERO);
}
