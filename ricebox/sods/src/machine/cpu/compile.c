// Machine translation: decode a RAM-backed straight-line unit in Wasm, emit
// direct Wasm integer operators and named control/memory calls, link only the
// helpers that the unit uses. The host compiles/instantiates the result.
#include "core.h"
#include "cache.h"
#include "dependencies.h"
#include "../legacy/legacy.h"
#include "../devices/ports.h"
#include "../../wasm.h"

enum { BODY_BYTES = 32768, MODULE_BYTES = 34816, WASM_LOCAL_TEE = 0x22 };
enum helper {
    PORT_RG,
    PORT_WG,
    PORT_PC,
    PORT_RF,
    PORT_FA,
    PORT_MADD,
    PORT_MOR,
    PORT_MAND,
    PORT_MSUB,
    PORT_MXOR,
    PORT_FSUB,
    PORT_FL,
    PORT_LM,
    PORT_SM,
    PORT_STATUS,
    PORT_PUSH,
    PORT_POP,
    PORT_RCR,
    PORT_WCR,
    PORT_SEG,
    PORT_LSEG,
    PORT_TABLE,
    PORT_FAR,
    PORT_RMSR,
    PORT_WMSR,
    PORT_SGS,
    PORT_CPUID,
    PORT_IFLG,
    PORT_DF,
    PORT_MOVS,
    PORT_STOS,
    PORT_HALT,
    PORT_UD,
    PORT_GP,
    PORT_NEAR,
    PORT_RETURN,
    PORT_PRIV,
    PORT_TASK,
    PORT_INVLPG,
    PORT_SYSTEM_CALL,
    PORT_SYSTEM_RETURN,
    PORT_POPF,
    PORT_LEGACY_IO,
    PORT_IRET,
    PORT_NO,
    PORT_N_HELPERS
};
struct fn {
    const char *name, *args, *ret;
};
static const struct fn fn[PORT_N_HELPERS] = {[PORT_RG] = {"readGpr", "i", "l"},
                                             [PORT_WG] = {"writeGpr", "iil", ""},
                                             [PORT_PC] = {"atRip", "l", ""},
                                             [PORT_RF] = {"readFlags", "", "l"},
                                             [PORT_MADD] = {"addMemory", "ilil", "i"},
                                             [PORT_MOR] = {"orMemory", "ilil", "i"},
                                             [PORT_MAND] = {"andMemory", "ilil", "i"},
                                             [PORT_MSUB] = {"subMemory", "ilil", "i"},
                                             [PORT_MXOR] = {"xorMemory", "ilil", "i"},
                                             [PORT_FA] = {"addFlags", "illl", ""},
                                             [PORT_FSUB] = {"subFlags", "illl", ""},
                                             [PORT_FL] = {"logicFlags", "il", ""},
                                             [PORT_LM] = {"loadMem", "ili", "l"},
                                             [PORT_SM] = {"storeMem", "ilil", "i"},
                                             [PORT_STATUS] = {"cpuStatus", "", "i"},
                                             [PORT_PUSH] = {"pushWord", "il", "i"},
                                             [PORT_POP] = {"popWord", "i", "l"},
                                             [PORT_RCR] = {"readCr", "i", "l"},
                                             [PORT_WCR] = {"writeCr", "il", "i"},
                                             [PORT_SEG] = {"segmentValue", "ii", "l"},
                                             [PORT_LSEG] = {"loadSeg", "il", "i"},
                                             [PORT_TABLE] = {"loadTable", "iil", "i"},
                                             [PORT_FAR] = {"farJump", "il", "i"},
                                             [PORT_RMSR] = {"readMsr", "", "i"},
                                             [PORT_WMSR] = {"writeMsr", "", "i"},
                                             [PORT_SGS] = {"swapGs", "", "i"},
                                             [PORT_CPUID] = {"cpuId", "", ""},
                                             [PORT_DF] = {"directionFlag", "i", ""},
                                             [PORT_MOVS] = {"moveString", "iiiil", ""},
                                             [PORT_STOS] = {"storeString", "iiiil", ""},
                                             [PORT_IFLG] = {"interruptFlag", "i", "i"},
                                             [PORT_HALT] = {"haltCpu", "", "i"},
                                             [PORT_UD] = {"raiseUD", "", "i"},
                                             [PORT_GP] = {"raiseGP", "", "i"},
                                             [PORT_RETURN] = {"nearOrFarReturn", "ii", "i"},
                                             [PORT_NEAR] = {"nearJump", "l", "i"},
                                             [PORT_PRIV] = {"needSupervisor", "", "i"},
                                             [PORT_TASK] = {"loadTask", "l", "i"},
                                             [PORT_INVLPG] = {"invlpg", "il", "i"},
                                             [PORT_SYSTEM_CALL] = {"systemCall", "l", "i"},
                                             [PORT_SYSTEM_RETURN] = {"systemReturn", "i", "i"},
                                             [PORT_POPF] = {"popFlags", "i", "i"},
                                             [PORT_LEGACY_IO] = {"legacyPort", "iil", ""},
                                             [PORT_IRET] = {"interruptReturn", "i", "i"},
                                             [PORT_NO] = {"stopUnsupported", "", "i"}};
