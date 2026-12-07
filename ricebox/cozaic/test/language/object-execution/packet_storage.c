#include "packet.h"

Packet packets[2] = {
    [1].payload.word = 0x123456789abUL, [1].values = {[1] = 13}, [1].next = packets,
    [0] = {.start = 7, .narrow = 5, .delta = -5, .length = 9}
};

const int _Alignas(64) aligned_marker = 9;
unsigned typedef long StorageSize;

static int route_local(int value) { return 3 * value; }
const struct Delivery *const fallback = &(const struct Delivery){.route = route_local, .code = 11};

static union Route {
    int *old;
    struct { short ignored, first, second; };
} cleared = {.old = &step_value, .first = 4, .second = 5};

inline int dispatch_code(int value) { return value ^ 0x55; }

#define SIZEOF_LITERAL(...) (sizeof __VA_ARGS__)

_Static_assert(sizeof(int[]){1, 2} == 2 * sizeof(int), "compound literal array size");

int compound_literal_sizes(void) {
    int effects = 0;
    const unsigned long array = SIZEOF_LITERAL((int[]){++effects, ++effects, ++effects});
    const unsigned long element = sizeof(int[]){1, 2}[0];
    const unsigned long member = sizeof(struct { short value; }){.value=1}.value;
    const unsigned long grouped = sizeof((int[]){1, 2, 3});
    return array == 3 * sizeof(int) && element == sizeof(int) &&
           member == sizeof(short) && grouped == array && effects == 0;
}

int aligned_integer_conversions(void) {
    _Alignas(32) int signed_value = -7;
    _Alignas(64) unsigned int unsigned_value = 0xfffffffdu;
    _Alignas(32) unsigned long wide_value = 0x100000007UL;
    return (long)signed_value == -7L && (unsigned long)unsigned_value == 4294967293UL &&
           (unsigned int)wide_value == 7u && signed_value + 3L == -4L;
}

int delivery(int register count) {
    extern int step_value;
    int static calls = 1;
    static const int *const pointer = &calls;
    _Alignas(64) int home[3] = {2, 4, 6};
    if ((StorageSize)home % 64 || (StorageSize)&aligned_marker % 64 ||
        dispatch_code(count) != (count ^ 0x55))
        return -1;
    struct Delivery current = (struct Delivery){.code=home[1], .route=fallback->route};
    struct Delivery *edit = &(struct Delivery){.code=current.code, .route=current.route};
    edit->code++;
    const int before = *pointer;
    ++calls;
    return edit->route(count) + edit->code + step_value + before +
           cleared.first + cleared.second + fallback->code;
}

unsigned long update_packet(Packet *p, Packet *copy, struct Tail *tail, int index) {
    p->start = 0xba;
    p->narrow = 7;
    if (p->narrow-- != 7 || p->narrow != 6) return 1;
    p->delta = -42;
    if ((p->delta += 3) != -39 || p->delta++ != -39 || p->delta != -38) return 2;
    p->active = index;
    p->wide = 0x8765432112ULL;
    p->wide ^= 0x0022331122ULL;
    p->length = (short)(index * 10);
    p->payload.word = 0x123456789abULL;
    p->values[1] = 13;
    p->next = copy;
    *copy = *p;
    if (copy->payload.bytes[1] != 0x89 || copy->next != copy || copy->values[1] != 13 ||
        copy->wide != 0x8747703030ULL || !copy->active) return 3;
    tail->entries[index] = (unsigned short)(p->wide >> 16);
    return sizeof(Packet)*100UL + _Alignof(Packet)*10UL +
           __builtin_offsetof(Packet,length);
}
