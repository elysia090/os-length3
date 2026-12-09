/* A polled/interrupt driven COM1 with 16450-compatible register spacing,
 * one receive character and one transmitted character in flight. The device
 * owner, not a host file descriptor, acknowledges actual wire transfers. */
#include "ports.h"
#include "../cpu/core.h"
#include "../legacy/legacy.h"
unsigned uart_enabled;
static uint8_t divisor[2], lcr, ier, mcr, scratch, rx, rx_full, tx_empty, tx_irq, shifting, holding;
static unsigned reason(void) {
    if ((ier & 1) && rx_full)
        return 4;
    if ((ier & 2) && tx_irq)
        return 2;
    return 1;
}
static void wire(void) {
    if (legacy_enabled)
        legacy_device_line(4, (mcr & 8) && reason() != 1);
}
static uint8_t data_mask(void) { return (uint8_t)((1u << (5 + (lcr & 3))) - 1); }
MACHINE_PORT("enableUart") int enable_uart(void) {
    if (cpu.booted || uart_enabled)
        return 0;
    uart_enabled = tx_empty = 1;
    return 1;
}
int uart_port(unsigned write, unsigned port, uint8_t *v) {
    if (!uart_enabled || port < 0x3f8 || port > 0x3ff)
        return 0;
    const unsigned r = port - 0x3f8;
    if ((lcr & 128) && r < 2) {
        if (write)
            divisor[r] = *v;
        else
            *v = divisor[r];
        return 1;
    }
    if (write) {
        switch (r) {
        case 0:
            if (!tx_empty)
                return 0;
            holding = *v & data_mask();
            if (!shifting && !device_issue(DEVICE_TX, holding))
                return 0;
            tx_empty = tx_irq = 0;
            cpu.status = CORE_TX;
            break;
        case 1:
            if (!((ier) & 2) && (*v & 2) && tx_empty)
                tx_irq = 1;
            ier = *v & 15;
            break;
        case 2:
            break; // No FIFO: writes do not enable one; IIR[7:6] always zero.
        case 3:
            if (*v & 64)
                return 0;
            lcr = *v;
            break; // no break stimulus on this wire
        case 4:
            if (*v & 16)
                return 0;
            mcr = *v & 15;
            break; // external-wire model, no modem loopback
        case 7:
            scratch = *v;
            break;
        default:
            break; // LSR/MSR are read-only
        }
    } else {
        switch (r) {
        case 0:
            *v = rx;
            rx_full = 0;
            break;
        case 1:
            *v = ier;
            break;
        case 2:
            *v = reason();
            if (*v == 2)
                tx_irq = 0;
            break;
        case 3:
            *v = lcr;
            break;
        case 4:
            *v = mcr;
            break;
        case 5:
            *v = (rx_full ? 1 : 0) | (tx_empty ? 0x20 : 0) | (tx_empty && !shifting ? 0x40 : 0);
            break;
        case 6:
            *v = 0;
            break; // no modem lines wired
        case 7:
            *v = scratch;
            break;
        }
    }
    wire();
    return 1;
}
MACHINE_PORT("offerRx") uint64_t offer_rx(void) {
    if (!uart_enabled || rx_full || cpu.status == CORE_RETIRED)
        return 0;
    return device_issue(DEVICE_RX, 1);
}
MACHINE_PORT("receiveByte") int receive_byte(uint64_t id, unsigned value) {
    if (value > 255 || rx_full || !device_matches(DEVICE_RX, id, 1))
        return 0;
    rx = value & data_mask();
    rx_full = 1;
    device_done(DEVICE_RX);
    wire();
    return 1;
}
MACHINE_PORT("acknowledgeTx") int acknowledge_tx(uint64_t id, unsigned value) {
    if (cpu.status != CORE_TX || !device_matches(DEVICE_TX, id, value))
        return 0;
    device_done(DEVICE_TX);
    tx_empty = tx_irq = 1;
    cpu.status = CORE_RUN;
    wire();
    return 1;
}

/* The register and the serial shift stage are distinct. A synchronous sink
 * may acknowledge a fully drained byte directly. An asynchronous wire takes
 * the byte now, returns a unique drain receipt later, and allows one further
 * character to occupy the holding register in between. */
MACHINE_PORT("beginTransmit") uint64_t begin_transmit(uint64_t id, unsigned value) {
    if (cpu.status != CORE_TX || shifting || !device_matches(DEVICE_TX, id, value))
        return 0;
    uint64_t drain = device_issue(DEVICE_DRAIN, value);
    if (!drain)
        return 0;
    device_done(DEVICE_TX);
    tx_empty = tx_irq = shifting = 1;
    cpu.status = CORE_RUN;
    wire();
    return drain;
}
MACHINE_PORT("finishDrain") int finish_drain(uint64_t id, unsigned value) {
    if (!shifting || !device_matches(DEVICE_DRAIN, id, value))
        return 0;
    device_done(DEVICE_DRAIN);
    shifting = 0;
    // A second guest OUT may now be offered on the wire. Never ask the host
    // to transmit it while its predecessor is still physically in flight.
    if (!tx_empty && !device_issue(DEVICE_TX, holding))
        return 0;
    wire();
    return 1;
}
