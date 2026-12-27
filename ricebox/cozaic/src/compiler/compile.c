#include "compile.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "elf/object.h"
#include "symbol.h"
#include "expression.h"
#include "constant.h"
#include "old.h"
#include "declaration.h"
#include "tree.h"
#include "statement.h"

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
    compiled_code =
        (Buf){0, hosted_language ? LIM_CODE : COZAIC_COMPACT_CODE_BYTES, cozaic_scratch.code};
    nr = 0;
    local_tail = LIM_RELOC;
    for (U32 i = 0; i < nf && !errmsg; i++)
        if (fn[i].definition) {
            if (fn[i].definition != FN_INLINE_DEF)
                body(&fn[i]);
            else {
                const U32 code_mark = compiled_code.n, rel_mark = nr, call_mark = local_tail;
                body(&fn[i]);
                /* External inline calls use the linked definition. */
                compiled_code.n = code_mark;
                nr = rel_mark;
                local_tail = call_mark;
            }
        }
    for (U32 i = 0; i < nf && !errmsg; i++)
        if (fn[i].internal && fn[i].used && !fn[i].definition)
            fail(tok[fn[i].name].offset, "missing definition of internal function");
    if (errmsg) return 0;
    /* An early prototype can order the caller's body before a visible
     * callee. Only here are all starts known, including offset zero. */
    for (U32 i = local_tail; i < LIM_RELOC && !errmsg; i++)
        branch_to(&compiled_code, relocation_address(rel + i), fn[rel[i].index].start);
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
#endif
