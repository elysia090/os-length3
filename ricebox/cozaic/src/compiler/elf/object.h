#ifndef COZAIC_ELF_OBJECT_H
#define COZAIC_ELF_OBJECT_H

#include "../base.h"
#include "../token.h"

extern U8 output[COZAIC_HOSTED_OUTPUT_CAP];
extern U32 literal_head;

U32 build_elf(U32 nlocal);

static inline void register_literal(U32 index) {
    tok[index].value = literal_head;
    literal_head = index;
}

#endif
