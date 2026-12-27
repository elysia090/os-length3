#ifndef COZAIC_STATIC_OBJECT_H
#define COZAIC_STATIC_OBJECT_H

#include "base.h"
#include "symbol.h"
#include "literal.h"
#include "scope.h"
#include "tree.h"
#include "initializer.h"

enum { STATIC_VALUES_CAP = 160 * 1024 };
enum { ADDRESS_INTEGER, ADDRESS_DATA, ADDRESS_FUNCTION, ADDRESS_LITERAL };
typedef struct {
    U64 addend;
    U32 symbol, kind;
} StaticAddress;
typedef struct {
    StaticAddress address;
    U32 offset;
} DataReference;
enum { DATA_REFERENCE_CAP = 2048 };

extern U8 static_values[STATIC_VALUES_CAP];
extern DataReference data_references[DATA_REFERENCE_CAP];
extern U32 ndata_references;
extern U32 nstatic_values;

U32 reserve_data(U32 name, U32 type, U32 qualifiers, U32 alignment, U32 state);
void string_bytes(Buf *b, U32 first, U32 units, enum StringEncoding encoding);
U32 predefined_function_name(Body *x, U32 site);
int constant_pointer_difference(const Node *n, U64 *value);
void static_initializer_plan(Body *x, Data *d);
U32 compound_literal(Body *x, U32 qualified, U32 site);

static inline void reset_static_initializers(void) { ndata_references = nstatic_values = 0; }
static inline void static_initializer(Body *x, Data *d) {
    reset_expression();
    static_initializer_plan(x, d);
}

#endif
