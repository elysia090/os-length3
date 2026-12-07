#include <stdio.h>
extern unsigned compiled_main(void);
extern unsigned other_value(void);
int main(void) { printf("%u %u\n",compiled_main(),other_value()); }