struct build {
    Writer w;
    uint8_t map[PORT_N_HELPERS], ids[PORT_N_HELPERS], n;
};
static uint8_t body[BODY_BYTES], module[MODULE_BYTES];
static uint64_t compiled_units, decoded_insns;
static void call(struct build *b, unsigned h) {
    if (!b->map[h]) {
        b->ids[b->n] = h;
        b->map[h] = ++b->n;
    }
    byte(&b->w, 0x10);
    uleb(&b->w, b->map[h] - 1);
}
static void check(Writer *w) {
    byte(w, 4);
    byte(w, 0x40);
    byte(w, RETURN);
    byte(w, END);
}
static void pc(struct build *b, uint64_t x) {
    i64(&b->w, x);
    call(b, PORT_PC);
}
static void local(Writer *w, unsigned op, unsigned i) {
    byte(w, op);
    uleb(w, i);
}
static void get(struct build *b, unsigned reg) {
    i32(&b->w, reg);
    call(b, PORT_RG);
}
static void put_local(struct build *b, unsigned reg, unsigned width, unsigned loc) {
    i32(&b->w, reg);
    i32(&b->w, width);
    local(&b->w, LOCAL_GET, loc);
    call(b, PORT_WG);
}
// Specialize the selected predicate during translation. A warm Jcc never
// decodes a CC or computes the other fifteen conditions.
static void condition(struct build *b, unsigned cc) {
    Writer *w = &b->w;
    const unsigned which = cc >> 1;
    call(b, PORT_RF);
    if (which >= 6) {
        local(w, WASM_LOCAL_TEE, 2);
        i64(w, 4);
        byte(w, 0x88); // OF bit 11 -> SF bit 7
        local(w, LOCAL_GET, 2);
        byte(w, I64_XOR);
        i64(w, 128);
        byte(w, I64_AND);
        if (which == 7) {
            local(w, LOCAL_GET, 2);
            i64(w, 64);
            byte(w, I64_AND);
            byte(w, I64_OR);
        }
    } else {
        static const uint16_t bit[] = {2048, 1, 64, 65, 128, 4};
        i64(w, bit[which]);
        byte(w, I64_AND);
    }
    byte(w, I64_EQZ);
    if (!(cc & 1))
        byte(w, 0x45); // i32.eqz after i64.eqz
}
static int near_proved(uint64_t ip) {
    return long_code() ? machine_canonical(ip) : ip <= cpu.seg[CS].limit;
}
// Both short and near encodings feed the same fixed predicate and PORT_PC rules.
static void direct(struct build *b, uint64_t at, uint64_t next, uint64_t dest, int cc) {
    Writer *w = &b->w;
    int proved = near_proved(dest) && (cc < 0 || near_proved(next));
    if (!proved)
        pc(b, at);
    i64(w, dest);
    if (cc >= 0) {
        i64(w, next);
        condition(b, (unsigned)cc);
        byte(w, 0x1b);
    }
    if (proved)
        call(b, PORT_PC);
    else {
        call(b, PORT_NEAR);
        byte(w, 0x1a);
    }
}
static void signature(Writer *w, const char *s) {
    unsigned n = 0;
    while (s[n])
        ++n;
    uleb(w, n);
    for (unsigned i = 0; i < n; i++)
        byte(w, s[i] == 'i' ? W_I32 : W_I64);
}
static unsigned finish(struct build *b) {
    Writer w = {.p = module, .cap = sizeof module};
    const uint8_t header[] = {0, 97, 115, 109, 1, 0, 0, 0};
    write_bytes(&w, header, sizeof header);
    unsigned s = section(&w, 1);
    uleb(&w, b->n + 1);
    byte(&w, 0x60);
    byte(&w, 0);
    byte(&w, 0);
    for (unsigned k = 0; k < b->n; k++) {
        const struct fn *f = &fn[b->ids[k]];
        byte(&w, 0x60);
        signature(&w, f->args);
        signature(&w, f->ret);
    }
    close_size(&w, s);
    s = section(&w, 2);
    uleb(&w, b->n);
    for (unsigned i = 0; i < b->n; i++) {
        name(&w, "cpu");
        name(&w, fn[b->ids[i]].name);
        byte(&w, 0);
        uleb(&w, 1 + i);
    }
    close_size(&w, s);
    s = section(&w, 3);
    byte(&w, 1);
    byte(&w, 0);
    close_size(&w, s);
    s = section(&w, 7);
    byte(&w, 1);
    name(&w, "execute");
    byte(&w, 0);
    uleb(&w, b->n);
    close_size(&w, s);
    s = section(&w, 10);
    byte(&w, 1);
    uleb(&w, b->w.at);
    write_bytes(&w, body, b->w.at);
    close_size(&w, s);
    return w.failed ? 0 : w.at;
}

