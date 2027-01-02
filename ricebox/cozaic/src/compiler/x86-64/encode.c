#include "encode.h"
#include "known.h"
#include "../statement.h"
#include "../token.h"

Buf code;
Rel rel[LIM_RELOC];
U32 nr, local_tail;
int reachable;

void write32(U8 *p, U32 x) {
    p[0] = (U8)x;
    p[1] = (U8)(x >> 8);
    p[2] = (U8)(x >> 16);
    p[3] = (U8)(x >> 24);
}
U32 read32(const U8 *p) { return (U32)p[0] | (U32)p[1] << 8 | (U32)p[2] << 16 | (U32)p[3] << 24; }
static U8 *reserve(Buf *b, U32 count) {
    static U8 discarded[8];
    if (b->cap - b->n < count) {
        fail(0, "module exceeds output capacity");
        return discarded;
    }
    b->n += count;
    return b->p + b->n - count;
}
void le16(Buf *b, U32 word) {
    U8 *p = reserve(b, 2);
    p[0] = (U8)word;
    p[1] = (U8)(word >> 8);
}
void le32(Buf *b, U32 word) { write32(reserve(b, 4), word); }
void le64(Buf *b, U64 word) {
    U8 *p = reserve(b, 8);
    write32(p, (U32)word);
    write32(p + 4, (U32)(word >> 32));
}
void align(Buf *b, U32 alignment) {
    const U32 padding = (0u - b->n) & (alignment - 1u), available = b->cap - b->n;
    const U32 fill = padding < available ? padding : available;
    HOST_FILL(b->p + b->n, 0, fill);
    b->n += fill;
    if (fill != padding) fail(0, "module exceeds output capacity");
}
void relocation(U32 kind, U32 index, U32 addend) {
    if (nr >= local_tail) {
        fail(tok[pos].offset, "text relocation capacity exceeded");
        return;
    }
    const Rel row = {.address = code.n, .kind = kind, .index = index};
    if (kind == REF_LOCAL_CALL)
        rel[--local_tail] = row;
    else
        rel[nr++] = row;
    le32(&code, addend);
}

/* Everything whose size or distance is settled when the function ends,
 * in ascending address: jumps, fields that hold a distance, and bytes
 * that turn out to be unnecessary. */
enum { LIM_FIXUPS = LIM_LABELS * 2 };
enum FixupKind { FIX_JUMP, FIX_BRANCH, FIX_FIELD, FIX_OPTIONAL };
enum FixupSize { SIZE_FULL, SIZE_SHORT, SIZE_NONE, SIZE_RETURN };
typedef struct {
    U32 start, label : 24, kind : 4, size : 3,
        reached : 1; /* label is the length of optional bytes */
} Fixup;
static Fixup fixups[LIM_FIXUPS];
static U8 label_used[LIM_LABELS];
static U32 nfixups, label_at[LIM_LABELS], nlabels_used, first_relocation, last_call;
typedef struct {
    U64 bits;
    U32 label;
} PoolConstant;
enum { LIM_POOL = 1024 };
static PoolConstant pool[LIM_POOL];
static U32 npool;

