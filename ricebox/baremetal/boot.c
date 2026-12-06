#include "boot.h"

/*
 * No allocations or protocol calls between the final map and ExitBootServices.
 * Only INVALID_PARAMETER means our key may have raced firmware. Even then,
 * do not use console, allocator-backed logging or other device protocols.
 */
uint64_t leave_firmware(struct boot_services *bs, void *image, void *workspace,
                        size_t capacity, uint64_t arena, struct handoff *out) {
    for (unsigned attempt = 0; attempt != 8; ++attempt) {
        size_t bytes = capacity, key = 0, stride = 0;
        uint32_t version = 0;
        uint64_t status = bs->get_memory_map(&bytes, workspace, &key, &stride, &version);
        if (status != 0) return status;
        if (!bytes || bytes > capacity || stride < sizeof(struct efi_descriptor) ||
            stride % _Alignof(struct efi_descriptor) || bytes % stride || version != 1)
            return EFI_DEVICE_ERROR;
        out->map = workspace;
        out->bytes = bytes;
        out->stride = stride;
        out->version = version;
        out->arena_physical = arena;
        status = bs->exit_boot_services(image, key);
        if (status != EFI_INVALID_PARAMETER) return status;
    }
    return EFI_INVALID_PARAMETER;
}