struct cursor {
    uint64_t off;
    unsigned insn_bytes;
    int invalid;
    uint8_t *p, *start;
    unsigned left;
};
static void refill(struct cursor *c) {
    if (c->start)
        code_consumed((unsigned)(c->p - c->start));
    uint64_t va;
    if (linear_address(CS, c->off, 1, 0, &va))
        return;
    uint64_t pa = va;
    unsigned leaf_shift=0;
    if (cpu.cr0 & CR0_PG) {
        struct resolved r;
        unsigned access = ACCESS_EXEC | (cpl() == 3 ? ACCESS_USER : 0);
        int st = machine_resolve(va, access, &r);
        if (st) {
            (void)mmu_error(machine_report_resolution(st, va, access));
            return;
        }
        pa = r.gpa;
        leaf_shift=r.leaf_shift;
    }
    unsigned n = 4096 - (pa & 4095);
    if (!long_code()) {
        const uint64_t segment_left = (uint64_t)cpu.seg[CS].limit - (uint32_t)c->off + 1;
        if (segment_left < n)
            n = (unsigned)segment_left;
    }
    c->p = machine_ram_span(pa, n);
    if (!c->p) {
        (void)machine_bus_stop();
        return;
    }
    c->start = c->p;
    code_span(c->p, va, leaf_shift);
    c->left = n;
}
static uint64_t take(struct cursor *c, unsigned n) {
    if (c->invalid || cpu.status)
        return 0;
    if (c->insn_bytes + n > 15) {
        c->invalid = 1;
        return 0;
    }
    uint64_t x = 0;
    for (unsigned i = 0; i < n; i++) {
        if (!c->left)
            refill(c);
        if (cpu.status)
            return 0;
        x |= (uint64_t)*c->p++ << (8 * i);
        --c->left;
        c->off = long_code() ? c->off + 1 : (uint32_t)(c->off + 1);
    }
    c->insn_bytes += n;
    return x;
}
enum { NONE = 16, RIP_BASE = 17 };
struct operand {
    unsigned reg, base, index, scale, segment, addr32;
    int mem;
    int64_t disp;
};
struct prefix {
    unsigned rex, rex_seen, op16, addr32, seg, explicit_seg, rep;
};
static struct operand rm(struct cursor *c, struct prefix f, unsigned modrm) {
    unsigned mod = modrm >> 6, r = modrm & 7;
    struct operand x = {.reg = r | ((f.rex & 1) << 3),
                        .base = NONE,
                        .index = NONE,
                        .segment = f.seg,
                        .addr32 = f.addr32,
                        .mem = mod != 3};
    if (mod == 3)
        return x;
    if (r == 4) {
        unsigned sib = take(c, 1);
        x.scale = sib >> 6;
        unsigned ix = (sib >> 3) & 7;
        if (ix != 4 || (f.rex & 2))
            x.index = ix | ((f.rex & 2) << 2);
        r = sib & 7;
        if (mod || r != 5)
            x.base = r | ((f.rex & 1) << 3);
    } else if (!mod && r == 5)
        x.base = long_code() ? RIP_BASE : NONE;
    else
        x.base = r | ((f.rex & 1) << 3);
    if (mod == 1)
        x.disp = (int8_t)take(c, 1);
    else if (mod == 2 || x.base == NONE || x.base == RIP_BASE)
        x.disp = (int32_t)take(c, 4);
    // Only (E/R)SP and (E/R)BP as the actual base choose SS; R12/R13 and an index do not.
    if (!f.explicit_seg && (x.base == 4 || x.base == 5))
        x.segment = SS;
    return x;
}
static void ea(struct build *b, struct operand x, uint64_t next) {
    Writer *w = &b->w;
    if (x.base < 16)
        get(b, x.base);
    else
        i64(w, x.base == RIP_BASE ? next : 0);
    if (x.index < 16) {
        get(b, x.index);
        if (x.scale) {
            i64(w, x.scale);
            byte(w, 0x86);
        }
        byte(w, I64_ADD);
    }
    if (x.disp) {
        i64(w, x.disp);
        byte(w, I64_ADD);
    }
    if (x.addr32)
        narrow(w, 32);
}
static void src(struct build *b, struct operand x, uint64_t next, unsigned width) {
    if (!x.mem) {
        get(b, x.reg);
        narrow(&b->w, width);
        return;
    }
    i32(&b->w, x.segment);
    ea(b, x, next);
    i32(&b->w, width / 8);
    call(b, PORT_LM);
    local(&b->w, LOCAL_SET, 2);
    call(b, PORT_STATUS);
    check(&b->w);
    local(&b->w, LOCAL_GET, 2);
}
static void store(struct build *b, struct operand x, uint64_t next, unsigned width, unsigned loc) {
    if (!x.mem) {
        put_local(b, x.reg, width, loc);
        return;
    }
    i32(&b->w, x.segment);
    ea(b, x, next);
    i32(&b->w, width / 8);
    local(&b->w, LOCAL_GET, loc);
    call(b, PORT_SM);
    check(&b->w);
}
static int unsupported_insn(struct build *b, uint64_t at) {
    pc(b, at);
    call(b, PORT_NO);
    byte(&b->w, 0x1a);
    return 1;
}
static int instruction(struct build *b, struct cursor *c, uint64_t at) {
    Writer *w = &b->w;
    const int mode64 = long_code();
    struct prefix f = {.addr32 = !mode64, .seg = DS};
    unsigned op;
    for (;;) {
        op = take(c, 1);
        if (c->invalid || cpu.status)
            return 1;
        if (op == 0xf3) {
            f.rep = 1;
            f.rex = f.rex_seen = 0;
        } else if (op == 0x66) {
            f.op16 = 1;
            f.rex = f.rex_seen = 0;
        } else if (op == 0x64 || op == 0x65) {
            f.seg = op == 0x64 ? FS : GS;
            f.explicit_seg = 1;
            f.rex = f.rex_seen = 0;
        } else if (op == 0x67) {
            if (!mode64)
                return unsupported_insn(b, at);
            f.addr32 = 1;
            f.rex = f.rex_seen = 0;
        } else if (mode64 && (op & 0xf0) == 0x40) {
            f.rex = op & 15;
            f.rex_seen = 1;
        } else
            break;
    }
    const unsigned width = f.rex & 8 ? 64 : f.op16 ? 16 : 32;
    const int string = op == 0xa4 || op == 0xa5 || op == 0xaa || op == 0xab;
    if (f.rep && !string)
        return unsupported_insn(b, at);
    int terminal = 0;
    if (op >= 0xb8 && op <= 0xbf) {
        const uint64_t imm = take(c, width / 8);
        i32(w, (op & 7) | ((f.rex & 1) << 3));
        i32(w, width);
        i64(w, imm);
        call(b, PORT_WG);
    } else if (string) {
        pc(b, at);
        i32(w, (op & 1) ? width / 8 : 1);
        i32(w, f.addr32);
        i32(w, f.seg);
        i32(w, f.rep);
        i64(w, c->off);
        call(b, (op == 0xa4 || op == 0xa5) ? PORT_MOVS : PORT_STOS);
        return 1;
    } else if (op == 0xfc || op == 0xfd) {
        i32(w, op == 0xfd);
        call(b, PORT_DF);
    } else if (op >= 0xa0 && op <= 0xa3) { // MOV accumulator, moffs or the reverse
        const unsigned size = (op & 1) ? width : 8;
        const uint64_t off = take(c, f.addr32 ? 4 : 8);
        pc(b, at);
        i32(w, f.seg);
        i64(w, off);
        i32(w, size / 8);
        if (op & 2) {
            get(b, 0);
            call(b, PORT_SM);
            check(w);
        } else {
            call(b, PORT_LM);
            local(w, LOCAL_SET, 2);
            call(b, PORT_STATUS);
            check(w);
            put_local(b, 0, size, 2);
        }
        terminal = 1;
    } else if (op == 0x85) {
        const unsigned m = take(c, 1), r = ((m >> 3) & 7) | ((f.rex & 4) << 1);
        const struct operand x = rm(c, f, m);
        if (x.mem)
            pc(b, at);
        // TEST neither stores nor changes a register. Faulting the one
        // full-width source read must leave all flags as they were.
        i32(w, width);
        src(b, x, c->off, width);
        get(b, r);
        byte(w, I64_AND);
        call(b, PORT_FL);
        terminal = legacy_enabled && x.mem;
    } else if (op == 0x8d) {
        unsigned m = take(c, 1), dest = ((m >> 3) & 7) | ((f.rex & 4) << 1);
        struct operand x = rm(c, f, m);
        if (!x.mem) {
            pc(b, at);
            call(b, PORT_UD);
            byte(w, 0x1a);
            return 1;
        }
        // LEA computes the effective offset, never a segment access or a load.
        i32(w, dest);
        i32(w, width);
        ea(b, x, c->off);
        call(b, PORT_WG);
    } else if (op == 0x89 || op == 0x8b || op == 0x8e || op == 0x8c) {
        unsigned m = take(c, 1), reg = ((m >> 3) & 7) | ((f.rex & 4) << 1);
        struct operand x = rm(c, f, m);
        if (x.mem || op == 0x8e)
            pc(b, at);
        if (op == 0x8e) {
            i32(w, reg);
            src(b, x, c->off, 16);
            call(b, PORT_LSEG);
            check(w);
            terminal = 1;
        } else if (op == 0x8c) {
            if (reg >= 6)
                return unsupported_insn(b, at);
            i32(w, reg);
            i32(w, 0);
            call(b, PORT_SEG);
            local(w, LOCAL_SET, 2);
            store(b, x, c->off, x.mem ? 16 : width, 2);
            terminal = x.mem;
        } else if (op == 0x89) {
            get(b, reg);
            local(w, LOCAL_SET, 2);
            store(b, x, c->off, width, 2);
            terminal = x.mem;
        } else {
            src(b, x, c->off, width);
            local(w, LOCAL_SET, 2);
            put_local(b, reg, width, 2);
            terminal = x.mem;
        }
    } else if (op == 0x83 || op == 0x81 || op == 0x0d || op == 0x05 || op == 0x2d || op == 0x3d ||
               op == 0x35 || op == 0x25 || op == 0x31 || op == 0x01 || op == 0x29 || op == 0x39) {
        unsigned m = 0, alu = 0, dst = 0;
        struct operand target = {0};
        uint64_t iv = 0;
        int immediate = 1;
        if (op == 0x83 || op == 0x81) {
            m = take(c, 1);
            alu = (m >> 3) & 7;
            target = rm(c, f, m);
            dst = target.reg;
            if (op == 0x83)
                iv = (int8_t)take(c, 1);
            else if (width == 16)
                iv = take(c, 2);
            else
                iv = (int32_t)take(c, 4);
        } else if (op == 0x31 || op == 0x01 || op == 0x29 || op == 0x39) {
            m = take(c, 1);
            target = rm(c, f, m);
            dst = target.reg;
            alu = (op >> 3) & 7;
            immediate = 0;
        } else {
            alu = (op >> 3) & 7;
            iv = width == 16 ? take(c, 2) : (uint64_t)(int64_t)(int32_t)take(c, 4);
        }
        unsigned operator = alu == 0               ? I64_ADD
                            : alu == 1             ? I64_OR
                            : alu == 4             ? I64_AND
                            : alu == 5 || alu == 7 ? I64_SUB
                            : alu == 6             ? I64_XOR
                                                   : 0;
        if (!operator)
            return unsupported_insn(b, at);
        if (target.mem && alu != 7) {
            const unsigned operation = alu == 0   ? PORT_MADD
                                       : alu == 1 ? PORT_MOR
                                       : alu == 4 ? PORT_MAND
                                       : alu == 5 ? PORT_MSUB
                                                  : PORT_MXOR;
            pc(b, at);
            i32(w, target.segment);
            ea(b, target, c->off);
            i32(w, width);
            if (immediate)
                i64(w, iv);
            else
                get(b, ((m >> 3) & 7) | ((f.rex & 4) << 1));
            call(b, operation);
            check(w);
            pc(b, c->off);
            return 1;
        }
        if (target.mem) {
            pc(b, at);
            src(b, target, c->off, width);
            terminal = 1;
        } else {
            get(b, dst);
            narrow(w, width);
        }
        local(w, LOCAL_SET, 0);
        if (immediate)
            i64(w, iv);
        else
            get(b, ((m >> 3) & 7) | ((f.rex & 4) << 1));
        narrow(w, width);
        local(w, LOCAL_SET, 1);
        local(w, LOCAL_GET, 0);
        local(w, LOCAL_GET, 1);
        byte(w, operator);
        narrow(w, width);
        local(w, LOCAL_SET, 2);
        i32(w, width);
        if (alu == 0 || alu == 5 || alu == 7) {
            local(w, LOCAL_GET, 0);
            local(w, LOCAL_GET, 1);
            local(w, LOCAL_GET, 2);
            call(b, alu == 0 ? PORT_FA : PORT_FSUB);
        } else {
            local(w, LOCAL_GET, 2);
            call(b, PORT_FL);
        }
        if (alu != 7)
            put_local(b, dst, width, 2);
    } else if (op == 0x90) {
        if (f.rex & 1)
            return unsupported_insn(b, at);
    } else if (op == 0xfa || op == 0xfb) {
        pc(b, at);
        i32(w, op == 0xfb);
        call(b, PORT_IFLG);
        check(w);
        terminal = legacy_enabled || op == 0xfb;
    } else if (op == 0x9c || (op >= 0x50 && op <= 0x57)) {
        const unsigned n = f.op16 ? 2 : mode64 ? 8 : 4;
        pc(b, at);
        i32(w, n);
        if (op == 0x9c) {
            call(b, PORT_RF);
            if (legacy_enabled) {
                i64(w, ~UINT64_C(0x30000));
                byte(w, I64_AND);
            }
        } else
            get(b, (op & 7) | ((f.rex & 1) << 3));
        call(b, PORT_PUSH);
        check(w);
        terminal = 1;
    } else if (op == 0x9d) {
        pc(b, at);
        i32(w, f.op16 ? 2 : mode64 ? 8 : 4);
        call(b, PORT_POPF);
        check(w);
        terminal = 1;
    } else if (op >= 0x58 && op <= 0x5f) {
        const unsigned n = f.op16 ? 2 : mode64 ? 8 : 4;
        pc(b, at);
        i32(w, n);
        call(b, PORT_POP);
        local(w, LOCAL_SET, 2);
        call(b, PORT_STATUS);
        check(w);
        put_local(b, (op & 7) | ((f.rex & 1) << 3), 8 * n, 2);
        terminal = 1;
    } else if (op == 0xe8) {
        if (mode64 && f.op16)
            return unsupported_insn(b, at);
        int64_t displacement = f.op16 ? (int16_t)take(c, 2) : (int32_t)take(c, 4);
        uint64_t dest = mode64   ? c->off + displacement
                        : f.op16 ? (uint16_t)(c->off + displacement)
                                 : (uint32_t)(c->off + displacement);
        if (!near_proved(dest))
            return unsupported_insn(b, at); // nonflat limits/noncanonical target not admitted for CALL
        pc(b, at);
        i32(w, mode64 ? 8 : f.op16 ? 2 : 4);
        i64(w, c->off);
        call(b, PORT_PUSH);
        check(w);
        pc(b, dest);
        return 1;
    } else if (op == 0x68 || op == 0x6a) {
        uint64_t v = op == 0x6a ? (uint64_t)(int64_t)(int8_t)take(c, 1)
                     : f.op16   ? take(c, 2)
                                : (uint64_t)(int64_t)(int32_t)take(c, 4);
        pc(b, at);
        i32(w, f.op16 ? 2 : mode64 ? 8 : 4);
        i64(w, v);
        call(b, PORT_PUSH);
        check(w);
        terminal = 1;
    } else if (op == 0xc3 || op == 0xcb) {
        if ((op == 0xcb && mode64) || (f.op16 && (mode64 || op == 0xcb)))
            return unsupported_insn(b, at);
        pc(b, at);
        i32(w, f.op16 ? 2 : mode64 ? 8 : 4);
        i32(w, op == 0xcb);
        call(b, PORT_RETURN);
        byte(w, 0x1a);
        return 1;
    } else if (op == 0xea) {
        if (mode64 || f.op16)
            return unsupported_insn(b, at);
        uint64_t dst = take(c, 4);
        unsigned sel = take(c, 2);
        pc(b, at);
        i32(w, sel);
        i64(w, dst);
        call(b, PORT_FAR);
        byte(w, 0x1a);
        return 1;
    } else if (op == 0xff) {
        unsigned m = take(c, 1);
        struct operand x = rm(c, f, m);
        if (((m >> 3) & 7) != 4 || f.op16)
            return unsupported_insn(b, at);
        pc(b, at);
        src(b, x, c->off, mode64 ? 64 : 32);
        call(b, PORT_NEAR);
        byte(w, 0x1a);
        return 1;
    } else if ((legacy_enabled || uart_enabled) && (op == 0xe4 || op == 0xe6 || op == 0xec || op == 0xee)) {
        pc(b, at);
        i32(w, !!(op & 2));
        if (op & 8) {
            get(b, 2);
            byte(w, 0xa7);
            i32(w, 65535);
            byte(w, 0x71);
        } else
            i32(w, (unsigned)take(c, 1));
        i64(w, c->off);
        call(b, PORT_LEGACY_IO);
        return 1;
    } else if (legacy_enabled && op == 0xcf) {
        if (f.op16 || (mode64 && !(f.rex & 8)))
            return unsupported_insn(b, at);
        pc(b, at);
        i32(w, mode64 ? 8 : 4);
        call(b, PORT_IRET);
        byte(w, 0x1a);
        return 1;
    } else if (op == 0xf4) {
        pc(b, at);
        call(b, PORT_HALT);
        check(w);
        terminal = 1;
    } else if (op == 0xe9 || op == 0xeb || (op >= 0x70 && op <= 0x7f)) {
        int short_form = op != 0xe9;
        if (!short_form && f.op16 && mode64)
            return unsupported_insn(b, at);
        int64_t d = short_form ? (int8_t)take(c, 1)
                    : f.op16   ? (int16_t)take(c, 2)
                               : (int32_t)take(c, 4);
        uint64_t dest = mode64 ? c->off + d : f.op16 ? (uint16_t)(c->off + d) : (uint32_t)(c->off + d);
        direct(b, at, c->off, dest, op >= 0x70 && op <= 0x7f ? (int)(op & 15) : -1);
        return 1;
    } else if (op == 0x0f) {
        unsigned op2 = take(c, 1);
        if (op2 >= 0x80 && op2 <= 0x8f) {
            if (f.op16 && mode64)
                return unsupported_insn(b, at);
            int64_t disp = f.op16 ? (int16_t)take(c, 2) : (int32_t)take(c, 4);
            uint64_t dest = mode64   ? c->off + disp
                            : f.op16 ? (uint16_t)(c->off + disp)
                                     : (uint32_t)(c->off + disp);
            direct(b, at, c->off, dest, op2 & 15);
            return 1;
        } else if (op2 == 0x05 || op2 == 0x07) {
            pc(b, at);
            if (op2 == 0x05) {
                i64(w, c->off);
                call(b, PORT_SYSTEM_CALL);
            } else {
                i32(w, !!(f.rex & 8));
                call(b, PORT_SYSTEM_RETURN);
            }
            byte(w, 0x1a);
            return 1;
        } else if (op2 == 0x20 || op2 == 0x22) {
            pc(b, at);
            unsigned m = take(c, 1), id = ((m >> 3) & 7) | ((f.rex & 4) << 1),
                     g = (m & 7) | ((f.rex & 1) << 3);
            if ((m >> 6) != 3)
                return unsupported_insn(b, at);
            i32(w, id);
            if (op2 == 0x22) {
                get(b, g);
                call(b, PORT_WCR);
                check(w);
                terminal = 1;
            } else {
                call(b, PORT_RCR);
                local(w, LOCAL_SET, 2);
                call(b, PORT_STATUS);
                check(w);
                put_local(b, g, mode64 ? 64 : 32, 2);
                terminal = legacy_enabled; // privilege or unsupported CR can stop before retirement
            }
        } else if (op2 == 0x00) {
            pc(b, at);
            unsigned m = take(c, 1);
            struct operand x = rm(c, f, m);
            if (((m >> 3) & 7) != 3)
                return unsupported_insn(b, at); // LTR r/m16
            // Privilege must be decided before reading a privilege-only operand.
            call(b, PORT_PRIV);
            check(w);
            src(b, x, c->off, 16);
            call(b, PORT_TASK);
            check(w);
            terminal = 1;
        } else if (op2 == 0x01) {
            pc(b, at);
            unsigned m = take(c, 1);
            if (m == 0xf8) {
                call(b, PORT_SGS);
                check(w);
                terminal = 1;
            } else {
                unsigned sub = (m >> 3) & 7;
                struct operand x = rm(c, f, m);
                if (!x.mem || (sub != 2 && sub != 3 && sub != 7) || f.op16)
                    return unsupported_insn(b, at);
                if (sub != 7)
                    i32(w, sub == 3);
                i32(w, x.segment);
                ea(b, x, c->off);
                call(b, sub == 7 ? PORT_INVLPG : PORT_TABLE);
                check(w);
                terminal = 1;
            }
        } else if (op2 == 0x30 || op2 == 0x32) {
            pc(b, at);
            call(b, op2 == 0x30 ? PORT_WMSR : PORT_RMSR);
            check(w);
            terminal = legacy_enabled || op2 == 0x30; // RDMSR may also fault
        } else if (op2 == 0xa2)
            call(b, PORT_CPUID);
        else if (op2 == 0x0b) {
            pc(b, at);
            call(b, PORT_UD);
            byte(w, 0x1a);
            return 1;
        } else if (op2 == 0xb7 || op2 == 0xb6) {
            unsigned m = take(c, 1);
            struct operand x = rm(c, f, m);
            if (x.mem)
                pc(b, at);
            if (op2 == 0xb6 && !x.mem && !f.rex_seen && x.reg >= 4) {
                get(b, x.reg - 4);
                i64(w, 8);
                byte(w, 0x88);
                narrow(w, 8);
            } else
                src(b, x, c->off, op2 == 0xb7 ? 16 : 8);
            local(w, LOCAL_SET, 2);
            put_local(b, ((m >> 3) & 7) | ((f.rex & 4) << 1), width, 2);
            terminal = x.mem;
        } else
            return unsupported_insn(b, at);
    } else
        return unsupported_insn(b, at);
    if (terminal)
        pc(b, c->off);
    return terminal;
}
MACHINE_PORT("compileUnit") unsigned compile_unit(void) {
    if (!cpu.booted || cpu.status)
        return 0;
    begin_unit(cpu.rip, cpu.context);
    struct cursor c = {.off = cpu.rip};
    struct build b = {.w = {.p = body, .cap = BODY_BYTES}};
    byte(&b.w, 1);
    byte(&b.w, 3);
    byte(&b.w, W_I64);
    // The successor of STI / MOV SS must publish the exact next boundary.
    const unsigned max_ops = cpu.shadow || (legacy_enabled && clock_horizon() < MAX_OPS) ? 1 : MAX_OPS;
    unsigned ops = 0;
    int deadline_cut = 0;
    for (unsigned i = 0; i < max_ops; i++) {
        uint64_t at = c.off;
        c.insn_bytes = 0;
        c.invalid = 0;
        if (i && c.left < 15) {
            pc(&b, at);
            break;
        } // never prefetch a later unretired page
        unsigned save = b.w.at, used = b.n;
        int terminal = instruction(&b, &c, at);
        if (cpu.status) {
            code_forget(CODE_PENDING);
            return 0;
        }
        if (c.invalid) {
            b.w.at = save;
            while (b.n > used)
                b.map[b.ids[--b.n]] = 0;
            pc(&b, at);
            call(&b, PORT_GP);
            byte(&b.w, 0x1a);
            terminal = 1;
        }
        ++ops;
        decoded_insns++;
        if (terminal)
            break;
        if (i + 1 == max_ops) {
            pc(&b, c.off);
            deadline_cut = !cpu.shadow && max_ops < MAX_OPS;
        }
    }
    if (c.start)
        code_consumed((unsigned)(c.p - c.start));
    byte(&b.w, END);
    if (b.w.failed) {
        unsupported();
        code_forget(CODE_PENDING);
        return 0;
    }
    unsigned n = finish(&b);
    if (!n) {
        unsupported();
        code_forget(CODE_PENDING);
        return 0;
    }
    set_unit_ops(ops, deadline_cut);
    compiled_units++;
    return n;
}
MACHINE_PORT("unitAddress") unsigned unit_address(void) {
    return (unsigned)(uintptr_t)module;
}
MACHINE_PORT("unitsEmitted") uint64_t units_emitted(void) {
    return compiled_units;
}
MACHINE_PORT("instructionsDecoded") uint64_t insns_decoded(void) {
    return decoded_insns;
}
