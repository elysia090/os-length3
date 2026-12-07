#include "local/bitwise.h"
#if (PAYLOAD_ALIGNMENT & (PAYLOAD_ALIGNMENT - 1)) != 0
int bitwise_alignment(void) { return 0; }
#else
int bitwise_alignment(void) { return PAYLOAD_ALIGNMENT; }
#endif
#if 0
#elif (~1L == -2 && (1 | 2 ^ 3) && (2 ^ 1 & 0)) || (0 & (1 / 0))
int bitwise_order(void) { return 7; }
#endif