U32 make_label(void) {
    if (nlabels_used + 1u >= LIM_LABELS) {
        fail(tok[pos].offset, "too many branches in one function");
        return 0;
    }
    label_used[++nlabels_used] = 0;
    known_new_label(nlabels_used);
    return nlabels_used;
}
/* Code after a jump runs only if something reaches a label there. */
void bind_label(U32 label) {
    known_at_label(label, reachable);
    label_at[label] = code.n;
    if (label_used[label]) reachable = 1;
}
void bind_backward_label(U32 label) {
    known_at_unknown_label(label);
    forget_known();
    label_at[label] = code.n;
    reachable = 1;
}
static U32 fixup(enum FixupKind kind, U32 label, U32 start) {
    if (nfixups == LIM_FIXUPS) {
        fail(tok[pos].offset, "too many branches in one function");
        return 0;
    }
    fixups[nfixups] = (Fixup){.start = start, .label = label, .kind = kind};
    if (kind != FIX_OPTIONAL) label_used[label] = 1;
    return nfixups++;
}
void jump(U32 label) {
    if (!reachable) return;
    known_at_jump(label);
    fixup(FIX_JUMP, label, code.n);
    put(&code, 0xe9);
    le32(&code, 0);
    reachable = 0;
}
void jump_if(enum Condition cc, U32 label) {
    known_at_jump(label);
    fixup(FIX_BRANCH, label, code.n);
    put(&code, 0x0f);
    put(&code, 0x80u + cc);
    le32(&code, 0);
}
static void distance_field(U32 label, U32 addend) {
    known_at_unknown_label(label);
    fixup(FIX_FIELD, label, code.n);
    le32(&code, addend);
}
U32 optional_bytes(U32 count) { return fixup(FIX_OPTIONAL, count, code.n); }
void drop_optional(U32 id) { fixups[id].size = SIZE_NONE; }
/* The entry holds the distance from the start of the table. */
void table_entry(U32 label, U32 index) { distance_field(label, 4u * index + 4u); }
Place pool_constant(U64 bits) {
    U32 i = 0;
    while (i < npool && pool[i].bits != bits) i++;
    if (i == npool) {
        if (npool == LIM_POOL) {
            fail(tok[pos].offset, "too many floating constants in one function");
            i = 0;
        } else
            pool[npool++] = (PoolConstant){bits, make_label()};
    }
    return (Place){.memory = {.base = NO_REGISTER,
                              .index = NO_REGISTER,
                              .reference = REF_LABEL,
                              .symbol = pool[i].label}};
}
void begin_text(U32 labels) {
    const U32 padding = (0u - code.n) & 15u;
    if (code.cap - code.n >= padding) HOST_FILL(code.p + code.n, 0xcc, padding);
    code.n += padding;
    if (code.n > code.cap) {
        code.n = code.cap;
        fail(0, "module exceeds output capacity");
    }
    nlabels_used = labels;
    for (U32 i = 0; i <= labels; i++) {
        label_used[i] = 0;
        known_new_label(i);
    }
    begin_known();
    nfixups = npool = 0;
    first_relocation = nr;
    last_call = local_tail;
    reachable = 1;
}

static U32 full_length(const Fixup *f) {
    static const U8 length[] = {5, 6, 4};
    return f->kind == FIX_OPTIONAL ? f->label : length[f->kind];
}
static U32 final_length(const Fixup *f) {
    return f->size == SIZE_FULL    ? full_length(f)
           : f->size == SIZE_SHORT ? 2u
                                   : f->size == SIZE_RETURN;
}
static U32 saving(const Fixup *f) { return full_length(f) - final_length(f); }
/* The first fixup at or after an address. */
static U32 first_fixup(U32 address) {
    U32 low = 0, high = nfixups;
    while (low < high) {
        const U32 mid = (low + high) / 2u;
        if (fixups[mid].start < address)
            low = mid + 1u;
        else
            high = mid;
    }
    return low;
}
/* Bytes saved before each fixup, and before any address. */
static U32 saved[LIM_FIXUPS + 1];
static void sum_savings(void) {
    saved[0] = 0;
    for (U32 i = 0; i < nfixups; i++) saved[i + 1u] = saved[i] + saving(fixups + i);
}
static U32 moved(U32 address) { return address - saved[first_fixup(address)]; }
/* The jump that starts at an address, if any. */
static U32 jump_at(U32 address) {
    const U32 i = first_fixup(address);
    return i < nfixups && fixups[i].start == address && fixups[i].kind == FIX_JUMP ? i : nfixups;
}
/* A branch over a jump becomes the opposite branch to its target. */
static void invert_branches(void) {
    for (U32 i = 0; i + 1u < nfixups; i++) {
        Fixup *f = fixups + i, *over = f + 1;
        if (f->kind != FIX_BRANCH || over->kind != FIX_JUMP || over->reached ||
            over->size == SIZE_NONE || f->start + 6u != over->start ||
            label_at[f->label] != over->start + 5u)
            continue;
        code.p[f->start + 1u] ^= 1u;
        f->label = over->label;
        over->size = SIZE_NONE;
    }
}
/* A jump to a bare return is a return itself. */
static void return_early(void) {
    enum { RET = 0xc3 };
    for (U32 i = 0; i < nfixups; i++) {
        Fixup *f = fixups + i;
        if (f->kind != FIX_JUMP || f->size == SIZE_NONE) continue;
        U32 at = label_at[f->label];
        if (at == f->start + full_length(f)) continue;
        for (U32 next = first_fixup(at);
             next < nfixups && fixups[next].start == at && fixups[next].kind == FIX_OPTIONAL &&
             fixups[next].size == SIZE_NONE;
             next++)
            at += full_length(fixups + next);
        if (at < code.n && code.p[at] == RET) f->size = SIZE_RETURN;
    }
}
/* Lead every branch to where the jumps at its target end up, then drop a
 * jump that follows another one and that nothing leads to any more. */
