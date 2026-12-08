#include "wasm.h"

static void successor(Writer *w, const Node *v, uint32_t target) {
    if (target == FAULT_EDGE)
        byte(w, 0x00); /* Bad fetch is observable only if the edge is taken. */
    else
        tail(w, v[target].function);
}

/* Even conditions test O, B, E, BE, S, P, L or LE; an odd condition is
   exactly its complement. Select the mask while emitting, never at runtime. */
static void condition(Writer *w, unsigned cc) {
    enum { CF = 1, PF = 4, ZF = 64, SF = 128, OF = 2048, FLAGS = 16 };
    const uint16_t mask[8] = {OF, CF, ZF, CF | ZF, SF, PF, SF, SF | ZF};
    op_index(w, GET, FLAGS);
    if (cc >= 12) {
        /* Replace SF by SF xor OF for signed order, leaving ZF untouched. */
        op_index(w, GET, FLAGS);
        i64(w, OF);
        byte(w, I64_AND);
        i64(w, 4);
        byte(w, 0x88); /* i64.shr_u */
        byte(w, I64_XOR);
    }
    i64(w, mask[cc >> 1]);
    byte(w, I64_AND);
    byte(w, I64_EQZ);
    if (!(cc & 1))
        byte(w, 0x45); /* i32.eqz */
}

/* Locals: original lhs, rhs, width-normalized result. All CPU flags have an
   owner; in particular INC/DEC preserve carry and MOV does not set zero. */
static void arithmetic(Writer *w, const Insn *x) {
    int test = x->op == TEST_REG || x->op == TEST_IMM;
    int logical = x->op == XOR_REG || x->op == AND_REG || x->op == AND_IMM || test;
    int add = x->op == ADD_REG || x->op == ADD_IMM || x->op == INC_REG;
    int keep_carry = x->op == INC_REG || x->op == DEC_REG;
    int compare = x->op == CMP_REG || x->op == CMP_IMM || test;
    int imm =
        x->op == ADD_IMM || x->op == SUB_IMM || x->op == CMP_IMM || x->op == AND_IMM ||
        x->op == TEST_IMM || keep_carry;
    uint64_t sign = UINT64_C(1) << (x->bits - 1);

    op_index(w, GET, x->dst);
    narrow(w, x->bits);
    op_index(w, LOCAL_SET, 0);
    if (imm)
        i64(w, x->value);
    else
        op_index(w, GET, x->src);
    narrow(w, x->bits);
    op_index(w, LOCAL_SET, 1);
    op_index(w, LOCAL_GET, 0);
    op_index(w, LOCAL_GET, 1);
    byte(w, logical ? (x->op == XOR_REG ? I64_XOR : I64_AND) : add ? I64_ADD : I64_SUB);
    narrow(w, x->bits);
    op_index(w, LOCAL_SET, 2);
    if (!compare) {
        op_index(w, LOCAL_GET, 2);
        op_index(w, SET, x->dst);
    }

    op_index(w, GET, 16);
    i64(w, ~(uint64_t)(keep_carry ? 0x8d4 : 0x8d5));
    byte(w, I64_AND);
    if (!logical && !keep_carry) {
        op_index(w, LOCAL_GET, add ? 2 : 0);
        op_index(w, LOCAL_GET, add ? 0 : 1);
        byte(w, I64_LTU);
        bool_bit(w, 0);
    }
    op_index(w, LOCAL_GET, 2);
    i64(w, 255);
    byte(w, I64_AND);
    byte(w, 0x7b); /* popcnt */
    i64(w, 1);
    byte(w, I64_AND);
    byte(w, I64_EQZ);
    bool_bit(w, 2);
    if (!logical) {
        op_index(w, LOCAL_GET, 0);
        op_index(w, LOCAL_GET, 1);
        byte(w, I64_XOR);
        op_index(w, LOCAL_GET, 2);
        byte(w, I64_XOR);
        i64(w, 16);
        byte(w, I64_AND);
        byte(w, I64_OR);
    }
    op_index(w, LOCAL_GET, 2);
    byte(w, I64_EQZ);
    bool_bit(w, 6);
    op_index(w, LOCAL_GET, 2);
    i64(w, sign);
    byte(w, I64_AND);
    byte(w, I64_EQZ);
    byte(w, 0x45);
    bool_bit(w, 7);
    if (!logical) {
        op_index(w, LOCAL_GET, 0);
        op_index(w, LOCAL_GET, 1);
        byte(w, I64_XOR);
        if (add) {
            i64(w, UINT64_MAX);
            byte(w, I64_XOR);
        }
        op_index(w, LOCAL_GET, 0);
        op_index(w, LOCAL_GET, 2);
        byte(w, I64_XOR);
        byte(w, I64_AND);
        i64(w, sign);
        byte(w, I64_AND);
        byte(w, I64_EQZ);
        byte(w, 0x45);
        bool_bit(w, 11);
    }
    op_index(w, SET, 16);
}

