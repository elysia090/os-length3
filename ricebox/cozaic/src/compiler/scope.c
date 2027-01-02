#include "scope.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "symbol.h"
#include "name.h"
#include "declaration.h"

Local locals[LIM_LOCALS];
U32 nlocals;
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
    return x->v[slot].mode == BIND_TYPEDEF ? x->v[slot].ty : NO_TYPE;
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
static void index_local(Body *x, U32 index) {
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
void add_binding(Body *x, Binding binding) {
    x->v[x->vn++] = binding;
    x->local_aliases += binding.mode == BIND_TYPEDEF;
    index_local(x, x->vn - 1u);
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
U32 variable_array_type(Body *x, U32 element, U64 extent, U32 node, U32 site) {
    if (!x || (parameter_scope && !capture_parameters))
        return derived_type_id(element, ARRAY_PROTOTYPE);
    if (nruntime_extents == RUNTIME_EXTENT_CAP) {
        fail(tok[site].offset, "too many variable array bounds");
        return TY_INT;
    }
    const U32 id = nruntime_extents++;
    runtime_extents[id] =
        (RuntimeExtent){.count = extent, .node = node, .element = element, .site = site};
    return derived_type_id(element, ARRAY_RUNTIME | id);
}
U32 delimit_runtime_bounds(U32 first, U32 last) {
    const U32 group = ++nextent_groups;
    for (U32 i = first; i < last; i++)
        if (!runtime_extents[i].group) runtime_extents[i].group = group;
    return group;
}
U32 add_local(U32 type, U32 qualifiers, U32 alignment, U32 site) {
    if (nlocals == LIM_LOCALS) {
        fail(tok[site].offset, "too many automatic objects in one function");
        return 0;
    }
    locals[nlocals] =
        (Local){.ty = type, .qualifiers = qualifiers, .alignment = alignment, .site = site};
    return nlocals++;
}
U32 bind_automatic(Body *x, U32 name, U32 type, U32 qualifiers, U32 alignment) {
    const U32 object = add_local(type, qualifiers, alignment, name);
    add_binding(x, (Binding){.name = name,
                             .ty = type,
                             .mode = BIND_OBJECT,
                             .value = object,
                             .qualifiers = qualifiers});
    return object;
}
