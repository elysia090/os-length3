/* Channel zero, binary count: mode 0 terminal count and mode 2 rate
   generator. Repeated pulses latch the one pending 8259 request; never
   loop once per elapsed tick. Other channels, read-back, BCD and gate
   reprogramming are deliberately not claimed. */
#include "legacy.h"
struct timer {
    unsigned rw, mode, low, write_high, read_high, latched, latch_high;
    unsigned divisor, left, running, output, load, after_terminal;
    uint16_t snapshot;
};
static struct timer p;
void pit_init(void) {
    p = (struct timer){.output = 1};
}
uint32_t pit_next(void) {
    return p.running ? p.left + p.load : 0;
}
static void output(unsigned high) {
    if (p.output != high) {
        p.output = high;
        pic_line(0, high);
    }
}
static unsigned live(void) {
    return (uint16_t)p.left;
}
int pit_port(unsigned write, unsigned port, uint8_t *v) {
    unsigned x = *v;
    if (port == 0x43) {
        if (!write || (x >> 6) != 0)
            return 0;
        unsigned rw = (x >> 4) & 3, mode = (x >> 1) & 7;
        if (!rw) {
            if (!p.rw)
                return 0;
            if (!p.latched) {
                p.snapshot = live();
                p.latched = 1;
                p.latch_high = 0;
            }
            return 1;
        }
        if ((x & 1) || (mode != 0 && mode != 2 && mode != 6))
            return 0;
        p.rw = rw;
        p.mode = mode ? 2 : 0;
        p.write_high = p.read_high = p.latched = p.running = 0;
        p.divisor = p.left = p.load = p.after_terminal = 0;
        output(p.mode == 2);
        return 1;
    }
    if (port != 0x40 || !p.rw)
        return 0;
    if (!write) {
        unsigned n = p.latched ? p.snapshot : live(),
                 high = p.rw == 2 || (p.rw == 3 && (p.latched ? p.latch_high : p.read_high));
        *v = high ? (n >> 8) : (uint8_t)n;
        if (p.latched) {
            if (p.rw != 3 || high)
                p.latched = 0;
            else
                p.latch_high = 1;
        } else if (p.rw == 3)
            p.read_high = !high;
        return 1;
    }
    if (p.rw == 3 && !p.write_high) {
        p.low = x;
        p.write_high = 1;
        if (!p.mode) {
            p.running = p.after_terminal = 0;
            output(0);
        }
        return 1;
    }
    unsigned reload = p.rw == 3 ? (p.low | (x << 8)) : p.rw == 2 ? (x << 8) : x;
    if (!reload)
        reload = 65536;
    if (p.mode == 2 && reload < 2)
        return 0;
    p.write_high = 0;
    p.read_high = 0;
    /* A replacement mode-2 count becomes active at the existing cycle's
       next reload. The effective remaining count does not jump mid-period. */
    p.divisor = reload;
    if (p.mode == 2 && p.running)
        return 1;
    p.left = reload;
    p.load = 1;
    p.running = 1;
    p.after_terminal = 0;
    output(p.mode == 2);
    return 1;
}
void pit_elapse(uint64_t n) {
    if (!n)
        return;
    if (!p.running) {
        if (p.after_terminal)
            p.left = (uint16_t)(p.left - (uint16_t)n);
        return;
    }
    if (p.load) {
        p.load = 0;
        if (!--n)
            return;
    }
    if (n < p.left) {
        p.left -= (unsigned)n;
        if (p.mode == 2)
            output(p.left != 1);
        return;
    }
    n -= p.left;
    if (!p.mode) {
        p.left = (uint16_t)(0u - (uint16_t)n);
        p.running = 0;
        p.after_terminal = 1;
        output(1);
        return;
    }
    pic_edge0();
    p.output = 1;
    p.left = p.divisor - (unsigned)(n % p.divisor);
    output(p.left != 1);
}
