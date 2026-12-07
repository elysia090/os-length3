#define VA_BIAS 6u
#define VA_ADD(a,b) ((a)+(b))
#define VA_APPLY(fn,...) fn(__VA_ARGS__)
#define VA_KEEP(first,...) first
