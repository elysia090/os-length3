#include "boot.h"

#include "platform.h"

#ifdef RICEBOX_COZAIC
void run_cozaic(uint32_t, struct arena);
#endif

static void putch(char c) { (void)console_put((uint8_t)c); }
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
    console_init();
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
    console_init();
    puts_uart("ricebox: boot-services=off descriptors=0x"); hex(h->bytes / h->stride);
    puts_uart(" conventional-pages=0x"); hex(free_pages);
    puts_uart(" owned-bytes=65536 ram-check=ok\r\n");
    struct arena a = {(uint8_t *)(uintptr_t)h->arena_physical, ARENA_PAGES * EFI_PAGE};
    uint32_t sectors = 0;
    enum result media = storage_probe(&sectors);
    puts_uart("ricebox: storage=");
    puts_uart(result_name(media));
    if (media == OK) {
        /* Both ends, not just the first sector or a fixed constant in the image. */
        uint64_t hash = UINT64_C(14695981039346656037);
        for (unsigned end = 0; end < 2; ++end) {
            uint32_t lba = end ? sectors - 1 : 0;
            if (storage_read(sectors,lba,a,0) != OK) boot_failure(EFI_DEVICE_ERROR);
            for (size_t i = 0; i < SECTOR; ++i)
                hash = (hash ^ a.base[i]) * UINT64_C(1099511628211);
        }
        puts_uart(" end-sectors-fnv="); hex(hash);
        puts_uart(" lba-end="); puts_uart(result_name(storage_read(sectors,sectors,a,0)));
        puts_uart(" ram-end="); puts_uart(result_name(storage_read(sectors,0,a,a.bytes-511)));
    }
    puts_uart(" write="); puts_uart(result_name(storage_write())); puts_uart("\r\n");
#ifdef RICEBOX_COZAIC
    if (media == OK) run_cozaic(sectors,a);
#endif
    puts_uart("ricebox: console-ready\r\n");
    for (;;) {
        uint8_t command;
        enum result r = console_get(&command);
        if (r == NOT_READY) continue;
        if (r != OK) halt();
        puts_uart("ricebox: console-rx=0x"); hex(command); puts_uart("\r\n");
    }
}
