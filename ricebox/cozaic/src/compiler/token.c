#include "token.h"
#include "base.h"
#include "type.h"
#include "source.h"
#include "constant.h"
#include "literal.h"

_Static_assert(sizeof(Tok) == 12 && COZAIC_HOSTED_INPUT_CAP <= TOKEN_SITE_MASK &&
                   (U32)T_GNU_ATTRIBUTE < T_FULL_INTEGER && TY_ULLONG < 8 &&
                   TOKEN_VALUE_HIGH_BITS <= 16 && 3 + 16 - TOKEN_VALUE_HIGH_BITS <= 15,
               "numeric payload and source site fit the token");
_Static_assert(T_ULLONG_NUMBER - T_LONG_NUMBER + 1 == WIDE_TYPES,
               "wide literal token types are contiguous");
Tok tok[LIM_TOKENS];
U32 pos, nt;
int ucn_names;
const char outside_token[] = "character outside limited-C token grammar";
static U32 word(const U8 *text, U32 n) {
    /* T_END is the reserved-word rejection, not an ordinary identifier. */
#define WORD(w, k)                                                                                 \
    _Static_assert(sizeof(#w) == length + 1u, "keyword in wrong length bucket");                   \
    if (word_equal(text, #w, length)) return k
#define RESERVED(w) WORD(w, T_END)
#define KEYWORDS(n, ...)                                                                           \
    case n: {                                                                                      \
        enum { length = n };                                                                       \
        __VA_ARGS__;                                                                               \
        break;                                                                                     \
    }
    switch (n) {
        KEYWORDS(2, WORD(if, T_IF); WORD(do, T_DO))
        KEYWORDS(3, WORD(int,T_INT); WORD(for,T_FOR))
        KEYWORDS(4, WORD(void, T_VOID); WORD(else, T_ELSE); WORD(enum, T_ENUM); WORD(long, T_LONG);
                 WORD(auto, T_AUTO); WORD(case, T_CASE); WORD(char, T_CHAR); WORD(goto, T_GOTO))
        KEYWORDS(5, WORD(while, T_WHILE); WORD(const, T_CONST); WORD(break, T_BREAK);
                 WORD(float, T_FLOAT); WORD(short, T_SHORT); WORD(union, T_UNION);
                 WORD(_Bool, T_BOOL))
        KEYWORDS(6, WORD(return, T_RETURN); WORD(extern, T_EXTERN); WORD(struct, T_STRUCT);
                 WORD(double, T_DOUBLE); WORD(inline, T_INLINE); WORD(signed, T_SIGNED);
                 WORD(sizeof, T_SIZEOF); WORD(static, T_STATIC); WORD(switch, T_SWITCH))
        KEYWORDS(7, WORD(typedef, T_TYPEDEF); WORD(default, T_DEFAULT);
                 WORD(_Atomic, hosted_language ? T_ATOMIC : T_END))
        KEYWORDS(8, WORD(unsigned, T_UNSIGNED); WORD(continue, T_CONTINUE);
                 WORD(register, T_REGISTER); WORD(restrict, T_RESTRICT); WORD(volatile, T_VOLATILE);
                 WORD(_Alignas, T_ALIGNAS); WORD(_Alignof, T_ALIGNOF);
                 WORD(_Complex, hosted_language ? T_COMPLEX : T_END); WORD(_Generic, T_GENERIC);
                 WORD(__func__, T_FUNC_NAME))
        KEYWORDS(9, WORD(_Noreturn, T_NORETURN))
        KEYWORDS(10, RESERVED(_Imaginary))
        KEYWORDS(13, WORD(_Thread_local, T_THREAD_LOCAL);
                 WORD(__attribute__, hosted_language ? T_GNU_ATTRIBUTE : T_END))
        KEYWORDS(14, WORD(_Static_assert, T_STATIC_ASSERT))
        KEYWORDS(17, WORD(__builtin_va_list, T_VA_LIST))
    default: break;
    }
#undef KEYWORDS
#undef RESERVED
#undef WORD
    return T_ID;
}
inline int append_token(U32 a, U32 width, U32 kind, U32 value, U32 len) {
    if (width > 65535 || nt + 1 >= (hosted_language ? LIM_TOKENS : COMPACT_TOKENS)) {
        fail(a, "token capacity exceeded");
        return 0;
    }
    tok[nt++] = (Tok){a, value, (U16)len, (U16)kind};
    return 1;
}
static U32 real_token(U32 start) {
    RealSpelling spelling;
    const U32 end = real_spelling(start, &spelling);
    if (end && spelling.imaginary && !hosted_language) {
        fail(start, "invalid floating constant spelling");
        return 0;
    }
    if (end && spelling.imaginary) complex_values = 1;
    const U32 type =
        end ? spelling.type + (spelling.imaginary ? TY_FLOAT_COMPLEX - TY_FLOAT : 0u) : 0;
    return end && append_token(start, spelling.bytes, T_REAL_NUMBER, type, spelling.bytes) ? end
                                                                                           : 0;
}
U64 full_magnitude(const Tok *t) {
    const U64 high = (U64)((t->kind >> 3) & TOKEN_VALUE_KIND_MASK) << TOKEN_VALUE_HIGH_BITS |
                     (t->offset >> TOKEN_SITE_BITS);
    return high << 48 | (U64)t->len << 32 | t->value;
}
U32 integer_token_type(U32 kind) {
    if (kind == T_NUMBER) return TY_INT;
    if (kind == T_UNSIGNED_NUMBER) return TY_UINT;
    if (kind == T_U16_NUMBER) return TY_U16;
    if (kind - T_LONG_NUMBER < WIDE_TYPES) return TY_LONG + kind - T_LONG_NUMBER;
    return full_integer(kind) ? kind & 7u : (U32)-1;
}
void lex(void) {
    U32 s = 0;
    nt = 0;
    ucn_names = 0;
    while (s < source_len && !errmsg) {
        const U32 a = s;
        U32 c = source[s++], k = c, v = 0;
        if (ws(c)) continue;
        if (c == '/' && source[s] == '/') {
            while (s < source_len && source[s] != '\n')
                if (source[s++] >= 128) s = comment_extension(s - 1u);
            continue;
        }
        if (c == '/' && source[s] == '*') {
            ++s;
            while (s < source_len && !(source[s] == '*' && source[s + 1] == '/'))
                if (source[s++] >= 128) s = comment_extension(s - 1u);
            if (s == source_len) {
                fail(a, "unterminated comment");
                break;
            }
            s += 2;
            continue;
        }
        const U32 head = source_class[c];
        if (head == NAME_LETTER) {
            U32 tail = source_class[source[s]];
            while (tail & (NAME_LETTER | NAME_DIGIT)) tail = source_class[source[++s]];
            if (HOST_UNLIKELY(tail == NAME_EXTENDED)) {
                s = extended_name(a, s);
                continue;
            }
            if (tail == NAME_SUFFIX && source[s] == '"' && literal_prefix(source + a, s - a, '"')) {
                const enum StringEncoding encoding = s == a + 2 ? STRING_UTF8
                                                     : c == 'u' ? STRING_UTF16
                                                     : c == 'U' ? STRING_UTF32
                                                                : STRING_WIDE;
                const U32 end = string_end(s + 1u, encoding, &v);
                if (!end) {
                    fail(a, "unsupported or unterminated string literal");
                    break;
                }
                s = end;
                k = T_STRING + (U32)encoding;
            } else if (source[s] == '\'' && s == a + 1 && (c == 'u' || c == 'U' || c == 'L'))
                v = character_token(a, s, c, &s, &k);
            else {
                k = word(source + a, s - a);
                if (k == T_END) fail(a, "C keyword outside the implemented grammar");
            }
        } else if (head == NAME_DIGIT) {
            U64 bits;
            const U32 ty = integer_literal(a, &s, &bits);
            if (errmsg) {
                const char *integer_error = errmsg;
                const U32 prior = at_error;
                errmsg = 0;
                const U32 end = real_token(a);
                if (end) {
                    s = end;
                    continue;
                }
                if (!errmsg) {
                    errmsg = integer_error;
                    at_error = prior;
                }
                break;
            }
            if (bits > 0xffffffffULL) {
                const U32 site = a | ((U32)(bits >> 48) << TOKEN_SITE_BITS);
                k = T_FULL_INTEGER | ((U32)(bits >> (48 + TOKEN_VALUE_HIGH_BITS)) << 3) | ty;
                if (!append_token(site, 0, k, (U32)bits, (U32)(bits >> 32))) break;
                continue;
            }
            k = ty == TY_INT    ? T_NUMBER
                : ty == TY_UINT ? T_UNSIGNED_NUMBER
                                : T_LONG_NUMBER + ty - TY_LONG;
            if (!append_token(a, 0, k, (U32)bits, 0)) break;
            continue;
        } else if (c == '\'') {
            v = character_token(a, a, 0, &s, &k);
        } else if (c == '"') {
            const U32 end = string_end(s, STRING_BYTE, &v);
            if (!end) {
                fail(a, "unsupported or unterminated ordinary string literal");
                break;
            }
            s = end;
            k = T_STRING;
        } else {
            U32 d = source[s];
            switch (c) {
            case '&':
                if (d == '&')
                    k = T_LOG_AND;
                else if (d == '=')
                    k = T_AND_EQ;
                break;
            case '|':
                if (d == '|')
                    k = T_LOG_OR;
                else if (d == '=')
                    k = T_OR_EQ;
                break;
            case '=':
                if (d == '=') k = T_EQ;
                break;
            case '!':
                if (d == '=') k = T_NE;
                break;
            case '>':
                if (d == '>')
                    k = T_SHR;
                else if (d == '=')
                    k = T_GE;
                break;
            case ':':
                if (d == '>') k = ']';
                break;
            case '<':
                if (d == '<')
                    k = T_SHL;
                else if (d == '=')
                    k = T_LE;
                else if (d == ':')
                    k = '[';
                else if (d == '%')
                    k = '{';
                break;
            case '+':
                if (d == '+')
                    k = T_INC;
                else if (d == '=')
                    k = T_ADD_EQ;
                break;
            case '-':
                if (d == '-')
                    k = T_DEC;
                else if (d == '=')
                    k = T_SUB_EQ;
                else if (d == '>')
                    k = T_ARROW;
                break;
            case '*':
                if (d == '=') k = T_MUL_EQ;
                break;
            case '/':
                if (d == '=') k = T_DIV_EQ;
                break;
            case '%':
                if (d == '=')
                    k = T_REM_EQ;
                else if (d == '>')
                    k = '}';
                break;
            case '^':
                if (d == '=') k = T_XOR_EQ;
                break;
            case '(':
            case ')':
            case '{':
            case '}':
            case '[':
            case ']':
            case '.':
                if (digit(d)) {
                    const U32 end = real_token(a);
                    if (end) {
                        s = end;
                        continue;
                    }
                } else if (d == '.' && source[s + 1] == '.') {
                    ++s;
                    k = T_ELLIPSIS;
                }
                break;
            case ';':
            case ',':
            case '~':
            case '?': break;
            default:
                if (c >= 128 || c == '\\') {
                    s = extended_name(a, a);
                    continue;
                }
                fail(a, outside_token);
                break;
            }
            if (k != c) {
                ++s;
                if ((k == T_SHL || k == T_SHR) && source[s] == '=') {
                    ++s;
                    k = k == T_SHL ? T_SHL_EQ : T_SHR_EQ;
                }
            }
        }
        if (!append_token(a, s - a, k, v, s - a)) break;
    }
    tok[nt] = (Tok){source_len, 0, 0, T_END};
}
