#include "scope.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "symbol.h"
#include "name.h"
#include "declaration.h"

_Static_assert(sizeof(TypeAlias) == 8, "type identities fit the existing alias row");
/* Insertion pushes a live slot onto its bucket. Lexical teardown pops
 * slots in reverse; completing a body, including a failed one, leaves
 * an empty index without touching buckets the function never used. */
static U16 local_heads[LOCAL_BUCKETS], local_links[LIM_LOCAL];
int varno(Body *x, U32 name) {
    if (!x) return -1;
    if (!x->indexed_names) {
        for (U32 j = x->vn; j > 0; --j)
            if (names(x->v[j - 1].name, name)) return (int)(j - 1);
        return -1;
    }
    const U32 hash = name_hash(name);
    for (U32 entry = local_heads[hash & (LOCAL_BUCKETS - 1u)]; entry;
         entry = local_links[entry - 1u]) {
        const U32 candidate = x->v[entry - 1u].name;
        if (name_hash(candidate) == hash && names(name, candidate)) return (int)(entry - 1u);
    }
    return -1;
}
U32 visible_alias(Body *x, U32 use) {
    for (const ParameterScope *scope = parameter_scope; scope; scope = scope->outer)
        for (U32 i = 0; i < scope->count; i++)
            if (scope->params[i].name && names(scope->params[i].name, use)) return NO_TYPE;
    if (!x) return parameter_enum_value(use, 0) ? NO_TYPE : alias_type(use);
    if (!x->local_aliases) {
        const U32 global = alias_type(use);
        return global == NO_TYPE || (varno(x, use) < 0 && !parameter_enum_value(use, 0)) ? global
                                                                                         : NO_TYPE;
    }
    const int slot = varno(x, use);
    if (slot < 0) return parameter_enum_value(use, 0) ? NO_TYPE : alias_type(use);
    return x->v[slot].mode == VAR_TYPEDEF ? x->v[slot].ty : NO_TYPE;
}
int bind_local(Body *x, U32 name, U32 base) {
    if (x->vn >= x->f->nparam + LIM_BODY_BINDINGS) {
        fail(tok[name].offset, "too many live variables");
        return 0;
    }
    if (base < x->vn && varno(x, name) >= (int)base) {
        fail(tok[name].offset, "duplicate variable");
        return 0;
    }
    return 1;
}
void index_local(Body *x, U32 index) {
    U32 first = index;
    if (!x->indexed_names) {
        if (x->vn < NAME_INDEX_MIN) return;
        x->indexed_names = 1;
        first = 0;
    }
    for (U32 i = first; i <= index; i++) {
        const U32 bucket = name_hash(x->v[i].name) & (LOCAL_BUCKETS - 1u);
        local_links[i] = local_heads[bucket];
        local_heads[bucket] = (U16)(i + 1u);
    }
}
void restore_locals(Body *x, U32 count) {
    if (x->indexed_names) {
        for (U32 i = x->vn; i > count;) {
            --i;
            const U32 bucket = name_hash(x->v[i].name) & (LOCAL_BUCKETS - 1u);
            local_heads[bucket] = local_links[i];
        }
    }
    x->vn = count;
}
U32 reserve_frame(Body *x, U64 width, U32 alignment, U32 name) {
    const U32 limit = COZAIC_WIDE_HOST && hosted_language ? 256u * 1024u : 32768u;
    if (width > limit || layout_align(x->frame + width, alignment) > limit) {
        fail(tok[name].offset, "automatic array frame exceeds capacity");
        return 0;
    }
    x->frame = (U32)layout_align(x->frame + width, alignment);
    return 0u - x->frame;
}
U32 variable_array_type(Body *x, U32 element, U64 extent, U32 node, U32 site) {
    if (!x || (parameter_scope && !capture_parameters))
        return derived_type_id(element, ARRAY_PROTOTYPE);
    if (nruntime_extents == RUNTIME_EXTENT_CAP) {
        fail(tok[site].offset, "too many variable array bounds");
        return TY_INT;
    }
    const U32 id = nruntime_extents++;
    runtime_extents[id] = (RuntimeExtent){.count = extent,
                                          .node = node,
                                          .element = element,
                                          .site = site,
                                          .home = reserve_frame(x, 8, 8, site)};
    return derived_type_id(element, ARRAY_RUNTIME | id);
}
U32 delimit_runtime_bounds(U32 first, U32 last) {
    const U32 group = ++nextent_groups;
    for (U32 i = first; i < last; i++)
        if (!runtime_extents[i].group) runtime_extents[i].group = group;
    return group;
}
void place_object(Body *x, Var *v) {
    const U64 width = object_size(v->ty);
    const U32 alignment = v->alignment ? v->alignment : object_alignment(v->ty);
    if (runtime_array(v->ty)) {
        v->mode = VAR_DYNAMIC;
        v->offset = reserve_frame(x, 8, 8, v->name);
        v->area = reserve_frame(x, 8, 8, v->name);
    } else if (alignment <= 16u)
        v->offset = reserve_frame(x, width, alignment, v->name);
    else {
        v->mode = VAR_ALIGNED;
        v->alignment = alignment;
        v->offset = reserve_frame(x, 8, 8, v->name);
        if (!errmsg) v->area = reserve_frame(x, width + alignment - 1u, 1, v->name);
    }
}
U32 bind_automatic(Body *x, U32 name, U32 type, U32 qualifiers, U32 alignment) {
    const U32 index = x->vn++;
    x->v[index] = (Var){.name = name,
                        .ty = type,
                        .mode = VAR_OBJECT,
                        .qualifiers = qualifiers,
                        .alignment = alignment};
    if (!array_type(type) || array_extent(type) != ARRAY_UNSIZED) place_automatic(x, index);
    index_local(x, index);
    return index;
}
U32 declare_automatic(Body *x, U32 name, U32 ty, U32 base, U32 qualifiers, U32 alignment) {
    if (!bind_local(x, name, base)) return 0;
    return bind_automatic(x, name, ty, qualifiers, alignment);
}
