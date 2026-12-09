#ifndef SODS_MACHINE_CORE_H
#define SODS_MACHINE_CORE_H
#include "../memory.h"

enum {
    CORE_RUN,
    CORE_HALT,
    CORE_FAULT,
    CORE_UNSUPPORTED,
    CORE_BUS,
    CORE_WINDOW,
    CORE_CLOCK_LIMIT,
    CORE_TX,
    CORE_RETIRED,
    CORE_DEVICE_LIMIT,
    CORE_PAGE,
    CORE_ENTRY
};
enum { BLOCK_STI = 1, BLOCK_SS = 2 };
enum { ES, CS, SS, DS, FS, GS };
enum { CR0_PE = 1, CR0_WP = 1 << 16, CR4_PAE = 32, EFER_LME = 256, EFER_LMA = 1024, EFER_NXE = 2048 };
#define CR0_PG (UINT64_C(1) << 31)
struct segment {
    uint64_t base;
    uint32_t limit;
    uint16_t selector, attr;
};
struct descriptor_table {
    uint64_t base;
    uint16_t limit;
};
struct core {
    uint64_t gpr[16], rip, flags, cr0, cr2, cr3, cr4, efer, kernel_gs, star, lstar, cstar, fmask;
    struct segment seg[6], tr;
    struct descriptor_table gdt, idt;
    unsigned status, vector, error, booted, kernel_entry;
    uint8_t shadow, next_shadow, request_window, partial_rep;
    uint64_t context;
};
extern struct core cpu;
// A second instruction of the same blocking kind need not extend the shadow.
static inline void block_after(unsigned kind) {
    cpu.next_shadow = cpu.shadow == kind ? 0 : kind;
}
int machine_physical_ready(void);
int machine_select_page_root(uint64_t);
int machine_invalidate_linear(uint64_t);
int machine_read_operand(uint64_t, unsigned, unsigned);
int machine_write_operand(uint64_t, unsigned, unsigned, unsigned, uint64_t);
int machine_fetch_bytes(uint64_t, unsigned, unsigned);
unsigned machine_fault_vector(void), machine_fault_error(void);
uint64_t machine_cr2(void), machine_last_value(void);

static inline int long_code(void) {
    return (cpu.seg[CS].attr & 0x2000) != 0 && (cpu.efer & EFER_LMA) != 0;
}
static inline unsigned cpl(void) {
    return cpu.seg[CS].selector & 3;
}
int fail(unsigned vec, unsigned err);
int irq_enter(unsigned vector);
int far_jump(unsigned selector, uint64_t offset);
int unsupported(void);
int machine_bus_stop(void);
int flags_supported(uint64_t);
void add_flags(unsigned, uint64_t, uint64_t, uint64_t);
void sub_flags(unsigned, uint64_t, uint64_t, uint64_t);
void logic_flags(unsigned, uint64_t);
int mmu_error(int st);
int machine_report_resolution(int, uint64_t, unsigned);
uint64_t mem_read(uint64_t, unsigned, unsigned seg);
int mem_write(uint64_t, unsigned, uint64_t, unsigned seg);
uint64_t system_read(uint64_t, unsigned);
int system_write(uint64_t, unsigned, uint64_t);
int linear_address(unsigned seg, uint64_t off, unsigned width, int write, uint64_t *va);
int descriptor_read(uint16_t selector, struct segment *out);
uint64_t reg_value(unsigned);
void reg_write(unsigned, unsigned, uint64_t);
#endif
