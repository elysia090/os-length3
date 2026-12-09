// Modern x86-64 bzImage, Linux's documented *32-bit protected* handoff.
// This loader writes real guest RAM; the compressed kernel, not the loader,
// owns the decompressor, page tables, exceptions and operating system.
#include "../cpu/core.h"

enum {
    HEADER = 0x1f1,
    HEADER_WINDOW = 0x282,
    GDT = 0x7000,
    PARAMS = 0x9000,
    CMDLINE = 0x20000,
    CMD_CAP = 0x10000,
    HIGH = 0x100000,
    LOW_END = 0xa0000
};
enum { KERNEL, INITRD, COMMAND, N_SPANS };
struct transfer {
    uint32_t source, target, count;
};
static uint8_t image_header[HEADER_WINDOW - HEADER];
static struct transfer transfers[N_SPANS];
static uint32_t kernel_start, cmd_length;
static int prepared;
extern uint32_t machine_ram_size(void);
extern int boot32(uint64_t, uint32_t);

static uint16_t u16(const uint8_t *p) {
    uint16_t n;
    __builtin_memcpy(&n, p, 2);
    return n;
}
static uint32_t u32(const uint8_t *p) {
    uint32_t n;
    __builtin_memcpy(&n, p, 4);
    return n;
}
static uint64_t u64(const uint8_t *p) {
    uint64_t n;
    __builtin_memcpy(&n, p, 8);
    return n;
}
static void w32(uint8_t *p, uint32_t n) { __builtin_memcpy(p, &n, 4); }
static void w64(uint8_t *p, uint64_t n) { __builtin_memcpy(p, &n, 8); }
static uint8_t *field(unsigned off) { return image_header + (off - HEADER); }
static void e820(uint8_t *p, uint64_t base, uint64_t length, uint32_t kind) {
    w64(p, base);
    w64(p + 8, length);
    w32(p + 16, kind);
}
MACHINE_PORT("linuxHeader") uint32_t linux_header(void) {
    return cpu.booted || prepared ? 0 : (uint32_t)(uintptr_t)image_header;
}
MACHINE_PORT("linuxPlan")
uint32_t linux_plan(uint32_t file, uint32_t initrd, uint32_t command) {
    if (cpu.booted || prepared || !machine_physical_ready() || file < HEADER_WINDOW)
        return 0;
    const uint32_t ram = machine_ram_size(), end = 0x202u + *field(0x201);
    if (u16(field(0x1fe)) != 0xaa55 || *field(0x200) != 0xeb || end < 0x264 || end > 0x281 ||
        u32(field(0x202)) != 0x53726448u || u16(field(0x206)) < 0x20c || !(*field(0x211) & 1) ||
        !(u16(field(0x236)) & 1) || u32(field(0x23c)))
        return 0;
    const uint32_t sectors = *field(HEADER) ? *field(HEADER) : 4, offset = (sectors + 1) * 512;
    const uint64_t count = (uint64_t)u32(field(0x1f4)) * 16;
    const uint32_t align = u32(field(0x230)), workspace = u32(field(0x260));
    if (offset > file || !count || count > file - offset || count > workspace || !align ||
        (align & (align - 1)) || command > u32(field(0x238)) || command >= CMD_CAP)
        return 0;
    const uint64_t preferred = u64(field(0x258));
    // This below-4GiB board admits a relocatable image at its preferred
    // alignment, not a second unprovided workspace into which the decompressor
    // must relocate.
    uint64_t base = u32(field(0x214));
    if (*field(0x234))
        base = preferred ? preferred : (((uint64_t)HIGH + align - 1) & ~((uint64_t)align - 1));
    if (base < HIGH || base > ram || workspace > ram - base || (*field(0x234) && (base & (align - 1))))
        return 0;
    if (!*field(0x234) && preferred && preferred != base)
        return 0;
    uint32_t rd = 0;
    if (initrd) {
        uint64_t ceiling = (uint64_t)u32(field(0x22c)) + 1;
        if (ceiling > ram)
            ceiling = ram;
        if (initrd > ceiling)
            return 0;
        rd = (uint32_t)((ceiling - initrd) & ~UINT64_C(4095));
        if (rd < base + workspace)
            return 0;
    }
    uint8_t *bp = machine_ram_span(PARAMS, 4096), *gd = machine_ram_span(GDT, 32);
    uint8_t *code = machine_ram_span(base, (uint32_t)count), *cmd = machine_ram_span(CMDLINE, command + 1);
    uint8_t *rdp = initrd ? machine_ram_span(rd, initrd) : 0;
    if (!bp || !gd || !code || !cmd || (initrd && !rdp))
        return 0;
    // Fresh Wasm RAM is already zero. Copy only the setup header (never boot
    // sector/real-mode instructions), then fill the loader-owned fields.
    for (unsigned i = HEADER; i < end; i++)
        bp[i] = *field(i);
    bp[0x210] = 0xff;
    bp[0x211] &= 1;
    w32(bp + 0x208, 0); // no real-mode hook
    w32(bp + 0x214, (uint32_t)base);
    w32(bp + 0x218, rd);
    w32(bp + 0x21c, initrd);
    w32(bp + 0x224, 0);
    w32(bp + 0x228, CMDLINE);
    w64(bp + 0x240, 0);
    w64(bp + 0x250, 0);
    bp[0x1e8] = 3;
    e820(bp + 0x2d0, 0, LOW_END, 1);
    e820(bp + 0x2d0 + 20, LOW_END, HIGH - LOW_END, 2);
    e820(bp + 0x2d0 + 40, HIGH, ram - HIGH, 1);
    w64(gd + 16, UINT64_C(0x00cf9b000000ffff));
    w64(gd + 24, UINT64_C(0x00cf93000000ffff));
    transfers[KERNEL] = (struct transfer){offset, (uint32_t)(uintptr_t)code, (uint32_t)count};
    transfers[INITRD] = (struct transfer){0, (uint32_t)(uintptr_t)rdp, initrd};
    transfers[COMMAND] = (struct transfer){0, (uint32_t)(uintptr_t)cmd, command};
    kernel_start = (uint32_t)base;
    cmd_length = command;
    prepared = 1;
    return (uint32_t)(uintptr_t)transfers;
}
MACHINE_PORT("linuxCommandReady") int linux_command_ready(void) {
    if (prepared != 1 || cpu.booted)
        return 0;
    const uint8_t *cmd = machine_ram_span(CMDLINE, cmd_length + 1);
    for (uint32_t i = 0; i < cmd_length; i++)
        if (!cmd[i])
            return 0;
    prepared = 2;
    return 1;
}
MACHINE_PORT("linuxStart") int linux_start(void) {
    if (prepared != 2 || cpu.booted || !boot32(kernel_start, PARAMS))
        return 0;
    cpu.gdt = (struct descriptor_table){GDT, 31};
    for (unsigned i = 0; i < 6; i++)
        cpu.seg[i].selector = i == CS ? 16 : 24;
    cpu.kernel_entry = 1;
    return 1;
}
