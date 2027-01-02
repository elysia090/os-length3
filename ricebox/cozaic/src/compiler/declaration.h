#ifndef COZAIC_DECLARATION_H
#define COZAIC_DECLARATION_H

#include "base.h"
#include "type.h"
#include "token.h"
#include "symbol.h"
#include "scope.h"
#include "attribute.h"

/* The enclosing declaration needs the parsed form, not the first raw token. */
enum { SPEC_OTHER, SPEC_TAG, SPEC_TAGLESS_RECORD };
enum {
    DECL_CAP = 96,
    DECL_PARAM_CAP = 512,
    DECLARATOR_DEPTH = 96,
    RECORD_DEPTH = 64,
    AGGREGATE_DEPTH = 48
};
typedef struct {
    U32 type, name;
    int register_object;
} DeclParameter;
typedef struct {
    DeclParameter params[LIM_ARGS];
    U32 identifiers, scope, begin;
} DeclFormals;
typedef struct ParameterScope {
    struct ParameterScope *outer;
    DeclParameter params[LIM_ARGS];
    U32 count, begin, first_enum, range;
} ParameterScope;
typedef struct {
    U32 bits;
    TokenIndex name;
    U16 scope;
} ParameterEnumerator;
enum NameRequirement { DECL_ABSTRACT, DECL_PARAMETER, DECL_NEEDS_NAME };

extern const char narrow_visible[];
extern ParameterScope *parameter_scope;
extern ParameterEnumerator parameter_enums[LIM_FILE_ENUMERATORS];
extern U32 nparameter_enums;

U32 type_hint(Body *x);
U32 declaration_specifiers(Body *x, U32 hint, DeclarationSpecifiers *spec);
U32 parameter_range(void);
int parameter_enum_value(U32 use, U32 *bits);
U32 declarator(Body *x, U32 base, enum NameRequirement requirement, U32 *name,
               DeclFormals *formals);
void alignment_specifiers(Body *x, U32 *alignment);
int validate_alignment(U32 type, U32 requested, U32 site);
void identifier_parameters(Body *x, DeclFormals *formals_out);
int function_symbol(U32 name, U32 type, int internal, int file_scope);
U32 declarations(void);
void static_assertion(Body *x);

static inline int declaration_attribute(U32 kind) {
    return kind - T_EXTERN <= T_TYPEDEF - T_EXTERN || kind - T_STATIC <= T_INLINE - T_STATIC ||
           kind - T_AUTO <= T_NORETURN - T_AUTO || kind == T_GNU_ATTRIBUTE;
}
static inline U32 declaration_type(Body *x, U32 hint) { return declaration_specifiers(x, hint, 0); }
static inline U32 parameter_tag_scope(void) {
    return parameter_scope ? (parameter_scope->range ? parameter_scope->range : NO_TYPE) : 0;
}
static inline U32 type_name(Body *x, U32 hint) {
    U32 unused, base = declaration_type(x, hint);
    return declarator(x, base, DECL_ABSTRACT, &unused, 0);
}

#endif
