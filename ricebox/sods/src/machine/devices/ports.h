#ifndef SODS_MACHINE_DEVICE_PORTS_H
#define SODS_MACHINE_DEVICE_PORTS_H
#include <stdint.h>
enum device_kind { DEVICE_NONE, DEVICE_PAGE, DEVICE_TX, DEVICE_RX, DEVICE_DRAIN };
extern unsigned pages_remaining, uart_enabled;
int device_pages_cover(uint32_t first, uint32_t last, int request);
uint64_t device_issue(unsigned kind, unsigned value);
int device_matches(unsigned kind, uint64_t id, unsigned value);
void device_done(unsigned kind);
int device_page_wait(void);
int uart_port(unsigned write, unsigned port, uint8_t *value);
#endif
