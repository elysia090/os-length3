#include "type.h"
#include "base.h"
#include "token.h"
#include "source.h"
#include "symbol.h"

Record records[LIM_RECORDS];
Member members[LIM_MEMBERS];
U32 nrecords, nmembers;
U32 va_record;
_Static_assert(PARAMETER_RANGES <= UINT16_MAX + 1u,
               "parameter range identity fits the low halfword");
U32 nenum_types;
U8 enum_rep[LIM_ENUM_TYPES];
_Static_assert(TY_ENUM + LIM_ENUM_TYPES == TY_DERIVED, "enum identities fit the type code");
_Static_assert((unsigned)(RECORD_BASE + LIM_RECORDS) <= QUAL_ATOMIC && LIM_MEMBERS <= UINT16_MAX,
               "half-open type and member indices fit their lanes");
_Static_assert(DERIVED_CAP * 2 <= DERIVED_BUCKETS && !(DERIVED_BUCKETS & (DERIVED_BUCKETS - 1)) &&
                   SIGNATURE_CAP * 2 <= SIGNATURE_BUCKETS &&
                   !(SIGNATURE_BUCKETS & (SIGNATURE_BUCKETS - 1)) &&
                   DERIVED_BUCKETS <= UINT16_MAX + 1u && SIGNATURE_BUCKETS <= UINT16_MAX + 1u,
               "type interning keeps a power-of-two table at most half full");
RuntimeExtent runtime_extents[RUNTIME_EXTENT_CAP];
U32 nruntime_extents, nprototype_extents, nextent_groups;
int capture_parameters;
DerivedType derived[DERIVED_CAP];
Signature signatures[SIGNATURE_CAP];
U16 signature_parameters[SIGNATURE_PARAMETER_CAP];
U32 nsignature_parameters;
_Static_assert(SIGNATURE_PARAMETER_CAP <= UINT16_MAX,
               "signature parameter offsets fit one halfword");
static U16 derived_buckets[DERIVED_BUCKETS], signature_buckets[SIGNATURE_BUCKETS];
U32 nderived, nsignatures;
/* This describes expression values, not the ABI memory class. */
int floating_type(U32 type) { return type - TY_FLOAT <= TY_LDOUBLE - TY_FLOAT; }
U32 derived_type_id(U32 element, U64 extent) {
    const U32 key =
        (element * 0x9e3779b9u) ^ ((U32)extent * 0x85ebca6bu) ^ ((U32)(extent >> 32) * 0xc2b2ae35u);
    U32 bucket = (key ^ (key >> 16)) & (DERIVED_BUCKETS - 1u);
    for (;;) {
        const U32 i = derived_buckets[bucket] - 1u;
        if (i >= nderived || derived[i].bucket != bucket) break;
        const DerivedType *entry = derived + i;
        if (entry->element == element && entry->extent == extent) return DERIVED_BASE + i;
        bucket = (bucket + 1u) & (DERIVED_BUCKETS - 1u);
    }
    if (nderived == (hosted_language ? DERIVED_CAP : COMPACT_DERIVED)) {
        fail(tok[pos].offset, "too many derived types");
        return TY_INT;
    }
    derived[nderived] =
        (DerivedType){.extent = extent, .element = (U16)element, .bucket = (U16)bucket};
    derived_buckets[bucket] = (U16)(nderived + 1u);
    return DERIVED_BASE + nderived++;
}
U32 signature_type(U32 result, const U32 *params, U32 count, U32 style) {
    U32 key = (result + count * 0x9e3779b9u) ^ (style << 18);
    for (U32 i = 0; i < count; i++) key = (key ^ params[i]) * 16777619u;
    U32 bucket = (key ^ (key >> 16)) & (SIGNATURE_BUCKETS - 1u);
    for (;;) {
        const U32 i = signature_buckets[bucket] - 1u;
        if (i >= nsignatures || signatures[i].bucket != bucket) break;
        const Signature *sig = signatures + i;
        if (sig->result == result && sig->count == count && sig->style == style) {
            const U16 *existing = signature_params(sig);
            U32 j = 0;
            while (j < count && params[j] == existing[j]) ++j;
            if (j == count) return SIGNATURE_BASE + i;
        }
        bucket = (bucket + 1u) & (SIGNATURE_BUCKETS - 1u);
    }
    if (nsignatures == (hosted_language ? SIGNATURE_CAP : COMPACT_SIGNATURES)) {
        fail(tok[pos].offset, "too many function types");
        return TY_INT;
    }
#if COZAIC_LARGE_HOST
    if (count > SIGNATURE_PARAMETER_CAP - nsignature_parameters) {
        fail(tok[pos].offset, "too many function type parameters");
        return TY_INT;
    }
#endif
    Signature *sig = signatures + nsignatures;
    sig->result = (U16)result;
    sig->count = (U16)count;
    sig->style = (U8)style;
    sig->bucket = (U16)bucket;
    sig->first_param = (U16)nsignature_parameters;
    sig->abi_plan = (U8)(style == SIG_VARIADIC || needs_abi_plan(result));
    for (U32 i = 0; i < count; i++) {
        signature_parameters[nsignature_parameters++] = (U16)params[i];
        sig->abi_plan |= (U8)needs_abi_plan(params[i]);
    }
    signature_buckets[bucket] = (U16)(nsignatures + 1u);
    return SIGNATURE_BASE + nsignatures++;
}
U32 pointer_to(U32 type) {
    switch (type) {
    case TY_CHAR | QUAL_CONST: return TY_PCONST_CHAR;
    case TY_U8 | QUAL_CONST: return TY_PCONST_UCHAR;
    case TY_U8: return TY_PUCHAR;
    case TY_ULONG: return TY_PULONG;
    default: return derived_type_id(type, 0);
    }
}
U32 pointed_type(U32 type) {
    switch (type) {
    case TY_PCONST_CHAR: return TY_CHAR | QUAL_CONST;
    case TY_PCONST_UCHAR: return TY_U8 | QUAL_CONST;
    case TY_PUCHAR: return TY_U8;
    case TY_PULONG: return TY_ULONG;
    default:
        if (derived_type(type)) return derived[type - DERIVED_BASE].element;
        return NO_TYPE;
    }
}
/* In C17, qualifying an array typedef qualifies its element type.
 * Keep that rule in type construction so decay never drops it. */
