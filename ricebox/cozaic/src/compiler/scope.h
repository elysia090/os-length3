#ifndef COZAIC_SCOPE_H
#define COZAIC_SCOPE_H

#include "base.h"
#include "type.h"
#include "symbol.h"

typedef struct Body Body;
typedef struct Switch Switch;
enum VarMode {
    VAR_OBJECT,
    VAR_ENUM,
    VAR_TYPEDEF,
    VAR_FUNCTION_DECL,
    VAR_DATA,
    VAR_ALIGNED,
    VAR_DYNAMIC
};
typedef struct {
    U32 name, ty, mode, offset, qualifiers, alignment, area;
} Var;
struct Body {
    Fn *f;
    Switch *selection;
    Var v[LIM_LOCAL];
    U32 vn, frame, sp, controls, name_scope, tag_scope, local_aliases, dynamic_scope;
    U32 return_buffer, x87_scratch, va_registers;
    AbiArguments named_args;
    int indexed_names, abi_plan;
    /* Each active loop or switch occupies one statement frame. */
    U32 break_patch[LIM_STATEMENT_DEPTH], continue_patch[LIM_STATEMENT_DEPTH],
        control_scope[LIM_STATEMENT_DEPTH];
    U8 loop_control[LIM_STATEMENT_DEPTH];
    U32 function_name_object;
};

int varno(Body *x, U32 name);
U32 visible_alias(Body *x, U32 use);
int bind_local(Body *x, U32 name, U32 base);
void index_local(Body *x, U32 index);
void restore_locals(Body *x, U32 count);
U32 reserve_frame(Body *x, U64 width, U32 alignment, U32 name);
U32 variable_array_type(Body *x, U32 element, U64 extent, U32 node, U32 site);
U32 delimit_runtime_bounds(U32 first, U32 last);
void place_object(Body *x, Var *v);
U32 bind_automatic(Body *x, U32 name, U32 type, U32 qualifiers, U32 alignment);

static inline int indirect_storage(const Var *v) {
    return v->mode == VAR_ALIGNED || v->mode == VAR_DYNAMIC;
}
static inline void place_automatic(Body *x, U32 slot) { place_object(x, x->v + slot); }

U32 declare_automatic(Body *x, U32 name, U32 ty, U32 base, U32 qualifiers, U32 alignment);
#endif
