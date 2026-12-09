/* Edge-triggered 8259A pair; the slave's INTR wire is master input 2.
   Fixed priority, non-automatic EOI, no rotation or special mask mode. */
#include "legacy.h"
struct chip {
    uint8_t request, service, mask, level, base, step, read_service;
};
static struct chip chip[2];
static unsigned top(unsigned x) {
    return x ? (unsigned)__builtin_ctz(x) : 8;
}
static unsigned choose(const struct chip *s) {
    const unsigned i = top(s->request & ~s->mask);
    return i < top(s->service) ? i : 8;
}
static void line(struct chip *s, unsigned i, unsigned high) {
    const unsigned b = 1u << i;
    if (high) {
        if (!(s->level & b))
            s->request |= b;
        s->level |= b;
    } else
        s->level &= ~b;
}
static void cascade(void) {
    line(&chip[0], 2, choose(&chip[1]) < 8);
}
void pic_init(void) {
    chip[0] = (struct chip){.mask = 255, .base = 8};
    chip[1] = (struct chip){.mask = 255, .base = 0x70};
}
void pic_line(unsigned irq, unsigned high) {
    line(&chip[irq >= 8], irq & 7, high);
    cascade();
}
void pic_edge0(void) {
    line(&chip[0], 0, 0);
    line(&chip[0], 0, 1);
}
int pic_timer_eligible(void) {
    return !(chip[0].mask & 1) && !(chip[0].service & 1);
}
int pic_pending(void) {
    return choose(&chip[0]) < 8;
}
int pic_take(void) {
    unsigned m = choose(&chip[0]);
    if (m == 8)
        return -1;
    chip[0].request &= ~(1u << m);
    chip[0].service |= 1u << m;
    if (m != 2)
        return chip[0].base + m;
    unsigned s = choose(&chip[1]);
    // Master acknowledged a previously signalled slave, now absent: IRQ15
    // is the spurious vector and is not marked in the slave's ISR.
    line(&chip[0], 2, 0);
    if (s == 8)
        return chip[1].base + 7;
    chip[1].request &= ~(1u << s);
    chip[1].service |= 1u << s;
    cascade();
    return chip[1].base + s;
}
int pic_port(unsigned write, unsigned port, uint8_t *v) {
    if (port != 0x20 && port != 0x21 && port != 0xa0 && port != 0xa1)
        return 0;
    const unsigned slave = port >= 0xa0;
    struct chip *c = &chip[slave];
    unsigned x = *v;
    if (!write) {
        *v = (port & 1) ? c->mask : c->read_service ? c->service : c->request;
        return 1;
    }
    if (port & 1) {
        switch (c->step) {
        case 0:
            c->mask = x;
            break;
        case 2:
            c->base = x & 0xf8;
            c->step = 3;
            break;
        case 3:
            if (x != (slave ? 2u : 4u))
                return 0;
            c->step = 4;
            break;
        case 4:
            if (x != 1)
                return 0;
            c->step = 0;
            break;
        default:
            return 0;
        }
    } else if (x == 0x11) {
        *c = (struct chip){.base = c->base, .level = c->level, .step = 2};
    } else if (x == 0x0a || x == 0x0b)
        c->read_service = x & 1;
    else if (x == 0x20) {
        unsigned i = top(c->service);
        if (i < 8)
            c->service &= ~(1u << i);
    } else if ((x & 0xf8) == 0x60)
        c->service &= ~(1u << (x & 7));
    else
        return 0;
    cascade();
    return 1;
}
