/* Hostile input for the whole compiler in one process, as a page's Worker
 * keeps one. Programs are cut, joined and altered at token borders; those
 * that reach new code are kept and altered further. After each, a program
 * known to compile must still give the same object: nothing of a rejected
 * one may stay behind.
 *
 * Build it with the sanitizers and run it with hostile.py, which starts it
 * again after a fault and keeps the program that caused it. */
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <fcntl.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>
#include "../../src/compiler/core.h"
#include "../../src/preprocess/preprocess.h"

enum { LARGEST = 96 * 1024, EDGES = 1 << 17, KEPT = 8192, SECONDS_EACH = 4 };
typedef struct {
    char *text;
    uint32_t size;
} Program;

static uint8_t reached[EDGES], seen[EDGES];
static uintptr_t previous;
__attribute__((no_sanitize("address", "undefined"))) void __sanitizer_cov_trace_pc(void) {
    const uintptr_t at = (uintptr_t)__builtin_return_address(0);
    const uintptr_t edge = (at ^ previous >> 1) * 0x9e3779b97f4a7c15u >> 47;
    if (reached[edge] < 255) reached[edge]++;
    previous = at;
}

static uint64_t state;
static uint32_t below(uint32_t n) {
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    return (uint32_t)((state * 0x2545f4914f6cdd1du) >> 32) % n;
}

static const char *const words[] = {
    "int", "unsigned", "long", "char", "short", "signed", "void", "_Bool", "float", "double", "long double",
    "_Complex", "struct", "union", "enum", "typedef", "static", "extern", "inline", "register", "const",
    "volatile", "restrict", "_Atomic", "_Alignas(64)", "_Alignof", "_Generic", "_Static_assert", "_Thread_local",
    "_Noreturn", "sizeof", "if", "else", "for", "while", "do", "switch", "case", "default", "break", "continue",
    "goto", "return", "asm", "__attribute__", "__builtin_va_list", "__builtin_va_arg", "__builtin_va_start",
    "__builtin_offsetof", "__builtin_constant_p", "__builtin_expect", "__builtin_memcpy", "__builtin_alloca",
    "__func__", "__int128", "typeof", "__extension__", "((packed))", "((aligned(16)))",
    "0", "1", "-1", "2147483647", "2147483648", "4294967295", "4294967296", "9223372036854775807",
    "18446744073709551615u", "18446744073709551616", "0x1p-1074", "1e309", "1.5f", "0.1L", "0x1p16383L", "1e-9999",
    "1.0i", "'\\377'", "'ab'", "L'\\xffff'", "\"\"", "\"abc\"", "L\"x\"", "u8\"\\u00e9\"", "0b1", "08", "1..2",
    "(", ")", "[", "]", "{", "}", ";", ",", ".", "->", "...", "=", "+=", "<<=", ">>=", "%=", "++", "--", "&", "&&",
    "|", "||", "^", "~", "!", "?", ":", "<", ">", "<=", ">=", "==", "!=", "<<", ">>", "+", "-", "*", "/", "%",
    "#", "##", "\n#define M(x,...) x##x #x __VA_ARGS__\n", "\n#define N N N\n", "\n#undef M\n", "\n#if 1\n",
    "\n#elif 0\n", "\n#else\n", "\n#endif\n", "\n#ifdef M\n", "\n#line 7 \"a\"\n", "\n#include \"a.h\"\n",
    "\n#pragma pack(1)\n", "\n#error\n", "defined", "M(1,2)", "N", "__LINE__", "__FILE__", "__COUNTER__", "_Pragma(\"x\")",
    "/*", "*/", "//", "\\\n", "\?\?/", "\v", "\x01", "\x80", "[1<<30]", "[sizeof(int[3])]", "{.a=1}", "{[3]=1}", "(int){1}",
    "int f(", "struct S {", "int x:3;", "int :0;", "x", "f", "a", "S"};
enum { WORDS = sizeof words / sizeof *words };

/* What is altered further: programs that compile, and those that are rejected. */
static struct {
    Program of[KEPT];
    uint32_t n;
} good, bad;
static char *now; /* the program being compiled: it outlives this process */
static char scratch[LARGEST * 2 + 1];
static uint32_t size;

