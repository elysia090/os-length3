// Faultable integer memory update: acquire both virtual permissions and the
// complete physical write span first. Commit result bytes and then flags.
// The generated code picks a named operation, not a run-time opcode decoder.
#include "core.h"
#include "writes.h"
#include "cell.h"

static int prepare(unsigned seg, uint64_t offset, unsigned bytes, struct cpu_cell *c) {
    uint64_t va;
    if (linear_address(seg, offset, bytes, 1, &va))
        return 1;
    if (cpu.cr0 & CR0_PG) {
        const int st = machine_prepare_write(va, bytes, cpl(), !!(cpu.cr0 & CR0_WP), c);
        if (st == MACHINE_NONCANONICAL && seg == SS)
            return fail(12, 0);
        return st ? mmu_error(st) : 0;
    }
    c->first = machine_ram_span(va, bytes);
    c->second = 0;
    c->first_count = bytes;
    if (!c->first) {
        (void)machine_bus_stop();
        return 1;
    }
    return 0;
}
static uint64_t old(const struct cpu_cell *c, unsigned bytes) {
    uint64_t value = 0;
    __builtin_memcpy(&value, c->first, c->first_count);
    if (c->second)
        __builtin_memcpy((uint8_t *)&value + c->first_count, c->second, bytes - c->first_count);
    return value;
}
static void commit(const struct cpu_cell *c, unsigned bytes, uint64_t value) {
    __builtin_memcpy(c->first, &value, c->first_count);
    if (c->second)
        __builtin_memcpy(c->second, (uint8_t *)&value + c->first_count, bytes - c->first_count);
    MACHINE_COMMITTED(c->first, c->first_count);
    if (c->second)
        MACHINE_COMMITTED(c->second, bytes - c->first_count);
}
#define OP(NAME, PORT, EXPR, FLAGS)                                                                    \
    MACHINE_PORT(PORT) int NAME(unsigned seg, uint64_t offset, unsigned width, uint64_t b) {           \
        struct cpu_cell cell;                                                                          \
        const unsigned bytes = width / 8;                                                              \
        if (prepare(seg, offset, bytes, &cell))                                                        \
            return 1;                                                                                  \
        const uint64_t a = old(&cell, bytes), v = (EXPR);                                              \
        commit(&cell, bytes, v);                                                                       \
        FLAGS;                                                                                         \
        return 0;                                                                                      \
    }
OP(add_memory, "addMemory", a + b, add_flags(width, a, b, v))
OP(sub_memory, "subMemory", a - b, sub_flags(width, a, b, v))
OP(or_memory, "orMemory", a | b, logic_flags(width, v))
OP(and_memory, "andMemory", a &b, logic_flags(width, v))
OP(xor_memory, "xorMemory", a ^ b, logic_flags(width, v))
