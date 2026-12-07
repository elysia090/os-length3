#include <assert.h>
#include <stdio.h>
#include "boot.h"

static unsigned maps, exits, stale, short_buffer, bad_stride;
static void *const image = (void *)(uintptr_t)0xabc;
static uint64_t EFIAPI memory_map(size_t *size, void *mem, size_t *key, size_t *stride,
                                  uint32_t *version) {
    ++maps;
    assert(mem && *size == 96);
    *key = 1000 + maps;
    *stride = bad_stride ? 32 : 48;
    *version = 1;
    return short_buffer ? EFI_BUFFER_TOO_SMALL : 0;
}
static uint64_t EFIAPI exit_boot(void *im, size_t key) {
    assert(im == image && key == 1000 + maps && maps == exits + 1);
    ++exits;
    return exits <= stale ? EFI_INVALID_PARAMETER : 0;
}
int main(void) {
    struct boot_services bs = {.get_memory_map = memory_map, .exit_boot_services = exit_boot};
    _Alignas(struct efi_descriptor) uint8_t buffer[96];
    struct handoff h = {0};
    stale = 1;
    assert(!leave_firmware(&bs,image,buffer,sizeof buffer,0x8000,&h));
    assert(maps == 2 && exits == 2 && h.bytes == 96 && h.stride == 48 &&
           h.map == buffer && h.arena_physical == 0x8000 && h.version == 1);
    maps = exits = 0; short_buffer = 1;
    assert(leave_firmware(&bs,image,buffer,sizeof buffer,0x8000,&h) == EFI_BUFFER_TOO_SMALL);
    assert(maps == 1 && exits == 0);
    maps = exits = short_buffer = 0; bad_stride = 1;
    assert(leave_firmware(&bs,image,buffer,sizeof buffer,0x8000,&h) == EFI_DEVICE_ERROR);
    assert(maps == 1 && exits == 0);
    maps = exits = bad_stride = 0; stale = 9;
    assert(leave_firmware(&bs,image,buffer,sizeof buffer,0x8000,&h) == EFI_INVALID_PARAMETER);
    assert(maps == 8 && exits == 8);
    puts("boot map-key, size, stride and retry-limit checks passed");
}