U32 qualify(U32 type, U32 qualifiers) {
    if (!qualifiers) return type;
    const U32 plain = unqualified(type);
    if (array_type(plain)) {
        const DerivedType *array = derived + plain - DERIVED_BASE;
        const U32 element = qualify(array->element, qualifiers);
        return derived_type_id(element, array->extent);
    }
    return type | qualifiers;
}
int variably_modified(U32 type) {
    for (;;) {
        type = unqualified(type);
        if (type < TY_DERIVED) return 0;
        if (runtime_array(type)) return 1;
        if (!array_type(type) && !pointer_type(type)) return 0;
        type = pointed_type(type);
    }
}
int compatible_type(U32 a, U32 b) {
    if (a == b) return 1;
    if ((a & QUALIFIERS) != (b & QUALIFIERS)) return 0;
    a = unqualified(a);
    b = unqualified(b);
    if (pointer_type(a) && pointer_type(b))
        return compatible_type(pointed_type(a), pointed_type(b));
    if (array_type(a) && array_type(b)) {
        const DerivedType *l = derived + a - DERIVED_BASE, *r = derived + b - DERIVED_BASE;
        return (l->extent == r->extent || l->extent == ARRAY_UNSIZED ||
                r->extent == ARRAY_UNSIZED || variable_extent(l->extent) ||
                variable_extent(r->extent)) &&
               compatible_type(l->element, r->element);
    }
    if (function_type(a) && function_type(b)) {
        const Signature *l = signatures + a - SIGNATURE_BASE, *r = signatures + b - SIGNATURE_BASE;
        if (!compatible_type(l->result, r->result)) return 0;
        if ((l->style == SIG_VARIADIC) != (r->style == SIG_VARIADIC)) return 0;
        if (l->style == SIG_UNPROTOTYPED || r->style == SIG_UNPROTOTYPED) {
            const Signature *prototype = l->style == SIG_UNPROTOTYPED ? r : l;
            const U16 *params = signature_params(prototype);
            for (U32 i = 0; i < prototype->count; i++)
                if (narrow_integer(params[i]) || params[i] == TY_FLOAT) return 0;
            return 1;
        }
        if (l->count != r->count) return 0;
        const U16 *left = signature_params(l), *right = signature_params(r);
        for (U32 i = 0; i < l->count; i++)
            if (!compatible_type(left[i], right[i])) return 0;
        return 1;
    }
    return !(enum_type(a) && enum_type(b)) && representation(a) == representation(b);
}
/* Called only after compatibility has been established. In particular,
 * an incomplete array inherits the bound of its complete counterpart. */
