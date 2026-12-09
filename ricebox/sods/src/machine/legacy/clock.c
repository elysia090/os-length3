/* Deterministic virtual input clocks, not host cycles. A normal completed
   x86 instruction costs one tick, a nonempty REP one per completed element.
   Translation/linking, IRQ entry itself, and failed instructions cost zero. */
#include "../cpu/core.h"
#include "legacy.h"
unsigned legacy_enabled;
static uint64_t ticks, delivered;
static unsigned prefix, last_cost;
static void elapse(uint64_t n) {
    ticks += n;
    pit_elapse(n);
}
MACHINE_PORT("enableLegacyClock") int enable_legacy_clock(void) {
    if (cpu.booted || legacy_enabled)
        return 0;
    legacy_enabled = 1;
    pic_init();
    pit_init();
    return 1;
}
MACHINE_PORT("clockTicks") uint64_t clock_ticks(void) {
    return ticks;
}
MACHINE_PORT("nextPitEdge") unsigned next_pit_edge(void) {
    return pit_next();
}
MACHINE_PORT("deliveredIrqs") uint64_t delivered_irqs(void) {
    return delivered;
}
static void wake(void) {
    if (cpu.status == CORE_HALT && (cpu.flags & 512) && !cpu.shadow && pic_pending())
        cpu.status = CORE_RUN;
}
MACHINE_PORT("advanceTime") int advance_time(uint64_t n) {
    if (!legacy_enabled || n > UINT64_MAX - ticks)
        return 0;
    elapse(n);
    wake();
    return 1;
}
MACHINE_PORT("setIrqLine") int set_irq_line(unsigned irq, unsigned high) {
    if (!legacy_enabled || irq >= 16 || irq == 0 || irq == 2 || high > 1)
        return 0;
    pic_line(irq, high);
    wake();
    return 1;
}
uint64_t clock_horizon(void) {
    uint64_t n = UINT64_MAX - ticks;
    if (cpu.flags & 512) {
        // A normal eligible IRQ was already accepted by clock_deliver. Only
        // the shadow may leave an older pending wire at a dispatch boundary.
        if (cpu.shadow && pic_pending())
            return n > 1 ? 1 : n;
        unsigned d = pit_next();
        if (d && pic_timer_eligible() && d < n)
            n = d;
    }
    return n;
}
void clock_begin(unsigned ops) {
    prefix = ops - 1;
    last_cost = 1;
}
void clock_sync_prefix(void) {
    if (prefix) {
        elapse(prefix);
        prefix = 0;
    }
}
void clock_finish(int retired) {
    elapse(prefix + (retired ? last_cost : 0));
    prefix = 0;
    wake();
}
unsigned clock_elements(unsigned n) {
    clock_sync_prefix();
    uint64_t limit = clock_horizon();
    return limit < n ? (unsigned)limit : n;
}
void clock_completed_elements(unsigned n) {
    last_cost = n;
}
int clock_deliver(void) {
    if (!(cpu.flags & 512) || cpu.shadow)
        return 0;
    const int vec = pic_take();
    if (vec < 0)
        return 0;
    if (!irq_enter((unsigned)vec))
        delivered++;
    return 1;
}
