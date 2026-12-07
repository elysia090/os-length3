#include "local/grouped.h"
int grouped_signed(void) { return INT_LEAST32_MAX; }
unsigned grouped_unsigned(void) { return GROUP_VALUE(UINT_LEAST32_MAX); }
int grouped_branch(void) { return GROUP_BRANCH; }
