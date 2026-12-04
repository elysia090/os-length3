#define CHAIN_N 1
#define CHAIN_N23 9u
#define CHAIN_VAL 7u
#define CHAIN_PART 2u
#define TAIL_SUFFIX 4u
#define CHAIN(a,b,c) a ## b ## c
#define CHAIN_EXPAND(a,b,c) CHAIN(a,b,c)
#define CHAIN_APPLY(a,b,c,x) a ## b %:%: c(x)
#define CHAIN_PLUS(x) ((x)+1u)
