#ifndef COZAIC_SCOPE_H
#define COZAIC_SCOPE_H

#include "base.h"
#include "type.h"
#include "symbol.h"

/* A name visible in a function body. The mode says what `value` holds. */
enum BindingMode {
    BIND_OBJECT,   /* automatic object: index into locals */
    BIND_ENUM,     /* enumeration constant: its bits */
    BIND_TYPEDEF,  /* type name: unused */
    BIND_FUNCTION, /* block-scope function declaration: function symbol */
    BIND_DATA      /* static or external object: data symbol */
};
typedef struct {
    U32 name, ty, mode, value, qualifiers;
} Binding;

/* An automatic object lives as long as the function's tree, while the
 * binding that names it ends with its block. The code generator fills in
 * the live range and the home. */
enum {
    LOCAL_ADDRESSED = 1u, /* its address is observed */
    LOCAL_DYNAMIC = 2u,   /* the frame holds a pointer to a run-time sized object */
    LOCAL_ALIGNED = 4u    /* the frame holds a pointer to an over-aligned object */
};
typedef struct {
    U32 ty, qualifiers, alignment, site, flags;
    U32 begin, end;             /* first and last statement that refer to it */
    U32 calls_begin, calls_end; /* calls made before either */
    U32 weight;                 /* references, weighted by loop depth */
    U32 reg, next_occupant;     /* register home, and who else lives there */
    U32 home, area;             /* frame offsets of the object and of an aligned backing store */
} Local;
enum { LIM_LOCALS = COZAIC_LARGE_HOST ? 16384 : 4096 };

typedef struct Switch Switch;
/* Statements are appended to the innermost open list. */
typedef struct {
    U32 first, last;
} StatementList;
typedef struct Body {
    Fn *f;
    Switch *selection;
    Binding v[LIM_LOCAL];
    U32 vn, name_scope, tag_scope, local_aliases, dynamic_scope;
    int indexed_names;
    U32 controls, control_scope[LIM_STATEMENT_DEPTH];
    U8 loop_control[LIM_STATEMENT_DEPTH];
    U32 function_name_object;
    StatementList list;
} Body;

extern Local locals[LIM_LOCALS];
extern U32 nlocals;

int varno(Body *x, U32 name);
U32 visible_alias(Body *x, U32 use);
int bind_local(Body *x, U32 name, U32 base);
void add_binding(Body *x, Binding binding);
void restore_locals(Body *x, U32 count);
U32 add_local(U32 type, U32 qualifiers, U32 alignment, U32 site);
U32 bind_automatic(Body *x, U32 name, U32 type, U32 qualifiers, U32 alignment);
U32 variable_array_type(Body *x, U32 element, U64 extent, U32 node, U32 site);
U32 delimit_runtime_bounds(U32 first, U32 last);

#endif
