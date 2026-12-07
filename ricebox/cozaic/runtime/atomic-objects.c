#include <stdatomic.h>

/* Shared locks serve the generic AMD64 atomic ABI. Address-based
 * selection lets unrelated objects proceed independently. */
static atomic_flag guards[64];

static atomic_flag *acquire(const volatile unsigned char *object)
{
    unsigned long address = (unsigned long)object;
    atomic_flag *guard = &guards[((address >> 3) ^ (address >> 11)) & 63ul];
    while (atomic_flag_test_and_set_explicit(guard, memory_order_acquire))
        while (atomic_load_explicit(&guard->__state, memory_order_relaxed)) {}
    return guard;
}

static void release(atomic_flag *guard)
{
    atomic_flag_clear_explicit(guard, memory_order_release);
}

static void copy_bytes(volatile unsigned char *to, const volatile unsigned char *from,
                       unsigned long size)
{
    for (unsigned long i = 0; i < size; ++i)
        to[i] = from[i];
}

void __atomic_load(unsigned long size, const volatile unsigned char *object,
                   unsigned char *result, int order)
{
    (void)order;
    atomic_flag *guard = acquire(object);
    copy_bytes(result, object, size);
    release(guard);
}

void __atomic_store(unsigned long size, volatile unsigned char *object,
                    const unsigned char *value, int order)
{
    (void)order;
    atomic_flag *guard = acquire(object);
    copy_bytes(object, value, size);
    release(guard);
}

void __atomic_exchange(unsigned long size, volatile unsigned char *object,
                       const unsigned char *value, unsigned char *old, int order)
{
    (void)order;
    atomic_flag *guard = acquire(object);
    copy_bytes(old, object, size);
    copy_bytes(object, value, size);
    release(guard);
}

_Bool __atomic_compare_exchange(unsigned long size, volatile unsigned char *object,
                                unsigned char *expected, const unsigned char *desired,
                                int success, int failure)
{
    (void)success;
    (void)failure;
    atomic_flag *guard = acquire(object);
    _Bool equal = 1;
    for (unsigned long i = 0; i < size; ++i) {
        if (object[i] != expected[i]) {
            equal = 0;
            break;
        }
    }
    if (equal)
        copy_bytes(object, desired, size);
    else
        copy_bytes(expected, object, size);
    release(guard);
    return equal;
}

void (atomic_thread_fence)(memory_order order) { atomic_thread_fence(order); }
void (atomic_signal_fence)(memory_order order) { atomic_signal_fence(order); }
_Bool (atomic_flag_test_and_set)(volatile atomic_flag *object)
{
    return atomic_flag_test_and_set(object);
}
_Bool (atomic_flag_test_and_set_explicit)(volatile atomic_flag *object, memory_order order)
{
    return atomic_flag_test_and_set_explicit(object, order);
}
void (atomic_flag_clear)(volatile atomic_flag *object) { atomic_flag_clear(object); }
void (atomic_flag_clear_explicit)(volatile atomic_flag *object, memory_order order)
{
    atomic_flag_clear_explicit(object, order);
}
