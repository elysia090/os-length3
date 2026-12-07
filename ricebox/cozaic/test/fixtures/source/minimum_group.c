#include "local/minimum_group.h"
int minimum_group_value(void) {return INT_LEAST32_MIN;}
int minimum_group_edge(void) {return MINIMUM_KEEP(MINIMUM_EDGE);}
#if INTMAX_MIN == (-9223372036854775807L - 1) && UINT64_MAX + INTMAX_MIN == INT64_MAX
#if INT_LEAST32_MIN == (-2147483647 - 1) && INT8_MIN == -128 && INT16_MIN == -32768
int minimum_group_case(void) {return 4;}
#else
int minimum_group_case(void) {return 8;}
#endif
#else
int minimum_group_case(void) {return 99;}
#endif
