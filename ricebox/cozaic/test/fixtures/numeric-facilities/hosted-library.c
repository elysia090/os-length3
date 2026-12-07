#include <assert.h>
#include <complex.h>
#include <ctype.h>
#include <errno.h>
#include <fenv.h>
#include <float.h>
#include <inttypes.h>
#include <iso646.h>
#include <limits.h>
#include <locale.h>
#include <math.h>
#include <setjmp.h>
#include <signal.h>
#include <stdalign.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <stdnoreturn.h>
#include <string.h>
#include <tgmath.h>
#include <threads.h>
#include <time.h>
#include <uchar.h>
#include <wchar.h>
#include <wctype.h>

struct Sample { char first; long value; };
static_assert(offsetof(struct Sample, value) == sizeof(long), "LP64 alignment");
static_assert(CHAR_BIT == 8 && sizeof(uint64_t) == 8, "LP64 integer widths");
static_assert(FLT_RADIX == 2 && alignof(max_align_t) >= alignof(long double), "real layout");

static jmp_buf escape;
static volatile sig_atomic_t received;
static alignas(32) atomic_int count = ATOMIC_VAR_INIT(0);

static noreturn void fail_check(int status) { _Exit(status); }
static void receive(int signum) { received = signum; }

static int worker(void *context)
{
    atomic_fetch_add(&count, *(const int *)context);
    return thrd_success;
}

static int total(int entries, ...)
{
    int sum = 0;
    va_list args;
    va_start(args, entries);
    for (int i = 0; i < entries; ++i)
        sum += va_arg(args, int);
    va_end(args);
    return sum;
}

int main(void)
{
    const int branch = setjmp(escape);
    if (!branch)
        longjmp(escape, 2);
    assert(branch == 2);
    if (signal(SIGINT, receive) == SIG_ERR || raise(SIGINT) || received != SIGINT)
        fail_check(1);
    if (setlocale(LC_ALL, "C") == NULL || localeconv()->decimal_point[0] != '.')
        fail_check(2);
    errno = EDOM;
    const bool ascii = isalpha('A') and not isdigit('A');
    if (!ascii || toupper('d') != 'D' || errno != EDOM)
        fail_check(3);
    if (fesetround(FE_TONEAREST) || fegetround() != FE_TONEAREST ||
        sqrt(25.0f) != 5.0f || creal(CMPLX(1, 2)) != 1.0)
        fail_check(4);
    char text[16];
    if (snprintf(text, sizeof text, "%" PRIu64, (uint64_t)42) != 2 || strcmp(text, "42"))
        fail_check(5);
    char *allocated = malloc(4);
    if (!allocated)
        fail_check(6);
    memcpy(allocated, "c17", 4);
    const bool match = strlen(allocated) == 3 && !memcmp(allocated, "c17", 4);
    free(allocated);
    if (!match)
        fail_check(7);
    const int step = total(3, 1, 2, 4);
    thrd_t thread;
    int result;
    if (thrd_create(&thread, worker, (void *)&step) != thrd_success ||
        thrd_join(thread, &result) != thrd_success || result ||
        atomic_load(&count) != 7 || (uintptr_t)&count % 32)
        fail_check(8);
    time_t epoch = 0;
    if (gmtime(&epoch)->tm_year != 70 || wcslen(L"C17") != 3 || !iswalpha(L'C'))
        fail_check(9);
    char16_t unit = 0;
    mbstate_t state = {0};
    if (mbrtoc16(&unit, "C", 1, &state) != 1 || unit != u'C')
        fail_check(10);
    return 0;
}
