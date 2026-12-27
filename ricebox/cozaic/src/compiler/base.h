#ifndef COZAIC_BASE_H
#define COZAIC_BASE_H

#include "../lex/character.h"
#include "record-layout.h"
#include "core.h"
#include "../lex/token.h"
#include "../compile-scratch.h"

typedef unsigned char U8;
typedef unsigned short U16;
typedef unsigned U32;
typedef unsigned long long U64;
typedef int I32;
#define LIM_CODE       COZAIC_CODE_BYTES
#define COMPACT_TOKENS 48000u
/* A real token consumes at least one expanded byte; reserve a
 * separate final entry for EOF, including for an exactly full input. */
#define LIM_TOKENS                                                                                 \
    (COZAIC_LARGE_HOST  ? COZAIC_HOSTED_INPUT_CAP + 1u                                             \
     : COZAIC_WIDE_HOST ? 128u * 1024u                                                             \
                        : COMPACT_TOKENS)
#if COZAIC_WIDE_HOST
typedef U32 TokenIndex;
#define TOKEN_INDEX_MAX UINT32_MAX
#else
typedef U16 TokenIndex;
#define TOKEN_INDEX_MAX UINT16_MAX
#endif
#define LIM_AST              8192u
#define LIM_FN               4096u
#define ORDINARY_FN          128u
#define LIM_DATA             4096u
#define ORDINARY_DATA        128u
#define LIM_TYPE_ALIASES     512u
#define COMPACT_TAGS         96u
#define LIM_TAGS             (COZAIC_LARGE_HOST ? 384u : COMPACT_TAGS)
#define COMPACT_RECORDS      96u
#define LIM_RECORDS          (COZAIC_LARGE_HOST ? 384u : COZAIC_WIDE_HOST ? 192u : COMPACT_RECORDS)
#define COMPACT_MEMBERS      1536u
#define LIM_MEMBERS          (COZAIC_LARGE_HOST ? 3072u : COMPACT_MEMBERS)
#define LIM_FILE_ENUMERATORS 1023u
#define LIM_ENUM_TYPES       64u
#define ENUM_BUCKETS         2048u
#define LIM_ARGS             127u
#define LIM_BODY_BINDINGS    511u
#define LIM_LOCAL            (LIM_ARGS + LIM_BODY_BINDINGS)
#define LIM_DEPTH            96u
#define LIM_STATEMENT_DEPTH  128u
/* Parentheses require both an expression and a unary parser frame. */
#define EXPRESSION_PARSE_DEPTH (2u * LIM_DEPTH)
#define LIM_RELOC              32768u
typedef struct {
    U32 n, cap;
    U8 *p;
} Buf;

#endif
