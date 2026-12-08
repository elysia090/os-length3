#include "translate.h"

/* Code and size fields are emitted forward. Section/body lengths may use
   the five-byte padded LEB32 encoding permitted by the Wasm binary format.
   Patching a length never moves the previously emitted payload. */
typedef struct {
    uint8_t *p;
    uint32_t at, cap;
    int failed;
} Writer;
enum {
    W_I32 = 0x7f,
    W_I64 = 0x7e,
    END = 0x0b,
    RETURN = 0x0f,
    GET = 0x23,
    SET = 0x24,
    LOCAL_GET = 0x20,
    LOCAL_SET = 0x21,
    I64_AND = 0x83,
    I64_OR = 0x84,
    I64_XOR = 0x85,
    I64_ADD = 0x7c,
    I64_SUB = 0x7d,
    I64_EQZ = 0x50,
    I64_EQ = 0x51,
    I64_LTU = 0x54,
    I64_LEU = 0x58,
    I64_GEU = 0x5a,
    I64_FROM_BOOL = 0xad,
    I32_WRAP = 0xa7
};

static void byte(Writer *w, uint8_t x) {
    if (w->at == w->cap) {
        w->failed = 1;
        return;
    }
    w->p[w->at++] = x;
}
static void uleb(Writer *w, uint32_t x) {
    do {
        uint8_t b = x & 127;
        x >>= 7;
        byte(w, b | (x ? 128 : 0));
    } while (x);
}
static void sleb(Writer *w, int64_t x) {
    for (;;) {
        uint8_t b = (uint64_t)x & 127;
        x >>= 7;
        if ((x == 0 && !(b & 64)) || (x == -1 && (b & 64))) {
            byte(w, b);
            return;
        }
        byte(w, b | 128);
    }
}
static void name(Writer *w, const char *s) {
    unsigned len = 0;
    while (s[len])
        ++len;
    uleb(w, len);
    for (unsigned i = 0; i < len; ++i)
        byte(w, s[i]);
}
static uint32_t begin(Writer *w) {
    uint32_t at = w->at;
    for (unsigned i = 0; i < 5; ++i)
        byte(w, 0);
    return at;
}
static void close_size(Writer *w, uint32_t at) {
    if (w->failed)
        return;
    uint32_t n = w->at - at - 5;
    for (unsigned i = 0; i < 5; ++i) {
        w->p[at + i] = (n & 127) | (i < 4 ? 128 : 0);
        n >>= 7;
    }
}
static uint32_t section(Writer *w, unsigned id) {
    byte(w, id);
    return begin(w);
}
static void op_index(Writer *w, unsigned op, unsigned i) {
    byte(w, op);
    uleb(w, i);
}
static void i64(Writer *w, uint64_t x) {
    byte(w, 0x42);
    sleb(w, (int64_t)x);
}
static void i32(Writer *w, uint32_t x) {
    byte(w, 0x41);
    sleb(w, (int32_t)x);
}
static void narrow(Writer *w, unsigned width) {
    if (width == 32) {
        byte(w, I32_WRAP);
        byte(w, I64_FROM_BOOL);
    }
}
static void bool_bit(Writer *w, unsigned bit) {
    byte(w, I64_FROM_BOOL);
    if (bit) {
        i64(w, bit);
        byte(w, 0x86);
    }
    byte(w, I64_OR);
}
static void const_register(Writer *w, unsigned reg, uint64_t value) {
    i64(w, value);
    op_index(w, SET, reg);
}
static void begin_if(Writer *w) {
    byte(w, 0x04);
    byte(w, 0x40);
}
static void tail(Writer *w, unsigned function) {
    op_index(w, 0x12, function);
} /* Wasm return_call. No native/host target lookup. */

static void successor(Writer *w, const Node *v, uint32_t target) {
    if (target == FAULT_EDGE)
        byte(w, 0x00); /* Bad fetch is observable only if the edge is taken. */
    else
        tail(w, v[target].function);
}

/* Locals: original lhs, rhs, width-normalized result. All CPU flags have an
   owner; in particular INC/DEC preserve carry and MOV does not set zero. */
