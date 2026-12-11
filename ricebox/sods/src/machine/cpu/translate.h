#ifndef SODS_TRANSLATE_H
#define SODS_TRANSLATE_H

#include <stdint.h>
void namespace_reset(void);

/* Limits of the initial static-process profile, not limits of x86 or Wasm. */
enum {
    MAX_IMAGE = 16 << 20,
    MAX_ARENA = 16 << 20, /* Per dynamic arena; neither reserves backing at instantiation. */
    MAX_OUTPUT = 8 << 20,
    MAX_LOADS = 32,
    MAX_INSNS = 32768,     /* distinct PC records owned by one image */
    UNIT_STARTS = MAX_INSNS / 8, /* per root or cold straight line: leave space for later work */
    MAX_STRINGS = 256,
    MAX_STRING_BYTES = 65536,
    RANDOM_BYTES = 16, /* Linux AT_RANDOM points to sixteen bytes on the entry stack. */
    STACK_BYTES = 256 << 10
};
/* The immutable, non-set-ID process principal. Not a host account or permission grant. */
enum { GUEST_PRINCIPAL = 65534 };
#define STACK_VA UINT64_C(0x00007fffffc00000)
/* Linux x86-64 four-level user space reserves the last lower-half page. */
#define TASK_END ((UINT64_C(1) << 47) - 4096)
enum { ANON_WORDS=64, ANON_INDEX_BYTES=8*(1+ANON_WORDS) };
_Static_assert(MAX_ARENA == 4096*64*ANON_WORDS, "each anonymous page has one hole bit");
enum { IO_WRITE, ADDRESS, STRING_INPUT, PROCESS_RUN, FIRST_BLOCK };
enum { INPUT_LENGTHS = 17, INPUT_ENTRIES, INPUT_BYTES, LAUNCHED, FS_BASE, GLOBAL_COUNT };
enum { NEEDS_RETURN = 1, NEEDS_REPEAT = 2, NEEDS_SYSCALL = 4, NEEDS_DYNAMIC_ENTRY = 8, NEEDS_WIDE_DIV = 16, NEEDS_REPEAT_MOVE = 32, EXTERNAL_SYSCALLS = 64 };
/* The upper 16 bits name the actual XMM registers needed by this image. */
enum { XMM_MASK_SHIFT = 16 };
enum { SCALE_MASK = 3, USE_FS = 4, ALIGN_16 = 8 }; /* Encoded addressing properties; never guest state. */

typedef struct {
    uint64_t va;
    uint32_t offset, filesz, memsz, flags;
    const uint8_t *source; /* owned, compact file bytes; null for pure BSS */
} Segment;

typedef struct {
    Segment load[MAX_LOADS];
    uint32_t count;
    uint8_t entry_segment, has_phdr;
    uint16_t phnum;
    uint64_t entry, base, end, phdr;
} Elf;

static inline uint32_t stack_offset(const Elf *e) {
    return ((uint32_t)(e->end - e->base) + 65535u) & ~65535u;
}
static inline uint32_t stack_top(const Elf *e) { return stack_offset(e) + STACK_BYTES; }

/* The guest heap starts after the last PT_LOAD. Both dynamic arenas use
   the original immutable image layout; their Wasm backing may move. */
static inline uint64_t heap_base(const Elf *e) { return (e->end + 4095) & ~UINT64_C(4095); }
static inline uint64_t heap_limit(const Elf *e) {
    uint64_t base = heap_base(e), ceiling = e->end <= STACK_VA ? STACK_VA : TASK_END;
    return ceiling - base < MAX_ARENA ? ceiling : base + MAX_ARENA;
}
/* Each ELF spans at most 16 MiB; with its adjacent heap its entire envelope
   is at most 32 MiB + one page. These disjoint candidate windows are many
   GiB apart and both exclude the fixed stack. No search per allocation. */
static inline uint64_t anon_base(const Elf *e) {
    const uint64_t upper=STACK_VA-4096-MAX_ARENA; /* leave one unmapped page before the stack */
    return heap_limit(e)<=upper || e->base>=STACK_VA ? upper : UINT64_C(0x100000000);
}
static inline int may_map(uint64_t addr, unsigned width, uint64_t lo, uint64_t hi) {
    return addr>=lo && addr<hi && width<=hi-addr;
}
/* Guest VAs cannot address this metadata page. The extra two rows hold
   concurrent input/prior snapshots within one synchronous sigaction call. */
enum { SIGNAL_COUNT = 64, ACTION_BYTES = 32, UTS_FIELD = 65, UTS_BYTES = 6 * UTS_FIELD, FD_COUNT = 64, IOV_LIMIT = 1024, PIPE_CHUNK = 4096 };
_Static_assert(4 * MAX_STRINGS + (SIGNAL_COUNT + 2) * ACTION_BYTES + UTS_BYTES + 7 + 8 + FD_COUNT + 16 * IOV_LIMIT + PIPE_CHUNK + 16 <= 65536,
               "all process records fit in one private Wasm page");
