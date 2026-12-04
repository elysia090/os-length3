#include "local/iso646.h"
#include "local/iso646.h"
int iso646_bits(int value, int bits) {
    value and_eq bits;
    value or_eq 17;
    value xor_eq 3;
    return (value bitand 31) bitor ((compl(bits) bitand 31) xor 9);
}
int iso646_truth(int a, int b) {return not(a not_eq b)or(a and b);}
#if defined(and)and not defined(MISSING) and (1 not_eq 2) and (0x12 bitand 3)
#if ((5 xor 7) bitor 1) and ((compl 0 bitand 15) not_eq 0) and not(0 and(1/0)) and (1 or(1/0))
int iso646_branch(void) {return 7;}
#else
int iso646_branch(void) {return 99;}
#endif
#else
int iso646_branch(void) {return 100;}
#endif
