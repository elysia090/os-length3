#ifndef COZAIC_ELF_OBJECT_H
#define COZAIC_ELF_OBJECT_H

#include "../base.h"
#include "../token.h"

extern U8 output[COZAIC_HOSTED_OUTPUT_CAP];
extern U32 literal_head;

U32 build_elf(U32 nlocal);

/* A string that is used needs only its place in the list, no longer the
 * number of its units. Several copies of an expression share the string. */
#define LITERAL_LISTED (1u << 31)
static inline void register_literal(U32 index) {
    if (tok[index].value & LITERAL_LISTED) return;
    tok[index].value = literal_head | LITERAL_LISTED;
    literal_head = index;
}

#endif
