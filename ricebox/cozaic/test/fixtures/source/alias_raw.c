#define TARGET 41
#define A TARGET
#define RAW_SPELL(x) #x
#define RAW_JOIN(a,b) a##b
RAW_SPELL(A)
RAW_JOIN(A,_tail)
#define ALIAS_PREFIX L
ALIAS_PREFIX'a'
#define L TARGET
L'a'
