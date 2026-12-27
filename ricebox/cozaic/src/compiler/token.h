#ifndef COZAIC_TOKEN_H
#define COZAIC_TOKEN_H

#include "base.h"
#include "source.h"

enum {
    T_END = 0,
    T_ID = 256,
    T_NUMBER,
    T_INT,
    T_UNSIGNED,
    T_VOID,
    T_RETURN,
    T_IF,
    T_ELSE,
    T_WHILE,
    T_FOR,
    T_CONST,
    T_BREAK,
    T_CONTINUE,
    T_EXTERN,
    T_TYPEDEF,
    T_STRUCT,
    T_LOG_AND,
    T_LOG_OR,
    T_EQ,
    T_NE,
    T_LE,
    T_GE,
    T_SHL,
    T_SHR,
    T_INC,
    T_DEC,
    T_ADD_EQ,
    T_SUB_EQ,
    T_MUL_EQ,
    T_DIV_EQ,
    T_REM_EQ,
    T_AND_EQ,
    T_OR_EQ,
    T_XOR_EQ,
    T_SHL_EQ,
    T_SHR_EQ,
    T_ENUM,
    T_UNSIGNED_NUMBER,
    T_LONG,
    T_LONG_NUMBER,
    T_ULONG_NUMBER,
    T_LLONG_NUMBER,
    T_ULLONG_NUMBER,
    T_SIGNED,
    T_SHORT,
    T_CHAR,
    T_BOOL,
    T_STATIC,
    T_INLINE,
    T_SIZEOF,
    T_ALIGNOF,
    T_STATIC_ASSERT,
    T_U16_NUMBER,
    T_STRING,
    T_STRING8,
    T_STRING16,
    T_STRING32,
    T_STRING_WIDE,
    T_VOLATILE,
    T_RESTRICT,
    T_ARROW,
    T_UNION,
    T_AUTO,
    T_REGISTER,
    T_ALIGNAS,
    T_THREAD_LOCAL,
    T_NORETURN,
    T_DO,
    T_SWITCH,
    T_CASE,
    T_DEFAULT,
    T_GOTO,
    T_GENERIC,
    T_FLOAT,
    T_DOUBLE,
    T_REAL_NUMBER,
    T_ELLIPSIS,
    T_VA_LIST,
    T_FUNC_NAME,
    T_COMPLEX,
    T_ATOMIC,
    T_GNU_ATTRIBUTE
};
/* One token row holds a full integer magnitude. Integer tokens
 * borrow the unused length and split the high 16 value bits between
 * the offset above the source site and the kind above the 3-bit type.
 * The highest kind bit marks this format. IDs and string tokens keep
 * their original offset and length. */
enum { T_FULL_INTEGER = 1u << 15 };
typedef struct {
    U32 offset, value;
    U16 len, kind;
} Tok;

extern Tok tok[LIM_TOKENS];
extern U32 pos, nt;
extern int ucn_names;
extern const char outside_token[];

int append_token(U32 a, U32 width, U32 kind, U32 value, U32 len);
U64 full_magnitude(const Tok *t);
U32 integer_token_type(U32 kind);
void lex(void);

static inline int full_integer(U32 kind) { return (kind & T_FULL_INTEGER) != 0; }
static inline U32 cur(void) { return tok[pos].kind; }
static inline int number_kind(U32 k) { return k == T_NUMBER || k == T_UNSIGNED_NUMBER; }
static inline int take(U32 k) {
    if (cur() == k) {
        ++pos;
        return 1;
    }
    return 0;
}
static inline U32 need(U32 k, const char *s) {
    const U32 i = pos;
    if (!take(k)) fail(tok[pos].offset, s);
    return i;
}

#endif
