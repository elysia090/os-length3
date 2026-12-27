#include "static-object.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "elf/object.h"
#include "symbol.h"
#include "constant.h"
#include "literal.h"
#include "scope.h"
#include "name.h"
#include "tree.h"
#include "complex-constant.h"
#include "initializer.h"

U8 static_values[STATIC_VALUES_CAP];
U32 reserve_data(U32 name, U32 type, U32 qualifiers, U32 alignment, U32 state) {
    if (nd == data_limit) {
        fail(tok[name].offset, "too many global data symbols");
        return 0;
    }
    const U32 slot = nd++;
    data[slot] = (Data){.name = name,
                        .ty = type,
                        .qualifiers = qualifiers,
                        .payload = NO_TYPE,
                        .alignment = (U16)alignment,
                        .defined = (U8)state,
                        .block_only = 1};
    return slot;
}
void string_bytes(Buf *b, U32 first, U32 units, enum StringEncoding encoding) {
    const U32 width = object_bytes(string_element(encoding));
    for (U32 at = first; units && string_token(tok[at].kind) && !errmsg; ++at) {
        const Tok *segment = tok + at;
        const U32 end = segment->offset + segment->len;
        U32 cursor = string_open(segment->offset, (enum StringEncoding)(segment->kind - T_STRING));
        while (units && cursor + 1u < end && !errmsg) {
            U32 count;
            const U32 value = string_unit(&cursor, end, encoding, &count);
            /* A multi-unit scalar is packed in source order. Each
             * individual target code unit is stored little-endian. */
            while (count && units) {
                const U32 unit = value >> ((--count) * 8u * width);
                for (U32 j = 0; j < width; j++) put(b, unit >> (8u * j));
                --units;
            }
        }
    }
    if (units)
        for (U32 j = 0; j < width; j++) put(b, 0);
}
/* The initializer has already checked the array bound. At most the
 * implicit terminator is omitted, so every explicit unit matters. */
static int nonzero_string(U32 first, enum StringEncoding encoding) {
    for (U32 at = first; string_token(tok[at].kind); ++at) {
        const Tok *segment = tok + at;
        const U32 end = segment->offset + segment->len;
        U32 cursor = string_open(segment->offset, (enum StringEncoding)(segment->kind - T_STRING));
        while (cursor + 1u < end && !errmsg) {
            U32 count;
            if (string_unit(&cursor, end, encoding, &count)) return 1;
        }
    }
    return 0;
}
DataReference data_references[DATA_REFERENCE_CAP];
/* A pointer field occupies an aligned eight-byte slot. A live ledger
 * row points back to its slot, so a new object needs no index clear.
 * See test/perf/elf.md for the reordered-initializer comparison. */
