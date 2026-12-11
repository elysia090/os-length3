/* The legacy PIC presents only a vector. Gate and descriptor reads, task-stack
   selection, interrupt entry, and the inverse IRET all belong to this CPU. */
#include "core.h"
#include "../legacy/legacy.h"
#include "../devices/ports.h"

static int access_desc(uint16_t sel, struct segment *s) {
    if (!(s->attr & 1)) {
        if (system_write(cpu.gdt.base + (sel & ~7u) + 5, 1, (uint8_t)s->attr | 1))
            return 1;
        s->attr |= 1;
    }
    return 0;
}
static int target_code(uint16_t sel, struct segment *s, unsigned external, int entering) {
    const unsigned index = sel & ~3u;
    if (descriptor_read(sel, s)) {
        if (external && cpu.vector == 13)
            cpu.error |= 1;
        return 1;
    }
    const unsigned a = s->attr, level = (a >> 5) & 3;
    if ((a & 0x18) != 0x18)
        return fail(13, index | external);
    if (a & 4)
        return unsupported(); // no conforming-code transitions
    if (entering ? level > cpl() : ((sel & 3) < cpl() || (sel & 3) != level))
        return fail(13, index | external);
    if (!(a & 128))
        return fail(11, index | external);
    const int ia32e = !!(cpu.efer & EFER_LMA);
    const unsigned mode = a & 0x6000;
    if (ia32e && entering) {
        // Even when interrupted CS.L=0, an IA-32e gate must target 64-bit code.
        if (mode != 0x2000)
            return fail(13, index | external);
    } else if (mode != 0x4000 && !(long_code() && !entering && mode == 0x2000)) {
        return unsupported(); // 16-bit code and unsupported return modes
    }
    if (level != cpl() && (!ia32e || (level != 0 && level != 3)))
        return unsupported();
    s->selector = (sel & ~3u) | level;
    return 0;
}
static int return_stack(uint16_t sel, unsigned level, struct segment *s) {
    const unsigned index = sel & ~3u;
    if (!index) {
        if (level == 3 || (sel & 3) != level)
            return fail(13, index);
        *s = (struct segment){.selector = sel};
        return 0;
    }
    if (descriptor_read(sel, s))
        return 1;
    const unsigned a = s->attr;
    if ((sel & 3) != level || ((a >> 5) & 3) != level || (a & 0x1a) != 0x12)
        return fail(13, index);
    if (!(a & 128))
        return fail(12, index);
    return access_desc(sel, s);
}
static int enter_push(uint64_t *sp, unsigned n, uint64_t value, unsigned new_level) {
    const uint64_t pos = n == 8 ? *sp - n : (uint32_t)(*sp - n);
    uint64_t va = pos;
    if (n == 8) {
        // A 64-bit gate pushes on a flat 64-bit stack, not through the
        // interrupted compatibility-mode SS base or its 32-bit limit.
        if (!machine_canonical(pos) || !machine_canonical(pos + n - 1))
            return fail(12, 0);
    } else if (linear_address(SS, pos, n, 1, &va))
        return 1;
    if (new_level < cpl()) {
        /* The outer context still owns all CPU registers until the assembled
           frame is ready. Its U/S access bit must not leak into the new stack. */
        if (system_write(va, n, value))
            return 1;
    } else if (mem_write(va, n, value, SS))
        return 1;
    *sp = pos;
    return 0;
}
static int frame_word(uint64_t sp, unsigned n, uint64_t *value) {
    uint64_t va;
    if (linear_address(SS, sp, n, 0, &va))
        return 1;
    *value = mem_read(va, n, SS);
    return !!cpu.status;
}
// An interrupt acknowledges its PIC vector once. An external backing-page
// wait is not an x86 exception: retain the resolved target and exactly the
// uncommitted suffix of its (at most six word) entry frame.
static struct {
    struct segment cs;
    uint64_t sp, dst, word[6];
    unsigned width, level, type, count, next;
} entry_frame;
static int finish_frame(void) {
    while (entry_frame.next < entry_frame.count) {
        if (enter_push(&entry_frame.sp, entry_frame.width, entry_frame.word[entry_frame.next],
                       entry_frame.level)) {
            if (!device_page_wait())
                entry_frame.count = 0;
            return 1;
        }
        ++entry_frame.next;
    }
    if (entry_frame.level < cpl())
        cpu.seg[SS] = (struct segment){.selector = entry_frame.level};
    cpu.seg[CS] = entry_frame.cs;
    cpu.gpr[4] = entry_frame.sp;
    cpu.rip = entry_frame.dst;
    cpu.flags &= ~(UINT64_C(0x34100) | (entry_frame.type == 14 ? UINT64_C(512) : 0));
    cpu.shadow = cpu.next_shadow = cpu.partial_rep = 0;
    entry_frame.count = 0;
    return 0;
}
static int enter_gate(unsigned vector, int irq, int has_error, unsigned error) {
    if (entry_frame.count)
        return finish_frame();
    // Both a hardware IRQ and an exception being delivered are external
    // causes for selector errors during delivery (not software INT n).
    const unsigned external = 1;
    const unsigned wide = !!(cpu.efer & EFER_LMA), n = wide ? 8 : 4, index = vector * (wide ? 16 : 8),
                   iderr = vector * 8 + 2 + external;
    if (index + (wide ? 15u : 7u) > cpu.idt.limit)
        return fail(13, iderr);
    const uint64_t gate = system_read(cpu.idt.base + index, 8);
    if (cpu.status)
        return 1;
    const unsigned a = (unsigned)(gate >> 40) & 255, type = a & 31, stack_index = (gate >> 32) & 7;
    if (type != 14 && type != 15)
        return fail(13, iderr);
    if (!(a & 128))
        return fail(11, iderr);
    uint64_t dst = (gate & 65535) | ((gate >> 32) & UINT64_C(0xffff0000));
    if (wide) {
        if ((gate >> 35) & 31)
            return fail(13, iderr);
        const uint64_t high = system_read(cpu.idt.base + index + 8, 8);
        if (cpu.status)
            return 1;
        if (high >> 32)
            return fail(13, iderr);
        dst |= high << 32;
    } else if ((gate >> 32) & 255)
        return unsupported();
    struct segment cs;
    const uint16_t selector = (uint16_t)(gate >> 16);
    if (target_code(selector, &cs, external, 1))
        return 1;
    if (wide ? !machine_canonical(dst) : dst > cs.limit)
        return fail(13, 0);
    const unsigned level = cs.selector & 3;
    const uint64_t old = cpu.gpr[4];
    uint64_t sp = wide ? old : (uint32_t)old;
    if (wide && (stack_index || level < cpl())) {
        const unsigned field = stack_index ? 36 + 8 * (stack_index - 1) : 4 + 8 * level;
        if (!(cpu.tr.attr & 128) || field + 7 > cpu.tr.limit)
            return fail(10, (cpu.tr.selector & ~3u) | external);
        sp = system_read(cpu.tr.base + field, 8);
        if (cpu.status)
            return 1;
        if (!machine_canonical(sp))
            return fail(12, 0);
    }
    if (wide)
        sp &= ~UINT64_C(15);
    if (access_desc(selector, &cs))
        return 1;
    // Snapshot the source registers before the first guest-memory commit.
    entry_frame.cs = cs;
    entry_frame.sp = sp;
    entry_frame.dst = dst;
    entry_frame.width = n;
    entry_frame.level = level;
    entry_frame.type = type;
    entry_frame.next = 0;
    unsigned i = 0;
    if (wide) {
        entry_frame.word[i++] = cpu.seg[SS].selector;
        entry_frame.word[i++] = old;
    }
    // The saved flags carry RF for these faults and for an IRQ inside REP.
    entry_frame.word[i++] = cpu.flags | ((!irq || cpu.partial_rep) ? UINT64_C(0x10000) : 0);
    entry_frame.word[i++] = cpu.seg[CS].selector;
    entry_frame.word[i++] = cpu.rip;
    if (has_error)
        entry_frame.word[i++] = error;
    entry_frame.count = i;
    return finish_frame();
}
int irq_enter(unsigned vector) { return enter_gate(vector, 1, 0, 0); }
// Only precise architectural faults enter guest IDT gates. Unsupported
// instructions, unowned buses, host waits and invalid delivery paths do not
// become made-up guest exceptions. No handler address is provided by JS.
MACHINE_PORT("deliverLinuxFault") int deliver_linux_fault(void) {
    if (!cpu.kernel_entry || cpu.status != CORE_FAULT)
        return 0;
    unsigned v = cpu.vector, e = cpu.error;
    if (v != 6 && v != 10 && v != 11 && v != 12 && v != 13 && v != 14)
        return 0;
    cpu.status = CORE_RUN;
    if (enter_gate(v, 0, v != 6, e)) {
        if (cpu.status == CORE_FAULT)
            cpu.status = CORE_ENTRY;
        return 0;
    }
    cpu.vector = cpu.error = 0;
    return 1;
}
MACHINE_PORT("interruptReturn") int interrupt_return(unsigned n) {
    if (!legacy_enabled || n != (long_code() ? 8u : 4u))
        return unsupported();
    const unsigned before = cpl();
    uint64_t sp = cpu.gpr[4], ip, cs, flags, oldsp = 0, ss = 0;
    if (frame_word(sp, n, &ip) || frame_word(sp + n, n, &cs) || frame_word(sp + 2 * n, n, &flags))
        return 1;
    if (!flags_supported(flags) || (flags & 0x24000))
        return unsupported();
    const unsigned level = cs & 3;
    struct segment d, sd;
    if (target_code((uint16_t)cs, &d, 0, 0))
        return 1;
    if ((d.attr & 0x2000) ? !machine_canonical(ip) : ip > d.limit)
        return fail(13, 0);
    if (long_code()) {
        if (frame_word(sp + 3 * n, n, &oldsp) || frame_word(sp + 4 * n, n, &ss))
            return 1;
        if (return_stack((uint16_t)ss, level, &sd))
            return 1;
        if (!machine_canonical(oldsp))
            return fail(12, 0);
    } else
        oldsp = (uint32_t)(sp + 3 * n);
    if (access_desc((uint16_t)cs, &d))
        return 1;
    uint64_t allowed = UINT64_C(0x254dd5);
    if (!before)
        allowed |= 0x3000;
    if (before <= ((cpu.flags >> 12) & 3))
        allowed |= 512;
    cpu.flags = (cpu.flags & ~allowed) | (flags & allowed) | 2;
    if (long_code())
        cpu.seg[SS] = sd;
    if (level > before)
        for (unsigned i = 0; i < 6; i++) {
            if (i == CS || i == SS)
                continue;
            const unsigned a = cpu.seg[i].attr;
            if ((a & 0x10) && ((a & 0xc) != 0xc) && ((a >> 5) & 3) < level)
                cpu.seg[i] = (struct segment){0};
        }
    cpu.gpr[4] = oldsp;
    cpu.seg[CS] = d;
    cpu.rip = ip;
    return 0;
}