static inline uint32_t actions_offset(const Elf *e) { return stack_top(e) + 4 * MAX_STRINGS; }
static inline uint32_t uts_offset(const Elf *e) { return actions_offset(e) + (SIGNAL_COUNT + 2) * ACTION_BYTES; }
/* An aligned occupancy bitmap precedes 64 one-byte descriptor entries. */
static inline uint32_t fd_offset(const Elf *e) { return (uts_offset(e) + UTS_BYTES + 7u) & ~7u; }
/* writev owns a private bounded header snapshot and one completed pipe chunk. */
static inline uint32_t iov_offset(const Elf *e) { return fd_offset(e) + 8 + FD_COUNT; }
static inline uint32_t timespec_offset(const Elf *e) { return iov_offset(e) + 16 * IOV_LIMIT + PIPE_CHUNK; }
static inline uint32_t pipe_offset(const Elf *e) { return iov_offset(e) + 16 * IOV_LIMIT; }
static inline uint32_t dynamic_offset(const Elf *e) { return stack_top(e) + 65536; }

/* Edge outcomes: a real fetch would fault here, or the translator exhausted
   its resource profile. Only the latter rejects the entire translation. */
#define FAULT_EDGE (UINT32_MAX - 1)
#define FRONTIER_RETURN UINT16_MAX /* known root CALL continuation, no root function */
#define NO_SEGMENT UINT8_MAX
enum { NO_REG = 16, NEXT_PC };
enum { MEM_OPERAND = 16, IMM_OPERAND }; /* ALU operands 0..15 are general registers. */
enum { HIGH8_OPERAND = 24 }; /* AH,CH,DH,BH name bits 15:8 of registers 0..3. */
static inline unsigned register_number(unsigned operand) {
    return operand >= HIGH8_OPERAND ? operand - HIGH8_OPERAND : operand;
}

enum Operation {
    ILLEGAL,
    MOV_IMM,
    MOV_REG,
    CMOV, SETCC,
    XCHG_REG, XCHG_MEM,
    CMPXCHG_MEM, XADD,
    SCAN_LOW, SCAN_HIGH, BT_REG, BTS_REG, BTR_REG, BTC_REG, MOVSXD, MOVSX8, MOVSX16,
    MOVZX,
    LEA,
    LOAD,
    STORE,
    STORE_IMM,
    EXTEND_ACC,
    ALU_XOR,
    ALU_OR,
    ALU_AND,
    ALU_TEST,
    ALU_ADD, ALU_ADC,
    ALU_SUB, ALU_SBB,
    ALU_CMP,
    ALU_INC,
    ALU_DEC,
    ALU_NEG,
    ALU_NOT,
    IMUL_IMM, IMUL_REG, UDIV, UMUL, SMUL,
    SHIFT_LEFT, SHIFT_RIGHT, SHIFT_SIGNED_RIGHT, DOUBLE_LEFT, DOUBLE_RIGHT, ROTL_REG, ROTR_REG,
    JMP,
    JMP_REG,
    JMP_MEM,
    JCC,
    PUSH_REG,
    PUSH_IMM,
    POP_REG,
    PUSH_MEM, POP_MEM, LEAVE,
    CALL,
    CALL_INDIRECT,
    RET,
    SYSCALL, RDTSC, CPUID,
    CHANGE_FLAG, PUSH_FLAGS,
    MOVS, STOS,
    REP_STOS, REP_MOVS,
    NOP,
    XMM_FROM_SCALAR, XMM_TO_SCALAR, XMM_COPY, XMM_LOW, XMM_LANE, XMM_SCALAR_MOVE, FP_BINARY, FP_FROM_INT, FP_TO_INT, FP_COMPARE, FP_MXCSR, XMM_BYTES, XMM_PACKED_EQ, XMM_PACKED_SUB, XMM_BYTE_MASK, XMM_OR, XMM_DWORD_SHIFT, XMM_SHUFFLE, XMM_SHUFFLE_WORDS, XMM_SHUFFLE_PD, XMM_PACK_SAT, XMM_INSERT_WORD, XMM_EXTRACT_WORD, XMM_UNPACK, XMM_AND, XMM_ANDN, XMM_ADDQ, XMM_XOR
};

typedef struct {
    uint8_t op, nbytes;
    union { uint8_t dst, cc; }; /* Branches have a condition, never a destination register. */
    uint8_t src;
    union { uint8_t bits, lane; }; /* Scalar width, or the selected XMM half (0 low, 1 high). */
    uint8_t base, index, address_mode;
    union {
        uint64_t value;                  /* Register immediate or branch target. */
        struct {
            int32_t disp;
            union { int32_t imm; uint32_t predicate; }; /* CMOV and SETcc have no immediate. */
        } mem;
    };
} Insn;
_Static_assert(sizeof(Insn) == 16, "effective addresses must not enlarge the instruction graph");

static inline int scalar_alu(unsigned op) {
    return op >= ALU_XOR && op <= ALU_NOT; /* This contiguous group accepts operand-size selection. */
}
/* Exactly the ordinary arithmetic memory updates admitting a LOCK prefix
   (Intel SDM, Vol. 2, LOCK). Unlisted/future operations do not gain it. */
