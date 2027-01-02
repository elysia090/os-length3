#include "object.h"
#include "../base.h"
#include "../type.h"
#include "../token.h"
#include "../source.h"
#include "../symbol.h"
#include "../x86-64/call.h"
#include "../x86-64/encode.h"
#include "../literal.h"
#include "../name.h"
#include "../attribute.h"
#include "../static-object.h"

U8 output[COZAIC_HOSTED_OUTPUT_CAP];
U32 literal_head;
/* ELF64 records are written explicitly in little-endian byte order.
 * Section placement and symbol ordering are decided by the caller. */
enum {
    SH_NULL,
    SH_TEXT,
    SH_RELA,
    SH_SYM,
    SH_STR,
    SH_DATA,
    SH_RODATA,
    SH_STACK,
    SH_SHSTR,
    SH_COUNT,
    SH_RELDATA = SH_COUNT,
    SH_RELRO,
    SH_RELRELRO,
    SH_ADDRESS_COUNT,
    SH_TDATA = SH_ADDRESS_COUNT,
    SH_TBSS,
    SH_RELTDATA,
    SH_TLS_COUNT,
    SH_BSS = SH_TLS_COUNT
};
/* This layout row is not a wire struct. It holds only 32-bit quantities;
 * the high halves of ELF64 fields and ET_REL sh_addr are zero. */
typedef struct {
    U32 name, type, flags, offset, size, link, info, align, stride;
} Section;
/* Name offsets address the concatenated .shstrtab fragments. The
 * caller assigns .bss a name and index after the enabled fragments. */
enum {
    N_TEXT = 1,
    N_RELA = N_TEXT + sizeof ".text",
    N_SYM = N_RELA + sizeof ".rela.text",
    N_STR = N_SYM + sizeof ".symtab",
    N_DATA = N_STR + sizeof ".strtab",
    N_RODATA = N_DATA + sizeof ".data",
    N_STACK = N_RODATA + sizeof ".rodata",
    N_SHSTR = N_STACK + sizeof ".note.GNU-stack"
};
static const U8 shstr[] =
    "\0.text\0.rela.text\0.symtab\0.strtab\0.data\0.rodata\0.note.GNU-stack\0.shstrtab";
enum {
    N_RELDATA = sizeof shstr,
    N_RELRO = N_RELDATA + sizeof ".rela.data",
    N_RELRELRO = N_RELRO + sizeof ".data.rel.ro"
};
static const U8 address_shstr[] = ".rela.data\0.data.rel.ro\0.rela.data.rel.ro";
enum {
    N_TDATA = sizeof shstr + sizeof address_shstr,
    N_TBSS = N_TDATA + sizeof ".tdata",
    N_RELTDATA = N_TBSS + sizeof ".tbss"
};
static const U8 tls_shstr[] = ".tdata\0.tbss\0.rela.tdata";
static const U8 bss_shstr[] = ".bss";
enum { SH_BYTES = 64 };
/* Two adjacent words encode one 64-bit field or two 32-bit fields.
 * No host alignment is required. */
static void field64(U8 *p, U32 lo, U32 hi) {
    write32(p, lo);
    write32(p + 4, hi);
}
static void pack_shdr(U8 *p, const Section *s) {
    field64(p, s->name, s->type);
    field64(p + 8, s->flags, 0);
    field64(p + 16, 0, 0);
    field64(p + 24, s->offset, 0);
    field64(p + 32, s->size, 0);
    field64(p + 40, s->link, s->info);
    field64(p + 48, s->align, 0);
    field64(p + 56, s->stride, 0);
}
static void short_shdr(Buf *b, const Section *s, U32 remaining) {
    if (remaining) {
        U8 record[SH_BYTES];
        pack_shdr(record, s);
        for (U32 i = 0; i < remaining; i++) b->p[b->n + i] = record[i];
        b->n += remaining;
    }
    fail(0, "module exceeds output capacity");
}
/* The caller supplies count initialized rows and b->n <= b->cap.
 * Reserve complete records in one step. On overflow write only the
 * fitting prefix of the next record, then report capacity exhaustion. */
