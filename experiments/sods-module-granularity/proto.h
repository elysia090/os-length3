#ifndef SODS_PROTO_H
#define SODS_PROTO_H

#include <stdint.h>

/* Clean 4-layer incremental x86-64 prototype realizing Proofs 1 & 2.
   Zero dependency on old single-block Wasm emitters or JS fallbacks. */

enum {
    MAX_IMAGE = 16 << 20,
    MAX_ARENA = 16 << 20,
    MAX_LOADS = 32,
    MAX_STRINGS = 256,
    MAX_STRING_BYTES = 65536,
    RANDOM_BYTES = 16,
    STACK_BYTES = 256 << 10,
    GUEST_PRINCIPAL = 65534,
    FD_COUNT = 64,
    SIGNAL_COUNT = 64,
    IOV_LIMIT = 1024,
    PIPE_CHUNK = 4096
};

#define STACK_VA UINT64_C(0x00007fffffc00000)
#define TASK_END ((UINT64_C(1) << 47) - 4096)

enum { NO_REG = 16, NEXT_PC = 17 };
enum { MEM_OPERAND = 16, IMM_OPERAND = 17 };
enum { HIGH8_OPERAND = 24 };
enum { SCALE_MASK = 3, USE_FS = 4, ALIGN_16 = 8 };

static inline unsigned reg_num(unsigned operand) {
    return operand >= HIGH8_OPERAND ? operand - HIGH8_OPERAND : operand;
}

enum DecodeStatus {
    DEC_OK = 0,
    DEC_NEED_MORE = 1, /* ran out of available bytes before completing (<15 B) */
    DEC_TOO_LONG = 2,  /* exceeded 15-byte x86 architectural limit (#GP(0)) */
    DEC_ILLEGAL = 3    /* unsupported or invalid encoding */
};

enum Operation {
    OP_ILLEGAL = 0,
    OP_MOV_IMM,
    OP_MOV_REG,
    OP_CMOV,
    OP_SETCC,
    OP_XCHG_REG,
    OP_XCHG_MEM,
    OP_CMPXCHG_MEM,
    OP_XADD,
    OP_SCAN_LOW,
    OP_SCAN_HIGH,
    OP_BT_REG,
    OP_BTS_REG,
    OP_BTR_REG,
    OP_BTC_REG,
    OP_MOVSXD,
    OP_MOVSX8,
    OP_MOVSX16,
    OP_MOVZX,
    OP_LEA,
    OP_LOAD,
    OP_STORE,
    OP_STORE_IMM,
    OP_EXTEND_ACC,
    OP_SIGN_EXTEND_DX,
    OP_ALU_XOR,
    OP_ALU_OR,
    OP_ALU_AND,
    OP_ALU_TEST,
    OP_ALU_ADD,
    OP_ALU_ADC,
    OP_ALU_SUB,
    OP_ALU_SBB,
    OP_ALU_CMP,
    OP_ALU_INC,
    OP_ALU_DEC,
    OP_ALU_NEG,
    OP_ALU_NOT,
    OP_IMUL_IMM,
    OP_IMUL_REG,
    OP_UDIV,
    OP_IDIV,
    OP_UMUL,
    OP_SMUL,
    OP_SHIFT_LEFT,
    OP_SHIFT_RIGHT,
    OP_SHIFT_SIGNED_RIGHT,
    OP_DOUBLE_LEFT,
    OP_DOUBLE_RIGHT,
    OP_ROTL_REG,
    OP_ROTR_REG,
    OP_JMP,
    OP_JMP_REG,
    OP_JMP_MEM,
    OP_JCC,
    OP_PUSH_REG,
    OP_PUSH_IMM,
    OP_POP_REG,
    OP_PUSH_MEM,
    OP_POP_MEM,
    OP_LEAVE,
    OP_CALL,
    OP_CALL_INDIRECT,
    OP_RET,
    OP_SYSCALL,
    OP_RDTSC,
    OP_CPUID,
    OP_CHANGE_FLAG,
    OP_PUSH_FLAGS,
    OP_MOVS,
    OP_STOS,
    OP_REP_STOS,
    OP_REP_MOVS,
    OP_NOP,
    OP_XMM_FROM_SCALAR,
    OP_XMM_TO_SCALAR,
    OP_XMM_COPY,
    OP_XMM_LOW,
    OP_XMM_LANE,
    OP_XMM_SCALAR_MOVE,
    OP_XMM_BYTES,
    OP_XMM_PACKED_EQ,
    OP_XMM_PACKED_SUB,
    OP_XMM_BYTE_MASK,
    OP_XMM_OR,
    OP_XMM_DWORD_SHIFT,
    OP_XMM_SHUFFLE,
    OP_XMM_SHUFFLE_WORDS,
    OP_XMM_SHUFFLE_PD,
    OP_XMM_PACK_SAT,
    OP_XMM_INSERT_WORD,
    OP_XMM_EXTRACT_WORD,
    OP_XMM_UNPACK,
    OP_XMM_AND,
    OP_XMM_ANDN,
    OP_XMM_ADDQ,
    OP_XMM_XOR
};

