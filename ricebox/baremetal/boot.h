#ifndef RICEBOX_BAREMETAL_BOOT_H
#define RICEBOX_BAREMETAL_BOOT_H

#include "uefi.h"

struct handoff {
    const uint8_t *map;
    size_t bytes, stride;
    uint64_t arena_physical;
    uint32_t version;
};

/* workspace lives in the loaded image, not on firmware's stack */
uint64_t leave_firmware(struct boot_services *, void *image, void *workspace,
                        size_t capacity, uint64_t arena, struct handoff *);

#endif