static void thread_jumps(void) {
    enum { LONGEST_CHAIN = 16 };
    for (U32 i = 0; i < nfixups; i++) fixups[i].reached = 0;
    for (U32 i = 0; i < nfixups; i++) {
        Fixup *f = fixups + i;
        if (f->kind == FIX_OPTIONAL) continue;
        U32 next = jump_at(label_at[f->label]);
        for (U32 step = 0; next < nfixups && step < LONGEST_CHAIN; step++) {
            f->label = fixups[next].label;
            next = jump_at(label_at[f->label]);
        }
        if (next < nfixups) fixups[next].reached = 1;
    }
    for (U32 i = 1; i < nfixups; i++) {
        const Fixup *previous = fixups + i - 1u;
        if (fixups[i].kind == FIX_JUMP && !fixups[i].reached && previous->kind == FIX_JUMP &&
            previous->start + 5u == fixups[i].start)
            fixups[i].size = SIZE_NONE;
    }
}
/* Every jump starts long and distances only shrink, so a jump that
 * reaches once keeps reaching. Stop when a pass finds no new one. */
static void choose_jump_sizes(void) {
    for (int changed = 1; changed;) {
        changed = 0;
        sum_savings();
        for (U32 i = 0; i < nfixups; i++) {
            Fixup *f = fixups + i;
            if (f->kind > FIX_BRANCH || f->size >= SIZE_NONE) continue;
            const U32 target = label_at[f->label], end = f->start + full_length(f);
            if (target == end)
                f->size = SIZE_NONE;
            else if (f->size == SIZE_FULL) {
                const U32 span = target > end ? target - end : end - target;
                if (span > 512u) continue; /* a jump shrinks to a third at most */
                const I32 distance = (I32)moved(target) - (I32)(end - saved[i + 1u]);
                if (distance < -124 || distance > 127) continue;
                f->size = SIZE_SHORT;
            } else
                continue;
            changed = 1;
        }
    }
}
static void close_gaps(U32 start) {
    U32 from = start, to = start;
    for (U32 i = 0; i <= nfixups; i++) {
        const Fixup *f = fixups + i;
        if (i < nfixups && f->size == SIZE_FULL) continue;
        const U32 end = i < nfixups ? f->start : code.n;
        if (from != to)
            for (; from < end; from++) code.p[to++] = code.p[from];
        else
            from = to = end;
        if (i == nfixups) break;
        if (f->size == SIZE_SHORT) {
            code.p[to] = f->kind == FIX_JUMP ? 0xeb : (U8)(code.p[from + 1u] - 0x10u);
            to += 2u;
        } else if (f->size == SIZE_RETURN)
            code.p[to++] = 0xc3;
        from = end + full_length(f);
    }
    code.n = to;
}
/* Place the constants, choose jump sizes, close the gaps and resolve. */
void finish_text(U32 start) {
    for (U32 i = 0; i < npool; i++) {
        label_at[pool[i].label] = code.n;
        le64(&code, pool[i].bits);
    }
    if (errmsg) return;
    thread_jumps();
    invert_branches();
    return_early();
    choose_jump_sizes();
    close_gaps(start);
    for (U32 i = first_relocation; i < nr; i++) rel[i].address = moved(rel[i].address);
    for (U32 i = local_tail; i < last_call; i++) rel[i].address = moved(rel[i].address);
    for (U32 i = 0; i < nfixups; i++) {
        const Fixup *f = fixups + i;
        if (f->kind == FIX_OPTIONAL || f->size >= SIZE_NONE) continue;
        const U32 end = f->start + full_length(f) - saved[i + 1u];
        const U32 distance = moved(label_at[f->label]) - end;
        if (f->size == SIZE_SHORT)
            code.p[end - 1u] = (U8)distance;
        else
            write32(code.p + end - 4u, read32(code.p + end - 4u) + distance);
    }
}
void op_bytes(const char *bytes, U32 count) {
    forget_known();
    for (U32 i = 0; i < count; i++) put(&code, (U8)bytes[i]);
}
static void operand(U32 field, const Place *place, U32 imm_bytes) {
    field = (field & 7u) << 3;
    if (place->direct) {
        put(&code, 0xc0u | field | (place->reg & 7u));
        return;
    }
    const Memory *m = &place->memory;
    if (m->reference != REF_NONE) {
        put(&code, 0x05u | field);
        if (m->reference == REF_LABEL)
            distance_field(m->symbol, (U32)m->disp - imm_bytes);
        else
            relocation(m->reference, m->symbol, (U32)m->disp - 4u - imm_bytes);
        return;
    }
    const U32 disp = (U32)m->disp;
    const int based = m->base != NO_REGISTER, indexed = m->index != NO_REGISTER;
    const int byte = m->disp >= -128 && m->disp <= 127;
    const U32 mode = !based || (!disp && (m->base & 7u) != RBP) ? 0u : byte ? 0x40u : 0x80u;
    if (based && !indexed && (m->base & 7u) != RSP)
        put(&code, mode | field | (m->base & 7u));
    else {
        const U32 scale = m->scale == 8 ? 3u : m->scale == 4 ? 2u : m->scale == 2 ? 1u : 0u;
        put(&code, mode | field | 4u);
        put(&code,
            scale << 6 | (indexed ? (m->index & 7u) << 3 : 0x20u) | (based ? m->base & 7u : 5u));
    }
    if (mode == 0x40u)
        put(&code, disp);
    else if (mode || !based)
        le32(&code, disp);
}
static void instruction(U32 opcode, U32 field, Place place, U32 imm_bytes) {
    known_instruction(opcode, field, &place);
    const Memory *m = &place.memory;
    U32 rex = (opcode & WIDE ? 8u : 0u) | (field & 8u ? 4u : 0u);
    if (place.direct)
        rex |= place.reg >> 3 & 1u;
    else
        rex |= (m->index != NO_REGISTER && m->index & 8u ? 2u : 0u) |
               (m->base != NO_REGISTER && m->base & 8u ? 1u : 0u);
    if ((opcode & BYTE_REG && field >= RSP) ||
        (opcode & BYTE_PLACE && place.direct && place.reg >= RSP))
        rex |= 0x40u;
    if (opcode & LOCKED) put(&code, 0xf0);
    if (opcode & PREFIX_66) put(&code, 0x66);
    if (opcode & PREFIX_F2) put(&code, 0xf2);
    if (opcode & PREFIX_F3) put(&code, 0xf3);
    if (rex) put(&code, 0x40u | rex);
    if (opcode & 0xff0000u) put(&code, opcode >> 16);
    if (opcode & 0xffff00u) put(&code, opcode >> 8);
    put(&code, opcode);
    operand(field, &place, imm_bytes);
}
void op_place(U32 opcode, U32 field, Place place) { instruction(opcode, field, place, 0); }
void op_place_imm(U32 opcode, U32 field, Place place, U32 imm, U32 imm_bytes) {
    instruction(opcode, field, place, imm_bytes);
    if (imm_bytes == 1u)
        put(&code, imm);
    else if (imm_bytes == 2u)
        le16(&code, imm);
    else
        le32(&code, imm);
}
/* Integer instructions come in a byte form and, one opcode higher, a
 * form whose width is set by prefixes. */
