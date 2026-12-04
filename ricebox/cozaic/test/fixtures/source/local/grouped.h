#define INT32_MAX (0x7fffffff)
#define UINT32_MAX (0xffffffffu)
#define INT_LEAST32_MAX INT32_MAX
#define UINT_LEAST32_MAX UINT32_MAX
#define GROUP_VALUE(x) x
#if INT_LEAST32_MAX == 0x7fffffff && !((1 ? -1 : UINT_LEAST32_MAX) < 0) && !(-1 < UINT32_MAX)
#define GROUP_BRANCH 4
#else
#define GROUP_BRANCH 8
#endif
