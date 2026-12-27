#include "statement.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "symbol.h"
#include "expression.h"
#include "constant.h"
#include "old.h"
#include "scope.h"
#include "name.h"
#include "declaration.h"
#include "attribute.h"
#include "static-object.h"
#include "tree.h"
#include "builtin.h"
#include "initializer.h"

#define NO_PATCH 0xffffffffu
static void pend(Buf *b, U32 *head) {
    U32 at = jump(b);
    patch32(b, at, *head);
    *head = at;
}
static void resolve(Buf *b, U32 head, U32 at) {
    while (head != NO_PATCH && !errmsg) {
        U32 next = read32(b->p + head);
        branch_to(b, head, at);
        head = next;
    }
}
static void local_typedef(Body *x, Buf *b, U32 scope, U32 base) {
    do {
        U32 name;
        const U32 first = nruntime_extents;
        const U32 type = declarator(x, base, DECL_NEEDS_NAME, &name, 0);
        if (errmsg) return;
        runtime_bounds(x, b, first, nruntime_extents, 0);
        if (variably_modified(type)) enter_dynamic_scope(x, 0, name);
        const int previous = varno(x, name);
        if (previous >= (int)scope) {
            const Var *old = x->v + previous;
            if (old->mode != VAR_TYPEDEF || !compatible_type(old->ty, type)) {
                fail(tok[name].offset, "conflicting local typedef");
                return;
            }
        } else {
            if (!bind_local(x, name, scope)) return;
            const U32 index = x->vn++;
            x->v[index] = (Var){.name = name, .ty = type, .mode = VAR_TYPEDEF};
            ++x->local_aliases;
            index_local(x, index);
        }
    } while (!errmsg && take(','));
    need(';', "expected ; after typedef");
}
static void block_function(Body *x, U32 name, U32 type, U32 scope) {
    const int prior = varno(x, name);
    if (prior >= (int)scope) {
        const Var *v = x->v + prior;
        if (v->mode != VAR_FUNCTION_DECL || !compatible_type(type, v->ty))
            fail(tok[name].offset, "conflicting local function declaration");
        else if (signatures[type - SIGNATURE_BASE].style != SIG_UNPROTOTYPED)
            x->v[prior].ty = type;
        return;
    }
    if (!bind_local(x, name, scope)) return;
    const int symbol = function_symbol(name, type, 0, 0);
    if (symbol < 0) return;
    const U32 index = x->vn++;
    x->v[index] = (Var){.name = name, .ty = type, .mode = VAR_FUNCTION_DECL, .offset = (U32)symbol};
    index_local(x, index);
}
static void bind_block_data(Body *x, U32 name, U32 type, U32 qualifiers, U32 slot) {
    const U32 i = x->vn++;
    x->v[i] =
        (Var){.name = name, .ty = type, .mode = VAR_DATA, .offset = slot, .qualifiers = qualifiers};
    index_local(x, i);
}
static void block_external(Body *x, U32 name, U32 type, U32 qualifiers, U32 alignment, U32 scope,
                           U8 thread) {
    if (cur() == '=') {
        fail(tok[name].offset, "block extern cannot have an initializer");
        return;
    }
    const int previous = varno(x, name);
    int symbol = finddata(name);
    if (symbol >= 0) {
        const Data *d = data + symbol;
        if (!compatible_type(d->ty, type) || d->qualifiers != qualifiers ||
            d->thread_storage != thread ||
            (local_data(d) &&
             (d->name >= name || (previous >= 0 && (x->v[previous].mode != VAR_DATA ||
                                                    x->v[previous].offset != (U32)symbol))))) {
            fail(tok[name].offset, "conflicting external object declaration");
            return;
        }
        type = composite_type(visible_data_type(d, name), type);
    } else {
        if (findfn(name) >= 0) {
            fail(tok[name].offset, "external object conflicts with a function");
            return;
        }
        symbol = (int)reserve_data(name, type, qualifiers, alignment, DATA_DECLARED);
        if (errmsg) return;
        data[symbol].thread_storage = thread;
        index_symbol(&data_names, (U32)symbol, name);
    }
    if (previous >= (int)scope) {
        Var *binding = x->v + previous;
        if (binding->mode != VAR_DATA || binding->offset != (U32)symbol) {
            fail(tok[name].offset, "conflicting local declaration");
            return;
        }
        binding->ty = composite_type(binding->ty, type);
    } else if (bind_local(x, name, scope))
        bind_block_data(x, name, type, qualifiers, (U32)symbol);
}
static void block_static(Body *x, U32 name, U32 type, U32 qualifiers, U32 alignment, U32 scope,
                         U8 thread) {
    if (!bind_local(x, name, scope)) return;
    const U32 slot = reserve_data(name, type, qualifiers, alignment, DATA_LOCAL_ZERO);
    if (errmsg) return;
    bind_block_data(x, name, type, qualifiers, slot);
    ++nblock_static;
    Data *d = data + slot;
    d->thread_storage = thread;
    if (take('=')) {
        static_initializer(x, d);
        d->defined = DATA_LOCAL_VALUE;
        x->v[x->vn - 1u].ty = d->ty;
    } else if (array_type(type) && array_extent(type) == ARRAY_UNSIZED) {
        fail(tok[name].offset, "incomplete static array requires an initializer");
        return;
    }
    if (!errmsg && object_size(d->ty) > OUTPUT_CAPACITY && !zero_fill_data(d))
        fail(tok[name].offset, "static object exceeds output capacity");
}
static void decl_stmt(Body *x, Buf *b, U32 scope, U32 hint, int for_init) {
    reset_expression();
    const U32 start = pos;
    DeclarationSpecifiers spec = {0};
    const U32 base = declaration_specifiers(x, hint, &spec);
    if (gnu_visibility(&spec.gnu)) {
        fail(tok[start].offset, "visibility requires a file-scope object or function declaration");
        return;
    }
    if (gnu_function_hints(&spec.gnu)) {
        fail(tok[start].offset, "GNU function attributes require file scope");
        return;
    }
    const U32 storage = spec.storage, alignment = spec.alignment;
    if (for_init &&
        (spec.thread_storage || (storage && storage != T_AUTO && storage != T_REGISTER))) {
        fail(tok[start].offset, "for declaration requires automatic storage");
        return;
    }
    if (spec.thread_storage && storage != T_EXTERN && storage != T_STATIC) {
        fail(tok[start].offset, "block _Thread_local requires static or extern");
        return;
    }
    if (errmsg) return;
    if (spec.form != SPEC_OTHER && take(';')) {
        if (spec.thread_storage)
            fail(tok[start].offset, "_Thread_local requires an object declaration");
        if (spec.noreturn_specifier)
            fail(tok[start].offset, "_Noreturn requires a function declaration");
        return;
    }
    if (storage == T_TYPEDEF) {
        if (spec.aligned || spec.inline_specifier || spec.noreturn_specifier)
            fail(tok[start].offset, "invalid typedef declaration specifier");
        else
            local_typedef(x, b, scope, base);
        return;
    }
    do {
        U32 name;
        const U32 first = nruntime_extents;
        const U32 qualified = declarator(x, base, DECL_NEEDS_NAME, &name, 0);
        const U32 ty = unqualified(qualified), qualifiers = qualified & QUALIFIERS;
        if (errmsg) return;
        if (function_type(ty)) {
            if ((storage && storage != T_EXTERN) || spec.aligned || spec.thread_storage) {
                fail(tok[name].offset, "invalid block function declaration");
                return;
            }
            block_function(x, name, ty, scope);
            continue;
        }
        if (ty == TY_VOID || (enum_type(ty) && !complete_enum(ty)) ||
            (agg(ty) && !complete_record(ty, name) && storage != T_EXTERN)) {
            fail(tok[name].offset, "automatic object requires a complete type");
            return;
        }
        if (spec.noreturn_specifier) {
            fail(tok[start].offset, "_Noreturn requires a function declaration");
            return;
        }
        if (spec.inline_specifier) {
            fail(tok[start].offset, "inline requires a function declaration");
            return;
        }
        if (storage == T_REGISTER && spec.aligned) {
            fail(tok[name].offset, "register object cannot specify an alignment");
            return;
        }
        if (!validate_alignment(ty, alignment, name)) return;
        const int dynamic = variably_modified(ty);
        if (dynamic && (storage == T_EXTERN || (storage == T_STATIC && runtime_array(ty)))) {
            fail(tok[name].offset, "invalid storage for variably modified object");
            return;
        }
        if (first != nruntime_extents) runtime_bounds(x, b, first, nruntime_extents, 0);
        if (storage == T_EXTERN) {
            block_external(x, name, ty, qualifiers, alignment, scope, spec.thread_storage);
            continue;
        }
        if (storage == T_STATIC) {
            if (dynamic) enter_dynamic_scope(x, 0, name);
            block_static(x, name, ty, qualifiers, alignment, scope, spec.thread_storage);
            continue;
        }
        const U32 slot = declare_automatic(
            x, name, ty, scope, qualifiers | (storage == T_REGISTER ? OBJECT_REGISTER : 0),
            alignment);
        if (errmsg) return;
        Var *object = x->v + slot;
        if (dynamic) enter_dynamic_scope(x, object->mode == VAR_DYNAMIC ? object->area : 0, name);
        if (object->mode == VAR_DYNAMIC) {
            if (cur() == '=') {
                fail(tok[name].offset, "variable length array cannot have an initializer");
                return;
            }
            dynamic_object(b, object);
            continue;
        }
        const int incomplete = array_type(ty) && array_extent(ty) == ARRAY_UNSIZED;
        if (take('=')) {
            reset_expression();
            InitPlan plan;
            const U32 complete = build_initializer(x, (InitTarget){.type = ty}, &plan);
            if (errmsg) return;
            if (incomplete) {
                object->ty = complete;
                place_automatic(x, slot);
            }
            if (!errmsg) {
                align_automatic(b, object);
                emit_initializer(x, b, object, plan.first);
            }
        } else if (incomplete) {
            fail(tok[name].offset, "incomplete automatic array requires an initializer");
            return;
        } else
            align_automatic(b, object);
    } while (!errmsg && take(','));
    need(';', "expected ; after declaration");
}
enum { BRANCH_NONNULL_HOME = 0 };
BranchTest condition(Body *x, Buf *b, U32 context) {
    reset_expression();
    const U32 n = comma_expression(x, expression_in(x, 1, context));
    const Node *v = &ast[n];
    if (context == IF_CONDITION_ROOT && !errmsg && n && v->kind == A_VAR && v->op == '!')
        return (BranchTest){v->value, BRANCH_NONNULL_HOME};
    (void)scalar_value(n);
    const int invert = v->kind == A_UNARY && v->op == '!' && qword_scalar(ast[v->a].ty);
    const U32 operand = invert ? v->a : n;
    /* The statement consumes only the false edge, not the Boolean:
     * (!x)==0 iff x!=0. Keep the operand at the unary child's depth. */
    emit(x, b, operand, (U32)invert);
    return (BranchTest){ast[operand].ty, invert ? 0x85u : 0x84u};
}
enum Discarded { DISCARD_STATEMENT, DISCARD_FOR_INIT, DISCARD_FOR_UPDATE };
static void discarded_expression(Body *x, Buf *b, U32 n, int statement_end) {
    const Node *effect = ast + n;
    if (effect->kind == A_MUTABLE_ASSIGN) {
        emit_as(x, b, effect->a, TY_PUCHAR, 1, 0);
        if (!errmsg) frame_store(b, 0, x->v[effect->value].offset, 8u);
    } else if (effect->kind == A_BYTE_STEP) {
        emit_byte_step(x, b, effect->value, effect->op);
    } else if (effect->kind == A_COPY_FIXED) {
        if (!statement_end || cur() != ';') {
            fail(tok[effect->b].offset, copy_discard);
            return;
        }
        /* The fixed copy retains one access at the declared width. */
        const Var *dst = x->v + effect->value, *src = x->v + effect->a;
        const int store = dst->ty == TY_PUCHAR;
        const U32 width = object_bytes((store ? src : dst)->ty);
        frame_load(b, src->offset, store ? width : 8u, 0);
        if (store) {
            op3(b, 0x48, 0x8b, 0x95);
            le32(b, dst->offset);
            scalar_store(b, 0, 0x02, width);
        } else {
            accumulator_load(b, 0x00, width, 0);
            frame_store(b, 0, dst->offset, width);
        }
    } else
        emit(x, b, n, 0);
}
static void expr_stmt(Body *x, Buf *b, enum Discarded mode) {
    const int statement_end = mode == DISCARD_STATEMENT;
    const U32 root = statement_end                ? STATEMENT_ROOT
                     : mode == DISCARD_FOR_UPDATE ? FOR_UPDATE_ROOT
                                                  : NO_TYPE;
    do {
        reset_expression();
        const U32 n = expression_in(x, 1, root);
        if (errmsg) return;
        discarded_expression(x, b, n, statement_end);
    } while (!errmsg && mode != DISCARD_FOR_UPDATE && take(','));
    if (statement_end) need(';', "expected ; after expression");
}
/* Function-local labels and structured branches. */
enum { LABEL_CAP = 256, GOTO_CAP = 1024, CASE_CAP = 1024 };
typedef struct {
    U32 name, address, scope;
} StatementLabel;
typedef struct {
    U32 target, patch, site, scope;
} GotoPatch;
static StatementLabel labels[LABEL_CAP];
static GotoPatch goto_patches[GOTO_CAP];
static U32 nlabels, ngotos;
typedef struct {
    U64 value;
    U32 address, site;
} SwitchCase;
static SwitchCase switch_cases[CASE_CAP];
static U32 ncases;
static U32 statement_label(U32 name) {
    for (U32 i = 0; i < nlabels; i++)
        if (names(name, labels[i].name)) return i;
    if (nlabels == LABEL_CAP) {
        fail(tok[name].offset, "too many statement labels");
        return 0;
    }
    labels[nlabels] = (StatementLabel){.name = name, .address = NO_PATCH};
    return nlabels++;
}
static void goto_statement(Body *x, Buf *b) {
    const U32 name = need(T_ID, "expected goto label");
    need(';', "expected ; after goto");
    if (errmsg) return;
    if (ngotos == GOTO_CAP) {
        fail(tok[name].offset, "too many goto statements");
        return;
    }
    const U32 target = statement_label(name);
    if (!errmsg) goto_patches[ngotos++] = (GotoPatch){target, jump(b), name, x->dynamic_scope};
}
static void resolve_gotos(Buf *b) {
    for (U32 i = 0; i < ngotos && !errmsg; i++) {
        const GotoPatch *patch = goto_patches + i;
        const StatementLabel *label = labels + patch->target;
        if (label->address == NO_PATCH) {
            fail(tok[patch->site].offset, "undefined goto label");
            return;
        }
        const U32 checkpoint = unwind_checkpoint(patch->scope, label->scope, patch->site);
        if (checkpoint) {
            branch_to(b, patch->patch, b->n);
            restore_dynamic_stack(b, checkpoint);
            branch_to(b, jump(b), label->address);
        } else
            branch_to(b, patch->patch, label->address);
    }
}
static void switch_label(Body *x, Buf *b, U32 site) {
    Switch *selection = x->selection;
    if (!selection) {
        fail(tok[site].offset, "switch label outside switch");
        return;
    }
    if (x->dynamic_scope != selection->scope) {
        fail(tok[site].offset, "switch label enters a variably modified scope");
        return;
    }
    if (tok[site].kind == T_DEFAULT) {
        if (selection->fallback != NO_PATCH) {
            fail(tok[site].offset, "duplicate default label");
            return;
        }
        selection->fallback = b->n;
    } else {
        U64 value;
        if (!integer_constant_expression(x, &value, 0, "expected integer constant case value"))
            return;
        if (ncases == CASE_CAP) {
            fail(tok[site].offset, "too many case labels");
            return;
        }
        switch_cases[ncases++] = (SwitchCase){integer_bits(value, selection->type), b->n, site};
    }
    need(':', "expected : after switch label");
}
static void exchange_cases(SwitchCase *a, SwitchCase *b) {
    const SwitchCase old = *a;
    *a = *b;
    *b = old;
}
static void sift_cases(SwitchCase *row, U32 index, U32 count, U64 order) {
    for (U32 child = index * 2u + 1u; child < count; child = index * 2u + 1u) {
        if (child + 1u < count && (row[child].value ^ order) < (row[child + 1u].value ^ order))
            ++child;
        if ((row[index].value ^ order) >= (row[child].value ^ order)) return;
        exchange_cases(row + index, row + child);
        index = child;
    }
}
static void sort_cases(SwitchCase *row, U32 count, int uns) {
    const U64 order = uns ? 0 : 1ull << 63;
    for (U32 i = count / 2u; i;) sift_cases(row, --i, count, order);
    for (U32 i = count; i > 1;) {
        exchange_cases(row, row + --i);
        sift_cases(row, 0, i, order);
    }
}
static void switch_compare(Buf *b, U32 type, U64 bits) {
    if (!wide_integer(type)) {
        put(b, 0x3d);
        le32(b, (U32)bits);
    } else if (integer_bits(bits, TY_INT) == bits) {
        op2(b, 0x48, 0x3d);
        le32(b, (U32)bits);
    } else {
        op2(b, 0x48, 0xba);
        le64(b, bits);
        op3(b, 0x48, 0x39, 0xd0); /* cmp rax,rdx */
    }
}
static void dispatch_cases(Buf *b, const SwitchCase *row, U32 count, U32 type, U32 fallback,
                           U32 *done) {
    if (errmsg) return;
    if (!count) {
        if (fallback == NO_PATCH)
            pend(b, done);
        else
            branch_to(b, jump(b), fallback);
        return;
    }
    const U32 mid = count / 2u;
    switch_compare(b, type, row[mid].value);
    branch_to(b, jump_flags(b, 0x84), row[mid].address);
    if (count == 1) {
        dispatch_cases(b, row, 0, type, fallback, done);
        return;
    }
    const U32 upper = jump_flags(b, unsigned_integer(type) ? 0x87u : 0x8fu);
    dispatch_cases(b, row, mid, type, fallback, done);
    branch_to(b, upper, b->n);
    dispatch_cases(b, row + mid + 1u, count - mid - 1u, type, fallback, done);
}
static void statement(Body *, Buf *, U32, int, U32);
typedef struct {
    U32 names, tags, enum_types, name_scope, tag_scope, aliases, dynamic;
} StatementBlock;
static StatementBlock enter_statement_block(Body *x, U32 base) {
    const StatementBlock block = {
        x->vn, ntags, nenum_types, x->name_scope, x->tag_scope, x->local_aliases, x->dynamic_scope};
    x->name_scope = base;
    x->tag_scope = ntags;
    return block;
}
static void leave_statement_block(Body *x, Buf *b, const StatementBlock *block) {
    leave_dynamic_scope(x, b, block->dynamic);
    restore_locals(x, block->names);
    x->name_scope = block->name_scope;
    x->tag_scope = block->tag_scope;
    x->local_aliases = block->aliases;
    ntags = block->tags;
    nenum_types = block->enum_types;
}
static void associated_statement(Body *x, Buf *b, U32 depth) {
    const U32 kind = cur();
    if (kind == '{' || kind == T_IF || kind == T_SWITCH || kind == T_WHILE || kind == T_FOR ||
        kind == T_DO) {
        statement(x, b, depth, 0, 0);
        return;
    }
    /* C17 6.8.4 and 6.8.5: an associated statement owns a block even without braces.
     * Compound and control statements already provide their own block. */
    const StatementBlock block = enter_statement_block(x, x->vn);
    statement(x, b, depth, 0, 0);
    leave_statement_block(x, b, &block);
}
static U32 open_control(Body *x, int loop) {
    const U32 level = x->controls++;
    x->break_patch[level] = x->continue_patch[level] = NO_PATCH;
    x->loop_control[level] = (U8)loop;
    x->control_scope[level] = x->dynamic_scope;
    return level;
}
static void switch_statement(Body *x, Buf *b, U32 depth) {
    const StatementBlock block = enter_statement_block(x, x->vn);
    need('(', "expected ( after switch");
    reset_expression();
    const U32 control = comma_expression(x, expression(x, 1));
    integer_scalar(control);
    need(')', "expected ) after switch");
    if (errmsg) {
        leave_statement_block(x, b, &block);
        return;
    }
    const U32 type = promote(ast[control].ty);
    emit_as(x, b, control, type, 0, 1);
    const U32 dispatch = jump(b), level = open_control(x, 0);
    Switch selection = {.outer = x->selection,
                        .type = type,
                        .first = ncases,
                        .fallback = NO_PATCH,
                        .scope = x->dynamic_scope};
    x->selection = &selection;
    associated_statement(x, b, depth + 1u);
    if (!errmsg) {
        pend(b, &x->break_patch[level]);
        branch_to(b, dispatch, b->n);
        SwitchCase *rows = switch_cases + selection.first;
        const U32 count = ncases - selection.first;
        sort_cases(rows, count, unsigned_integer(type));
        for (U32 i = 1; i < count && !errmsg; i++)
            if (rows[i - 1u].value == rows[i].value) {
                const U32 site =
                    rows[i - 1u].site > rows[i].site ? rows[i - 1u].site : rows[i].site;
                fail(tok[site].offset, "duplicate case value");
            }
        dispatch_cases(b, rows, count, type, selection.fallback, &x->break_patch[level]);
        resolve(b, x->break_patch[level], b->n);
    }
    ncases = selection.first;
    x->selection = selection.outer;
    --x->controls;
    leave_statement_block(x, b, &block);
}
static void do_statement(Body *x, Buf *b, U32 depth) {
    const StatementBlock block = enter_statement_block(x, x->vn);
    const U32 start = b->n, level = open_control(x, 1);
    associated_statement(x, b, depth + 1u);
    resolve(b, x->continue_patch[level], b->n);
    need(T_WHILE, "expected while after do statement");
    need('(', "expected ( after while");
    const BranchTest test = condition(x, b, NO_TYPE);
    need(')', "expected ) after do condition");
    need(';', "expected ; after do statement");
    if (!errmsg) {
        branch_to(b, jump_if(b, test.opcode ^ 1u, test.subject), start);
        resolve(b, x->break_patch[level], b->n);
    }
    --x->controls;
    leave_statement_block(x, b, &block);
}
typedef struct {
    U32 start, size, rel_first, rel_end, call_first, call_end;
} ForUpdate;
static void move_code(Buf *b, U32 dst, U32 src, U32 size) {
    if (!size || dst == src) return;
    if (dst + size <= src || src + size <= dst)
        HOST_COPY(b->p + dst, b->p + src, size);
    else if (dst < src) {
        for (U32 i = 0; i < size; ++i) b->p[dst + i] = b->p[src + i];
    } else {
        for (U32 i = size; i; --i) b->p[dst + i - 1u] = b->p[src + i - 1u];
    }
}
static ForUpdate stage_for_update(Body *x, Buf *b) {
    ForUpdate update = {.start = b->n, .rel_first = nr, .call_end = local_tail};
    while (cur() != ')' && !errmsg) {
        expr_stmt(x, b, DISCARD_FOR_UPDATE);
        if (errmsg || cur() == ')') break;
        const U32 separator = pos;
        if (!take(',') || cur() == ')' || cur() == ',') {
            fail(tok[separator].offset, "invalid for update");
            break;
        }
    }
    if (errmsg) return update;
    /* Resolve names in header order. Only its emitted bytes are deferred.
     * Reserving the tail also keeps a nested loop out of this range. */
    update.size = b->n - update.start;
    update.rel_end = nr;
    update.call_first = local_tail;
    b->cap -= update.size;
    move_code(b, b->cap, update.start, update.size);
    b->n = update.start;
    return update;
}
static void shift_text_relocations(U32 first, U32 end, U32 delta) {
    for (U32 i = first; i < end; ++i) {
        Rel *r = rel + i;
        const U32 at = relocation_address(r) + delta;
        r->address_lo = (U16)at;
        r->address_hi = (U8)(at >> 16);
    }
}
static void finish_for_update(Buf *b, const ForUpdate *update) {
    const U32 saved = b->cap;
    b->cap += update->size;
    if (errmsg || !update->size) return;
    const U32 delta = b->n - update->start;
    move_code(b, b->n, saved, update->size);
    b->n += update->size;
    /* Internal rel32 displacements move unchanged. Only references
     * resolved outside the update need absolute offsets rebased. */
    shift_text_relocations(update->rel_first, update->rel_end, delta);
    shift_text_relocations(update->call_first, update->call_end, delta);
}
static void statement(Body *x, Buf *b, U32 depth, int allow_decl, U32 scope_base) {
    if (errmsg) return;
    if (depth >= LIM_STATEMENT_DEPTH) {
        fail(tok[pos].offset, "statement nesting too deep");
        return;
    }
    if (take('{')) {
        const U32 base = depth == 0 ? 0 : x->vn;
        const StatementBlock block = enter_statement_block(x, base);
        while (cur() != '}' && cur() != T_END && !errmsg) statement(x, b, depth + 1, 1, base);
        need('}', "expected }");
        leave_statement_block(x, b, &block);
        return;
    }
    const U32 first = cur();
    if (first >= T_DO && first <= T_GOTO) {
        ++pos;
        switch (first) {
        case T_CASE:
        case T_DEFAULT:
            switch_label(x, b, pos - 1u);
            statement(x, b, depth + 1u, 0, 0);
            return;
        case T_GOTO: goto_statement(x, b); return;
        case T_SWITCH: switch_statement(x, b, depth); return;
        case T_DO: do_statement(x, b, depth); return;
        }
    }
    if (first == T_ID && tok[pos + 1u].kind == ':') {
        const U32 name = pos;
        pos += 2;
        StatementLabel *label = labels + statement_label(name);
        if (label->address != NO_PATCH)
            fail(tok[name].offset, "duplicate statement label");
        else {
            label->address = b->n;
            label->scope = x->dynamic_scope;
        }
        statement(x, b, depth + 1u, 0, 0);
        return;
    }
    const U32 hint = type_hint(x);
    if (hint != NO_TYPE || declaration_attribute(cur())) {
        if (!allow_decl) {
            fail(tok[pos].offset, "use a block for declarations");
            return;
        }
        decl_stmt(x, b, scope_base, hint, 0);
        return;
    }
    if (cur() == T_STATIC_ASSERT) {
        if (allow_decl)
            static_assertion(x);
        else
            fail(tok[pos].offset, "use a block for declarations");
        return;
    }
    if (take(T_RETURN)) {
        const U32 ty = x->f->ty;
        if (ty != TY_VOID) {
            reset_expression();
            const U32 n = comma_expression(x, expression(x, 1));
            matches(n, ty);
            emit_as(x, b, n, ty, 0, !narrow_integer(ty));
            if (!errmsg && needs_abi_plan(ty)) sysv_return(x, b, ty);
        }
        need(';', "expected ; after return");
        end_function(b);
        return;
    }
    if (take(T_IF)) {
        const StatementBlock block = enter_statement_block(x, x->vn);
        need('(', "expected ( after if");
        const BranchTest test = condition(x, b, IF_CONDITION_ROOT);
        need(')', "expected ) after if");
        U32 skip;
        if (test.opcode == BRANCH_NONNULL_HOME) {
            if (errmsg) {
                leave_statement_block(x, b, &block);
                return;
            }
            skip = skip_nonnull_home(x, b, test.subject);
        } else
            skip = jump_if(b, test.opcode, test.subject);
        associated_statement(x, b, depth + 1);
        if (take(T_ELSE)) {
            U32 end = jump(b);
            branch_to(b, skip, b->n);
            associated_statement(x, b, depth + 1);
            branch_to(b, end, b->n);
        } else
            branch_to(b, skip, b->n);
        leave_statement_block(x, b, &block);
        return;
    }
    if (take(T_WHILE) || take(T_FOR)) {
        int for_loop = tok[pos - 1].kind == T_FOR;
        const StatementBlock block = enter_statement_block(x, x->vn);
        need('(', "expected loop header");
        if (for_loop) {
            const U32 init = type_hint(x);
            if (init != NO_TYPE || declaration_attribute(cur()))
                decl_stmt(x, b, block.names, init, 1);
            else {
                if (cur() != ';') expr_stmt(x, b, DISCARD_FOR_INIT);
                need(';', "expected first ; in for");
            }
        }
        U32 cond_at = b->n, skip = NO_PATCH;
        if (!for_loop || cur() != ';') {
            const BranchTest test = condition(x, b, NO_TYPE);
            skip = jump_if(b, test.opcode, test.subject);
        }
        ForUpdate update;
        if (for_loop) {
            need(';', "expected second ; in for");
            update = stage_for_update(x, b);
        }
        need(')', "expected ) after loop");
        const U32 level = open_control(x, 1);
        associated_statement(x, b, depth + 1);
        if (for_loop) {
            resolve(b, x->continue_patch[level], b->n);
            finish_for_update(b, &update);
        } else
            resolve(b, x->continue_patch[level], cond_at);
        U32 back = jump(b);
        branch_to(b, back, cond_at);
        if (skip != NO_PATCH) branch_to(b, skip, b->n);
        resolve(b, x->break_patch[level], b->n);
        --x->controls;
        leave_statement_block(x, b, &block);
        return;
    }
    if (take(T_BREAK) || take(T_CONTINUE)) {
        const int cont = tok[pos - 1].kind == T_CONTINUE;
        U32 level = x->controls;
        if (cont)
            while (level && !x->loop_control[level - 1u]) --level;
        if (!level) {
            fail(tok[pos - 1].offset, "loop jump outside loop");
            return;
        }
        U32 *head = cont ? x->continue_patch : x->break_patch;
        restore_dynamic_stack(
            b, unwind_checkpoint(x->dynamic_scope, x->control_scope[level - 1u], pos - 1u));
        need(';', "expected ; after loop jump");
        pend(b, head + level - 1u);
        return;
    }
    if (take(';')) return;
    expr_stmt(x, b, DISCARD_STATEMENT);
}
void body(Fn *f) {
    Body x;
    const U32 tags_before = ntags, enums_before = nparameter_enums,
              ranges_before = nparameter_ranges;
    /* Bindings and loop patches are written before entering their scope. */
    x.f = f;
    x.selection = 0;
    x.vn = x.frame = x.sp = x.controls = x.name_scope = x.tag_scope = x.local_aliases =
        x.dynamic_scope = 0;
    nlabels = ngotos = ncases = nruntime_extents = ndynamic_scopes = nextent_groups = 0;
    x.indexed_names = 0;
    x.return_buffer = x.x87_scratch = x.va_registers = x.function_name_object = 0;
    const Signature *sig =
        signatures + (f->entry_signature ? f->entry_signature : f->signature) - SIGNATURE_BASE;
    x.abi_plan = sig->abi_plan;
    pos = f->begin;
    Buf *b = &compiled_code;
    f->start = b->n;
    op4(b, 0x55, 0x48, 0x89, 0xe5);
    op3(b, 0x48, 0x81, 0xec);
    U32 frame = hole(b);
    if (sig->abi_plan) {
        x.named_args = sysv_formals(&x, b, f->entry_signature ? signature_params(sig) : 0);
        if (sig->style == SIG_VARIADIC) save_variadic_registers(&x, b);
    } else
        for (U32 i = 0; i < f->nparam; i++) {
            const Formal *formal = formals + f->first_param + i;
            const U32 object = formal_object(formal), ty = object & ~(QUALIFIERS | OBJECT_REGISTER);
            /* The declarator already validated the type and unique formal name. */
            const U32 v =
                bind_automatic(&x, formal->name, ty, object & (QUALIFIERS | OBJECT_REGISTER), 0);
            if (errmsg) goto retire;
            const U32 width = object_bytes(ty);
            if (i < ABI_GP_ARGS)
                frame_store(b, abi_reg(i), x.v[v].offset, width);
            else {
                frame_load(b, 16u + 8u * (i - ABI_GP_ARGS), width, 0);
                frame_store(b, 0, x.v[v].offset, width);
            }
        }
    if (f->declarator_at) {
        const U32 body_at = pos;
        pos = f->declarator_at;
        capture_parameters = 1;
        reset_expression();
        U32 name;
        DeclFormals parameters;
        parameters.identifiers = parameters.scope = parameters.begin = 0;
        const U32 type = declarator(&x, f->result_base, DECL_NEEDS_NAME, &name, &parameters);
        if (parameters.identifiers && !errmsg) identifier_parameters(&x, &parameters);
        if (parameters.scope) parameter_ranges[parameters.scope].end = (TokenIndex)f->end;
        capture_parameters = 0;
        pos = body_at;
        if (errmsg || !function_type(type)) goto retire;
        for (U32 i = 0; i < f->nparam; i++) x.v[i].ty = unqualified(parameters.params[i].type);
        runtime_bounds(&x, b, 0, nruntime_extents, 0);
    }
    statement(&x, b, 0, 0, 0);
    if (pos != f->end || x.sp) fail(tok[pos].offset, "incomplete function body");
    if (f->ty == TY_VOID)
        end_function(b);
    else if (main_name(f->name)) {
        imm(b, 0);
        end_function(b);
    } else
        op2(b, 0x0f, 0x0b); /* Missing required value, if executed, is outside contract. */
    resolve_gotos(b);
    patch32(b, frame, (x.frame + 15u) & ~15u);
    f->code_end = b->n;
retire:
    ntags = tags_before;
    nparameter_enums = enums_before;
    nparameter_ranges = ranges_before;
    restore_locals(&x, 0);
}
