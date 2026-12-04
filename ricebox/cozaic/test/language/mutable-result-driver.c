#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

_Static_assert(sizeof(void *) == 8 && sizeof(unsigned long) == 8 &&
               sizeof(unsigned int) == 4, "pinned LP64 carrier");
typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;
u8 *lower_result(u8 *, const u8 *, u32);
u8 *borrow_result(const u8 *, u64);
u64 lower_observe(u8 *, const u8 *, u32, u64);
u8 *identity_result(u8 *);
u8 *select_result(u8 *, u8 *, int);
u8 *route_slots(u64, u64, u64, u64, u64, u64, u8 *, u64, u64, u64,
                u64, u64, u64, u64, u64, u8 *);
u64 bridge_slots(const u8 *, u64);

static u8 *left, *right; /* Same bytes; different live objects. */
static unsigned lookups, observations, slot_calls, high32_seen;
static u8 *want_observed, *want7, *want16;
static const u8 *want_key;
static u64 want_tag, observe_tag;
enum { CAP = 160, NCASES = 65, NGEOMETRIES = 7 };
static void high(u8 *p) { if ((uintptr_t)p >> 32) high32_seen = 1; }

u8 *select_bytes(const u8 *key, u64 tag) {
    assert(key == want_key);
    assert(tag == want_tag || tag == want_tag + 2u);
    ++lookups;
    if ((tag & 3u) == 3u) return NULL;
    return ((tag >> 1) & 1u ? right : left) + ((tag >> 2) & 7u);
}
u64 observe_bytes(u8 *dst, u64 tag) {
    assert(dst == want_observed && tag == observe_tag);
    ++observations;
    return (tag ^ 0x71f04e3210abc5d2UL) + (dst ? dst[0] : 0u);
}
u64 observe_slots(u64 a1, u64 a2, u64 a3, u64 a4, u64 a5, u64 a6, u8 *a7,
                  u64 a8, u64 a9, u64 a10, u64 a11, u64 a12, u64 a13,
                  u64 a14, u64 a15, u8 *a16) {
    const u64 words[] = {a1,a2,a3,a4,a5,a6,a8,a9,a10,a11,a12,a13,a14,a15};
    for (unsigned i = 0; i < sizeof words / sizeof words[0]; ++i)
        assert(words[i] == 0x100000001UL + i + (i >= 6));
    assert(a7 == want7 && a16 == want16);
    high(a7); high(a16);
    ++slot_calls;
    return 0xfedcba9876543210UL;
}

static u8 map_lower(u8 x) {
    return x >= 'A' && x <= 'Z' ? (u8)(x + 32) : x;
}
static void oracle(u8 *bytes, int dst, int src, u32 n) {
    for (u32 i = 0; i < n; i += 8) {
        u8 lanes[8]; /* All eight reads happen before any output in this chunk. */
        for (unsigned j = 0; j < 8; ++j) lanes[j] = bytes[src + i + j];
        for (unsigned j = 0; j < 8; ++j) bytes[dst + i + j] = map_lower(lanes[j]);
    }
}
static void seed(u8 *bytes, unsigned salt) {
    for (unsigned i = 0; i < CAP; ++i)
        bytes[i] = (i + salt) % 3u == 0 ? (u8)('A' + (i + salt) % 26u)
                                       : (u8)(73u * i + 19u * salt);
}
static u8 *expected_select(u64 tag) {
    if (tag % 4 == 3) return NULL;
    return (tag % 4 >= 2 ? right : left) + ((tag / 4) % 8);
}

int main(int argc, char **argv) {
    (void)argv;
    const int edit = argc == 2;
    u8 left_object[40] = {0}, right_object[40] = {0};
    left = left_object; right = right_object;
    assert(((uintptr_t)left >> 32) && ((uintptr_t)right >> 32));
    const int dests[NGEOMETRIES] = {16,17,15,23,9,96,0};
    unsigned lower_count = 0, observed = 0, selected = 0;
    for (unsigned g = 0; g < NGEOMETRIES; ++g) for (u32 n = 0; n < NCASES; ++n) {
        u8 buf[CAP], expected[CAP];
        const int d = dests[g], s = 16;
        seed(buf,n+g); memcpy(expected,buf,sizeof buf); oracle(expected,d,s,n);
        u8 *const result = lower_result(buf+d,buf+s,n);
        if (result != buf+d || memcmp(buf,expected,CAP)) return 17;
        high(result); ++lower_count;
    }
    /* Defined zero-length calls: no pointer offset or dereference occurs. */
    u8 tail[8];
    if (lower_result(NULL,NULL,0) != NULL || lower_result(tail+8,tail+8,0) != tail+8)
        return 18;
    for (u32 n = 0; n <= 64; ++n) {
        u8 buf[CAP], expected[CAP];
        seed(buf,n); memcpy(expected,buf,sizeof buf); oracle(expected,96,16,n);
        want_observed = buf+96;
        observe_tag = 0xfedc123400000000UL | n;
        const u64 result = lower_observe(buf+96,buf+16,n,observe_tag);
        const u64 want = (observe_tag ^ 0x71f04e3210abc5d2UL) + expected[96];
        if (result != want || memcmp(buf,expected,CAP)) return 19;
        ++observed;
    }
    assert(&left[0] != &right[0] && memcmp(left,right,sizeof left_object) == 0);
    high(left); high(right);
    want_key = left + 3;
    for (u64 i = 0; i < 96; ++i) {
        want_tag = 0xabcd123400000000UL | i;
        unsigned before = lookups;
        u8 *result = borrow_result(want_key,want_tag);
        if (result != expected_select(want_tag) || lookups != before + 1) return 20;
        if (identity_result(result) != result) return 21;
    }
    for (unsigned i = 0; i < 192; ++i) {
        u8 *p = (i&4u) ? NULL : left+(i&7u);
        u8 *q = (i&8u) ? NULL : right+(i&7u);
        const int choice = (i&1u) ? -7 : 0;
        if (select_result(p,q,choice) != (!edit && choice ? q : p)) return 22;
        ++selected;
    }
    for (u64 i = 0; i < 192; ++i) {
        want7 = i&4u ? NULL : left+(i&7u);
        want16 = i&8u ? NULL : right+(i&7u);
        unsigned before = slot_calls;
        u8 *p = route_slots(0x100000001UL,0x100000002UL,0x100000003UL,0x100000004UL,
             0x100000005UL,0x100000006UL,want7,0x100000008UL,0x100000009UL,
             0x10000000aUL,0x10000000bUL,0x10000000cUL,0x10000000dUL,
             0x10000000eUL,0x10000000fUL,want16);
        if (p != want16 || slot_calls != before+1) return 23;
        want_tag = 0x9876543200000000UL | i;
        want7 = expected_select(want_tag); want16 = expected_select(want_tag+2);
        before = slot_calls;
        unsigned picked = lookups;
        if (bridge_slots(want_key,want_tag) != 0xfedcba9876543210UL ||
            slot_calls != before+1 || lookups != picked+2) return 24;
    }
    if (!high32_seen || observations != observed || lookups != 480 || slot_calls != 384)
        return 25;
    printf("lower=%u+2 observed=%u lookups=%u selections=%u slotcalls=%u high32=%u\n",
           lower_count,observed,lookups,selected,slot_calls,high32_seen);
    return 0;
}