static U32 sized(U32 opcode, U32 width) {
    return width == 1u   ? opcode | BYTE_REG | BYTE_PLACE
           : width == 2u ? (opcode + 1u) | PREFIX_66
           : width == 8u ? (opcode + 1u) | WIDE
                         : opcode + 1u;
}
void alu_place_reg(enum Alu op, U32 width, Place place, U32 reg) {
    op_place(sized(op * 8u, width), reg, place);
}
void alu_reg_place(enum Alu op, U32 width, U32 reg, Place place) {
    op_place(sized(op * 8u + 2u, width), reg, place);
}
void alu_place_imm(enum Alu op, U32 width, Place place, I32 imm) {
    /* The group opcodes ignore BYTE_REG: their field is not a register. */
    const U32 form = sized(0x80, width) & ~(U32)BYTE_REG;
    if (op == ALU_CMP && !imm && place.direct) {
        alu_place_reg(ALU_CMP, width, place, place.reg);
        code.p[code.n - 2u] = (U8)(width == 1u ? 0x84 : 0x85); /* test reg, reg */
    } else if (width == 1u)
        op_place_imm(form, op, place, (U32)imm, 1);
    else if (imm >= -128 && imm <= 127)
        op_place_imm(form + 2u, op, place, (U32)imm, 1);
    else
        op_place_imm(form, op, place, (U32)imm, width == 2u ? 2u : 4u);
}
void push_reg(U32 reg) {
    if (reg >= R8) put(&code, 0x41);
    put(&code, 0x50u | (reg & 7u));
}
void pop_reg(U32 reg) {
    if (reg >= R8) put(&code, 0x41);
    put(&code, 0x58u | (reg & 7u));
}
void move_reg(U32 to, U32 from, U32 width) {
    op_place(width == 8u ? 0x89 | WIDE : 0x89, from, direct(to));
}
void move_imm(U32 reg, U64 value) {
    if (!value)
        alu_place_reg(ALU_XOR, 4, direct(reg), reg);
    else if (value >> 31 == 0x1ffffffffULL)
        op_place_imm(0xc7 | WIDE, 0, direct(reg), (U32)value, 4);
    else {
        const int wide = value >> 32 != 0;
        known_instruction(0x8b, reg, 0); /* changes the register alone, like a load */
        if (wide || reg >= R8) put(&code, 0x40u | (wide ? 8u : 0u) | (reg >= R8));
        put(&code, 0xb8u | (reg & 7u));
        if (wide)
            le64(&code, value);
        else
            le32(&code, (U32)value);
    }
}
/* Extend a narrow place to 32 or 64 bits. A 32-bit result also clears
 * the upper half, so an unsigned load never needs the wide form. */
