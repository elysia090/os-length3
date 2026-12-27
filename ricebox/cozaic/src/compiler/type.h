#ifndef COZAIC_TYPE_H
#define COZAIC_TYPE_H

#include "base.h"

/* The promoted LP64 ranks have adjacent signed/unsigned codes.
 * Narrow types keep their own storage and argument type. */
enum {
    TY_INT = 0,
    TY_UINT,
    TY_LONG,
    TY_ULONG,
    TY_LLONG,
    TY_ULLONG,
    TY_VOID,
    TY_S8,
    TY_U8,
    TY_S16,
    TY_U16,
    TY_CHAR,
    TY_BOOL,
    TY_PCONST_CHAR,
    TY_PCONST_UCHAR,
    TY_PUCHAR,
    TY_PULONG,
    TY_FLOAT,
    TY_DOUBLE,
    TY_LDOUBLE,
    TY_FLOAT_COMPLEX,
    TY_DOUBLE_COMPLEX,
    TY_LDOUBLE_COMPLEX,
    TY_ENUM = 64,
    TY_DERIVED = 128,
    WIDE_TYPES = TY_ULLONG - TY_LONG + 1
};
enum { MEMBER_BIT_FIELD = 1u, MEMBER_ANONYMOUS = 2u, MEMBER_FLEXIBLE = 4u };
typedef struct {
    U64 offset;
    TokenIndex name;
    U16 type, next;
    U8 width, shift, flags;
} Member;
enum {
    RECORD_UNION = 1u,
    RECORD_FLEXIBLE = 2u,
    RECORD_CONST = 4u,
    RECORD_WORD_PAIR = 8u,
    RECORD_ABI_CACHED = 16u,
    RECORD_PACKED = 32u,
    RECORD_PACKED_MEMBER = 64u,
    RECORD_ATOMIC_FORWARD = 128u
};
typedef struct {
    U64 size;
    U32 alignment, complete_at;
    U16 first, last, count;
    U8 flags;
} Record;
#define NO_TYPE      ((U32) - 1)
#define TYPE_KEYWORD ((U32) - 2)
enum {
    QUAL_ATOMIC = 1u << 12,
    QUAL_CONST = 1u << 13,
    QUAL_VOLATILE = 1u << 14,
    QUAL_RESTRICT = 1u << 15,
    QUALIFIERS = QUAL_ATOMIC | QUAL_CONST | QUAL_VOLATILE | QUAL_RESTRICT
};
/* Intern derived types in dense arrays. Buckets index the full type key,
 * so repeating a declarator does not walk earlier declarations. */
/* These native-large budgets share one type identity space; base IDs
 * below DERIVED_BASE and the three half-open ranges must not use
 * any qualifier bit. Derived/signature buckets stay at most half full. */
enum {
    DERIVED_BASE = TY_DERIVED,
    COMPACT_DERIVED = 1024,
    DERIVED_CAP = COZAIC_LARGE_HOST ? 1536 : COMPACT_DERIVED,
    DERIVED_BUCKETS = COZAIC_LARGE_HOST ? 4096 : 2048,
    SIGNATURE_BASE = DERIVED_BASE + DERIVED_CAP,
    COMPACT_SIGNATURES = 256,
    SIGNATURE_CAP = COZAIC_LARGE_HOST  ? 2048
                    : COZAIC_WIDE_HOST ? 512
                                       : COMPACT_SIGNATURES,
    SIGNATURE_BUCKETS = 2 * SIGNATURE_CAP,
    RECORD_BASE = SIGNATURE_BASE + SIGNATURE_CAP
};
typedef struct {
    U64 extent;
    U16 element, bucket;
} DerivedType; /* zero extent denotes a pointer */
enum SignatureStyle { SIG_PROTOTYPE, SIG_UNPROTOTYPED, SIG_VARIADIC };
typedef struct {
    U16 result, count, bucket, first_param;
    U8 style, abi_plan;
} Signature;
#define ARRAY_UNSIZED   (~0ull)
#define ARRAY_RUNTIME   (1ull << 63)
#define ARRAY_PROTOTYPE (ARRAY_RUNTIME | (1ull << 62))
enum { RUNTIME_EXTENT_CAP = 384 };
typedef struct {
    U64 count;
    U32 node, element, site, home, group;
} RuntimeExtent;
/* Each interned signature owns only its actual parameter types. */
enum { SIGNATURE_PARAMETER_CAP = COZAIC_LARGE_HOST ? UINT16_MAX : SIGNATURE_CAP * LIM_ARGS };
/* SysV AMD64 classification for ordinary C objects. The profile uses
 * scalar integer, SSE and x87 carriers, with at most two record lanes. */
enum AbiClass { ABI_EMPTY, ABI_INTEGER, ABI_SSE, ABI_X87, ABI_X87UP, ABI_COMPLEX_X87, ABI_MEMORY };
enum { ABI_GP_ARGS = 6, ABI_SSE_ARGS = 8, ABI_LANES = 2 };
typedef struct {
    U8 lane[ABI_LANES], gp_count, sse_count;
    U32 width, alignment;
} AbiType;
typedef struct {
    U32 gp_used, sse_used, stack_bytes, stack_alignment;
} AbiArguments;
typedef struct {
    AbiType type;
    /* Stack argument offset, or a private register home in a call packet. */
    U32 offset;
    U8 first_gp, first_sse, on_stack;
} AbiArgument;

