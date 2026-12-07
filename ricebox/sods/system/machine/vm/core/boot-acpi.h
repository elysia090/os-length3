#ifndef VM_BOOT_ACPI_H
#define VM_BOOT_ACPI_H
#include <support/types.h>
enum { VM_BOOT_ACPI_ROM = 0xe0000u, VM_BOOT_ACPI_FACS = 0x9f000u };
/* Projects only the one declared virtual block device into erased firmware
 * ROM; it does not describe any host or add a platform service. */
void vm_boot_block_firmware(pl_u8 *, pl_u32);
void vm_boot_block_facs(pl_u8 *);
#endif