static int letter(int c) {
    return (c | 32) >= 'a' && (c | 32) <= 'z' || c >= '0' && c <= '9' || c == '_';
}
/* A token's border at or after `at`. */
static uint32_t border(const char *text, uint32_t n, uint32_t at) {
    while (at && at < n && letter(text[at - 1]) && letter(text[at])) at++;
    return at < n ? at : n;
}
static void replace(uint32_t from, uint32_t to, const char *with, uint32_t n) {
    if (size - (to - from) + n > LARGEST) return;
    memmove(now + from + n, now + to, size - to);
    memcpy(now + from, with, n);
    size += n - (to - from);
}
static uint32_t place(void) { return border(now, size, below(size + 1)); }
static uint32_t extent(uint32_t from) {
    const uint32_t most = below(4) ? 12 : 400;
    return border(now, size, from + below(most) + 1 < size ? from + below(most) + 1 : size);
}
/* One token for another of its kind: a program that compiled often still does. */
static int like(void) {
    static const char *const operators[] = {"+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", "<", ">", "<=", ">=", "==", "!=",
                                            "&&", "||", ",", "=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="};
    static const char *const numbers[] = {"0", "1", "2", "3", "7", "8", "31", "32", "63", "64", "127", "128", "255", "256", "65535",
                                          "65536", "2147483647", "2147483648", "4294967295u", "4294967296", "9223372036854775807",
                                          "18446744073709551615u", "0.5f", "1e300", "0.1L", "1.0"};
    static const char *const types[] = {"char", "short", "int", "long", "unsigned", "signed char", "unsigned char", "unsigned short",
                                        "unsigned long", "_Bool", "float", "double", "long double", "double _Complex"};
#define ANY(list) list[below(sizeof list / sizeof *list)]
    const uint32_t from = place();
    uint32_t to = from;
    if (from >= size) return 0;
    const int c = now[from];
    const char *with = 0;
    if (letter(c)) {
        while (to < size && letter(now[to])) to++;
        if (c >= '0' && c <= '9') {
            with = ANY(numbers);
        } else {
            for (uint32_t i = 0; i < sizeof types / sizeof *types; i++)
                if (strlen(types[i]) == to - from && !memcmp(types[i], now + from, to - from)) with = ANY(types);
            if (!with) { /* another name of the program */
                const uint32_t a = place();
                uint32_t b = a;
                while (b < size && letter(now[b])) b++;
                if (b == a || b - a > 200) return 0;
                memcpy(scratch, now + a, b - a);
                replace(from, to, scratch, b - a);
                return 1;
            }
        }
    } else if (strchr("+-*/%&|^<>=!,", c)) {
        while (to < size && to < from + 3 && strchr("+-*/%&|^<>=!,", now[to]) && now[to]) to++;
        with = ANY(operators);
    } else {
        return 0;
    }
    replace(from, to, with, (uint32_t)strlen(with));
    return 1;
}
static void alter(void) {
    if (below(3))
        for (int i = 0; i < 20; i++)
            if (like()) return;
    const uint32_t from = place();
    uint32_t to = extent(from);
    if (to < from) to = from;
    switch (below(8)) {
    case 0: replace(from, to, "", 0); break;
    case 1:
    case 2: {
        const char *word = words[below(WORDS)];
        memcpy(scratch, " ", 1);
        memcpy(scratch + 1, word, strlen(word));
        scratch[strlen(word) + 1] = ' ';
        replace(from, below(2) ? to : from, scratch, (uint32_t)strlen(word) + 2);
        break;
    }
    case 3: { /* many times over */
        const uint32_t n = to - from, room = LARGEST - size;
        uint32_t times = below(4) ? below(6) + 1 : below(3000) + 1, have = 0;
        while (times-- && have + n <= room && n) memcpy(scratch + have, now + from, n), have += n;
        replace(from, from, scratch, have);
        break;
    }
    case 4: { /* elsewhere */
        const uint32_t n = to - from, at = place();
        memcpy(scratch, now + from, n);
        replace(at, at, scratch, n);
        break;
    }
    case 5:
    case 6: { /* of another program */
        const Program *p = below(2) ? good.of + below(good.n) : bad.of + below(bad.n);
        const uint32_t a = border(p->text, p->size, below(p->size + 1));
        uint32_t n = below(below(3) ? 60 : 2000);
        if (n > p->size - a) n = p->size - a;
        replace(from, below(2) ? to : from, p->text + a, n);
        break;
    }
    default:
        if (from < size) now[from] = (char)below(256);
    }
}

static unsigned feed(const char *text, uint32_t n) {
    memcpy(pp_root(), "a.c", 3);
    unsigned status = pp_begin_hosted(3, 1);
    while (status == PP_NEED) {
        if (strcmp(pp_needed(), "a.c")) {
            if (!strcmp(pp_needed(), "a.h")) {
                memcpy(pp_dst(), "int a;", 6);
                status = pp_feed(6);
            } else if (pp_deps() && pp_deps() < PP_FILES) {
                status = pp_miss();
            } else {
                return 0;
            }
            continue;
        }
        if (n > pp_limit()) return 0;
        memcpy(pp_dst(), text, n);
        status = pp_feed(n);
    }
    if (status != PP_READY) return 0;
    const unsigned object = compiler_run_hosted(pp_size());
    if (!object) pp_locate(compiler_error_at());
    return object;
}

