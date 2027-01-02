#include "statement.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "symbol.h"
#include "expression.h"
#include "constant.h"
#include "scope.h"
#include "name.h"
#include "declaration.h"
#include "attribute.h"
#include "static-object.h"
#include "tree.h"
#include "initializer.h"

U32 nlabels;

static void append(Body *x, U32 kind, U32 a, U32 b, U32 c, U32 value) {
    const U32 n = add_node(kind, TY_VOID, 0, a, b, c, value, tok[pos].offset);
    if (x->list.last)
        ast[x->list.last].next = n;
    else
        x->list.first = n;
    x->list.last = n;
}
static StatementList open_list(Body *x) {
    const StatementList outer = x->list;
    x->list = (StatementList){0};
    return outer;
}
static U32 close_list(Body *x, StatementList outer) {
    const U32 first = x->list.first;
    x->list = outer;
    return first;
}
static U32 new_label(U32 site) {
    if (nlabels + 1u >= LIM_LABELS) fail(tok[site].offset, "too many statement labels");
    return ++nlabels;
}

/* Leaving the scope of a variably modified declaration restores the
 * stack that its object replaced. Scopes form a tree by their parents,
 * so a jump releases everything between its own scope and the target's. */
enum { DYNAMIC_SCOPE_CAP = 384 };
typedef struct {
    U32 parent, saved; /* saved: local holding the older stack, plus one */
} DynamicScope;
static DynamicScope dynamic_scopes[DYNAMIC_SCOPE_CAP];
static U32 ndynamic_scopes;
static void enter_dynamic_scope(Body *x, U32 saved, U32 site) {
    if (ndynamic_scopes == DYNAMIC_SCOPE_CAP) {
        fail(tok[site].offset, "too many variably modified declarations");
        return;
    }
    dynamic_scopes[ndynamic_scopes] = (DynamicScope){x->dynamic_scope, saved};
    x->dynamic_scope = ++ndynamic_scopes;
}
static U32 stack_to_release(U32 from, U32 to, U32 site) {
    U32 saved = 0;
    while (from != to) {
        if (!from) {
            fail(tok[site].offset, "jump enters a variably modified scope");
            return 0;
        }
        const DynamicScope *scope = dynamic_scopes + from - 1u;
        if (scope->saved) saved = scope->saved;
        from = scope->parent;
    }
    return saved;
}
static void release_stack(Body *x, U32 to, U32 site) {
    const U32 saved = stack_to_release(x->dynamic_scope, to, site);
    if (saved) append(x, S_RELEASE, 0, 0, 0, saved);
}