void load_place(U32 reg, Place place, U32 width, int sign, U32 to_width) {
    const U32 wide = sign && to_width == 8u ? WIDE : 0u;
    if (width == 8u)
        op_place(0x8b | WIDE, reg, place);
    else if (width == 4u)
        op_place(wide ? 0x63 | WIDE : 0x8b, reg, place);
    else
        op_place(((sign ? 0x0fbeu : 0x0fb6u) + (width == 2u)) | wide |
                     (width == 1u ? (U32)BYTE_PLACE : 0u),
                 reg, place);
}
void store_place(Place place, U32 reg, U32 width) { op_place(sized(0x88, width), reg, place); }
void store_imm(Place place, U32 imm, U32 width) {
    op_place_imm(sized(0xc6, width) & ~(U32)BYTE_REG, 0, place, imm, width == 8u ? 4u : width);
}
void lea(U32 reg, Memory memory, U32 width) {
    op_place(width == 8u ? 0x8d | WIDE : 0x8d, reg, (Place){.memory = memory});
}
void shift_imm(U32 field, U32 width, Place place, U32 count) {
    const U32 form = sized(0xc0, width) & ~(U32)BYTE_REG;
    if (count == 1u)
        op_place(form + 0x10u, field, place);
    else
        op_place_imm(form, field, place, count, 1);
}
void xmm_load(U32 reg, Place place, U32 width) {
    if (place.direct)
        op_place(0x0f28, reg, place);
    else
        op_place(0x0f10 | (width == 4u ? PREFIX_F3 : PREFIX_F2), reg, place);
}
void xmm_store(Place place, U32 reg, U32 width) {
    op_place(0x0f11 | (width == 4u ? PREFIX_F3 : PREFIX_F2), reg, place);
}