extern Record records[LIM_RECORDS];
extern Member members[LIM_MEMBERS];
extern U32 nrecords, nmembers;
extern U32 va_record;
extern U32 nenum_types;
extern U8 enum_rep[LIM_ENUM_TYPES];
extern RuntimeExtent runtime_extents[RUNTIME_EXTENT_CAP];
extern U32 nruntime_extents, nprototype_extents, nextent_groups;
extern int capture_parameters;
extern DerivedType derived[DERIVED_CAP];
extern Signature signatures[SIGNATURE_CAP];
extern U16 signature_parameters[SIGNATURE_PARAMETER_CAP];
extern U32 nsignature_parameters;
extern U32 nderived, nsignatures;

int floating_type(U32 type);
U32 derived_type_id(U32 element, U64 extent);
U32 signature_type(U32 result, const U32 *params, U32 count, U32 style);
U32 pointer_to(U32 type);
U32 pointed_type(U32 type);
U32 qualify(U32 type, U32 qualifiers);
int variably_modified(U32 type);
int compatible_type(U32 a, U32 b);
U32 composite_type(U32 a, U32 b);
int qword_scalar(U32 type);
U32 object_bytes(U32 type);
U64 object_size(U32 ty);
U32 object_alignment(U32 ty);
AbiType classify_abi(U32 type);
U32 lane_register(const AbiType *type, U32 lane, U32 first_gp, U32 first_sse);
AbiArgument assign_argument(AbiArguments *state, U32 type);
U64 integer_bits(U64 value, U32 ty);
U32 usual_integer_type(U32 a, U32 b);

static inline U32 unqualified(U32 type) { return type & ~QUALIFIERS; }
static inline int narrow_integer(U32 ty) { return ty - TY_S8 <= TY_BOOL - TY_S8; }
static inline int enum_type(U32 ty) { return ty - TY_ENUM < LIM_ENUM_TYPES; }
static inline U32 representation(U32 ty) { return enum_type(ty) ? enum_rep[ty - TY_ENUM] : ty; }
static inline int complete_enum(U32 ty) { return enum_type(ty) && representation(ty) != TY_VOID; }
static inline int value_integer(U32 ty) {
    return ty <= TY_ULLONG || narrow_integer(ty) || complete_enum(ty);
}
static inline int wide_integer(U32 ty) { return ty - TY_LONG < WIDE_TYPES; }
static inline int unsigned_integer(U32 ty) {
    ty = representation(ty);
    return ty <= TY_ULLONG ? (int)(ty & 1u) : ty == TY_U8 || ty == TY_U16 || ty == TY_BOOL;
}
static inline U32 promote(U32 ty) { return narrow_integer(ty) ? TY_INT : representation(ty); }
static inline int opaque_pointer(U32 type) {
    return type - TY_PCONST_CHAR <= TY_PULONG - TY_PCONST_CHAR;
}
static inline const U16 *signature_params(const Signature *sig) {
    return signature_parameters + sig->first_param;
}
static inline int agg(U32 type) { return type - RECORD_BASE < LIM_RECORDS; }
static inline int word_pair(U32 type) {
    return agg(type) && (records[type - RECORD_BASE].flags & RECORD_WORD_PAIR);
}
static inline int complex_type(U32 type) {
    return type - TY_FLOAT_COMPLEX <= TY_LDOUBLE_COMPLEX - TY_FLOAT_COMPLEX;
}
static inline int floating_or_complex(U32 type) {
    return type - TY_FLOAT <= TY_LDOUBLE_COMPLEX - TY_FLOAT;
}
static inline U32 complex_component(U32 type) { return type - (TY_FLOAT_COMPLEX - TY_FLOAT); }
static inline int composite_value(U32 type) {
    return complex_type(type) || (agg(type) && !word_pair(type));
}
static inline U32 default_argument_type(U32 type) {
    if (type == TY_FLOAT) return TY_DOUBLE;
    return value_integer(type) ? promote(type) : type;
}
static inline int floating_operands(U32 a, U32 b) {
    return (a | b) >= TY_FLOAT && (floating_or_complex(a) || floating_or_complex(b));
}
static inline int needs_abi_plan(U32 type) {
    return floating_or_complex(type) || (agg(type) && !word_pair(type));
}
static inline int complete_record(U32 type, U32 use) {
    return records[type - RECORD_BASE].complete_at <= use;
}
static inline int derived_type(U32 type) { return type - DERIVED_BASE < DERIVED_CAP; }
static inline int function_type(U32 type) { return type - SIGNATURE_BASE < SIGNATURE_CAP; }
static inline int array_type(U32 type) {
    return derived_type(type) && derived[type - DERIVED_BASE].extent != 0;
}
static inline int pointer_type(U32 type) {
    return opaque_pointer(type) || (derived_type(type) && !derived[type - DERIVED_BASE].extent);
}
static inline U64 array_extent(U32 type) {
    return derived[unqualified(type) - DERIVED_BASE].extent;
}
static inline int variable_extent(U64 extent) {
    return extent >= ARRAY_RUNTIME && extent != ARRAY_UNSIZED;
}
static inline int runtime_array(U32 type) {
    return array_type(type) && variable_extent(array_extent(type));
}
static inline U32 integer_width(U32 ty) { return object_bytes(ty) * 8u; }
static inline U64 integer_mask(U32 ty) { return ~0ull >> (64u - integer_width(ty)); }

#endif
