#include "atomic-packet.h"
#include <threads.h>

static _Atomic(struct Packet) packet;
static int places[4];
static _Atomic(int *) cursor = places;

static int update(void *argument)
{
    (void)argument;
    for (int i = 0; i < 2000; ++i) {
        struct Packet previous = atomic_load_explicit(&packet, memory_order_acquire);
        struct Packet next;
        do {
            if (previous.count != previous.check || previous.fixed != 23)
                return 1;
            next = (struct Packet){previous.count + 1, previous.check + 1, 23};
        } while (!atomic_compare_exchange_weak(&packet, &previous, next));
    }
    return 0;
}

int main(void)
{
    atomic_init(&packet, ((struct Packet){0, 0, 23}));
    thrd_t left, right;
    int first, last;
    if (thrd_create(&left, update, 0) != thrd_success ||
        thrd_create(&right, update_packet, &packet) != thrd_success)
        return 1;
    if (thrd_join(left, &first) != thrd_success || thrd_join(right, &last) != thrd_success ||
        first || last || atomic_is_lock_free(&packet))
        return 2;
    struct Packet previous = atomic_exchange(&packet, ((struct Packet){4, 4, 23}));
    if (previous.count != 4000 || previous.check != 4000 || atomic_load(&packet).count != 4)
        return 3;
    packet = (struct Packet){6, 6, 23};
    previous = packet;
    if (previous.count != 6 || atomic_fetch_add(&cursor, 2) != places || cursor != places + 2)
        return 4;
    _Atomic(long double) wide = 3.0L;
    return (wide += 0.5L) != 3.5L || wide != 3.5L;
}
