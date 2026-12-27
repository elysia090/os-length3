#ifndef COZAIC_ATTRIBUTE_H
#define COZAIC_ATTRIBUTE_H

#include "base.h"

/* The low two flag bits keep a symbol's explicitly selected visibility.
 * Untouched declarations preserve ordinary linkage and layout. */
enum { VISIBILITY_UNSPECIFIED, VISIBILITY_DEFAULT, VISIBILITY_HIDDEN };
enum { GNU_VISIBILITY_MASK = 3u, GNU_MALLOC = 4u, GNU_NOINLINE = 8u, GNU_PACKED = 16u, GNU_RETURNS_TWICE = 32u };
enum GnuAttributeContext { GNU_DECLARATION, GNU_RECORD };
typedef struct {
    U8 flags, size_arg, count_arg;
} GnuAttributes;
typedef struct {
    U32 storage, alignment;
    U8 inline_specifier, noreturn_specifier, aligned, thread_storage, form;
    GnuAttributes gnu;
} DeclarationSpecifiers;

void merge_visibility(U8 *current, U8 visibility, U32 site);
void gnu_attributes(GnuAttributes *attr, enum GnuAttributeContext context);
void check_gnu_function_hints(const GnuAttributes *attr, U32 type, U32 name);

static inline U8 gnu_visibility(const GnuAttributes *attr) {
    return attr->flags & GNU_VISIBILITY_MASK;
}
static inline int gnu_function_hints(const GnuAttributes *attr) {
    return (attr->flags & (GNU_MALLOC | GNU_NOINLINE | GNU_RETURNS_TWICE)) || attr->size_arg;
}
static inline int gnu_declaration_attributes(const GnuAttributes *attr) {
    return gnu_visibility(attr) || gnu_function_hints(attr);
}

#endif
