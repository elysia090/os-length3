#ifndef COZAIC_RECORD_H
#define COZAIC_RECORD_H

#include "base.h"
#include "scope.h"

/* Record declarations and member lookup within the C parser. */
typedef struct {
    U64 offset;
    U32 type;
    U16 member;
} MemberPath;

int find_member(U32 type, U32 name, MemberPath *path);
U32 record_specifier(Body *x, U8 *form);

#endif
