#include "boot.h"

static _Alignas(struct efi_descriptor) uint8_t map[64 * 1024];
static struct handoff handoff;
_Noreturn void boot_failure(uint64_t status);
_Noreturn void enter_ricebox(const struct handoff *);

uint64_t EFIAPI efi_main(void *image, struct system_table *system) {
    struct boot_services *bs = system->boot;
    uint64_t arena = 0;
    uint64_t status = bs->allocate_pages(AllocateAnyPages, EfiLoaderData, ARENA_PAGES, &arena);
    if (status != 0) return status;
    status = leave_firmware(bs, image, map, sizeof map, arena, &handoff);
    if (status != 0) boot_failure(status); /* boot services may be partially shut down */
    enter_ricebox(&handoff);
}