static void arithmetic(Writer *w, const Insn *x) {
    int logical = x->op == XOR_REG;
    int add = x->op == ADD_REG || x->op == ADD_IMM || x->op == INC_REG;
    int keep_carry = x->op == INC_REG || x->op == DEC_REG;
    int compare = x->op == CMP_REG || x->op == CMP_IMM;
    int imm = x->op == ADD_IMM || x->op == SUB_IMM || x->op == CMP_IMM || keep_carry;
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
    byte(w, logical ? I64_XOR : add ? I64_ADD : I64_SUB);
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

/* Linux x86-64 takes int syscall numbers and unsigned-int file descriptors.
   Neither width applies to pointers or byte counts. */
static void abi_u32_is(Writer *w, unsigned reg, uint32_t value) {
    op_index(w, GET, reg);
    byte(w, I32_WRAP);
    i32(w, value);
    byte(w, 0x46); /* i32.eq */
}

/* The initial ELF ABI has no OS process behind it. Wasm, not the transport,
   identifies SYS_write/SYS_exit and checks the guest's readable span. */
static void syscall(Writer *w, const Elf *e, uint64_t next) {
    enum { RAX = 0, RCX = 1, RDX = 2, RSI = 6, RDI = 7, R11 = 11 };
    const_register(w, RCX, next);
    op_index(w, GET, 16);
    op_index(w, SET, R11);
    abi_u32_is(w, RAX, 60);
    abi_u32_is(w, RAX, 231);
    byte(w, 0x72); /* i32.or */
    begin_if(w);
    op_index(w, GET, RDI);
    byte(w, I32_WRAP);
    i32(w, 255);
    byte(w, 0x71);
    byte(w, RETURN);
    byte(w, END);
    abi_u32_is(w, RAX, 1);
    byte(w, 0x45);
    begin_if(w);
    byte(w, 0x00);
    byte(w, END); /* unsupported syscall cannot silently succeed */
    abi_u32_is(w, RDI, 1);
    abi_u32_is(w, RDI, 2);
    byte(w, 0x72);
    begin_if(w);
    op_index(w, GET, RDX);
    byte(w, I64_EQZ);
    begin_if(w);
    const_register(w, RAX, 0);
    byte(w, 0x05); /* else */
    const_register(w, RAX, (uint64_t)-14);
    for (unsigned j = 0; j < e->count; ++j) {
        const Segment *s = &e->load[j];
        if (!(s->flags & 4))
            continue;
        uint64_t hi = s->va + s->memsz;
        op_index(w, GET, RSI);
        i64(w, s->va);
        byte(w, I64_GEU);
        op_index(w, GET, RSI);
        i64(w, hi);
        byte(w, I64_LEU);
        byte(w, 0x71);
        op_index(w, GET, RDX);
        i64(w, hi);
        op_index(w, GET, RSI);
        byte(w, I64_SUB);
        byte(w, I64_LEU);
        byte(w, 0x71);
        begin_if(w);
        op_index(w, GET, RDI);
        byte(w, I32_WRAP);
        op_index(w, GET, RSI);
        i64(w, e->base);
        byte(w, I64_SUB);
        byte(w, I32_WRAP);
        op_index(w, GET, RDX);
        byte(w, I32_WRAP);
        op_index(w, 0x10, 0); /* io.write */
        byte(w, 0xac);
        op_index(w, SET, RAX);
        byte(w, END); /* signed I/O result */
    }
    byte(w, END);
    byte(w, 0x05);
    const_register(w, RAX, (uint64_t)-9);
    byte(w, END);
}

static void block(Writer *w, const Elf *e, const Node *v, unsigned i, uint32_t *emitted) {
    uint32_t body = begin(w);
    uleb(w, 1);
    uleb(w, 3);
    byte(w, W_I64);
    for (;;) {
        const Node *b = &v[i];
        const Insn *x = &b->insn;
        ++*emitted;
        switch (x->op) {
        case ILLEGAL:
            byte(w, 0);
            goto done;
        case MOV_IMM:
        case LEA_RIP:
            const_register(w, x->dst, x->bits == 32 ? (uint32_t)x->value : x->value);
            break;
        case MOV_REG:
            op_index(w, GET, x->src);
            narrow(w, x->bits);
            op_index(w, SET, x->dst);
            break;
        case JMP:
            successor(w, v, b->target);
            goto done;
        case JZ:
        case JNZ:
            op_index(w, GET, 16);
            i64(w, 64);
            byte(w, I64_AND);
            byte(w, I64_EQZ);
            if (x->op == JZ)
                byte(w, 0x45);
            begin_if(w);
            successor(w, v, b->target);
            byte(w, END);
            successor(w, v, b->next);
            goto done;
        case SYSCALL:
            syscall(w, e, b->pc + x->nbytes);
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
                     uint32_t functions, uint32_t *emitted) {
    Writer writer = {out, 0, cap, 0}, *w = &writer;
    const uint8_t header[] = {0, 97, 115, 109, 1, 0, 0, 0};
    for (unsigned i = 0; i < sizeof(header); ++i)
        byte(w, header[i]);
    uint32_t s = section(w, 1);
    uleb(w, 2);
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
    close_size(w, s);
    s = section(w, 2);
    uleb(w, 1);
    name(w, "io");
    name(w, "write");
    byte(w, 0);
    uleb(w, 0);
    close_size(w, s);
    s = section(w, 3);
    uleb(w, functions);
    for (unsigned j = 0; j < functions; ++j)
        uleb(w, 1);
    close_size(w, s);
    s = section(w, 5);
    uleb(w, 1);
    byte(w, 0);
    uleb(w, (e->end - e->base + 65535) / 65536);
    close_size(w, s);
    s = section(w, 6);
    uleb(w, 17);
    for (unsigned j = 0; j < 17; ++j) {
        byte(w, W_I64);
        byte(w, 1);
        i64(w, j == 16 ? 0x202 : 0);
        byte(w, END);
    }
    close_size(w, s);
    s = section(w, 7);
    uleb(w, 2);
    name(w, "memory");
    byte(w, 2);
    uleb(w, 0);
    name(w, "run");
    byte(w, 0);
    uleb(w, nodes[0].function);
    close_size(w, s);
    s = section(w, 10);
    uleb(w, functions);
    for (unsigned j = 0; j < n; ++j)
        if (nodes[j].leader)
            block(w, e, nodes, j, emitted);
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