U32 composite_type(U32 a, U32 b) {
    if (a == b) return a;
    const U32 qualifiers = a & QUALIFIERS;
    a = unqualified(a);
    b = unqualified(b);
    if (pointer_type(a))
        return pointer_to(composite_type(pointed_type(a), pointed_type(b))) | qualifiers;
    if (array_type(a)) {
        U64 extent = array_extent(a), right = array_extent(b);
        if (extent == ARRAY_UNSIZED || extent == ARRAY_PROTOTYPE ||
            (variable_extent(extent) && right < ARRAY_RUNTIME))
            extent = right;
        return derived_type_id(composite_type(pointed_type(a), pointed_type(b)), extent);
    }
    if (function_type(a)) {
        const Signature *left = signatures + a - SIGNATURE_BASE,
                        *right = signatures + b - SIGNATURE_BASE;
        const Signature *prototype = left->style == SIG_UNPROTOTYPED ? right : left;
        const U16 *lp = signature_params(left), *rp = signature_params(right);
        U32 params[prototype->count ? prototype->count : 1u];
        for (U32 i = 0; i < prototype->count; i++)
            params[i] = left->style == SIG_UNPROTOTYPED    ? rp[i]
                        : right->style == SIG_UNPROTOTYPED ? lp[i]
                                                           : composite_type(lp[i], rp[i]);
        return signature_type(composite_type(left->result, right->result), params, prototype->count,
                              prototype->style) |
               qualifiers;
    }
    return a | qualifiers;
}
/* SysV carrier width does not give a pointer integer rank or operations. */
int qword_scalar(U32 type) { return wide_integer(type) || pointer_type(type); }
U32 object_bytes(U32 type) {
    const U32 ty = unqualified(type);
    if (ty <= TY_ULLONG) return 4u << (ty >= TY_LONG);
    if (narrow_integer(ty)) return ty == TY_S16 || ty == TY_U16 ? 2u : 1u;
    if (floating_type(ty)) return 4u << (ty - TY_FLOAT);
    if (complex_type(ty)) return 8u << (ty - TY_FLOAT_COMPLEX);
    return 4u << (word_pair(ty) || pointer_type(ty));
}
U64 object_size(U32 ty) {
    ty = unqualified(ty);
    if (ty < TY_DERIVED) return object_bytes(ty);
    if (agg(ty)) return records[ty - RECORD_BASE].size;
    if (!array_type(ty)) return object_bytes(ty);
    const DerivedType *t = derived + ty - DERIVED_BASE;
    if (variable_extent(t->extent)) return 0;
    return t->extent * object_size(t->element);
}
U32 object_alignment(U32 ty) {
    ty = unqualified(ty);
    while (array_type(ty)) ty = unqualified(pointed_type(ty));
    if (complex_type(ty)) return object_bytes(complex_component(ty));
    return agg(ty) ? records[ty - RECORD_BASE].alignment : object_bytes(ty);
}
static U8 merge_abi_classes(U8 a, U8 b) {
    if (a == b || b == ABI_EMPTY) return a;
    if (a == ABI_EMPTY) return b;
    if (a == ABI_MEMORY || b == ABI_MEMORY) return ABI_MEMORY;
    if (a == ABI_INTEGER || b == ABI_INTEGER) return ABI_INTEGER;
    if (a >= ABI_X87 || b >= ABI_X87) return ABI_MEMORY;
    return ABI_SSE;
}
static void classify_bytes(AbiType *out, U32 offset, U32 bytes, U8 kind) {
    if (!bytes) return;
    const U32 first = offset / 8u, last = (offset + bytes - 1u) / 8u;
    for (U32 i = first; i <= last; i++) out->lane[i] = merge_abi_classes(out->lane[i], kind);
}
static void classify_object(AbiType *out, U32 type, U32 offset) {
    type = unqualified(type);
    if (array_type(type)) {
        const U32 element = pointed_type(type), width = (U32)object_size(element);
        const U64 count = array_extent(type);
        if (count == ARRAY_UNSIZED) return;
        for (U32 i = 0; i < count; i++) classify_object(out, element, offset + i * width);
    } else if (agg(type)) {
        const Record *r = records + type - RECORD_BASE;
        for (U32 row = r->first; row; row = members[row - 1u].next) {
            const Member *m = members + row - 1u;
            if (m->flags & MEMBER_FLEXIBLE) continue;
            const U32 start = offset + (U32)m->offset;
            /* A small packed record can still use registers. Only a field at
             * an offset incompatible with its natural type forces MEMORY. */
            if ((r->flags & RECORD_PACKED) && (start & (object_alignment(m->type) - 1u))) {
                out->lane[0] = ABI_MEMORY;
                return;
            }
            if (m->flags & MEMBER_BIT_FIELD)
                classify_bytes(out, start, (m->shift + m->width + 7u) / 8u, ABI_INTEGER);
            else
                classify_object(out, m->type, start);
        }
    } else if (type == TY_LDOUBLE) {
        classify_bytes(out, offset, 8, ABI_X87);
        classify_bytes(out, offset + 8u, 8, ABI_X87UP);
    } else
        classify_bytes(out, offset, object_bytes(type),
                       floating_or_complex(type) ? ABI_SSE : ABI_INTEGER);
}
static AbiType describe_abi(U32 type) {
    if (type == TY_VOID) return (AbiType){0};
    const U64 size = object_size(type);
    AbiType result = {.width = size > UINT32_MAX ? UINT32_MAX : (U32)size,
                      .alignment = object_alignment(type)};
    if (type == TY_LDOUBLE_COMPLEX) {
        result.lane[0] = ABI_COMPLEX_X87;
        return result;
    }
    if (size > 16u || !size) {
        result.lane[0] = ABI_MEMORY;
        return result;
    }
    if (agg(type) || array_type(type) || complex_type(type))
        classify_object(&result, type, 0);
    else if (type == TY_LDOUBLE) {
        result.lane[0] = ABI_X87;
        result.lane[1] = ABI_X87UP;
    } else
        result.lane[0] = floating_type(type) ? ABI_SSE : ABI_INTEGER;
    if (result.lane[0] == ABI_MEMORY || result.lane[1] == ABI_MEMORY ||
        (result.lane[1] == ABI_X87UP && result.lane[0] != ABI_X87)) {
        result.lane[0] = ABI_MEMORY;
        result.lane[1] = ABI_EMPTY;
    } else
        for (U32 i = 0; i < ABI_LANES; i++) {
            result.gp_count += result.lane[i] == ABI_INTEGER;
            result.sse_count += result.lane[i] == ABI_SSE;
        }
    return result;
}
AbiType classify_abi(U32 type) {
    static AbiType record_abi[LIM_RECORDS];
    if (!agg(type)) return describe_abi(type);
    const U32 index = type - RECORD_BASE;
    const U8 flags = records[index].flags;
    if ((flags & RECORD_PACKED_MEMBER) ||
        ((flags & (RECORD_PACKED | RECORD_FLEXIBLE)) == (RECORD_PACKED | RECORD_FLEXIBLE))) {
        fail(tok[pos].offset, "cannot pass nested or flexible packed records by value");
        return (AbiType){0};
    }
    if (!(flags & RECORD_ABI_CACHED)) {
        record_abi[index] = describe_abi(type);
        records[index].flags |= RECORD_ABI_CACHED;
    }
    return record_abi[index];
}
/* Each register bank numbers its own class. In the two-eightbyte
 * profile only an earlier lane of the same class advances its index. */
