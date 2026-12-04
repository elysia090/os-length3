#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef unsigned char u8;
typedef unsigned long u64;
static const u64 umax = 0xffffffffffffffffUL;
u64 scan_page(int, const char *, const u8 *, unsigned, u64);
u64 advance(u64);
u64 guarded(u64, int);
u64 observed(u64);
u64 scoped(u64);
u64 frame128(u64);
u64 frame136(u64);

static u8 page_bytes[80];
static u64 page_size;
static unsigned choice, ja_calls, en_calls, path_length;
static char path[3];
static unsigned seen_calls;
static u64 *before_address;

u8 *page(const char *who, const char *lang, u64 *size) {
    if (strcmp(who, "Ada") || path_length == 2u) exit(17);
    if (!strcmp(lang, "ja")) {
        ++ja_calls;
        path[path_length++] = 'J';
        if (choice != 2u) return NULL;
    } else if (!strcmp(lang, "en")) {
        ++en_calls;
        path[path_length++] = 'E';
        if (!choice) return NULL;
    } else exit(18);
    *size = page_size;
    return page_bytes;
}

void see_home(u64 *p, u64 expected) {
    if (*p != expected) exit(65);
    if (!(seen_calls & 1u)) before_address = p;
    else {
        if (p != before_address) exit(66);
        before_address = NULL;
    }
    ++seen_calls;
}

static void scan(unsigned prefer_ja, unsigned n, unsigned stop, u64 start, int edited) {
    static const u8 data[] = {0, 128, 255, 'A', 'z'};
    u8 source[80];
    for (unsigned j = 0; j < sizeof source; ++j) source[j] = data[(j + n) % sizeof data];
    if (stop <= n) source[stop] = '\n';
    memset(page_bytes, 0x7a, sizeof page_bytes);
    page_size = n;
    path_length = 0;
    u64 actual = scan_page((int)prefer_ja, "Ada", source, n, start);
    const char *orders = !prefer_ja ? "E" : choice == 2u ? "J" : "JE";
    path[path_length] = 0;
    if (strcmp(path, orders)) exit(19);
    /* The LF is outside the possible interval if stop<start or stop>=n.
       No loop or dereference is needed to derive the expected endpoint. */
    u64 expected = start >= n ? start : (stop >= start && stop < n ? stop : n);
    if (!choice) expected = 0;
    else expected += (unsigned)edited;
    if (actual != expected) exit(21);
    /* The full allocation exists and lower needs at most rounded-up n. */
    for (unsigned j = (n + 7u) & ~7u; j < sizeof page_bytes; ++j)
        if (page_bytes[j] != 0x7a) exit(22);
}

int main(int argc, char **argv) {
    int edited = argc == 2 && !strcmp(argv[1], "edited");
    if (argc != 1 && !edited) return 16;
    unsigned routes = 0;
    for (unsigned ja = 0; ja < 2; ++ja)
      for (choice = 0; choice < 3; ++choice)
        for (unsigned n = 0; n <= 64; ++n) {
            for (unsigned stop = 0; stop <= n + 1u; ++stop) {
                scan(ja, n, stop, 0, edited);
                scan(ja, n, stop, n / 2u, edited);
                routes += 2;
            }
            scan(ja, n, n + 1u, n, edited);
            scan(ja, n, n + 1u, n + 1u, edited);
            scan(ja, n, n + 1u, umax, edited);
            routes += 3;
        }

    const u64 ends[] = {0,1,0xffUL,0xffffUL,0xffffffffUL,0x100000000UL,
                        0x1ffffffffUL,0x7fffffffffffffffUL,0x8000000000000000UL,
                        0xfffffffffffffffeUL,0xffffffffffffffffUL};
    const unsigned cnt = (unsigned)(sizeof ends / sizeof *ends);
    for (unsigned i = 0; i < cnt + 64u; ++i) {
        u64 x = i < cnt ? ends[i] : 1UL << (i - cnt);
        u64 next = x + 1UL;
        if (advance(x) != next) return 61;
        if (guarded(x, 0) != x || guarded(x, 1) != next) return 62;
        if (observed(x) != next) return 63;
        if (scoped(x) != next || frame128(x) != next || frame136(x) != next) return 64;
    }
    if (before_address || seen_calls != 2u * (cnt + 64u)) return 67;
    printf("routes=%u ja=%u en=%u scalar_vectors=%u observed_homes=%u\n",
           routes, ja_calls, en_calls, cnt + 64u, seen_calls);
    return 0;
}