static U16 reference_slots[STATIC_VALUES_CAP / 8];
U32 ndata_references;
U32 nstatic_values;
static void overwrite_addresses(U32 first, U32 offset, U32 end) {
    for (U32 slot = offset / 8; slot < (end + 7u) / 8; slot++) {
        const U32 row = reference_slots[slot] - 1u;
        if (row >= first && row < ndata_references && data_references[row].offset / 8 == slot)
            data_references[row].address.kind = ADDRESS_INTEGER;
    }
}
static U8 *reserve_static_values(Data *d, U64 size) {
    if (size > STATIC_VALUES_CAP - nstatic_values) {
        fail(tok[d->name].offset, "initialized global objects exceed storage capacity");
        return 0;
    }
    d->payload = nstatic_values;
    nstatic_values += (U32)size;
    return static_values + d->payload;
}
static U8 *materialize_static_values(Data *d, U64 size) {
    U8 *values = reserve_static_values(d, size);
    if (values) HOST_FILL(values, 0, (U32)size);
    return values;
}
U32 predefined_function_name(Body *x, U32 site) {
    if (!x) {
        fail(tok[site].offset, "__func__ requires a function body");
        return 0;
    }
    if (!x->function_name_object) {
        const U32 name = x->f->name, length = identifier_length(name);
        const U32 type = derived_type_id(TY_CHAR | QUAL_CONST, length + 1u);
        const U32 slot = reserve_data(site, type, 0, 0, DATA_LOCAL_VALUE);
        if (errmsg) return 0;
        U8 *value = reserve_static_values(data + slot, length + 1u);
        if (!value) return 0;
        Buf text = {0, length, value};
        write_identifier(&text, name);
        value[length] = 0;
        x->function_name_object = slot + 1u;
        ++nblock_static;
    }
    const U32 slot = x->function_name_object - 1u;
    return leaf_at(A_DATA, data[slot].ty, slot, 0, tok[site].offset);
}
static int constant_address(U32 id, StaticAddress *result, U32 depth);
static int constant_place(U32 id, StaticAddress *result, U32 depth) {
    const Node *n = ast + id;
    if (depth > EXPRESSION_PARSE_DEPTH) return 0;
    switch (n->kind) {
    case A_DATA: *result = (StaticAddress){.symbol = n->value, .kind = ADDRESS_DATA}; return 1;
    case A_FUNCTION:
        *result = (StaticAddress){.symbol = n->value, .kind = ADDRESS_FUNCTION};
        return 1;
    case A_STRING: *result = (StaticAddress){.symbol = n->value, .kind = ADDRESS_LITERAL}; return 1;
    case A_DEREF: return constant_address(n->a, result, depth + 1u);
    case A_MEMBER:
        if (!constant_place(n->a, result, depth + 1u)) return 0;
        result->addend += member_offset(n);
        return 1;
    default: return 0;
    }
}
static int constant_address(U32 id, StaticAddress *result, U32 depth) {
    if (!id || errmsg || depth > EXPRESSION_PARSE_DEPTH) return 0;
    const Node *n = ast + id;
    if (value_integer(n->ty)) {
        result->addend =
            evaluate_constant(id, "expected an integer constant in address initializer");
        return !errmsg;
    }
    if (n->kind == A_ADDRESS) return constant_place(n->a, result, depth + 1u);
    if (n->kind == A_CAST) return constant_address(n->a, result, depth + 1u);
    if (n->kind == A_CHOICE) {
        const U64 cond = evaluate_constant(n->a, "expected constant address condition");
        return constant_address(cond ? n->b : n->c, result, depth + 1u);
    }
    if (n->kind == A_POINTER_OP && pointer_type(n->ty)) {
        if (!constant_address(n->a, result, depth + 1u)) return 0;
        const U64 count = evaluate_constant(n->b, "expected constant pointer offset");
        const U64 stride = element_size(n), delta = count * stride;
        result->addend += n->op == '-' ? 0ull - delta : delta;
        return !errmsg;
    }
    return (array_type(n->ty) || function_type(n->ty)) && constant_place(id, result, depth + 1u);
}
int constant_pointer_difference(const Node *n, U64 *value) {
    /* musl's portable offsetof spelling subtracts addresses relative
     * to the same base. No address relocation survives the subtraction. */
    if (n->op != '-' || n->ty != TY_LONG) return 0;
    StaticAddress a = {0}, b = {0};
    if (!constant_address(n->a, &a, 0) || !constant_address(n->b, &b, 0) || a.kind != b.kind ||
        a.symbol != b.symbol)
        return 0;
    const U64 stride = element_size(n);
    if (!stride) return 0;
    const U64 delta = a.addend - b.addend;
    *value = delta >> 63 ? 0ull - (0ull - delta) / stride : delta / stride;
    return 1;
}
static RealBits static_scalar(U32 id, U32 ty, StaticAddress *address) {
    if (pointer_type(ty) || ((ty == TY_BOOL) && pointer_type(value_type(id)))) {
        if (!constant_address(id, address, 0)) {
            fail(ast[id].site, "expected an address constant initializer");
            return (RealBits){0};
        }
        if (ty == TY_BOOL) {
            const int truth = address->kind != ADDRESS_INTEGER || address->addend != 0;
            address->kind = ADDRESS_INTEGER;
            return (RealBits){(U64)truth, 0};
        }
        return (RealBits){address->kind == ADDRESS_INTEGER ? address->addend : 0, 0};
    }
    return arithmetic_initializer(id, ty);
}
/* Evaluate the planned entries in source order. A writable object keeps
 * no bytes until the first nonzero one, so large zero objects are free. */
