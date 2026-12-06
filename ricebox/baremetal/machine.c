#include "boot.h"

/* Explicit PC/QEMU profile: 16550-compatible COM1. No EFI protocols here. */
enum { COM1 = 0x3f8 };
static inline void out8(unsigned short port, uint8_t byte) {
    __asm__ volatile("outb %0,%1" :: "a"(byte), "Nd"(port));
}
static inline uint8_t in8(unsigned short port) {
    uint8_t byte;
    __asm__ volatile("inb %1,%0" : "=a"(byte) : "Nd"(port));
    return byte;
}
static void uart_begin(void) {
    out8(COM1 + 1, 0);       /* interrupts off */
    out8(COM1 + 3, 0x80);   /* access divisor */
    out8(COM1, 1);           /* 115200 baud */
    out8(COM1 + 1, 0);
    out8(COM1 + 3, 3);       /* 8N1 */
    out8(COM1 + 2, 7);       /* FIFOs on, clear */
    out8(COM1 + 4, 3);       /* DTR, RTS */
}
static void putch(char c) {
    while (!(in8(COM1 + 5) & 0x20)) {}
    out8(COM1, (uint8_t)c);
}
static void puts_uart(const char *s) { while (*s) putch(*s++); }
static void hex(uint64_t n) {
    static const char digits[] = "0123456789abcdef";
    for (int shift = 60; shift >= 0; shift -= 4) putch(digits[(n >> shift) & 15]);
}
static _Noreturn void halt(void) {
    __asm__ volatile("cli");
    for (;;) __asm__ volatile("hlt");
}

_Noreturn void boot_failure(uint64_t status) {
    uart_begin();
    puts_uart("ricebox: boot failed status="); hex(status); puts_uart("\r\n");
    halt();
}

/* Runs only after successful ExitBootServices, on the image's own stack. */
_Noreturn void ricebox_start(const struct handoff *h) {
    uint64_t free_pages = 0;
    int owns_arena = 0;
    for (size_t at = 0; at < h->bytes; at += h->stride) {
        const struct efi_descriptor *d = (const void *)(h->map + at);
        if (d->type == EfiConventionalMemory) {
            if (d->pages > UINT64_MAX - free_pages) boot_failure(EFI_DEVICE_ERROR);
            free_pages += d->pages;  /* count only; no blanket reuse of firmware pages */
        }
        if (d->type == EfiLoaderData && d->physical <= h->arena_physical &&
            d->pages >= ARENA_PAGES &&
            (h->arena_physical - d->physical) / EFI_PAGE <= d->pages - ARENA_PAGES)
            owns_arena = 1;
    }
    if (!owns_arena || !h->arena_physical || (h->arena_physical % EFI_PAGE))
        boot_failure(EFI_DEVICE_ERROR);
    volatile uint8_t *arena = (volatile uint8_t *)(uintptr_t)h->arena_physical;
    /* Prove the reserved extent actually works after firmware handoff. */
    for (size_t i = 0; i < ARENA_PAGES * EFI_PAGE; ++i) arena[i] = 0;
    arena[0] = 0xa5; arena[ARENA_PAGES * EFI_PAGE - 1] = 0x5a;
    if (arena[0] != 0xa5 || arena[ARENA_PAGES * EFI_PAGE - 1] != 0x5a)
        boot_failure(EFI_DEVICE_ERROR);
    arena[0] = 0; arena[ARENA_PAGES * EFI_PAGE - 1] = 0;
    uart_begin();
    puts_uart("ricebox: boot-services=off descriptors=0x"); hex(h->bytes / h->stride);
    puts_uart(" conventional-pages=0x"); hex(free_pages);
    puts_uart(" owned-bytes=65536 ram-check=ok\r\n");
    halt();
}