U32 lane_register(const AbiType *type, U32 lane, U32 first_gp, U32 first_sse) {
    const U8 kind = type->lane[lane];
    return (kind == ABI_INTEGER ? first_gp : first_sse) + (lane == 1 && kind == type->lane[0]);
}
AbiArgument assign_argument(AbiArguments *state, U32 type) {
    const AbiType shape = classify_abi(type);
    AbiArgument arg = {
        .type = shape, .first_gp = (U8)state->gp_used, .first_sse = (U8)state->sse_used};
    if (shape.lane[0] >= ABI_X87 || shape.lane[1] >= ABI_X87 ||
        state->gp_used + shape.gp_count > ABI_GP_ARGS ||
        state->sse_used + shape.sse_count > ABI_SSE_ARGS) {
        const U32 alignment = shape.alignment < 8u ? 8u : shape.alignment;
        const U64 start = layout_align(state->stack_bytes, alignment);
        const U64 end = start + layout_align(shape.width, 8u);
        if (end > INT32_MAX) {
            fail(tok[pos].offset, "SysV argument area exceeds target capacity");
            return arg;
        }
        arg.on_stack = 1;
        arg.offset = (U32)start;
        state->stack_bytes = (U32)end;
        if (alignment > state->stack_alignment) state->stack_alignment = alignment;
    } else {
        state->gp_used += shape.gp_count;
        state->sse_used += shape.sse_count;
    }
    return arg;
}
U64 integer_bits(U64 value, U32 ty) {
    if (ty == TY_BOOL) return value != 0;
    const U64 mask = integer_mask(ty), sign = (mask >> 1) + 1;
    const U64 low = value & mask;
    return low | (!unsigned_integer(ty) && (low & sign) ? ~mask : 0ull);
}
/* At a higher signed rank, all lower unsigned values fit iff the
 * higher width is greater. Otherwise set the high rank's unsigned bit.
 * LOWER-BOUND.md, Distinct LP64 long-long ranks. */
U32 usual_integer_type(U32 a, U32 b) {
    if (a == b) return promote(a);
    a = promote(a);
    b = promote(b);
    const U32 hi = a > b ? a : b, lo = a > b ? b : a;
    return hi | (unsigned_integer(lo) && wide_integer(hi) == wide_integer(lo));
}
