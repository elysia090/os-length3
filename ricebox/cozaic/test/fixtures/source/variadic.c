#include "local/variadic.h"
unsigned variadic_value(void) {
    return VA_APPLY(VA_ADD,10u,12u) + VA_KEEP(7u,VA_ADD(1u,2u,3u)) + VA_BIAS;
}
