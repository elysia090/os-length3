#include <stdint.h>

unsigned gcc_six(unsigned a, unsigned b, unsigned c, unsigned d, unsigned e, unsigned f) {
    return a * 3u + b * 5u + c * 7u + d * 11u + e * 13u + f * 17u;
}

unsigned gcc_twist(unsigned x) {
    return (x ^ UINT32_C(0x9e3779b9)) + (x >> 5);
}
