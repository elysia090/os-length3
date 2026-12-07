#include "atomic-packet.h"

int update_packet(void *argument)
{
    _Atomic(struct Packet) *object = argument;
    for (int i = 0; i < 2000; ++i) {
        struct Packet previous = atomic_load_explicit(object, memory_order_acquire);
        struct Packet next;
        do {
            if (previous.count != previous.check || previous.fixed != 23)
                return 1;
            next = (struct Packet){previous.count + 1, previous.check + 1, 23};
        } while (!atomic_compare_exchange_weak(object, &previous, next));
    }
    return 0;
}