static int fixed_address(const Insn *x) {
    return x->base >= NO_REG && x->index == NO_REG;
}

static uint64_t address_constant(const Insn *x, uint64_t next_pc) {
    return (x->base == NEXT_PC ? next_pc : 0) + (uint64_t)(int64_t)x->mem.disp;
}

static void effective_address(Writer *w, const Insn *x, uint64_t next_pc) {
    if (fixed_address(x)) {
        i64(w, address_constant(x, next_pc));
        return;
    }
    if (x->base < NO_REG)
        op_index(w, GET, x->base);
    if (x->index != NO_REG) {
        op_index(w, GET, x->index);
        if (x->scale) {
            i64(w, x->scale);
            byte(w, 0x86); /* i64.shl */
        }
        if (x->base < NO_REG)
            byte(w, I64_ADD);
    }
    if (x->mem.disp) {
        i64(w, (uint64_t)(int64_t)x->mem.disp);
        byte(w, I64_ADD);
    }
}

static void memory_operand(Writer *w, const Elf *e, const Insn *x, uint64_t next_pc) {
    unsigned permission = x->op == LOAD ? 4 : 2, width = x->bits / 8;
    if (fixed_address(x)) {
        uint32_t off = fixed_offset(e, address_constant(x, next_pc), width, permission);
        if (off == UINT32_MAX) {
            byte(w, 0x00);
            return;
        }
        i32(w, off);
    } else {
        effective_address(w, x, next_pc);
        i64(w, width);
        i32(w, permission);
        op_index(w, 0x10, ADDRESS);
    }
    /* ADDRESS returns -1 on denial. Nothing in the small Wasm memory can
       satisfy a non-wrapping hardware load/store starting at 0xffffffff. */
    if (x->op == STORE)
        op_index(w, GET, x->src);
    else if (x->op == STORE_IMM)
        i64(w, (uint64_t)(int64_t)x->mem.imm);
    byte(w, x->op == LOAD ? (width == 8 ? 0x29 : 0x35) : (width == 8 ? 0x37 : 0x3e));
    uleb(w, width == 8 ? 3 : 2);
    uleb(w, 0);
    if (x->op == LOAD)
        op_index(w, SET, x->dst);
}

static void block(Writer *w, const Elf *e, const Node *v, unsigned i, uint32_t *emitted,
                  unsigned return_to) {
    uint32_t body = begin(w);
    uleb(w, 2);
    uleb(w, 3);
    byte(w, W_I64);
    uleb(w, 1);
    byte(w, W_I32);
    for (;;) {
        const Node *b = &v[i];
        const Insn *x = &b->insn;
        ++*emitted;
        switch (x->op) {
        case ILLEGAL:
            byte(w, 0);
            goto done;
        case MOV_IMM:
            const_register(w, x->dst, x->bits == 32 ? (uint32_t)x->value : x->value);
            break;
        case EXTEND_ACC:
            op_index(w, GET, 0);
            byte(w, x->bits == 64 ? 0xc4 : 0xc3); /* i64.extend32_s / i64.extend16_s */
            narrow(w, x->bits); /* CWDE writes EAX and clears its upper 32 bits. */
            op_index(w, SET, 0);
            break;
        case LEA:
            effective_address(w, x, b->pc + x->nbytes);
            narrow(w, x->bits);
            op_index(w, SET, x->dst);
            break;
        case LOAD:
        case STORE:
        case STORE_IMM:
            memory_operand(w, e, x, b->pc + x->nbytes);
            break;
        case MOV_REG:
            op_index(w, GET, x->src);
            narrow(w, x->bits);
            op_index(w, SET, x->dst);
            break;
        case JMP:
            successor(w, v, b->target);
            goto done;
        case PUSH_REG:
        case PUSH_IMM:
            wasm_push(w, x, x->value);
            break;
        case POP_REG:
            wasm_pop(w, x->dst);
            break;
        case CALL:
            wasm_push(w, x, b->pc + x->nbytes);
            successor(w, v, b->target);
            goto done;
        case RET:
            wasm_ret(w, (unsigned)x->value, return_to);
            goto done;
        case JCC:
            condition(w, x->cc);
            begin_if(w);
            successor(w, v, b->target);
            byte(w, END);
            successor(w, v, b->next);
            goto done;
        case SYSCALL:
            wasm_syscall(w, b->pc + x->nbytes);
            break;
        case NOP:
            break;
        default:
            arithmetic(w, x);
            break;
        }
        i = b->next;
        if (i == FAULT_EDGE || v[i].leader) {
            successor(w, v, i);
            break;
        }
    }
done:
    byte(w, END);
    close_size(w, body);
}

