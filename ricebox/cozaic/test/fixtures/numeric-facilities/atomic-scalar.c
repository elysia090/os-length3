#include <stdatomic.h>
#include <threads.h>

static atomic_int count = ATOMIC_VAR_INIT(0);
static volatile _Atomic(unsigned long) bits;
static atomic_flag flag = ATOMIC_FLAG_INIT;
static _Atomic short narrow = -9;

static int add(void *argument)
{
    const unsigned long bit = *(unsigned long *)argument;
    for (int i = 0; i < 10000; ++i) {
        if (atomic_fetch_add_explicit(&count, 1, memory_order_relaxed) < 0)
            return 1;
        atomic_fetch_or_explicit(&bits, bit, memory_order_release);
    }
    return 0;
}

int main(void)
{
    thrd_t left, right;
    unsigned long one = 1, two = 2;
    int a, b;
    if (thrd_create(&left, add, &one) != thrd_success ||
        thrd_create(&right, add, &two) != thrd_success)
        return 1;
    if (thrd_join(left, &a) != thrd_success || thrd_join(right, &b) != thrd_success || a || b)
        return 2;
    if (!atomic_is_lock_free(&count) || atomic_load(&count) != 20000 ||
        atomic_load_explicit(&bits, memory_order_acquire) != 3)
        return 3;
    int expected = 1;
    if (atomic_compare_exchange_strong(&count, &expected, 4) || expected != 20000 ||
        !atomic_compare_exchange_strong_explicit(&count, &expected, 4,
                                                memory_order_release, memory_order_relaxed))
        return 4;
    if (count++ != 4 || ++count != 6 || (count *= 3) != 18 || (count >>= 1) != 9)
        return 5;
    if (atomic_fetch_xor(&bits, 2ul) != 3 || atomic_fetch_and(&bits, 0ul) != 1 ||
        atomic_exchange(&bits, 7ul) != 0 || atomic_fetch_sub(&bits, 1ul) != 7)
        return 6;
    if (atomic_flag_test_and_set(&flag) || !atomic_flag_test_and_set(&flag))
        return 7;
    atomic_flag_clear(&flag);
    if (atomic_flag_test_and_set(&flag) || narrow++ != -9 || narrow != -8)
        return 8;
    /* C17 7.17.3.1: preserve the value and type, evaluate exactly once. */
    int evaluations = 0;
    _Static_assert(_Generic(kill_dependency((short)0), short: 1, default: 0), "preserve type");
    if (kill_dependency(++evaluations) != 1 || evaluations != 1 ||
        kill_dependency(&evaluations) != &evaluations)
        return 9;
    atomic_thread_fence(memory_order_seq_cst);
    atomic_signal_fence(memory_order_acq_rel);
    return 0;
}
