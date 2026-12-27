#include "literal.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"

/* The lexer selects the first C17 candidate for the magnitude, base
 * and suffix. LP64 makes long and long long equal in width but keeps
 * them distinct ranks. The bound is checked before each digit. */
U32 integer_literal(U32 start, U32 *cursor, U64 *out) {
    U32 a = start, base = 10;
    U64 limit = ~0ull / 10;
    U32 last = 5;
    if (source[a] == '0') {
        if ((source[a + 1] | 32u) == 'x') {
            a += 2;
            base = 16;
            limit = ~0ull >> 4;
            last = 15;
            if (char_hex(source[a]) >= 16) {
                fail(start, "expected hex digits");
                return T_NUMBER;
            }
        } else {
            base = 8;
            limit = ~0ull >> 3;
            last = 7;
        }
    }
    U64 bits = 0;
    while (a < source_len) {
        const U32 d = char_hex(source[a]);
        if (d >= base) break;
        if (bits > limit || (bits == limit && d > last)) {
            fail(start, "integer literal exceeds 64 bits");
            return T_NUMBER;
        }
        bits = bits * base + d;
        ++a;
    }
    if (base == 8 && digit(source[a])) {
        fail(start, "invalid digit in octal integer literal");
        return T_NUMBER;
    }
    const PpIntegerSuffix suffix = pp_integer_suffix(source, a, source_len, 1);
    if (pp_number_step(source, suffix.end, source_len) || (suffix.end == a && a == start)) {
        fail(start, "invalid integer literal spelling or suffix");
        return T_NUMBER;
    }
    if (base == 10 && !suffix.uns && bits > 0x7fffffffffffffffULL) {
        fail(start, "decimal integer literal exceeds signed long long");
        return T_NUMBER;
    }
    *cursor = suffix.end;
    *out = bits;
    if (!suffix.longs) {
        if (bits <= 0x7fffffffULL && !suffix.uns) return TY_INT;
        if (bits <= 0xffffffffULL && (suffix.uns || base != 10)) return TY_UINT;
    }
    return (suffix.longs == 2 ? TY_LLONG : TY_LONG) + (suffix.uns || bits > 0x7fffffffffffffffULL);
}
RealFormat real_format(U32 type) {
    if (type == TY_FLOAT) return (RealFormat){24, 127};
    if (type == TY_DOUBLE) return (RealFormat){53, 1023};
    return (RealFormat){64, 16383};
}
U32 real_spelling(U32 start, RealSpelling *out) {
    const U32 base = source[start] == '0' && (source[start + 1] | 32u) == 'x' ? 16u : 10u;
    U32 at = start + (base == 16 ? 2u : 0u), first = at, point = 0, digits = 0;
    while (at < source_len) {
        const U32 c = source[at];
        if (c == '.' && !point)
            point = at + 1u;
        else if (char_hex(c) < base)
            ++digits;
        else
            break;
        ++at;
    }
    const U32 last = at, marker = (source[at] | 32u) == (base == 16 ? 'p' : 'e');
    if (!point && !marker) return 0;
    I32 exponent = 0;
    if (marker) {
        ++at;
        const int negative = source[at] == '-';
        if (negative || source[at] == '+') ++at;
        const U32 begin = at;
        while (digit(source[at])) {
            if (exponent < 1000000) exponent = exponent * 10 + (I32)(source[at] - '0');
            ++at;
        }
        if (negative) exponent = -exponent;
        if (at == begin) digits = 0;
    }
    U32 type = TY_DOUBLE;
    const U32 suffix = source[at] | 32u;
    if (suffix == 'f' || suffix == 'l') {
        type = suffix == 'f' ? TY_FLOAT : TY_LDOUBLE;
        ++at;
    }
    /* musl's _Complex_I uses the GNU floating imaginary suffix. */
    const int imaginary = (source[at] | 32u) == 'i' || (source[at] | 32u) == 'j';
    if (imaginary) ++at;
    if (!digits || (base == 16 && !marker) || pp_number_step(source, at, source_len)) {
        fail(start, "invalid floating constant spelling");
        return 0;
    }
    exponent -= (I32)(point ? last - point : 0u) * (base == 16 ? 4 : 1);
    *out = (RealSpelling){exponent, base, first, last, point, at - start, type, imaginary};
    return at;
}
Magnitude real_left, real_right;
static void magnitude_mul(Magnitude *n, U32 factor, U32 add) {
    U64 carry = add;
    for (U32 i = 0; i < n->used; i++) {
        carry += (U64)n->words[i] * factor;
        n->words[i] = (U32)carry;
        carry >>= 32;
    }
    if (carry) n->words[n->used++] = (U32)carry;
}
static U32 magnitude_bits(const Magnitude *n) {
    return n->used ? 32u * n->used - (U32)HOST_CLZ32(n->words[n->used - 1u]) : 0;
}
static U32 shifted_word(const Magnitude *n, U32 index, U32 words, U32 shift) {
    if (index < words) return 0;
    index -= words;
    U32 value = index < n->used ? n->words[index] << shift : 0;
    if (shift && index && index <= n->used) value |= n->words[index - 1u] >> (32u - shift);
    return value;
}
static void magnitude_shift(Magnitude *n, U32 bits) {
    if (!n->used || !bits) return;
    U32 size = (magnitude_bits(n) + bits + 31u) / 32u;
    for (U32 i = size; i; i--) n->words[i - 1u] = shifted_word(n, i - 1u, bits / 32u, bits % 32u);
    n->used = size;
}
static int magnitude_compare(const Magnitude *a, const Magnitude *b, U32 shift) {
    const U32 bits = magnitude_bits(a), other = b->used ? magnitude_bits(b) + shift : 0;
    if (bits != other) return bits < other ? -1 : 1;
    for (U32 i = a->used; i; i--) {
        const U32 x = a->words[i - 1u], y = shifted_word(b, i - 1u, shift / 32u, shift % 32u);
        if (x != y) return x < y ? -1 : 1;
    }
    return 0;
}
static void magnitude_subtract(Magnitude *a, const Magnitude *b, U32 shift) {
    U64 borrow = 0;
    for (U32 i = shift / 32u; i < a->used; i++) {
        const U64 x = a->words[i], y = (U64)shifted_word(b, i, shift / 32u, shift % 32u) + borrow;
        a->words[i] = (U32)(x - y);
        borrow = x < y;
    }
    while (a->used && !a->words[a->used - 1u]) --a->used;
}
static void magnitude_power5(Magnitude *n, U32 power) {
    while (power >= 13) {
        magnitude_mul(n, 1220703125u, 0);
        power -= 13;
    }
    U32 tail = 1;
    while (power--) tail *= 5;
    if (tail != 1) magnitude_mul(n, tail, 0);
}
RealBits pack_real(U32 type, U64 bits, U32 exponent, int negative) {
    if (type == TY_LDOUBLE) return (RealBits){bits, (U16)(exponent | (negative ? 0x8000u : 0u))};
    const RealFormat format = real_format(type);
    const U32 fraction = format.precision - 1u;
    return (RealBits){(bits & ((1ULL << fraction) - 1u)) | (U64)exponent << fraction |
                          (U64)negative << (type == TY_FLOAT ? 31u : 63u),
                      0};
}
RealBits round_real(Magnitude *a, Magnitude *b, U32 type, I32 scale, int negative, int sticky) {
    const RealFormat format = real_format(type);
    const I32 minimum = 1 - format.bias, maximum = format.bias;
    if (!a->used) return pack_real(type, 0, 0, negative);
    I32 estimate = (I32)magnitude_bits(a) - (I32)magnitude_bits(b);
    if (estimate >= 0 ? magnitude_compare(a, b, (U32)estimate) < 0
                      : magnitude_compare(b, a, (U32)-estimate) > 0)
        --estimate;
    I32 exponent = estimate + scale;
    if (exponent > maximum)
        return pack_real(type, 1ULL << 63, (U32)(2 * format.bias + 1), negative);
    if (exponent < minimum - (I32)format.precision) return pack_real(type, 0, 0, negative);
    const I32 shift = scale + (I32)format.precision - 1 - (exponent < minimum ? minimum : exponent);
    if (shift >= 0)
        magnitude_shift(a, (U32)shift);
    else
        magnitude_shift(b, (U32)-shift);
    U64 bits = 0;
    I32 bit = (I32)magnitude_bits(a) - (I32)magnitude_bits(b);
    if (bit > 63) bit = 63;
    for (; bit >= 0; --bit)
        if (magnitude_compare(a, b, (U32)bit) >= 0) {
            magnitude_subtract(a, b, (U32)bit);
            bits |= 1ULL << bit;
        }
    const U64 leading = 1ULL << (format.precision - 1u);
    const int remainder = magnitude_compare(b, a, 1);
    if (remainder < 0 || (remainder == 0 && (sticky || (bits & 1)))) {
        if (bits == (leading - 1u) + leading) {
            bits = leading;
            ++exponent;
        } else
            ++bits;
    }
    if (exponent > maximum)
        return pack_real(type, 1ULL << 63, (U32)(2 * format.bias + 1), negative);
    const U32 biased = bits < leading ? 0 : exponent < minimum ? 1u : (U32)(exponent + format.bias);
    return pack_real(type, bits, biased, negative);
}
RealBits floating_constant(const RealSpelling *spell) {
    Magnitude *a = &real_left;
    const U32 base = spell->base;
    const int binary = base == 16;
    const U32 limit = binary ? 32u : REAL_DIGITS;
    magnitude_set(a, 0);
    magnitude_set(&real_right, 1);
    I32 scale = spell->scale;
    U32 retained = 0, chunk = 0, chunk_digits = 0;
    int sticky = 0;
    for (U32 i = spell->first; i < spell->last; i++) {
        if (i + 1u == spell->point) continue;
        const U32 digit = char_hex(source[i]);
        if (!retained && !digit) continue;
        if (retained == limit) {
            scale += binary ? 4 : 1;
            sticky |= digit != 0;
            continue;
        }
        ++retained;
        chunk = chunk * base + digit;
        if (++chunk_digits == (binary ? 7u : 9u)) {
            magnitude_mul(a, binary ? 0x10000000u : 1000000000u, chunk);
            chunk = chunk_digits = 0;
        }
    }
    if (chunk_digits) {
        U32 factor = 1;
        while (chunk_digits--) factor *= base;
        magnitude_mul(a, factor, chunk);
    }
    if (!binary && retained) {
        const I32 order = scale + (I32)retained;
        if (order > 5000)
            return pack_real(spell->type, 1ULL << 63, (U32)(2 * real_format(spell->type).bias + 1),
                             0);
        if (order < -5000) return (RealBits){0};
        if (scale >= 0)
            magnitude_power5(a, (U32)scale);
        else
            magnitude_power5(&real_right, (U32)-scale);
    }
    return round_real(a, &real_right, spell->type, scale, 0, sticky);
}
UnpackedReal unpack_real(U32 type, RealBits value) {
    const RealFormat format = real_format(type);
    const U32 fraction = format.precision - 1u;
    const U32 maximum = (U32)(2 * format.bias + 1);
    const U32 field = type == TY_LDOUBLE ? value.exponent : (U32)(value.bits >> fraction);
    const U32 exponent = field & maximum;
    const U64 leading = 1ULL << fraction;
    const U64 payload = value.bits & (leading - 1u);
    return (UnpackedReal){payload | (exponent ? leading : 0),
                          (I32)(exponent ? exponent : 1u) - format.bias - (I32)fraction,
                          (field & (maximum + 1u)) != 0,
                          exponent != maximum ? REAL_FINITE
                          : payload           ? REAL_NAN
                                              : REAL_INFINITY};
}
RealBits real_special(U32 type, enum RealClass kind, int negative) {
    const RealFormat format = real_format(type);
    U64 value = 1ULL << (format.precision - 1u);
    if (kind == REAL_NAN) value |= value >> 1;
    return pack_real(type, value, (U32)(2 * format.bias + 1), negative);
}
RealBits flip_real_sign(U32 type, RealBits value) {
    if (type == TY_LDOUBLE)
        value.exponent ^= 0x8000u;
    else
        value.bits ^= 1ULL << (type == TY_FLOAT ? 31 : 63);
    return value;
}
static void magnitude_add(Magnitude *a, const Magnitude *b) {
    const U32 left = a->used, size = left > b->used ? left : b->used;
    U64 carry = 0;
    for (U32 i = 0; i < size; i++) {
        if (i < left) carry += a->words[i];
        if (i < b->used) carry += b->words[i];
        a->words[i] = (U32)carry;
        carry >>= 32;
    }
    a->used = size;
    if (carry) a->words[a->used++] = (U32)carry;
}
static void magnitude_product(Magnitude *out, U64 a, U64 b) {
    const U64 low = (U64)(U32)a * (U32)b, high = (a >> 32) * (b >> 32);
    const U64 cross1 = (a >> 32) * (U32)b, cross2 = (U64)(U32)a * (b >> 32);
    const U64 middle = (low >> 32) + (U32)cross1 + (U32)cross2;
    const U64 upper = high + (cross1 >> 32) + (cross2 >> 32) + (middle >> 32);
    out->words[0] = (U32)low;
    out->words[1] = (U32)middle;
    out->words[2] = (U32)upper;
    out->words[3] = (U32)(upper >> 32);
    out->used = 4;
    while (out->used && !out->words[out->used - 1u]) --out->used;
}
static RealBits add_real(U32 type, UnpackedReal a, UnpackedReal b) {
    if (a.kind == REAL_INFINITY || b.kind == REAL_INFINITY) {
        if (a.kind == b.kind && a.negative != b.negative) return real_special(type, REAL_NAN, 1);
        return real_special(type, REAL_INFINITY, a.kind == REAL_INFINITY ? a.negative : b.negative);
    }
    const I32 scale = a.scale < b.scale ? a.scale : b.scale;
    Magnitude *left = &real_left, *right = &real_right;
    magnitude_set(left, a.magnitude);
    magnitude_shift(left, (U32)(a.scale - scale));
    magnitude_set(right, b.magnitude);
    magnitude_shift(right, (U32)(b.scale - scale));
    int negative = a.negative;
    if (a.negative == b.negative)
        magnitude_add(left, right);
    else {
        const int order = magnitude_compare(left, right, 0);
        if (!order) return (RealBits){0};
        if (order < 0) {
            left = &real_right;
            right = &real_left;
            negative = b.negative;
        }
        magnitude_subtract(left, right, 0);
    }
    magnitude_set(right, 1);
    return round_real(left, right, type, scale, negative, 0);
}
RealBits arithmetic_real(U32 type, U32 op, RealBits left, RealBits right) {
    UnpackedReal a = unpack_real(type, left), b = unpack_real(type, right);
    if (a.kind == REAL_NAN || b.kind == REAL_NAN)
        return real_special(type, REAL_NAN, a.kind == REAL_NAN ? a.negative : b.negative);
    if (op == '-') b.negative = !b.negative;
    if (op == '+' || op == '-') return add_real(type, a, b);
    const int negative = a.negative != b.negative;
    if (op == '*') {
        if (a.kind == REAL_INFINITY || b.kind == REAL_INFINITY)
            return a.magnitude && b.magnitude ? real_special(type, REAL_INFINITY, negative)
                                              : real_special(type, REAL_NAN, 1);
        magnitude_product(&real_left, a.magnitude, b.magnitude);
        magnitude_set(&real_right, 1);
        return round_real(&real_left, &real_right, type, a.scale + b.scale, negative, 0);
    }
    if ((a.kind == REAL_INFINITY && b.kind == REAL_INFINITY) || (!a.magnitude && !b.magnitude))
        return real_special(type, REAL_NAN, 1);
    if (a.kind == REAL_INFINITY || !b.magnitude) return real_special(type, REAL_INFINITY, negative);
    if (b.kind == REAL_INFINITY) return pack_real(type, 0, 0, negative);
    magnitude_set(&real_left, a.magnitude);
    magnitude_set(&real_right, b.magnitude);
    return round_real(&real_left, &real_right, type, a.scale - b.scale, negative, 0);
}
int compare_real_constants(U32 type, U32 op, RealBits left, RealBits right) {
    const UnpackedReal a = unpack_real(type, left), b = unpack_real(type, right);
    if (a.kind == REAL_NAN || b.kind == REAL_NAN) return op == T_NE;
    int order = 0;
    if (a.magnitude || b.magnitude) {
        if (a.negative != b.negative)
            order = a.negative ? -1 : 1;
        else {
            if (a.scale != b.scale)
                order = a.scale < b.scale ? -1 : 1;
            else if (a.magnitude != b.magnitude)
                order = a.magnitude < b.magnitude ? -1 : 1;
            if (a.negative) order = -order;
        }
    }
    switch (op) {
    case T_EQ: return !order;
    case T_NE: return order != 0;
    case '<': return order < 0;
    case '>': return order > 0;
    case T_LE: return order <= 0;
    default: return order >= 0;
    }
}
static const char *character_error(CharLiteral literal, U32 prefix) {
    switch (literal.error) {
    case CHAR_NO_UNIT: return "unterminated character";
    case CHAR_NO_ESCAPE: return "unterminated escape";
    case CHAR_EMPTY: return "invalid unescaped character";
    case CHAR_RAW_RANGE:
        return literal.unit < 128 ? "invalid unescaped character" : "expected one ASCII character";
    case CHAR_BAD_ESCAPE: return "unsupported character escape";
    case CHAR_BAD_UNIVERSAL: return "invalid universal character in character constant";
    case CHAR_NO_HEX_DIGIT: return "hexadecimal character escape requires a digit";
    case CHAR_UNIT_OVERFLOW:
        return prefix ? "character escape exceeds its code unit"
                      : "character escape exceeds one byte";
    default: return "expected one ASCII character";
    }
}
U32 character_token(U32 start, U32 open, U32 prefix, U32 *cursor, U32 *kind) {
    const CharLiteral literal = read_character(source, open + 1u, source_len, prefix);
    if (literal.error) {
        fail(start, character_error(literal, prefix));
        return 0;
    }
    *cursor = literal.cursor;
    *kind = prefix == 'u' ? T_U16_NUMBER : prefix == 'U' ? T_UNSIGNED_NUMBER : T_NUMBER;
    return literal.unit;
}
U32 string_unit(U32 *at, U32 end, enum StringEncoding encoding, U32 *count) {
    U32 a = *at;
    const U32 c = source[a];
    *count = 1;
    if (c != '\\' && c && c < 128 && c != '\n' && c != '\r' && c != '"') {
        *at = a + 1u;
        return c;
    }
    if (c >= 128 || (a + 1u < end && c == '\\' && (source[a + 1] == 'u' || source[a + 1] == 'U'))) {
        U32 code;
        if (c >= 128) {
            const Utf8Character utf8 = decode_utf8(source + a, end - a);
            if (!utf8.width) return 0;
            code = utf8.value;
            a += utf8.width;
        } else {
            const U32 spelling = pp_read_ucn(source, a, end, &code);
            if (!spelling) return 0;
            a += spelling;
            if (!universal_character(code)) return 0;
        }
        *at = a;
        if (encoding <= STRING_UTF8) return utf8_unit(code, count);
        if (encoding == STRING_UTF16 && code >= 0x10000) {
            const U32 offset = code - 0x10000u;
            *count = 2;
            return ((0xd800u + (offset >> 10)) << 16) | (0xdc00u + (offset & 1023u));
        }
        return code;
    }
    const U32 max = encoding <= STRING_UTF8    ? UINT8_MAX
                    : encoding == STRING_UTF16 ? UINT16_MAX
                                               : UINT32_MAX;
    const CharLiteral unit = read_literal_unit(source, a, end, max, 1, 0x7f, '"');
    if (unit.error) return 0;
    *at = unit.cursor;
    return unit.unit;
}
U32 string_end(U32 a, enum StringEncoding encoding, U32 *length) {
    *length = 0;
    while (a < source_len) {
        if (source[a] == '"') return a + 1;
        const U32 before = a;
        U32 count;
        string_unit(&a, source_len, encoding, &count);
        if (a == before) return 0;
        *length += count;
    }
    return 0;
}
enum StringEncoding string_sequence(U32 first, U32 *end) {
    enum StringEncoding encoding = STRING_BYTE;
    U32 at = first;
    while (string_token(tok[at].kind)) {
        const enum StringEncoding next = (enum StringEncoding)(tok[at].kind - T_STRING);
        if (next != STRING_BYTE) {
            if (encoding != STRING_BYTE && encoding != next) {
                fail(tok[at].offset, "incompatible prefixes on adjacent string literals");
                break;
            }
            encoding = next;
        }
        ++at;
    }
    *end = at;
    return encoding;
}
U32 string_units(U32 first, U32 end, enum StringEncoding encoding) {
    U32 units = 1; /* the terminating zero */
    for (U32 at = first; at < end && !errmsg; ++at) {
        const Tok *segment = tok + at;
        const enum StringEncoding original = (enum StringEncoding)(segment->kind - T_STRING);
        if (encoding == original || encoding <= STRING_UTF8)
            units += segment->value;
        else {
            /* An unprefixed neighbor participates in the wide sequence.
             * Its UCNs can have different widths after concatenation. */
            const U32 stop = segment->offset + segment->len;
            U32 source_at = string_open(segment->offset, original);
            while (source_at + 1u < stop) {
                const U32 before = source_at;
                U32 count;
                string_unit(&source_at, stop, encoding, &count);
                if (source_at == before) {
                    fail(before, "invalid string conversion");
                    break;
                }
                units += count;
            }
        }
    }
    return units;
}
HOST_COLD U32 encode_identifier(const U8 *p, U32 n, Buf *out, U32 *hash) {
    U32 length = 0;
    for (U32 i = 0; i < n;) {
        U32 width;
        const U32 code = utf8_unit(pp_name_code(p, &i, n), &width);
        length += width;
        while ((out || hash) && width) {
            const U8 byte = (U8)(code >> (8u * --width));
            if (out) put(out, byte);
            if (hash) *hash = (*hash ^ byte) * 16777619u;
        }
    }
    return length;
}
HOST_COLD U32 extended_name(U32 a, U32 tail) {
    const U32 end =
        a == tail ? name_end(source, a, source_len) : name_tail(source, tail, source_len);
    if (end == tail) {
        fail(tail, outside_token);
        return end;
    }
    if (!pp_valid_name(source + a, end - a)) {
        fail(a, "invalid extended identifier");
        return end;
    }
    U32 first = a;
    while (first < end && source[first] != '\\') ++first;
    U32 hash = 0;
    if (first < end) {
        ucn_names = 1;
        hash = 2166136261u;
        (void)encode_identifier(source + a, end - a, 0, &hash);
        hash = finish_name_hash(hash);
    }
    append_token(a, end - a, T_ID, hash, end - a);
    return end;
}
HOST_COLD U32 comment_extension(U32 at) {
    const Utf8Character utf8 = decode_utf8(source + at, source_len - at);
    if (!utf8.width) {
        fail(at, "non-ASCII source byte");
        return at + 1u;
    }
    return at + utf8.width;
}