uint32_t wasm_module(uint8_t *out, uint32_t cap, const Elf *e, const Node *nodes, uint32_t n,
                     uint32_t functions, uint32_t *emitted, int has_ret, uint16_t returns) {
    Writer writer = {out, 0, cap, 0}, *w = &writer;
    const uint8_t header[] = {0, 97, 115, 109, 1, 0, 0, 0};
    for (unsigned i = 0; i < sizeof(header); ++i)
        byte(w, header[i]);
    uint32_t s = section(w, 1);
    uleb(w, 4 + has_ret);
    byte(w, 0x60);
    uleb(w, 3);
    for (unsigned j = 0; j < 3; ++j)
        byte(w, W_I32);
    uleb(w, 1);
    byte(w, W_I32);
    byte(w, 0x60);
    uleb(w, 0);
    uleb(w, 1);
    byte(w, W_I32);
    byte(w, 0x60);
    uleb(w, 3);
    byte(w, W_I64);
    byte(w, W_I64);
    byte(w, W_I32);
    uleb(w, 1);
    byte(w, W_I32);
    byte(w, 0x60);
    uleb(w, 1);
    byte(w, W_I32);
    uleb(w, 1);
    byte(w, W_I32);
    if (has_ret) {
        byte(w, 0x60);
        uleb(w, 2);
        byte(w, W_I64);
        byte(w, W_I32);
        uleb(w, 1);
        byte(w, W_I32);
    }
    close_size(w, s);
    s = section(w, 2);
    uleb(w, 1);
    name(w, "io");
    name(w, "write");
    byte(w, 0);
    uleb(w, 0);
    close_size(w, s);
    s = section(w, 3);
    uleb(w, functions + 3 + has_ret);
    uleb(w, 2); /* ADDRESS: (guest VA, byte count, permission) -> physical offset or -1 */
    uleb(w, 3); /* STRING_INPUT: (total bytes) -> physical input span */
    uleb(w, 0); /* PROCESS_RUN: (argc, envc, total bytes) -> process status */
    for (unsigned j = 0; j < functions; ++j)
        uleb(w, 1);
    if (has_ret)
        uleb(w, 4); /* (return PC, stack bytes consumed) -> process status */
    close_size(w, s);
    s = section(w, 5);
    uleb(w, 1);
    byte(w, 0);
    uleb(w, (stack_top(e) + 4 * MAX_STRINGS + 65535) / 65536);
    close_size(w, s);
    s = section(w, 6);
    uleb(w, GLOBAL_COUNT);
    for (unsigned j = 0; j < 17; ++j) {
        byte(w, W_I64);
        byte(w, 1);
        i64(w, j == 16 ? 0x202 : 0);
        byte(w, END);
    }
    const uint32_t process_globals[] = {stack_top(e), MAX_STRINGS, MAX_STRING_BYTES, 0};
    for (unsigned g = INPUT_LENGTHS; g < GLOBAL_COUNT; ++g) {
        byte(w, W_I32);
        byte(w, g == LAUNCHED);
        i32(w, process_globals[g - INPUT_LENGTHS]);
        byte(w, END);
    }
    close_size(w, s);
    s = section(w, 7);
    uleb(w, 6);
    name(w, "memory");
    byte(w, 2);
    uleb(w, 0);
    name(w, "run");
    byte(w, 0);
    uleb(w, PROCESS_RUN);
    name(w, "lengths");
    byte(w, 3);
    uleb(w, INPUT_LENGTHS);
    name(w, "strings");
    byte(w, 0);
    uleb(w, STRING_INPUT);
    name(w, "maxStrings");
    byte(w, 3);
    uleb(w, INPUT_ENTRIES);
    name(w, "maxBytes");
    byte(w, 3);
    uleb(w, INPUT_BYTES);
    close_size(w, s);
    s = section(w, 10);
    uleb(w, functions + 3 + has_ret);
    wasm_offset_body(w, e);
    wasm_strings_body(w, e);
    wasm_start_body(w, e, nodes[0].function);
    for (unsigned j = 0; j < n; ++j)
        if (nodes[j].leader)
            block(w, e, nodes, j, emitted, FIRST_BLOCK + functions);
    if (has_ret)
        wasm_returns_body(w, nodes, returns);
    close_size(w, s);
    s = section(w, 11);
    uleb(w, e->count);
    for (unsigned j = 0; j < e->count; ++j) {
        const Segment *m = &e->load[j];
        uleb(w, 0);
        i32(w, m->va - e->base);
        byte(w, END);
        uleb(w, m->filesz);
        for (unsigned k = 0; k < m->filesz; ++k)
            byte(w, e->file[m->offset + k]);
    }
    close_size(w, s);
    return w->failed ? 0 : w->at;
}