static const char known[] =
    "#define TWICE(x) ((x)+(x))\n#include \"a.h\"\nstruct P{int x;double y[3];};static struct P p={1,{2,3}};"
    "static int g(int n){return n?g(n-1)+TWICE(n):0;}int h(const char*s,int n){long t=0;for(int i=0;i<n;i++)"
    "t+=s[i]*(long)i;switch(n){case 1:t++;break;case 9:t--;default:;}return t+p.x+(int)p.y[1]+g(n)+a;}\n";
static unsigned char *first;
static unsigned first_size;
static void same_again(void) {
    const unsigned n = feed(known, sizeof known - 1);
    if (!first) {
        if (!n) {
            const char *why = pp_error() ? pp_error() : compiler_error();
            fprintf(stderr, "the known program was rejected: %s\n", why ? why : "no reason"), abort();
        }
        first = malloc(n);
        memcpy(first, compiler_output(), first_size = n);
    }
    if (n != first_size || memcmp(first, compiler_output(), n)) fputs("the known program gave another object\n", stderr), abort();
}

static int news(void) {
    int any = 0;
    for (uint32_t i = 0; i < EDGES; i++) {
        const uint8_t count = reached[i];
        if (!count) continue;
        const uint8_t kind = count < 2 ? 1 : count < 4 ? 2 : count < 16 ? 4 : count < 128 ? 8 : 16;
        if (kind & ~seen[i]) seen[i] |= kind, any = 1;
    }
    return any;
}
static void keep(int compiled, const char *text, uint32_t n) {
    const uint32_t at = compiled ? good.n < KEPT ? good.n++ : below(KEPT) : bad.n < KEPT ? bad.n++ : below(KEPT);
    Program *p = (compiled ? good.of : bad.of) + at;
    free(p->text);
    p->text = malloc(n + 1);
    memcpy(p->text, text, p->size = n);
}
static void late(int signal) {
    (void)signal;
    static const char said[] = "a program took too long\n";
    (void)!write(2, said, sizeof said - 1);
    abort();
}
static unsigned try_it(uint32_t n) {
    const struct itimerval limit = {{0, 0}, {SECONDS_EACH, 0}}, none = {{0, 0}, {0, 0}};
    memcpy(now + LARGEST, &n, sizeof n);
    memset(reached, 0, sizeof reached);
    previous = 0;
    setitimer(ITIMER_VIRTUAL, &limit, 0);
    const unsigned object = feed(now, n);
    setitimer(ITIMER_VIRTUAL, &none, 0);
    return object;
}

/* hostile SHARED SEED SECONDS PROGRAM... : SHARED keeps the program being compiled. */
int main(int argc, char **argv) {
    if (argc < 5) return 2;
    const int file = open(argv[1], O_RDWR | O_CREAT, 0600);
    if (file < 0 || ftruncate(file, LARGEST + 4)) return 2;
    now = mmap(0, LARGEST + 4, PROT_READ | PROT_WRITE, MAP_SHARED, file, 0);
    if (now == MAP_FAILED) return 2;
    state = strtoull(argv[2], 0, 10) * 0x9e3779b97f4a7c15u + 1;
    const time_t until = time(0) + atoi(argv[3]);
    signal(SIGVTALRM, late);
    same_again();
    for (int i = 4; i < argc; i++) {
        FILE *in = fopen(argv[i], "rb");
        if (!in) return 2;
        size = (uint32_t)fread(now, 1, LARGEST, in);
        fclose(in);
        keep(try_it(size) != 0, now, size);
        news();
    }
    if (!good.n || !bad.n) return 2;
    const uint32_t given = good.n + bad.n;
    unsigned long tried = 0, compiled = 0;
    while (time(0) < until) {
        const Program *p = below(4) ? good.of + below(good.n) : bad.of + below(bad.n);
        memcpy(now, p->text, size = p->size);
        for (uint32_t n = below(4) ? below(3) + 1 : below(12) + 1; n--;) alter();
        const int object = try_it(size) != 0;
        compiled += object;
        tried++;
        if (news()) keep(object, now, size);
        if (!(tried & 15)) same_again();
    }
    printf("%lu tried, %lu compiled, %u kept\n", tried, compiled, good.n + bad.n - given);
    return 0;
}
