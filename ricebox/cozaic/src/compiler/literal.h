#ifndef COZAIC_LITERAL_H
#define COZAIC_LITERAL_H

#include "base.h"
#include "type.h"
#include "token.h"

/* Convert source arithmetic to the target formats without the compiler host's
 * locale, rounding mode, long double format, or C library. */
typedef struct {
    U64 bits;
    U16 exponent;
} RealBits;
typedef struct {
    U32 precision;
    I32 bias;
} RealFormat;
typedef struct {
    I32 scale;
    U32 base, first, last, point, bytes, type;
    int imaginary;
} RealSpelling;
/* A binary80 rounding midpoint has at most 11,516 significant decimal
 * digits, even at the smallest subnormal. Retain 12,000 and a sticky bit. */
enum { REAL_DIGITS = 12000, REAL_LIMBS = 1920 };
typedef struct {
    U32 used, words[REAL_LIMBS];
} Magnitude;
enum RealClass { REAL_FINITE, REAL_INFINITY, REAL_NAN };
typedef struct {
    U64 magnitude;
    I32 scale;
    int negative;
    enum RealClass kind;
} UnpackedReal;
enum StringEncoding { STRING_BYTE, STRING_UTF8, STRING_UTF16, STRING_UTF32, STRING_WIDE };

extern Magnitude real_left, real_right;

U32 integer_literal(U32 start, U32 *cursor, U64 *out);
RealFormat real_format(U32 type);
U32 real_spelling(U32 start, RealSpelling *out);
RealBits pack_real(U32 type, U64 bits, U32 exponent, int negative);
RealBits round_real(Magnitude *a, Magnitude *b, U32 type, I32 scale, int negative, int sticky);
RealBits floating_constant(const RealSpelling *spell);
UnpackedReal unpack_real(U32 type, RealBits value);
RealBits real_special(U32 type, enum RealClass kind, int negative);
RealBits flip_real_sign(U32 type, RealBits value);
RealBits arithmetic_real(U32 type, U32 op, RealBits left, RealBits right);
int compare_real_constants(U32 type, U32 op, RealBits left, RealBits right);
U32 character_token(U32 start, U32 open, U32 prefix, U32 *cursor, U32 *kind);
U32 string_unit(U32 *at, U32 end, enum StringEncoding encoding, U32 *count);
U32 string_end(U32 a, enum StringEncoding encoding, U32 *length);
enum StringEncoding string_sequence(U32 first, U32 *end);
U32 string_units(U32 first, U32 end, enum StringEncoding encoding);
U32 encode_identifier(const U8 *p, U32 n, Buf *out, U32 *hash);
U32 extended_name(U32 a, U32 tail);
U32 comment_extension(U32 at);

static inline void magnitude_set(Magnitude *n, U64 bits) {
    n->used = bits > 0xffffffffULL ? 2u : bits ? 1u : 0u;
    n->words[0] = (U32)bits;
    n->words[1] = (U32)(bits >> 32);
}
static inline int string_token(U32 kind) { return kind - T_STRING <= STRING_WIDE; }
static inline U32 string_open(U32 at, enum StringEncoding encoding) {
    return at + (encoding == STRING_BYTE ? 1u : encoding == STRING_UTF8 ? 3u : 2u);
}
static inline U32 string_element(enum StringEncoding encoding) {
    return encoding <= STRING_UTF8    ? TY_CHAR
           : encoding == STRING_UTF16 ? TY_U16
           : encoding == STRING_UTF32 ? TY_UINT
                                      : TY_INT;
}
static inline U32 finish_name_hash(U32 hash) { return (hash ^ (hash >> 16)) | 1u << 31; }

#endif
