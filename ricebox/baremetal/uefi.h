#ifndef RICEBOX_BAREMETAL_UEFI_H
#define RICEBOX_BAREMETAL_UEFI_H

/* x64 UEFI 2.x, sections 4 and 7. Bind only the three services we call. */
#include <stddef.h>
#include <stdint.h>

#define EFIAPI __attribute__((ms_abi))
#define EFI_ERROR(n) (UINT64_C(0x8000000000000000) | (n))
#define EFI_INVALID_PARAMETER EFI_ERROR(2)
#define EFI_BUFFER_TOO_SMALL EFI_ERROR(5)
#define EFI_DEVICE_ERROR EFI_ERROR(7)
#define EFI_OUT_OF_RESOURCES EFI_ERROR(9)

enum { AllocateAnyPages = 0, EfiLoaderData = 2, EfiConventionalMemory = 7 };
enum { EFI_PAGE = 4096, ARENA_PAGES = 16 };

struct efi_descriptor {
    uint32_t type, pad;
    uint64_t physical, virtual_address, pages, attributes;
};
struct boot_services {
    uint64_t before_allocate_pages[5];
    uint64_t (EFIAPI *allocate_pages)(unsigned, unsigned, size_t, uint64_t *);
    void *free_pages;
    uint64_t (EFIAPI *get_memory_map)(size_t *, void *, size_t *, size_t *, uint32_t *);
    uint64_t before_exit[21];
    uint64_t (EFIAPI *exit_boot_services)(void *, size_t);
};
struct system_table {
    uint64_t before_boot_services[12];
    struct boot_services *boot;
};
_Static_assert(sizeof(void *) == 8, "x64 only");
_Static_assert(sizeof(struct efi_descriptor) == 40, "UEFI descriptor prefix");
_Static_assert(offsetof(struct system_table, boot) == 96, "EFI system table");
_Static_assert(offsetof(struct boot_services, allocate_pages) == 40, "AllocatePages");
_Static_assert(offsetof(struct boot_services, get_memory_map) == 56, "GetMemoryMap");
_Static_assert(offsetof(struct boot_services, exit_boot_services) == 232, "ExitBootServices");

#endif
