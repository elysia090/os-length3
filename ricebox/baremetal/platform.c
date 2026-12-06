#include "platform.h"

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
void console_init(void) {
    out8(COM1 + 1, 0);       /* interrupts off */
    out8(COM1 + 3, 0x80);   /* access divisor */
    out8(COM1, 1);           /* 115200 baud */
    out8(COM1 + 1, 0);
    out8(COM1 + 3, 3);       /* 8N1 */
    out8(COM1 + 2, 7);       /* FIFOs on, clear */
    out8(COM1 + 4, 3);       /* DTR, RTS */
}
enum result console_put(uint8_t c) {
    for (unsigned n = 0; n < 1000000; ++n) {
        unsigned lsr = in8(COM1 + 5);
        if (lsr == 0xff) return NO_DEVICE;
        if (lsr & 0x20) { out8(COM1,c); return OK; }
    }
    return TIMEOUT;
}
enum result console_get(uint8_t *out) {
    unsigned lsr = in8(COM1 + 5);
    if (lsr == 0xff) return NO_DEVICE;
    if (!(lsr & 1)) return NOT_READY;
    if (lsr & 0x1e) { (void)in8(COM1); return IO_ERROR; }
    *out = in8(COM1);
    return OK;
}

const char *result_name(enum result r) {
    switch (r) {
    case OK: return "ok";
    case NO_DEVICE: return "absent";
    case RANGE: return "range";
    case TIMEOUT: return "timeout";
    case IO_ERROR: return "error";
    case READ_ONLY: return "readonly";
    case NOT_READY: return "not-ready";
    }
    return "unknown";
}

/* Optional, explicit legacy-PC backend. Only secondary-master ATA is touched;
 * never probe the ESP/primary disk. No ATA write command is implemented. */
enum { DATA=0x170, COUNT=0x172, LBA0=0x173, LBA1=0x174, LBA2=0x175,
       DRIVE=0x176, STATUS=0x177, ALT=0x376, LBA28_SECTORS=1u<<28 };
static uint16_t data_word(void) {
    uint16_t word;
    __asm__ volatile("inw %1,%0" : "=a"(word) : "Nd"((uint16_t)DATA));
    return word;
}
static void settle(void) {
    for (int i = 0; i < 4; ++i) (void)in8(ALT);
}
static enum result ready(int data) {
    for (unsigned n = 0; n < 1000000; ++n) {
        unsigned s = in8(STATUS);
        if (s == 0 || s == 0xff) return NO_DEVICE;
        if (s & 0x80) continue;             /* BSY */
        if (s & (0x20 | 0x01)) return IO_ERROR;
        if (data ? !!(s & 0x08) : !(s & 0x08)) return OK;
    }
    return TIMEOUT;
}
enum result storage_probe(uint32_t *sectors) {
    out8(DRIVE,0xa0); settle();
    if (!in8(STATUS) || in8(STATUS) == 0xff) return NO_DEVICE;
    enum result r = ready(0);
    if (r != OK) return r;
    out8(COUNT,0); out8(LBA0,0); out8(LBA1,0); out8(LBA2,0);
    out8(STATUS,0xec); settle();            /* IDENTIFY DEVICE */
    r = ready(1);
    if (r != OK) return r;
    uint16_t id[256];
    for (unsigned i = 0; i < 256; ++i) id[i] = data_word();
    r = ready(0);
    if (r != OK) return r;
    /* This implementation accepts 512-byte logical sectors and LBA28 only. */
    if (!(id[49] & (1u<<9))) return IO_ERROR;
    if ((id[106] & 0xc000u) == 0x4000u && (id[106] & 0x1000u) &&
        (!(id[117] == 256 && id[118] == 0))) return IO_ERROR;
    *sectors = (uint32_t)id[60] | ((uint32_t)id[61] << 16);
    if (*sectors > LBA28_SECTORS) *sectors = LBA28_SECTORS;
    return *sectors ? OK : IO_ERROR;
}
enum result storage_read(uint32_t sectors, uint32_t lba, struct arena a, size_t offset) {
    uint8_t *dest;
    if (lba >= sectors || lba >= LBA28_SECTORS || slice(a,offset,SECTOR,&dest) != OK)
        return RANGE;
    out8(DRIVE,(uint8_t)(0xe0u | (lba >> 24))); settle();
    enum result r = ready(0);
    if (r != OK) return r;
    out8(COUNT,1); out8(LBA0,(uint8_t)lba);
    out8(LBA1,(uint8_t)(lba >> 8)); out8(LBA2,(uint8_t)(lba >> 16));
    out8(STATUS,0x20); settle();            /* READ SECTORS, no DMA */
    r = ready(1);
    if (r != OK) return r;
    uint8_t sector[SECTOR];
    for (unsigned i = 0; i < SECTOR; i += 2) {
        uint16_t w = data_word(); sector[i] = (uint8_t)w; sector[i+1] = (uint8_t)(w >> 8);
    }
    r = ready(0);
    if (r == OK) for (size_t i = 0; i < sizeof sector; ++i) dest[i] = sector[i];
    return r;
}
