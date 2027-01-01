#ifndef COZAIC_COMPILE_SCRATCH_H
#define COZAIC_COMPILE_SCRATCH_H
#include "lex/token.h"
#include "compiler/core.h"

enum { COZAIC_COMPACT_CODE_BYTES=384*1024,
       COZAIC_CODE_BYTES=COZAIC_LARGE_HOST?4*1024*1024:
                         COZAIC_WIDE_HOST?448*1024:COZAIC_COMPACT_CODE_BYTES,
       COZAIC_MACRO_TOKENS=8192,
       COZAIC_PLAN_TOKENS=COZAIC_WIDE_HOST?57344:16384, COZAIC_TEXT_BYTES=128*1024 };

struct Quote;
typedef struct {
    union { const U8 *text; struct Quote *quote; };
    U32 length,origin;
    U8 kind,flags,pads;
} MacroToken;
typedef struct { MacroToken tok; U32 next; } MacroTokenLink;

/* Macro rescans finish within a preprocessing call. Code bytes live
 * until the compiler call publishes its object. Neither scratch range
 * is borrowed by the caller or retained between API calls. Plan
 * compaction also takes place between macro rescans. */
typedef union {
    U8 code[COZAIC_CODE_BYTES];
    uint16_t plan_offsets[COZAIC_PLAN_TOKENS];
    struct {
        MacroTokenLink tape[COZAIC_MACRO_TOKENS];
        U8 generated[COZAIC_TEXT_BYTES];
    } macros;
} CompileScratch;
_Static_assert(sizeof(CompileScratch)==COZAIC_CODE_BYTES,"macro rescans fit in code scratch");
extern CompileScratch cozaic_scratch;
#endif