static void write_static_object(Data *d, U32 type, U32 first, int virtual_storage) {
    d->first_ref = (U16)ndata_references;
    const int buffered = array_type(type) || agg(type) || type == TY_LDOUBLE || complex_type(type);
    const int zero_storage = buffered && virtual_storage;
    const U64 size = buffered ? object_size(type) : 0;
    U8 *object = buffered && !zero_storage ? materialize_static_values(d, size) : 0;
    if (errmsg) return;
    U32 high = 0;
    int overwrite = 0;
    for (U32 i = first; i && !errmsg; i = initializers[i - 1u].next) {
        const Initializer *entry = initializers + i - 1u;
        const U32 end = entry->offset + entry->bytes;
        if (entry->offset < high) {
            overwrite = 1;
            if (d->first_ref != ndata_references)
                overwrite_addresses(d->first_ref, entry->offset, end);
        }
        if (end > high) high = end;
        if (entry->kind == INIT_CLEAR) {
            if (object)
                for (U32 j = entry->offset; j < end; j++) object[j] = 0;
        } else if (entry->kind == INIT_STRING) {
            U32 end_token;
            const enum StringEncoding encoding = string_sequence(entry->node, &end_token);
            if (!object && nonzero_string(entry->node, encoding))
                object = materialize_static_values(d, size);
            if (object && !errmsg) {
                Buf payload = {0, entry->bytes, object + entry->offset};
                string_bytes(&payload, entry->node,
                             entry->bytes / object_bytes(string_element(encoding)), encoding);
            }
        } else if (complex_type(entry->ty)) {
            const ComplexBits value = complex_initializer(entry->node, entry->ty);
            const U32 real = complex_component(entry->ty), width = object_bytes(real);
            if (!object && !errmsg &&
                (value.real.bits || value.imag.bits ||
                 (width == 16 && (value.real.exponent || value.imag.exponent))))
                object = materialize_static_values(d, size);
            for (U32 j = 0; j < 2 && object && !errmsg; j++) {
                U8 *dest = object + entry->offset + j * width;
                const RealBits part = j ? value.imag : value.real;
                const U32 bytes = width == 16 ? 8u : width;
                for (U32 k = 0; k < bytes; k++) dest[k] = (U8)(part.bits >> (8u * k));
                if (width == 16) {
                    dest[8] = (U8)part.exponent;
                    dest[9] = (U8)(part.exponent >> 8);
                    for (U32 k = 10; k < 16; k++) dest[k] = 0;
                }
            }
        } else {
            StaticAddress address = {0};
            const RealBits value = static_scalar(entry->node, entry->ty, &address);
            const U64 bits = value.bits;
            if (!buffered)
                d->value = bits;
            else if (entry->kind == INIT_BIT_FIELD) {
                const Member *m = members + entry->member - 1u;
                const U64 mask = (~0ull >> (64u - m->width)) << m->shift;
                const U64 value = (bits << m->shift) & mask;
                if (!object && !errmsg && value) object = materialize_static_values(d, size);
                for (U32 j = 0; j < entry->bytes && object && !errmsg; j++) {
                    const U8 touched = (U8)(mask >> (8u * j));
                    U8 *byte = object + entry->offset + j;
                    *byte = (U8)((*byte & ~touched) | ((value >> (8u * j)) & touched));
                }
            } else if (!errmsg) {
                const U64 stored =
                    entry->bytes >= 8u ? bits : bits & ((1ull << (entry->bytes * 8u)) - 1u);
                if (!object && (stored || address.kind != ADDRESS_INTEGER ||
                                (entry->ty == TY_LDOUBLE && value.exponent)))
                    object = materialize_static_values(d, size);
                if (errmsg) return;
                if (object) {
                    U8 *dest = object + entry->offset;
                    if (entry->ty == TY_LDOUBLE) {
                        for (U32 j = 0; j < 8; j++) dest[j] = (U8)(bits >> (8u * j));
                        dest[8] = (U8)value.exponent;
                        dest[9] = (U8)(value.exponent >> 8);
                        for (U32 j = 10; j < 16; j++) dest[j] = 0;
                    } else
                        for (U32 j = 0; j < entry->bytes; j++) dest[j] = (U8)(bits >> (8u * j));
                }
            }
            if (address.kind != ADDRESS_INTEGER) {
                if (ndata_references == DATA_REFERENCE_CAP) {
                    fail(tok[d->name].offset, "too many static address initializers");
                    return;
                }
                data_references[ndata_references] = (DataReference){address, entry->offset};
                reference_slots[entry->offset / 8] = (U16)++ndata_references;
            }
        }
    }
    U32 keep = d->first_ref;
    for (U32 i = d->first_ref; i < ndata_references && !errmsg; i++) {
        const DataReference ref = data_references[i];
        const StaticAddress *address = &ref.address;
        switch (address->kind) {
        case ADDRESS_INTEGER: continue;
        case ADDRESS_LITERAL: register_literal(address->symbol); break;
        case ADDRESS_DATA: data[address->symbol].used = 1; break;
        case ADDRESS_FUNCTION: fn[address->symbol].used = 1; break;
        }
        data_references[keep++] = ref;
    }
    d->ref_count = (U16)(keep - d->first_ref);
    ndata_references = keep;
    if (zero_storage && object && overwrite && !d->ref_count && !errmsg) {
        /* Only a later overlapping entry can remove the last nonzero
         * byte or relocation from an already materialized object. */
        U32 i = 0;
        while (i < (U32)size && !object[i]) ++i;
        if (i == (U32)size) {
            if (nstatic_values == d->payload + i) nstatic_values = d->payload;
            d->payload = NO_TYPE;
        }
    }
}
/* The tree of a static initializer is spent once its bytes are written.
 * Release it without touching the enclosing function's tree. */
