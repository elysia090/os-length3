#define PASTE_N 3
#define PASTE_N4 9u
#define PASTE_BIAS 8u
#define PASTE_JOIN(a,b) a ## b
#define PASTE_EXPAND(a,b) PASTE_JOIN(a,b)
#define PASTE_PACK(head,...) head ## __VA_ARGS__
#define PASTE_CALL(a,b,n) a %:%: b(n)
#define PASTE_INC(n) ((n)+1u)