static void local_typedef(Body *x, U32 scope, U32 base) {
    do {
        U32 name;
        const U32 first = nruntime_extents;
        const U32 type = declarator(x, base, DECL_NEEDS_NAME, &name, 0);
        if (errmsg) return;
        if (first != nruntime_extents) append(x, S_BOUNDS, 0, first, nruntime_extents, 0);
        if (variably_modified(type)) enter_dynamic_scope(x, 0, name);
        const int previous = varno(x, name);
        if (previous >= (int)scope) {
            const Binding *old = x->v + previous;
            if (old->mode != BIND_TYPEDEF || !compatible_type(old->ty, type)) {
                fail(tok[name].offset, "conflicting local typedef");
                return;
            }
        } else {
            if (!bind_local(x, name, scope)) return;
            add_binding(x, (Binding){.name = name, .ty = type, .mode = BIND_TYPEDEF});
        }
    } while (!errmsg && take(','));
    need(';', "expected ; after typedef");
}
static void block_function(Body *x, U32 name, U32 type, U32 scope) {
    const int prior = varno(x, name);
    if (prior >= (int)scope) {
        const Binding *v = x->v + prior;
        if (v->mode != BIND_FUNCTION || !compatible_type(type, v->ty))
            fail(tok[name].offset, "conflicting local function declaration");
        else if (signatures[type - SIGNATURE_BASE].style != SIG_UNPROTOTYPED)
            x->v[prior].ty = type;
        return;
    }
    if (!bind_local(x, name, scope)) return;
    const int symbol = function_symbol(name, type, 0, 0);
    if (symbol < 0) return;
    add_binding(x,
                (Binding){.name = name, .ty = type, .mode = BIND_FUNCTION, .value = (U32)symbol});
}
static void bind_block_data(Body *x, U32 name, U32 type, U32 qualifiers, U32 slot) {
    add_binding(
        x,
        (Binding){
            .name = name, .ty = type, .mode = BIND_DATA, .value = slot, .qualifiers = qualifiers});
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
             (d->name >= name || (previous >= 0 && (x->v[previous].mode != BIND_DATA ||
                                                    x->v[previous].value != (U32)symbol))))) {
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
        Binding *binding = x->v + previous;
        if (binding->mode != BIND_DATA || binding->value != (U32)symbol) {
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
static void declaration(Body *x, U32 scope, U32 hint, int for_init) {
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
            local_typedef(x, scope, base);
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
        if (first != nruntime_extents) append(x, S_BOUNDS, 0, first, nruntime_extents, 0);
        if (storage == T_EXTERN) {
            block_external(x, name, ty, qualifiers, alignment, scope, spec.thread_storage);
            continue;
        }
        if (storage == T_STATIC) {
            if (dynamic) enter_dynamic_scope(x, 0, name);
            block_static(x, name, ty, qualifiers, alignment, scope, spec.thread_storage);
            continue;
        }
        if (!bind_local(x, name, scope)) return;
        const U32 object = bind_automatic(
            x, name, ty, qualifiers | (storage == T_REGISTER ? OBJECT_REGISTER : 0), alignment);
        Local *local = locals + object;
        const int variable = runtime_array(ty);
        if (variable) local->flags |= LOCAL_DYNAMIC;
        if (dynamic) enter_dynamic_scope(x, variable ? object + 1u : 0, name);
        const int incomplete = array_type(ty) && array_extent(ty) == ARRAY_UNSIZED;
        if (variable) {
            if (cur() == '=')
                fail(tok[name].offset, "variable length array cannot have an initializer");
            append(x, S_ALLOCATE, 0, 0, 0, object);
        } else if (take('=')) {
            const U32 binding = x->vn - 1u;
            InitPlan plan;
            const U32 complete = build_initializer(x, (InitTarget){.type = ty}, &plan);
            if (errmsg) return;
            if (incomplete) x->v[binding].ty = local->ty = complete;
            append(x, S_INITIALIZE, plan.first, 0, 0, object);
        } else if (incomplete)
            fail(tok[name].offset, "incomplete automatic array requires an initializer");
    } while (!errmsg && take(','));
    need(';', "expected ; after declaration");
}
/* Function-local labels and structured branches. */
enum { LABEL_CAP = 1024, GOTO_CAP = 4096, CASE_CAP = 4096 };
typedef struct {
    U32 name, label, scope;
    int defined;
} StatementLabel;
typedef struct {
    U32 target, node, site, scope;
} PendingGoto;
static StatementLabel labels[LABEL_CAP];
static PendingGoto gotos[GOTO_CAP];
static U32 nnamed, ngotos;
static StatementLabel *statement_label(U32 name) {
    for (U32 i = 0; i < nnamed; i++)
        if (names(name, labels[i].name)) return labels + i;
    if (nnamed == LABEL_CAP) {
        fail(tok[name].offset, "too many statement labels");
        return labels;
    }
    labels[nnamed] = (StatementLabel){.name = name, .label = new_label(name)};
    return labels + nnamed++;
}
static void goto_statement(Body *x) {
    const U32 name = need(T_ID, "expected goto label");
    need(';', "expected ; after goto");
    if (errmsg) return;
    if (ngotos == GOTO_CAP) {
        fail(tok[name].offset, "too many goto statements");
        return;
    }
    const StatementLabel *target = statement_label(name);
    append(x, S_GOTO, 0, 0, 0, target->label);
    gotos[ngotos++] = (PendingGoto){(U32)(target - labels), x->list.last, name, x->dynamic_scope};
}
/* A label may follow its jumps, so scopes are compared at the end. */
static void resolve_gotos(void) {
    for (U32 i = 0; i < ngotos && !errmsg; i++) {
        const PendingGoto *jump = gotos + i;
        const StatementLabel *label = labels + jump->target;
        if (label->defined)
            ast[jump->node].c = stack_to_release(jump->scope, label->scope, jump->site);
        else
            fail(tok[jump->site].offset, "undefined goto label");
    }
}
typedef struct {
    U64 value;
    U32 label, site;
} SwitchCase;
struct Switch {
    Switch *outer;
    U32 type, first, fallback, scope;
};
static SwitchCase switch_cases[CASE_CAP];
static U32 ncases;
static void switch_label(Body *x, U32 site) {
    Switch *selection = x->selection;
    if (!selection) {
        fail(tok[site].offset, "switch label outside switch");
        return;
    }
    if (x->dynamic_scope != selection->scope) {
        fail(tok[site].offset, "switch label enters a variably modified scope");
        return;
    }
    const U32 label = new_label(site);
    if (tok[site].kind == T_DEFAULT) {
        if (selection->fallback) {
            fail(tok[site].offset, "duplicate default label");
            return;
        }
        selection->fallback = label;
    } else {
        U64 value;
        if (!integer_constant_expression(x, &value, 0, "expected integer constant case value"))
            return;
        if (ncases == CASE_CAP) {
            fail(tok[site].offset, "too many case labels");
            return;
        }
        switch_cases[ncases++] = (SwitchCase){integer_bits(value, selection->type), label, site};
    }
    need(':', "expected : after switch label");
    append(x, S_LABEL, 0, 0, nlocals, label);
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
/* The generator receives the cases in ascending order of value. */
static U32 case_chain(const Switch *selection) {
    SwitchCase *rows = switch_cases + selection->first;
    const U32 count = ncases - selection->first;
    sort_cases(rows, count, unsigned_integer(selection->type));
    U32 chain = 0;
    for (U32 i = count; i-- > 0 && !errmsg;) {
        if (i && rows[i - 1u].value == rows[i].value) {
            const U32 a = rows[i - 1u].site, b = rows[i].site;
            fail(tok[a > b ? a : b].offset, "duplicate case value");
        }
        chain = add_node(S_CASE, selection->type, rows[i].label, (U32)(rows[i].value >> 32), 0,
                         chain, (U32)rows[i].value, tok[rows[i].site].offset);
    }
    return chain;
}

static void statement(Body *, U32, int, U32);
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
static void leave_statement_block(Body *x, const StatementBlock *block) {
    if (!errmsg) release_stack(x, block->dynamic, pos);
    x->dynamic_scope = block->dynamic;
    restore_locals(x, block->names);
    x->name_scope = block->name_scope;
    x->tag_scope = block->tag_scope;
    x->local_aliases = block->aliases;
    ntags = block->tags;
    nenum_types = block->enum_types;
}
/* C17 6.8.4 and 6.8.5: an associated statement is a block of its own. */
static U32 associated_statement(Body *x, U32 depth) {
    const StatementList outer = open_list(x);
    const StatementBlock block = enter_statement_block(x, x->vn);
    statement(x, depth + 1u, 0, 0);
    leave_statement_block(x, &block);
    return close_list(x, outer);
}
static void open_control(Body *x, int loop) {
    x->loop_control[x->controls] = (U8)loop;
    x->control_scope[x->controls++] = x->dynamic_scope;
}
static U32 condition(Body *x) {
    const U32 n = comma_expression(x);
    (void)scalar_value(n);
    return n;
}
static void if_statement(Body *x, U32 depth) {
    need('(', "expected ( after if");
    const U32 test = condition(x);
    need(')', "expected ) after if");
    const U32 then = associated_statement(x, depth);
    const U32 otherwise = take(T_ELSE) ? associated_statement(x, depth) : 0;
    append(x, S_IF, test, then, otherwise, 0);
}
static void switch_statement(Body *x, U32 depth) {
    need('(', "expected ( after switch");
    const U32 control = comma_expression(x);
    integer_scalar(control);
    need(')', "expected ) after switch");
    if (errmsg) return;
    Switch selection = {.outer = x->selection,
                        .type = promote(ast[control].ty),
                        .first = ncases,
                        .scope = x->dynamic_scope};
    x->selection = &selection;
    open_control(x, 0);
    const U32 list = associated_statement(x, depth);
    --x->controls;
    x->selection = selection.outer;
    const U32 cases = case_chain(&selection);
    ncases = selection.first;
    append(x, S_SWITCH, control, list, cases, 0);
    ast[x->list.last].op = selection.fallback;
    ast[x->list.last].ty = selection.type;
}
static void do_statement(Body *x, U32 depth) {
    const U32 outer = nlocals;
    open_control(x, 1);
    const U32 list = associated_statement(x, depth);
    --x->controls;
    need(T_WHILE, "expected while after do statement");
    need('(', "expected ( after while");
    const U32 test = condition(x);
    need(')', "expected ) after do condition");
    need(';', "expected ; after do statement");
    append(x, S_DO, test, list, 0, outer);
}
static void loop_statement(Body *x, U32 depth, int for_loop) {
    need('(', "expected loop header");
    if (for_loop) {
        const U32 hint = type_hint(x);
        if (hint != NO_TYPE || declaration_attribute(cur()))
            declaration(x, x->vn, hint, 1);
        else {
            if (cur() != ';') append(x, S_EXPRESSION, comma_expression(x), 0, 0, 0);
            need(';', "expected first ; in for");
        }
    }
    const U32 outer = nlocals;
    const U32 test = for_loop && cur() == ';' ? 0 : condition(x);
    U32 step = 0;
    if (for_loop) {
        need(';', "expected second ; in for");
        const StatementList outer = open_list(x);
        if (cur() != ')') append(x, S_EXPRESSION, comma_expression(x), 0, 0, 0);
        step = close_list(x, outer);
    }
    need(')', "expected ) after loop");
    open_control(x, 1);
    const U32 list = associated_statement(x, depth);
    --x->controls;
    append(x, S_WHILE, test, list, step, outer);
}
static void loop_jump(Body *x, int again) {
    const U32 site = pos - 1u;
    U32 level = x->controls;
    if (again)
        while (level && !x->loop_control[level - 1u]) --level;
    if (!level) {
        fail(tok[site].offset, "loop jump outside loop");
        return;
    }
    need(';', "expected ; after loop jump");
    release_stack(x, x->control_scope[level - 1u], site);
    append(x, again ? S_CONTINUE : S_BREAK, 0, 0, 0, 0);
}
static void return_statement(Body *x) {
    U32 value = 0;
    if (x->f->ty != TY_VOID) {
        value = comma_expression(x);
        matches(value, x->f->ty);
    }
    need(';', "expected ; after return");
    append(x, S_RETURN, value, 0, 0, 0);
}
static int control_statement(Body *x, U32 depth) {
    const U32 kind = cur();
    if (kind != T_IF && kind != T_SWITCH && kind != T_DO && kind != T_WHILE && kind != T_FOR)
        return 0;
    ++pos;
    const StatementBlock block = enter_statement_block(x, x->vn);
    switch (kind) {
    case T_IF: if_statement(x, depth); break;
    case T_SWITCH: switch_statement(x, depth); break;
    case T_DO: do_statement(x, depth); break;
    default: loop_statement(x, depth, kind == T_FOR); break;
    }
    leave_statement_block(x, &block);
    return 1;
}
static void statement(Body *x, U32 depth, int allow_decl, U32 scope_base) {
    if (errmsg) return;
    if (depth >= LIM_STATEMENT_DEPTH) {
        fail(tok[pos].offset, "statement nesting too deep");
        return;
    }
    if (take('{')) {
        const U32 base = depth == 0 ? 0 : x->vn;
        const StatementBlock block = enter_statement_block(x, base);
        while (cur() != '}' && cur() != T_END && !errmsg) statement(x, depth + 1u, 1, base);
        need('}', "expected }");
        leave_statement_block(x, &block);
        return;
    }
    if (cur() == T_ID && tok[pos + 1u].kind == ':') {
        const U32 name = pos;
        pos += 2;
        StatementLabel *label = statement_label(name);
        if (label->defined) fail(tok[name].offset, "duplicate statement label");
        label->defined = 1;
        label->scope = x->dynamic_scope;
        append(x, S_LABEL, 0, 0, nlocals, label->label);
        statement(x, depth + 1u, 0, 0);
        return;
    }
    if (take(T_CASE) || take(T_DEFAULT)) {
        switch_label(x, pos - 1u);
        statement(x, depth + 1u, 0, 0);
        return;
    }
    if (control_statement(x, depth) || take(';')) return;
    if (take(T_GOTO)) {
        goto_statement(x);
        return;
    }
    if (take(T_BREAK) || take(T_CONTINUE)) {
        loop_jump(x, tok[pos - 1u].kind == T_CONTINUE);
        return;
    }
    if (take(T_RETURN)) {
        return_statement(x);
        return;
    }
    const U32 hint = type_hint(x);
    const int declares = hint != NO_TYPE || declaration_attribute(cur());
    if ((declares || cur() == T_STATIC_ASSERT) && !allow_decl) {
        fail(tok[pos].offset, "use a block for declarations");
        return;
    }
    if (declares)
        declaration(x, scope_base, hint, 0);
    else if (cur() == T_STATIC_ASSERT)
        static_assertion(x);
    else {
        const U32 value = comma_expression(x);
        need(';', "expected ; after expression");
        append(x, S_EXPRESSION, value, 0, 0, 0);
    }
}
/* Array parameters with run-time bounds evaluate them on entry. Parse
 * the declarator again, now with the parameters in scope. */
static void capture_parameter_bounds(Body *x) {
    const Fn *f = x->f;
    const U32 body_at = pos;
    pos = f->declarator_at;
    capture_parameters = 1;
    U32 name;
    DeclFormals parameters;
    parameters.identifiers = parameters.scope = parameters.begin = 0;
    const U32 type = declarator(x, f->result_base, DECL_NEEDS_NAME, &name, &parameters);
    if (parameters.identifiers && !errmsg) identifier_parameters(x, &parameters);
    if (parameters.scope) parameter_ranges[parameters.scope].end = (TokenIndex)f->end;
    capture_parameters = 0;
    pos = body_at;
    if (errmsg || !function_type(type)) return;
    for (U32 i = 0; i < f->nparam; i++) x->v[i].ty = unqualified(parameters.params[i].type);
    if (nruntime_extents) append(x, S_BOUNDS, 0, 0, nruntime_extents, 0);
}
/* Parameters are the first bindings and the first locals. */
U32 function_tree(Fn *f) {
    static Body x;
    const U32 tags_before = ntags, enums_before = nparameter_enums,
              ranges_before = nparameter_ranges;
    x.f = f;
    x.selection = 0;
    x.list = (StatementList){0};
    x.vn = x.name_scope = x.tag_scope = x.local_aliases = x.dynamic_scope = x.controls = 0;
    x.indexed_names = 0;
    x.function_name_object = 0;
    na = ninitializers = nlocals = nlabels = nnamed = ngotos = ncases = 0;
    nruntime_extents = ndynamic_scopes = nextent_groups = 0;
    pos = f->begin;
    for (U32 i = 0; i < f->nparam; i++) {
        const Formal *formal = formals + f->first_param + i;
        const U32 object = formal_object(formal), flags = QUALIFIERS | OBJECT_REGISTER;
        bind_automatic(&x, formal->name, object & ~flags, object & flags, 0);
    }
    if (f->declarator_at) capture_parameter_bounds(&x);
    statement(&x, 0, 0, 0);
    if (pos != f->end) fail(tok[pos].offset, "incomplete function body");
    resolve_gotos();
    ntags = tags_before;
    nparameter_enums = enums_before;
    nparameter_ranges = ranges_before;
    restore_locals(&x, 0);
    return x.list.first;
}
