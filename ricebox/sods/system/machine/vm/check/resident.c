/* Match the resident page directory against known row identities. Low and
 * high canonical addresses deliberately alias every recent-cache slot. */
#include "../core/memory-internal.h"
#include <stddef.h>
#include <stdio.h>

enum { page_bytes = VM_MEMORY_PAGE_BYTES, count = 512 };
static _Alignas(8) pl_u8 ram[(count + 1u) * page_bytes];
static vm_memory_page rows[count + 1u];
static vm_memory_branch branches[count];
static vm_memory memory;

#define CHECK(test) do { if (!(test)) { \
    fprintf(stderr, "resident: line %d: %s\n", __LINE__, #test); return 1; \
} } while (0)

static pl_u64 address(pl_u32 id)
{
    pl_u64 half = id < 256u ? 0u : 0xffff800000000000ull;
    return half + (pl_u64)(id & 255u) * page_bytes;
}

static int check_appends(void)
{
    const vm_memory_page *expected[count] = {0};
    CHECK(!vm_memory_open(&memory, ram, sizeof ram, page_bytes,
                          rows, 0u, count + 1u, branches, 7u));
    for (pl_u32 i = 0u; i < count; ++i) {
        pl_u32 id = (73u * i + 19u) % count, lane = id & 255u;
        pl_u64 key = address(id);
        pl_u32 next = (pl_u32)memory.next_offset;
        const vm_memory_page *before = memory.recent[lane];
        CHECK(!vm_memory_find(&memory, key));
        CHECK(memory.recent[lane] == before);
        switch (id % 3u) {
        case 0u:
            CHECK(!vm_memory_append_device(&memory, key));
            CHECK(rows[i].kind == VM_MEMORY_DEVICE && !rows[i].offset);
            CHECK(memory.next_offset == next);
            break;
        case 1u:
            CHECK(!vm_memory_append_rom(&memory, key, next));
            CHECK(rows[i].kind == VM_MEMORY_ROM && rows[i].offset == next);
            CHECK(memory.next_offset == next + page_bytes);
            break;
        default:
            CHECK(!vm_memory_append(&memory, key, next, MACHINE_MEMORY_READ));
            CHECK(rows[i].kind == VM_MEMORY_RAM && rows[i].offset == next);
            CHECK(rows[i].rights == MACHINE_MEMORY_READ);
            CHECK(memory.next_offset == next + page_bytes);
            break;
        }
        CHECK(memory.page_count == i + 1u && memory.recent[lane] == before);
        expected[id] = &rows[i];
    }

    for (pl_u32 id = 0u; id < count; ++id) {
        pl_u32 lane = id & 255u;
        pl_u64 key = address(id), alias = address(id ^ 256u);
        CHECK(vm_memory_find(&memory, alias) == expected[id ^ 256u]);
        CHECK(vm_memory_find_readonly(&memory, key + page_bytes - 1u) == expected[id]);
        CHECK(!vm_memory_find_readonly(&memory, key + 256u * page_bytes));
        CHECK(memory.recent[lane] == expected[id ^ 256u]);
        pl_u64 next = memory.next_offset;
        CHECK(vm_memory_append_device(&memory, key) == -1);
        CHECK(memory.page_count == count && memory.next_offset == next);
        CHECK(memory.recent[lane] == expected[id]);
        CHECK(vm_memory_find(&memory, key + 1u) == expected[id]);
    }
    return 0;
}

static int check_reopen(void)
{
    /* Sorted initial rows construct the same index from scratch. */
    for (pl_u32 i = 0u; i < count; ++i)
        rows[i] = (vm_memory_page){.address = address(i), .kind = VM_MEMORY_DEFERRED};
    CHECK(!vm_memory_open(&memory, ram, sizeof ram, page_bytes,
                          rows, count, count + 1u, branches, 8u));
    for (pl_u32 i = 0u; i < count; ++i) {
        CHECK(vm_memory_find_readonly(&memory, address(i)) == &rows[i]);
        CHECK(!memory.recent[i & 255u]);
    }
    pl_u64 missing = address(256u) + 256u * page_bytes;
    CHECK(vm_memory_append(&memory, missing, page_bytes, 0u) == -1);
    CHECK(vm_memory_append_rom(&memory, missing, page_bytes + 1u) == -1);
    memory.reservation.parts = 1u;
    CHECK(vm_memory_append_device(&memory, missing) == -1);
    vm_memory_abort(&memory);
    CHECK(memory.page_count == count && memory.next_offset == page_bytes);
    CHECK(!vm_memory_find(&memory, missing));
    CHECK(!vm_memory_append(&memory, missing, page_bytes, MACHINE_MEMORY_WRITE));
    CHECK(vm_memory_find(&memory, missing) == &rows[count]);
    CHECK(vm_memory_append_device(&memory, missing + page_bytes) == -1);
    return 0;
}

static int check_store(void)
{
    CHECK(!vm_memory_open(&memory, ram, sizeof ram, page_bytes,
                          rows, 0u, 3u, branches, 9u));
    vm_memory_store(ram, 9u, 8u);
    CHECK(!vm_memory_append(&memory, 0u, page_bytes, 3u));
    CHECK(!vm_memory_append(&memory, page_bytes, 2u * page_bytes, MACHINE_MEMORY_READ));
    CHECK(!vm_memory_append_rom(&memory, 2u * page_bytes, 3u * page_bytes));
    ram[2u * page_bytes - 1u] = 11u;
    ram[2u * page_bytes] = 22u;
    CHECK(vm_memory_access(&memory, 0u, page_bytes - 1u, 2u, MACHINE_MEMORY_WRITE, 0u)
          == MACHINE_RESULT_BARRIER);
    CHECK(!memory.write_touched && ram[2u * page_bytes - 1u] == 11u && ram[2u * page_bytes] == 22u);
    CHECK(!vm_memory_access(&memory, 0u, page_bytes - 1u, 2u, MACHINE_MEMORY_READ, 0u));
    CHECK(vm_memory_load(ram + offsetof(machine_memory_port, value), 8u) == (22u * 256u + 11u));
    ram[3u * page_bytes] = 33u;
    CHECK(!vm_memory_access(&memory, 0u, 2u * page_bytes, 1u, MACHINE_MEMORY_WRITE, 0u));
    CHECK(!memory.write_touched && ram[3u * page_bytes] == 33u);
    vm_memory_store(ram, 8u, 8u);
    CHECK(vm_memory_access(&memory, 0u, page_bytes - 1u, 1u, MACHINE_MEMORY_WRITE, 0u)
          == MACHINE_RESULT_STALE_GENERATION);
    CHECK(!memory.write_touched && ram[2u * page_bytes - 1u] == 11u);
    return 0;
}

int main(void)
{
    if (check_appends() || check_reopen() || check_store()) return 1;
    puts("C resident memory: mixed appends, cache aliases, sorted reopen and store boundaries passed");
    return 0;
}