static inline int alu_rmw(unsigned op) {
    switch (op) {
    case ALU_ADD: case ALU_ADC: case ALU_SUB: case ALU_SBB:
    case ALU_AND: case ALU_OR: case ALU_XOR:
    case ALU_INC: case ALU_DEC: case ALU_NEG: case ALU_NOT: return 1;
    default: return 0;
    }
}
static inline int xmm_op(unsigned op) {
    return op >= XMM_FROM_SCALAR && op <= XMM_XOR;
}
/* Which vector operations write an ordinary general register.
   Its memory form still preserves every GPR. Both sparse XMM allocation and
   direct-target proofs consume this same register-file classification. */
static inline unsigned xmm_gpr_destination(const Insn *x) {
    return (x->op == XMM_TO_SCALAR || x->op == XMM_EXTRACT_WORD || x->op == XMM_BYTE_MASK || x->op == FP_TO_INT)
        ? x->dst : MEM_OPERAND;
}
static inline unsigned xmm_registers(const Insn *x) {
    unsigned mask = 0;
    if (x->op == FP_MXCSR) return 0;
    if (x->dst != MEM_OPERAND && xmm_gpr_destination(x) == MEM_OPERAND) mask |= 1u << x->dst;
    if (x->op != XMM_INSERT_WORD && x->op != FP_FROM_INT && x->op != XMM_FROM_SCALAR && x->src != MEM_OPERAND) mask |= 1u << x->src;
    return mask;
}

typedef struct {
    uint64_t pc;
    Insn insn;
    union { uint32_t next, pending_link, target_definition; };
    uint32_t target;
    uint16_t function;
    union { uint16_t predecessor, left; }; /* Discovery, then RET table emission. */
    uint16_t right;
    uint8_t segment, leader;
} Node;
_Static_assert(sizeof(Node) == 40, "return targets fit the existing graph footprint");
enum { BLOCK_START = 1, AFTER_CALL = 2, COLD_IR = 4, COLD_ENTRY = 8, COLD_RETURN = 16 };
uint16_t register_target(const Node *, unsigned site, uint64_t *address, uint32_t *steps);
/* One-based node links: a continuation starts as a member of one list and
   becomes one comparison-tree node. No shadow stack or guest-RAM table. */
uint16_t return_tree(Node *, uint16_t first, unsigned count, uint64_t image_base);

/* A miss carries the page lookup to insertion; no intervening insert may
   invalidate that cursor. Each record is keyed by its guest address. */
typedef struct {
    uint32_t offset, page_id;
} StartCursor;
enum { SITE_SHIFT=6, SITE_PER_PAGE=1<<SITE_SHIFT, SITE_WIDTH=24, SITE_KEY_OFFSET=16 };
uint32_t fragment_site_directory(void);
void *starts_page(unsigned bytes);
void starts_reset(uint32_t source_end);
uint32_t starts_find(StartCursor *, const Node *, uint32_t count, uint64_t base, uint64_t pc);
uint32_t starts_lookup(const Node *, uint32_t count, uint64_t base, uint64_t pc);
int starts_insert(StartCursor, const Node *, uint32_t index, uint64_t base);

/* Header and program descriptors are consumed once, before file backing is requested. */
typedef struct {
    uint64_t bias;
    uint32_t size, phoff, phbytes, visited;
    int pie;
    const uint8_t *dynamic;
} ElfLayout;
int elf_header(Elf *, ElfLayout *, const uint8_t *, uint32_t size, uint64_t bias, int explicit_bias);
int elf_segments(Elf *, ElfLayout *, const uint8_t *programs);
int elf_ready(const Elf *, const ElfLayout *);
int source_programs(Elf *, uint64_t bias, int explicit_bias, uint8_t *output_scratch);
int source_segments(Elf *);
uint32_t source_finish(const Elf *); /* index scratch starts above the owned image */
static inline int elf_contains_code(const Segment *s, uint64_t pc) {
    return (s->flags & 1) && pc >= s->va && pc - s->va < s->filesz;
}
uint8_t elf_code_segment(const Elf *, uint64_t);
uint32_t fixed_offset(const Elf *, uint64_t address, unsigned bytes, unsigned permission);
Insn x86_decode(const uint8_t *, uint32_t, uint64_t);
Insn x86_mapped_decode(const uint8_t *, uint32_t, uint64_t);
uint32_t wasm_mapped_core(uint8_t *, uint32_t);
uint32_t wasm_mapped_strings(uint8_t *, uint32_t);
uint32_t wasm_template(uint8_t *, uint32_t, const Elf *, const Node *, const uint16_t *,
                       unsigned instructions, uint64_t fallthrough, unsigned xmm_mask, int wide, unsigned shape);
uint32_t wasm_fragment(uint8_t *, uint32_t, const Elf *, const Node *, const uint16_t *,
                       unsigned instructions, uint64_t fallthrough, unsigned xmm_mask, int wide);
uint32_t wasm_module(uint8_t *, uint32_t, const Elf *, Node *, uint32_t, uint32_t,
                     uint32_t *emitted, unsigned features, uint16_t returns);

#endif
