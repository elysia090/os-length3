#include "compile.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "elf/object.h"
#include "symbol.h"
#include "expression.h"
#include "constant.h"
#include "x86-64/call.h"
#include "x86-64/encode.h"
#include "x86-64/lower.h"
#include "declaration.h"
#include "tree.h"
#include "statement.h"
#include "laps.h"
#include "slices.h"

U32 compiler_set_tls_model(U32 model) {
    if (model > COZAIC_TLS_LOCAL_EXEC) return 0;
    tls_model = model;
    return 1;
}
U32 compiler_run(U32 n) {
    errmsg = 0;
    complex_values = 0;
    at_error = count_depth = na = const_context = runtime_called = 0;
    const U32 input_cap = hosted_language ? COZAIC_HOSTED_INPUT_CAP : COZAIC_INPUT_CAP;
    if (n > input_cap) {
        fail(0, hosted_language ? "source exceeds " COZAIC_HOSTED_INPUT_SIZE
                                : "source exceeds 128 KiB");
        return 0;
    }
    source_len = n;
    source[n] = 0;
    lex();
    if (errmsg) return 0;
    literal_head = NO_TYPE;
    const U32 nlocal = declarations();
    if (errmsg) return 0;
    code = (Buf){0, hosted_language ? LIM_CODE : COZAIC_COMPACT_CODE_BYTES, cozaic_scratch.code};
    nr = 0;
    local_tail = LIM_RELOC;
    for (U32 i = 0; i < nf && !errmsg; i++) {
        if (!fn[i].definition) continue;
        const U32 body = function_tree(fn + i);
        /* External inline calls use the linked definition. */
        if (!errmsg && fn[i].definition != FN_INLINE_DEF)
            generate_function(fn + i, advance_laps(hoist_slices(body)));
    }
    for (U32 i = 0; i < nf && !errmsg; i++)
        if (fn[i].internal && fn[i].used && !fn[i].definition)
            fail(tok[fn[i].name].offset, "missing definition of internal function");
    if (errmsg) return 0;
    /* An early prototype can order the caller's body before a visible
     * callee. Only here are all starts known, including offset zero. */
    for (U32 i = local_tail; i < LIM_RELOC && !errmsg; i++)
        write32(code.p + rel[i].address, fn[rel[i].index].start - rel[i].address - 4u);
    if (errmsg) return 0;
    U32 out = build_elf(nlocal + nblock_static);
    return errmsg ? 0 : out;
}
U32 compiler_run_hosted(U32 n) {
    /* The hosted call selects translation budgets. The ordinary
     * entry remains the compilation body in the native build. */
    function_limit = LIM_FN;
    data_limit = LIM_DATA;
    hosted_language = 1;
    const U32 size = compiler_run(n);
    hosted_language = 0;
    function_limit = ORDINARY_FN;
    data_limit = ORDINARY_DATA;
    return size;
}
#ifdef __wasm__
void *memset(void *dst, int x, __SIZE_TYPE__ n) {
    U8 *p = dst;
    for (__SIZE_TYPE__ i = 0; i < n; i++) p[i] = (U8)x;
    return dst;
}
void *memcpy(void *dst, const void *src, __SIZE_TYPE__ n) {
    U8 *p = dst;
    const U8 *q = src;
    for (__SIZE_TYPE__ i = 0; i < n; i++) p[i] = q[i];
    return dst;
}
void *memmove(void *dst, const void *src, __SIZE_TYPE__ n) {
    if ((__SIZE_TYPE__)dst - (__SIZE_TYPE__)src >= n) return memcpy(dst, src, n);
    U8 *p = dst;
    const U8 *q = src;
    while (n--) p[n] = q[n];
    return dst;
}
#endif