/* Placement-independent decoded instruction rule (16 bytes).
   For JMP/JCC/CALL, `value` is the signed relative offset from instruction start
   (i.e. target_pc = entry_pc + (int64_t)value). Zero dependence on absolute pc,
   loadBias, mapping, or owner state. */
typedef struct {
    uint8_t op, nbytes;
    union { uint8_t dst, cc; };
    uint8_t src;
    union { uint8_t bits, lane; };
    uint8_t base, index, address_mode;
    union {
        uint64_t value;
        struct {
            int32_t disp;
            union { int32_t imm; uint32_t predicate; };
        } mem;
    };
} Rule;
_Static_assert(sizeof(Rule) == 16, "PIC Rule fits in two i64 words");

typedef struct {
    Rule rule;
    uint8_t status; /* enum DecodeStatus */
    uint8_t consumed;
} DecodeResult;

static inline int is_scalar_alu(unsigned op) {
    return op >= OP_ALU_XOR && op <= OP_ALU_NOT;
}
static inline int is_alu_rmw(unsigned op) {
    switch (op) {
    case OP_ALU_ADD: case OP_ALU_ADC: case OP_ALU_SUB: case OP_ALU_SBB:
    case OP_ALU_AND: case OP_ALU_OR: case OP_ALU_XOR:
    case OP_ALU_INC: case OP_ALU_DEC: case OP_ALU_NEG: case OP_ALU_NOT:
        return 1;
    default: return 0;
    }
}
static inline int is_xmm_op(unsigned op) {
    return op >= OP_XMM_FROM_SCALAR && op <= OP_XMM_XOR;
}

DecodeResult x86_decode_pic(const uint8_t *p, uint32_t avail, int mapped);

/* Stop codes returned by Runner */
enum StopCode {
    STOP_EXIT = 0,          /* exit status in exit_code (0..255) */
    STOP_BUDGET = 1,        /* timeslice / Worker fairness turn */
    STOP_FAULT = 2,         /* architectural fault: vector, error, cr2, rip */
    STOP_UNSUPPORTED = 3,   /* explicit unsupported instruction/syscall */
    STOP_EXTERNAL = 4,      /* external Stop / cancellation */
    STOP_IO_PENDING = 5,    /* pending exclusive I/O ticket */
    STOP_COMPILE_LOOP = 6   /* Tier-1 hot-loop Wasm bytes ready for host compile/bind */
};

/* Relative ELF segment descriptor (bias-independent for PIE) */
typedef struct {
    uint64_t rel_va;   /* va - rel_base (or raw va if ET_EXEC) */
    uint32_t file_off, filesz, memsz, flags;
    uint32_t src_off;  /* offset in RuleStore's compact source buffer */
} RelSegment;

/* Theorem C2: Bias-independent, owner-independent relative dispatch entry (32 B).
   Shared in Layer 1 for immutable W^X ELF images; each Runner owns its own
   private copy, positive-only page-auth bitmap, and jit_slot handles! */
enum { MAX_DISP = 65535, DISP_HT_SIZE = 131072, DISP_HT_MASK = DISP_HT_SIZE - 1 };
enum {
    RDISP_CROSSES_PAGE = 1, /* instruction spans into (rel_pc>>12)+1 */
    RDISP_HAS_PIC_LOOP = 2, /* Layer 1 already caches a compiled PIC Tier-1 loop here */
    RDISP_DIRECT_TGT   = 4  /* direct JMP/JCC/CALL whose tgt_disp is bias-independent */
};
typedef struct {
    uint32_t rel_pc;    /* pc - g_base (bias-independent!) */
    uint16_t flags;     /* RDISP_* */
    uint16_t prof_id;   /* Runner-private hot-loop profile slot (0 = none; zeroed on init) */
    Rule     rule;      /* 16 B inline PIC rule; op == 0 means empty/invalidated */
    uint16_t next_disp; /* 1-based intra-image fallthrough hint */
    uint16_t tgt_disp;  /* 1-based intra-image direct branch/call target hint */
    uint16_t hot_cnt;   /* Runner-private: bit 15 = last_taken, bits 0..14 = back-edge/entry counters */
    uint16_t jit_slot;  /* Runner-private: 0 = unauth, 1 = auth (no JIT), >=2 = auth + Tier-1 (len<<10)|slot */
} DispEntry;
_Static_assert(sizeof(DispEntry) == 32, "DispEntry is 32 bytes (half a cache line)");

#endif