static void section_headers(Buf *b, const Section *s, U32 count) {
    const U32 available = b->cap - b->n;
    const U32 whole = available < SH_BYTES * count ? available / SH_BYTES : count;
    U8 *out = b->p + b->n;
    for (U32 i = 0; i < whole; i++) pack_shdr(out + i * SH_BYTES, s + i);
    b->n += whole * SH_BYTES;
    if (whole != count) short_shdr(b, s + whole, available % SH_BYTES);
}
static void symbol_with_visibility(Buf *b, U32 name, U32 info, U32 sh, U32 val, U32 sz,
                                   U8 visibility) {
    le32(b, name);
    put(b, info);
    put(b, visibility == VISIBILITY_HIDDEN ? 2u : 0u);
    le16(b, sh);
    le64(b, val);
    le64(b, sz);
}
static void symbol(Buf *b, U32 name, U32 info, U32 sh, U32 val, U32 sz) {
    symbol_with_visibility(b, name, info, sh, val, sz, VISIBILITY_UNSPECIFIED);
}
static U32 data_section_id(const Data *d) {
    if (d->thread_storage)
        return d->defined == DATA_DEFINED || d->defined == DATA_LOCAL_VALUE ? SH_TDATA : SH_TBSS;
    if (zero_fill_data(d)) return SH_BSS;
    if (!readonly_data(d)) return SH_DATA;
    return d->ref_count ? SH_RELRO : SH_RODATA;
}
static U32 data_section_index(const Data *d, U32 bss_index) {
    const U32 section = data_section_id(d);
    return section == SH_BSS ? bss_index : section;
}
static U32 data_alignment(const Data *d) {
    return d->alignment ? d->alignment : object_alignment(d->ty);
}
static void data_section(Buf *b, Section *s, U32 section) {
    /* The .bss offset is conceptual; its alignment only consumes virtual
     * space. Keep the existing TLS section layout independently. */
    if (section != SH_BSS) align(b, s->align);
    s->offset = b->n;
    for (U32 i = 0; i < nd && !errmsg; i++)
        if (data[i].defined && data_section_id(data + i) == section) {
            Data *d = data + i;
            const U64 size = object_size(d->ty);
            const U32 alignment = data_alignment(d);
            if (section == SH_TBSS || section == SH_BSS) {
                const U64 start = layout_align(s->size, alignment);
                if (start > UINT32_MAX || size > UINT32_MAX - start) {
                    fail(tok[d->name].offset, "zero-fill section exceeds 32-bit layout capacity");
                    return;
                }
                d->offset = (U32)start;
                s->size = (U32)(start + size);
                continue;
            }
            align(b, alignment);
            d->offset = b->n - s->offset;
            if (d->payload != NO_TYPE)
                bytes(b, static_values + d->payload, (U32)size);
            else if (size > 8u || array_type(d->ty))
                for (U32 j = 0; j < size && !errmsg; j++) put(b, 0);
            else
                for (U32 j = 0; j < size; j++) put(b, (U32)(d->value >> (8u * j)));
        }
    if (section != SH_TBSS && section != SH_BSS) s->size = b->n - s->offset;
}
static void literal_data(Buf *b, Section *s) {
    for (U32 i = literal_head; i != NO_TYPE && !errmsg;) {
        Tok *t = tok + i;
        const U32 next = t->value == NO_TYPE ? NO_TYPE : t->value & ~LITERAL_LISTED;
        U32 end;
        const enum StringEncoding encoding = string_sequence(i, &end);
        align(b, object_alignment(string_element(encoding)));
        const U32 offset = b->n - s->offset;
        string_bytes(b, i, UINT32_MAX, encoding);
        if (errmsg) return;
        t->value = offset;
        i = next;
    }
    s->size = b->n - s->offset;
}
static void string_symbol(Buf *b, U32 name) {
    write_identifier(b, name);
    put(b, 0);
}
static void data_relocations(Buf *b, Section *relocations, U32 section, const U32 *functions,
                             const U32 *objects, U32 literal_symbol) {
    align(b, 8);
    relocations->offset = b->n;
    for (U32 i = 0; i < nd && !errmsg; i++) {
        const Data *d = data + i;
        if (!d->ref_count || data_section_id(d) != section) continue;
        const U32 end = d->first_ref + d->ref_count;
        for (U32 j = d->first_ref; j < end && !errmsg; j++) {
            const DataReference *ref = data_references + j;
            const StaticAddress *address = &ref->address;
            U64 addend = address->addend;
            U32 symbol;
            if (address->kind == ADDRESS_FUNCTION)
                symbol = functions[address->symbol];
            else if (address->kind == ADDRESS_DATA)
                symbol = objects[address->symbol];
            else {
                symbol = literal_symbol;
                addend += tok[address->symbol].value;
            }
            le64(b, d->offset + ref->offset);
            le64(b, ((U64)symbol << 32) | 1u); /* R_X86_64_64 */
            le64(b, addend);
        }
    }
    relocations->size = b->n - relocations->offset;
}
static const Section elf_base_sections[SH_COUNT] = {
    {0, 0, 0, 0, 0, 0, 0, 0, 0},
    {N_TEXT, 1, 6, 0, 0, 0, 0, 16, 0},
    {N_RELA, 4, 0, 0, 0, SH_SYM, SH_TEXT, 8, 24},
    {N_SYM, 2, 0, 0, 0, SH_STR, 0, 8, 24},
    {N_STR, 3, 0, 0, 0, 0, 0, 1, 0},
    {N_DATA, 1, 3, 0, 0, 0, 0, 4, 0},
    {N_RODATA, 1, 2, 0, 0, 0, 0, 4, 0},
    {N_STACK, 1, 0, 0, 0, 0, 0, 1, 0},
    {N_SHSTR, 3, 0, 0, 0, 0, 0, 1, 0},
};
static const Section elf_address_sections[SH_ADDRESS_COUNT - SH_COUNT] = {
    {N_RELDATA, 4, 0, 0, 0, SH_SYM, SH_DATA, 8, 24},
    {N_RELRO, 1, 3, 0, 0, 0, 0, 8, 0},
    {N_RELRELRO, 4, 0, 0, 0, SH_SYM, SH_RELRO, 8, 24},
};
static const Section elf_tls_sections[SH_TLS_COUNT - SH_ADDRESS_COUNT] = {
    {N_TDATA, 1, 0x403, 0, 0, 0, 0, 1, 0},
    {N_TBSS, 8, 0x403, 0, 0, 0, 0, 1, 0},
    {N_RELTDATA, 4, 0, 0, 0, SH_SYM, SH_TDATA, 8, 24},
};
U32 build_elf(U32 nlocal) {
    Buf b = {0, OUTPUT_CAPACITY, output};
    const int has_literals = literal_head != NO_TYPE;
    const U32 literal_sym = 2u + nlocal, first_global = literal_sym + has_literals;
    Section s[SH_TLS_COUNT + 1];
    HOST_COPY(s, elf_base_sections, sizeof elf_base_sections);
    s[SH_SYM].info = first_global;
    U32 fi[LIM_FN], fo[LIM_FN], di[LIM_DATA], dso[LIM_DATA], nsym = first_global, ns = 1;
    U32 local = 2;
    for (U32 i = 0; i < nf; i++) {
        if ((fn[i].definition && fn[i].definition != FN_INLINE_DEF) || fn[i].used) {
            fi[i] = fn[i].definition == FN_LOCAL_DEF ? local++ : nsym++;
            fo[i] = ns;
            ns += identifier_length(fn[i].name) + 1u;
        } else
            fi[i] = 0;
    }
    const U32 file_objects = local;
    /* Every defined object contributes to exactly one section. Its
     * strongest alignment is known before that section writes any bytes. */
    U32 section_align[SH_BSS + 1] = {0};
    int has_tls = 0, has_bss = 0;
    for (U32 i = 0; i < nd; i++) {
        const Data *d = data + i;
        if (d->defined || d->used) {
            di[i] = local_data(d) ? local++ : nsym++;
            dso[i] = ns;
            ns += identifier_length(d->name) + 1u;
        } else
            di[i] = 0;
        if (d->defined) {
            const U32 section = data_section_id(d), alignment = data_alignment(d);
            if (alignment > section_align[section]) section_align[section] = alignment;
            has_tls |= d->thread_storage != 0;
            has_bss |= section == SH_BSS;
        }
    }
    U32 runtime_used = 0, runtime_indices[RUNTIME_SYMBOLS];
    if (runtime_called) {
        for (U32 i = 0; i < nr; i++)
            if (rel[i].kind == REF_RUNTIME_CALL) runtime_used |= 1u << rel[i].index;
        U32 next = nsym;
        for (U32 uses = runtime_used; uses; uses &= uses - 1u)
            runtime_indices[__builtin_ctz(uses)] = next++;
    }
    const U32 bss_index = has_tls ? SH_TLS_COUNT : ndata_references ? SH_ADDRESS_COUNT : SH_COUNT;
    const U32 section_count = bss_index + (U32)has_bss;
    if (bss_index >= SH_ADDRESS_COUNT)
        HOST_COPY(s + SH_COUNT, elf_address_sections, sizeof elf_address_sections);
    if (has_tls) HOST_COPY(s + SH_ADDRESS_COUNT, elf_tls_sections, sizeof elf_tls_sections);
    if (has_bss) s[bss_index] = (Section){.type = 8, .flags = 3, .align = 1};
    for (U32 i = 0; i < section_count; i++) {
        const U32 alignment = section_align[i == bss_index ? SH_BSS : i];
        if (alignment > s[i].align) s[i].align = alignment;
    }
    bytes(&b, (const U8[]){0x7f, 'E', 'L', 'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0}, 16);
    le16(&b, 1);
    le16(&b, 62);
    le32(&b, 1);
    le64(&b, 0);
    le64(&b, 0);
    U32 shoff = b.n;
    le64(&b, 0);
    le32(&b, 0);
    le16(&b, 64);
    le16(&b, 0);
    le16(&b, 0);
    le16(&b, SH_BYTES);
    le16(&b, section_count);
    le16(&b, SH_SHSTR);
    align(&b, 16u);
    s[SH_TEXT].offset = b.n;
    s[SH_TEXT].size = code.n;
    bytes(&b, cozaic_scratch.code, code.n);
    for (U32 i = 0; i < nr && !errmsg; i++) write32(output + s[SH_TEXT].offset + rel[i].address, 0);
    data_section(&b, s + SH_DATA, SH_DATA);
    data_section(&b, s + SH_RODATA, SH_RODATA);
    if (has_literals && !errmsg) literal_data(&b, s + SH_RODATA);
    if (has_tls && !errmsg) {
        data_section(&b, s + SH_TDATA, SH_TDATA);
        data_section(&b, s + SH_TBSS, SH_TBSS);
        data_relocations(&b, s + SH_RELTDATA, SH_TDATA, fi, di, literal_sym);
    }
    if ((ndata_references || has_tls) && !errmsg) {
        data_section(&b, s + SH_RELRO, SH_RELRO);
        data_relocations(&b, s + SH_RELDATA, SH_DATA, fi, di, literal_sym);
        data_relocations(&b, s + SH_RELRELRO, SH_RELRO, fi, di, literal_sym);
    }
    if (has_bss && !errmsg) data_section(&b, s + bss_index, SH_BSS);
    align(&b, 8u);
    s[SH_RELA].offset = b.n;
    for (U32 i = 0; i < nr && !errmsg; i++) {
        const Rel *r = rel + i;
        const int literal = r->kind == REL_PC32_LITERAL;
        const int function = r->kind == REL_PLT32 || r->kind == REF_FUNCTION_ADDRESS;
        const U32 index = literal                       ? literal_sym
                          : function                    ? fi[r->index]
                          : r->kind == REF_RUNTIME_CALL ? runtime_indices[r->index]
                                                        : di[r->index];
        const U32 kind =
            r->kind == REF_STATIC_DATA ? REL_PC32_LITERAL
            : r->kind == REF_FUNCTION_ADDRESS
                ? (fn[r->index].definition == FN_LOCAL_DEF ? REL_PC32_LITERAL : REL_REX_GOTPCRELX)
            : r->kind == REF_RUNTIME_CALL ? REL_PLT32
                                          : r->kind;
        le64(&b, r->address);
        le64(&b, (U64)index << 32 | kind);
        const I32 addend = (I32)read32(cozaic_scratch.code + r->address);
        le64(&b, (literal ? (U64)tok[r->index].value : 0u) + (U64)(long long)addend);
    }
    s[SH_RELA].size = b.n - s[SH_RELA].offset;
    align(&b, 8u);
    s[SH_SYM].offset = b.n;
    symbol(&b, 0, 0, SH_NULL, 0, 0);
    symbol(&b, 0, 3, SH_TEXT, 0, 0);
    /* Symbol order is by binding, not the order of name bytes. */
    if (file_objects != 2u)
        for (U32 i = 0; i < nf && !errmsg; i++)
            if (fn[i].definition == FN_LOCAL_DEF) {
                const Fn *f = fn + i;
                symbol(&b, fo[i], 0x02, SH_TEXT, f->start, f->code_end - f->start);
            }
    if (local != file_objects)
        for (U32 i = 0; i < nd && !errmsg; i++)
            if (di[i] && di[i] < literal_sym) {
                const Data *d = data + i;
                symbol(&b, dso[i], d->thread_storage ? 0x06 : 0x01,
                       data_section_index(d, bss_index), d->offset, (U32)object_size(d->ty));
            }
    if (has_literals && !errmsg) symbol(&b, 0, 3, SH_RODATA, 0, 0);
    for (U32 i = 0; i < nf && !errmsg; i++)
        if (fi[i] >= first_global) {
            const Fn *f = fn + i;
            const int defined = f->definition == FN_PUBLIC_DEF;
            symbol_with_visibility(&b, fo[i], 0x12, defined ? SH_TEXT : SH_NULL,
                                   defined ? f->start : 0, defined ? f->code_end - f->start : 0,
                                   f->visibility);
        }
    for (U32 i = 0; i < nd && !errmsg; i++)
        if (di[i] >= first_global) {
            const Data *d = data + i;
            symbol_with_visibility(&b, dso[i], d->thread_storage ? 0x16 : 0x11,
                                   d->defined ? data_section_index(d, bss_index) : SH_NULL,
                                   d->defined ? d->offset : 0,
                                   d->defined ? (U32)object_size(d->ty) : 0, d->visibility);
        }
    for (U32 uses = runtime_used; uses; uses &= uses - 1u) {
        const U32 index = (U32)__builtin_ctz(uses);
        symbol(&b, ns, 0x10, SH_NULL, 0, 0);
        ns += runtime_names[index].length;
    }
    s[SH_SYM].size = b.n - s[SH_SYM].offset;
    s[SH_STR].offset = b.n;
    put(&b, 0);
    for (U32 i = 0; i < nf && !errmsg; i++)
        if (fi[i]) string_symbol(&b, fn[i].name);
    for (U32 i = 0; i < nd && !errmsg; i++)
        if (di[i]) string_symbol(&b, data[i].name);
    for (U32 uses = runtime_used; uses; uses &= uses - 1u) {
        const U32 index = (U32)__builtin_ctz(uses);
        bytes(&b, runtime_names[index].text, runtime_names[index].length);
    }
    s[SH_STR].size = b.n - s[SH_STR].offset;
    s[SH_STACK].offset = b.n;
    s[SH_SHSTR].offset = b.n;
    bytes(&b, shstr, sizeof shstr);
    if ((ndata_references || has_tls) && !errmsg) bytes(&b, address_shstr, sizeof address_shstr);
    if (has_tls && !errmsg) bytes(&b, tls_shstr, sizeof tls_shstr);
    if (has_bss && !errmsg) {
        s[bss_index].name = b.n - s[SH_SHSTR].offset;
        bytes(&b, bss_shstr, sizeof bss_shstr);
    }
    s[SH_SHSTR].size = b.n - s[SH_SHSTR].offset;
    align(&b, 8u);
    write32(output + shoff, b.n);
    if (!errmsg) section_headers(&b, s, section_count);
    return b.n;
}
const U8 *compiler_output(void) { return output; }
