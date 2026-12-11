// CPU waits for at most one physical-page or TX transaction. Independent RX
// credit is real capacity in a one-character receiver, not a guest read.
// A separately tracked shift/drain may span either kind of CPU wait.
#include "ports.h"
#include "../cpu/core.h"
struct receipt {
    uint64_t id;
    unsigned kind, value;
};
static struct receipt waits[3];
static uint64_t last_id;
static struct receipt *slot(unsigned kind) {
    return &waits[kind == DEVICE_RX ? 1 : kind == DEVICE_DRAIN ? 2 : 0];
}
uint64_t device_issue(unsigned kind, unsigned value) {
    struct receipt *r = slot(kind);
    if (r->kind)
        return r->kind == kind && r->value == value ? r->id : 0;
    if (last_id == UINT64_MAX) {
        cpu.status = CORE_DEVICE_LIMIT;
        return 0;
    }
    *r = (struct receipt){++last_id, kind, value};
    return r->id;
}
int device_matches(unsigned kind, uint64_t id, unsigned value) {
    const struct receipt *r = slot(kind);
    return id && r->id == id && r->kind == kind && r->value == value;
}
void device_done(unsigned kind) { *slot(kind) = (struct receipt){0}; }
int device_page_wait(void) { return waits[0].kind == DEVICE_PAGE; }
MACHINE_PORT("deviceKind") unsigned device_kind(void) {
    return waits[0].kind ? waits[0].kind : cpu.status == CORE_TX ? waits[2].kind : 0;
}
MACHINE_PORT("deviceId") uint64_t device_id(void) { return waits[0].kind ? waits[0].id : waits[2].id; }
MACHINE_PORT("deviceValue") unsigned device_value(void) {
    return waits[0].kind ? waits[0].value : waits[2].value;
}
MACHINE_PORT("retireDevices") void retire_devices(void) {
    waits[0] = waits[1] = waits[2] = (struct receipt){0};
    cpu.status = CORE_RETIRED;
}
