#include "boot-acpi.h"
#include "memory-internal.h"
#include <vm/io.h>

enum { RSDP_BYTES=36, XSDT=64, XSDT_BYTES=44, FADT=128, FADT_BYTES=276, DSDT=512, SDT_HEADER=36 };
/* ASL: Scope(\_SB) { Device(VBLK) {
 *   Name(_HID, "LNRO0005") Name(_UID, Zero)
 *   Name(_CRS, ResourceTemplate () {
 *     Memory32Fixed (ReadWrite, BLOCK_ADDRESS, 0x1000)
 *     IRQNoFlags () {11}
 *   }) } }
 * AML confirmed by IASL and AcpiExec. The only relocated operand is the
 * Memory32Fixed physical base at byte 47 of the body.
 */
static const pl_u8 aml[]={
    0x10u,0x3bu,0x5fu,0x53u,0x42u,0x5fu,0x5bu,0x82u,0x34u,0x56u,0x42u,0x4cu,
    0x4bu,0x08u,0x5fu,0x48u,0x49u,0x44u,0x0du,0x4cu,0x4eu,0x52u,0x4fu,0x30u,
    0x30u,0x30u,0x35u,0x00u,0x08u,0x5fu,0x55u,0x49u,0x44u,0x00u,0x08u,0x5fu,
    0x43u,0x52u,0x53u,0x11u,0x14u,0x0au,0x11u,0x86u,0x09u,0x00u,0x01u,0x00u,
    0x00u,0x00u,0x00u,0x00u,0x10u,0x00u,0x00u,0x22u,0x00u,0x08u,0x79u,0x00u,
};
_Static_assert(DSDT+SDT_HEADER+sizeof aml<=4096u,"one ROM page");

static void label(pl_u8 *out,const char *str,pl_u32 bytes)
{ for(pl_u32 i=0u;i<bytes;++i)out[i]=(pl_u8)str[i]; }

static void check(pl_u8 *out,pl_u32 bytes,pl_u32 at)
{
    pl_u32 total=0u;out[at]=0u;
    for(pl_u32 i=0u;i<bytes;++i)total+=out[i];
    out[at]=(pl_u8)(0u-total);
}

static void table(pl_u8 *out,const char *signature,pl_u32 bytes,pl_u8 revision)
{
    for(pl_u32 i=0u;i<bytes;++i)out[i]=0u;
    label(out,signature,4u);
    vm_memory_store(out+4u,bytes,4u);
    out[8u]=revision;
    label(out+10u,"SODS  ",6u);
    label(out+16u,"VIRTDISK",8u);
    vm_memory_store(out+24u,1u,4u);
    label(out+28u,"SODS",4u);
    vm_memory_store(out+32u,1u,4u);
}

void vm_boot_block_firmware(pl_u8 *page,pl_u32 address)
{
    for(pl_u32 i=0u;i<RSDP_BYTES;++i)page[i]=0u;
    label(page,"RSD PTR ",8u);
    label(page+9u,"SODS  ",6u);
    page[15u]=2u;
    vm_memory_store(page+20u,RSDP_BYTES,4u);
    vm_memory_store(page+24u,VM_BOOT_ACPI_ROM+XSDT,8u);
    check(page,20u,8u);
    check(page,RSDP_BYTES,32u);

    pl_u8 *xsdt=page+XSDT;
    table(xsdt,"XSDT",XSDT_BYTES,1u);
    vm_memory_store(xsdt+SDT_HEADER,VM_BOOT_ACPI_ROM+FADT,8u);
    check(xsdt,XSDT_BYTES,9u);

    pl_u8 *fadt=page+FADT;
    table(fadt,"FACP",FADT_BYTES,6u);
    vm_memory_store(fadt+36u,VM_BOOT_ACPI_FACS,4u);
    vm_memory_store(fadt+40u,VM_BOOT_ACPI_ROM+DSDT,4u);
    vm_memory_store(fadt+46u,9u,2u); // SCI route exists; this platform has no fixed events.
    vm_memory_store(fadt+56u,VM_ACPI_PM_EVT,4u);
    vm_memory_store(fadt+64u,VM_ACPI_PM_CNT,4u);
    fadt[88u]=4u; fadt[89u]=2u; // PM1 event = status/enable, followed by control.
    vm_memory_store(fadt+109u,13u,2u); // Legacy PIC, no i8042/VGA/MSI.
    // Normal ACPI, always in ACPI mode, no fixed buttons or RTC wake.
    // HW_REDUCED would tell the Linux x86 entry to disable our PIC/PIT.
    vm_memory_store(fadt+112u,(1u<<4u)|(1u<<5u)|(1u<<6u),4u);
    fadt[131u]=5u;
    vm_memory_store(fadt+132u,VM_BOOT_ACPI_FACS,8u);
    vm_memory_store(fadt+140u,VM_BOOT_ACPI_ROM+DSDT,8u);
    check(fadt,FADT_BYTES,9u);

    pl_u8 *dsdt=page+DSDT;
    table(dsdt,"DSDT",SDT_HEADER+sizeof aml,2u);
    for(pl_u32 i=0u;i<sizeof aml;++i)dsdt[SDT_HEADER+i]=aml[i];
    vm_memory_store(dsdt+SDT_HEADER+47u,address,4u);
    check(dsdt,SDT_HEADER+sizeof aml,9u);
}

void vm_boot_block_facs(pl_u8 *page)
{
    /* ACPICA owns the writable NVS global lock, never a ROM substitute. */
    label(page,"FACS",4u);
    vm_memory_store(page+4u,64u,4u);
    page[32u]=2u;
}
