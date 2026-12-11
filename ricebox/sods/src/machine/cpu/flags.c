#include "core.h"
static uint64_t mask(unsigned w) {
    return w == 64 ? UINT64_MAX : (UINT64_C(1) << w) - 1;
}
static uint64_t common(unsigned w, uint64_t r) {
    r &= mask(w);
    return (uint64_t)(!__builtin_parity((uint8_t)r)) * 4 | (uint64_t)(r == 0) * 64 |
           ((r >> (w - 1)) & 1) * 128;
}
static void set(unsigned w, uint64_t a, uint64_t b, uint64_t r, int sub) {
    const uint64_t m = mask(w), sign = UINT64_C(1) << (w - 1);
    a &= m;
    b &= m;
    r &= m;
    const unsigned cf = sub ? a < b : r < a, of = ((sub ? (a ^ b) : ~(a ^ b)) & (a ^ r) & sign) != 0;
    cpu.flags =
        (cpu.flags & ~UINT64_C(0x8d5)) | common(w, r) | cf | ((a ^ b ^ r) & 16) | ((uint64_t)of << 11);
}
MACHINE_PORT("addFlags") void add_flags(unsigned w, uint64_t a, uint64_t b, uint64_t r) {
    set(w, a, b, r, 0);
}
MACHINE_PORT("subFlags") void sub_flags(unsigned w, uint64_t a, uint64_t b, uint64_t r) {
    set(w, a, b, r, 1);
}
MACHINE_PORT("logicFlags") void logic_flags(unsigned w, uint64_t r) {
    cpu.flags = (cpu.flags & ~UINT64_C(0x8d5)) | common(w, r);
}

// The ordinary direct-boot profile has no debug single-step, virtual-8086
// execution, alignment-check exception, or nested task return yet.
int flags_supported(uint64_t next) {
    return !(next & (UINT64_C(1) << 8 | UINT64_C(1) << 14 | UINT64_C(1) << 17)) &&
           !((next & (UINT64_C(1) << 18)) && (cpu.cr0 & (UINT64_C(1) << 18)));
}
