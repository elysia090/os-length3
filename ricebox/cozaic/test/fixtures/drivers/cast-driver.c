#include <stdio.h>

int cast_order(unsigned, unsigned), cast_printed(int, unsigned);
int cast_negative(unsigned), cast_unsigned_cmp(int), cast_arshift(unsigned);
unsigned cast_logshift(int);
int cast_constant(void), cast_unary(unsigned), cast_nested(int);
int cast_global(void), cast_once(void), cast_short(unsigned);
int cast_parenthesized(int), cast_slot(unsigned), cast_member(int, unsigned);
int cast_config(unsigned);
extern int cast_touch;

int main(int argc, char **argv) {
    (void)argv;
    if (cast_order(4u,9u)!=-5 || cast_order(9u,4u)!=5 ||
        cast_printed(4,5u)!=5 || cast_printed(4,6u)!=4) return 1;
    if (cast_negative(4294967295u)!=1 || cast_negative(0u)!=0 ||
        cast_unsigned_cmp(-1)!=0 || cast_unsigned_cmp(9)!=1 ||
        cast_logshift(-16)!=536870910u || cast_arshift(4294967280u)!=-2) return 2;
    if (cast_constant()!=-1 || cast_unary(3u)!=-4 || cast_nested(-19)!=-19 ||
        cast_parenthesized(0)!=9 || cast_slot(2u)!=23 ||
        cast_member(-7,4294967294u)!=-2) return 3;
    if (cast_touch!=9 || cast_global()!=9 || cast_once()!=9 || cast_touch!=10 ||
        cast_short(0u)!=0 || cast_touch!=10 || cast_short(1u)!=1 || cast_touch!=11) return 4;
    const int mask=cast_config(5u);
    if (mask!=(argc==1)) return 5;
    printf("cast checks: %d\n",mask);
    return 0;
}