void static_initializer(Body *x, Data *d) {
    const U32 nodes = na, entries = ninitializers;
    const int virtual_storage = ordinary_writable_data(d);
    InitPlan plan;
    ++const_context;
    const U32 type = build_initializer_with_limit(x, (InitTarget){.type = d->ty}, &plan,
                                                  virtual_storage ? UINT32_MAX : OUTPUT_CAPACITY);
    --const_context;
    if (!errmsg) complete_data_type(d, type, pos);
    if (!errmsg) write_static_object(d, type, plan.first, virtual_storage);
    na = nodes;
    ninitializers = entries;
}
U32 compound_literal(Body *x, U32 qualified, U32 site) {
    const U32 type = unqualified(qualified);
    if (type == TY_VOID || function_type(type) || variably_modified(type) ||
        (agg(type) && !complete_record(type, pos))) {
        fail(tok[site].offset, "compound literal requires a fixed object type");
        return 0;
    }
    if (!x) {
        const U32 slot = reserve_data(site, type, qualified & QUALIFIERS, 0, DATA_LOCAL_VALUE);
        if (errmsg) return 0;
        ++nblock_static;
        static_initializer(0, data + slot);
        const U32 n = operator_ast(A_DATA, qualified & QUALIFIERS, data[slot].ty, 0, 0, 0, site);
        if (n) ast[n].value = slot;
        return n;
    }
    InitPlan plan;
    const U32 completed = build_initializer(x, (InitTarget){.type = type}, &plan);
    if (errmsg) return 0;
    const U32 object = add_local(completed, qualified & QUALIFIERS, 0, site);
    locals[object].flags = LOCAL_ADDRESSED;
    const U32 n =
        operator_ast(A_COMPOUND, qualified & QUALIFIERS, completed, plan.first, 0, 0, site);
    if (n) ast[n].value = object;
    return n;
}
