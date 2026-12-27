#include "initializer.h"
#include "base.h"
#include "type.h"
#include "token.h"
#include "source.h"
#include "expression.h"
#include "constant.h"
#include "literal.h"
#include "scope.h"
#include "name.h"
#include "declaration.h"
#include "tree.h"

Initializer initializers[INIT_CAP];
U32 ninitializers, nplans;
static InitPlan *active_initializer;
static void init_entry(U64 offset, U32 node, U64 bytes, U32 type, U32 kind) {
    const U32 limit = active_initializer->limit;
    if (offset > limit || bytes > limit - offset) {
        fail(tok[pos].offset, "initializer exceeds object capacity");
        return;
    }
    if (ninitializers == INIT_CAP) {
        fail(tok[pos].offset, "too many initializer elements");
        return;
    }
    const U16 row = (U16)++ninitializers;
    initializers[row - 1u] = (Initializer){.offset = (U32)offset,
                                           .node = node,
                                           .bytes = (U32)bytes,
                                           .ty = (U16)type,
                                           .kind = (U16)kind};
    if (active_initializer->last)
        initializers[active_initializer->last - 1u].next = row;
    else
        active_initializer->first = row;
    active_initializer->last = row;
    ++active_initializer->count;
}
static int string_for_array(U32 ty, U32 token) {
    if (!array_type(ty) || !string_token(tok[token].kind)) return 0;
    const U32 element = unqualified(pointed_type(ty));
    if (array_type(element)) return 0;
    if (element == TY_CHAR || element == TY_S8 || element == TY_U8) return 1;
    return element == TY_U16 || element == TY_UINT || element == TY_INT;
}
static U32 plan_initializer(Body *x, InitTarget target, U32 depth);
static U32 string_initializer(U32 ty, U64 offset, int braces) {
    const U32 start = pos;
    U32 end;
    const enum StringEncoding encoding = string_sequence(pos, &end);
    const U32 literal_type = string_element(encoding), element = unqualified(pointed_type(ty));
    const int character_bytes =
        literal_type == TY_CHAR && (element == TY_CHAR || element == TY_S8 || element == TY_U8);
    if (!character_bytes && !compatible_type(literal_type, element)) {
        fail(tok[start].offset, "string and array element types are incompatible");
        return ty;
    }
    const U32 units = string_units(start, end, encoding);
    if (errmsg) return ty;
    pos = end;
    if (braces) {
        (void)take(',');
        need('}', "expected } after string initializer");
    }
    U64 extent = array_extent(ty);
    if (extent == ARRAY_UNSIZED) {
        extent = units;
        ty = derived_type_id(pointed_type(ty), extent);
    } else if (extent + 1u < units) {
        fail(tok[start].offset, "string is too long for array initializer");
        return ty;
    }
    const U64 copied = (extent < units ? extent : units) * object_bytes(element);
    init_entry(offset, start, copied, ty, INIT_STRING);
    return ty;
}
enum { INIT_UNION_CAP = 1024, INIT_UNION_BUCKETS = 2048 };
typedef struct {
    U32 offset;
    U16 type, member, bucket, plan;
} UnionChoice;
static UnionChoice union_choices[INIT_UNION_CAP];
static U16 union_choice_buckets[INIT_UNION_BUCKETS];
static U32 nchoices;
U32 build_initializer_with_limit(Body *x, InitTarget target, InitPlan *plan, U32 limit) {
    InitPlan *outer = active_initializer;
    if (!outer && !ninitializers) nchoices = nplans = 0;
    *plan = (InitPlan){.identity = (U16)++nplans, .limit = limit};
    active_initializer = plan;
    const U32 type = plan_initializer(x, target, 0);
    active_initializer = outer;
    return type;
}
static int aggregate_initializer_type(U32 type) { return array_type(type) || agg(type); }
typedef struct {
    U64 offset;
    U32 type, child;
} InitLevel;
typedef struct {
    InitLevel levels[AGGREGATE_DEPTH];
    U32 depth;
} InitCursor;
static InitLevel init_level(U32 type, U64 offset) {
    const U32 first = agg(type) ? records[type - RECORD_BASE].first : 0;
    return (InitLevel){.offset = offset, .type = type, .child = first};
}
static int current_subobject(const InitLevel *level, InitTarget *target) {
    const U32 type = level->type, index = level->child;
    if (array_type(type)) {
        const U32 child = unqualified(pointed_type(type));
        const U64 stride = object_size(child);
        const U32 limit = active_initializer->limit;
        if (index >= array_extent(type) || level->offset > limit ||
            index > (limit - level->offset) / stride)
            return 0;
        *target = (InitTarget){.offset = level->offset + index * stride, .type = child};
        return 1;
    }
    if (!index) return 0;
    const Member *member = members + index - 1u;
    if (member->flags & MEMBER_FLEXIBLE) return 0;
    *target = (InitTarget){.offset = level->offset + member->offset,
                           .type = unqualified(member->type),
                           .member = index};
    return 1;
}
static int open_subobject(InitCursor *cursor, InitTarget target) {
    if (cursor->depth == AGGREGATE_DEPTH) {
        fail(tok[pos].offset, "initializer nesting too deep");
        return 0;
    }
    cursor->levels[cursor->depth++] = init_level(target.type, target.offset);
    return 1;
}
static void next_subobject(InitCursor *cursor) {
    while (cursor->depth) {
        InitLevel *level = cursor->levels + cursor->depth - 1u;
        if (array_type(level->type)) {
            ++level->child;
            if (level->child < array_extent(level->type)) return;
        } else if (!(records[level->type - RECORD_BASE].flags & RECORD_UNION)) {
            level->child = members[level->child - 1u].next;
            if (level->child && !(members[level->child - 1u].flags & MEMBER_FLEXIBLE)) return;
        }
        --cursor->depth;
    }
}
static int seek_record_member(InitCursor *cursor, U32 name) {
    InitLevel *level = cursor->levels + cursor->depth - 1u;
    if (!agg(level->type)) return 0;
    const Record *record = records + level->type - RECORD_BASE;
    for (U32 id = record->first; id; id = members[id - 1u].next) {
        const Member *member = members + id - 1u;
        if (member->name && names(member->name, name)) {
            level->child = id;
            return 1;
        }
        if (member->flags & MEMBER_ANONYMOUS) {
            InitTarget nested = {.offset = level->offset + member->offset,
                                 .type = unqualified(member->type)};
            level->child = id;
            if (!open_subobject(cursor, nested)) return 0;
            if (seek_record_member(cursor, name)) return 1;
            --cursor->depth;
        }
    }
    return 0;
}
static int seek_designator(Body *x, InitCursor *cursor, InitLevel root) {
    cursor->depth = 1;
    cursor->levels[0] = root;
    for (;;) {
        InitLevel *level = cursor->levels + cursor->depth - 1u;
        if (take('[')) {
            const U32 site = pos;
            U64 index;
            if (!array_designator(x, &index)) return 0;
            need(']', "expected ] after designator");
            if (!array_type(level->type) || index > UINT32_MAX) {
                fail(tok[site].offset, "array designator is outside the object");
                return 0;
            }
            level->child = (U32)index;
        } else {
            ++pos; /* . */
            const U32 field = need(T_ID, "expected member name after designator");
            if (!seek_record_member(cursor, field)) {
                fail(tok[field].offset, "unknown record member in initializer");
                return 0;
            }
        }
        InitTarget target;
        if (!current_subobject(cursor->levels + cursor->depth - 1u, &target)) {
            fail(tok[pos].offset, "designator is outside the object");
            return 0;
        }
        if (cur() != '[' && cur() != '.') break;
        if (!aggregate_initializer_type(target.type)) {
            fail(tok[pos].offset, "designator requires an aggregate");
            return 0;
        }
        if (!open_subobject(cursor, target)) return 0;
    }
    need('=', "expected = after designator");
    return !errmsg;
}
static void select_union_members(const InitCursor *cursor) {
    for (U32 i = 0; i < cursor->depth && !errmsg; i++) {
        const InitLevel *level = cursor->levels + i;
        if (!agg(level->type) || !(records[level->type - RECORD_BASE].flags & RECORD_UNION))
            continue;
        if (level->offset > active_initializer->limit) {
            fail(tok[pos].offset, "initializer exceeds object capacity");
            return;
        }
        const U16 plan = active_initializer->identity;
        U32 bucket =
            ((U32)level->offset * 0x9e3779b9u ^ level->type * 0xc2b2ae35u ^ plan * 0x85ebca6bu);
        bucket = (bucket ^ (bucket >> 16)) & (INIT_UNION_BUCKETS - 1u);
        for (;; bucket = (bucket + 1u) & (INIT_UNION_BUCKETS - 1u)) {
            const U32 row = union_choice_buckets[bucket] - 1u;
            if (row >= nchoices || union_choices[row].bucket != bucket) {
                if (nchoices == INIT_UNION_CAP) {
                    fail(tok[pos].offset, "too many union selections in initializer");
                    return;
                }
                union_choices[nchoices] = (UnionChoice){(U32)level->offset, (U16)level->type,
                                                        (U16)level->child, (U16)bucket, plan};
                union_choice_buckets[bucket] = (U16)++nchoices;
                break;
            }
            UnionChoice *choice = union_choices + row;
            if (choice->offset == level->offset && choice->type == level->type &&
                choice->plan == plan) {
                if (choice->member != level->child) {
                    init_entry(level->offset, 0, object_size(level->type), level->type, INIT_CLEAR);
                    choice->member = (U16)level->child;
                }
                break;
            }
        }
    }
}
static U32 initializer_expression(Body *x) {
    const_context += (x == 0);
    const U32 node = expression(x, 1);
    const_context -= (x == 0);
    return node;
}
static U64 record_initializer_value(InitTarget target, U32 node) {
    const Member *member = target.member ? members + target.member - 1u : 0;
    matches(node, target.type);
    if (errmsg) return 0;
    const int bit = member && (member->flags & MEMBER_BIT_FIELD);
    const U64 width = bit ? (member->width + member->shift + 7u) / 8u : object_size(target.type);
    const U32 mark = ninitializers;
    init_entry(target.offset, node, width, target.type, bit ? INIT_BIT_FIELD : INIT_EXPRESSION);
    if (bit && ninitializers > mark) initializers[mark].member = (U16)target.member;
    return target.offset + width;
}
/* A flat array of scalars advances by one known stride. Its designator
 * can only replace that index, so it does not need an aggregate cursor. */
static U32 scalar_array_initializer(Body *x, InitTarget target, U32 element, U32 depth) {
    const U32 type = target.type;
    const U64 extent = array_extent(type);
    const U32 width = object_bytes(element);
    const U32 bytes = active_initializer->limit;
    const U64 slots = target.offset <= bytes ? (bytes - target.offset) / width + 1u : 0;
    const U64 limit = extent < slots ? extent : slots;
    U64 index = 0, high = 0;
    do {
        if (take('[')) {
            const U32 site = pos;
            if (!array_designator(x, &index)) break;
            need(']', "expected ] after designator");
            if (index >= limit) {
                fail(tok[site].offset, "array designator is outside the object");
                break;
            }
            need('=', "expected = after designator");
        }
        if (index >= limit) {
            fail(tok[pos].offset, "excess aggregate initializer");
            break;
        }
        const U64 offset = target.offset + index * width;
        if (cur() == '{')
            (void)plan_initializer(x, (InitTarget){.offset = offset, .type = element}, depth + 1u);
        else {
            const U32 node = initializer_expression(x);
            matches(node, element);
            if (!errmsg) init_entry(offset, node, width, element, INIT_EXPRESSION);
        }
        if (++index > high) high = index;
    } while (!errmsg && take(',') && cur() != '}');
    need('}', "expected } after aggregate initializer");
    return !errmsg && extent == ARRAY_UNSIZED ? derived_type_id(pointed_type(type), high) : type;
}
/* A current-object cursor follows the explicit brace group. Brace elision
 * extends its path to the actual leaf, and a designation replaces that path. */
static U32 aggregate_initializer(Body *x, InitTarget target, U32 depth) {
    const U32 type = target.type;
    if (string_for_array(type, pos)) return string_initializer(type, target.offset, 0);
    if (!take('{')) {
        if (array_type(type)) {
            fail(tok[pos].offset, "array initializer requires braces or a string");
            return type;
        }
        record_initializer_value(target, initializer_expression(x));
        return type;
    }
    if (string_for_array(type, pos)) return string_initializer(type, target.offset, 1);
    if (cur() == '}') {
        fail(tok[pos].offset, "empty initializer list");
        return type;
    }
    if (array_type(type)) {
        const U32 element = unqualified(pointed_type(type));
        if (!aggregate_initializer_type(element))
            return scalar_array_initializer(x, target, element, depth);
    }
    const U16 before = active_initializer->last;
    const U32 plan_start = active_initializer->count;
    const InitLevel root = init_level(type, target.offset);
    InitCursor cursor = {.depth = 1};
    cursor.levels[0] = root;
    U64 high = target.offset;
    do {
        const int designated = cur() == '[' || cur() == '.';
        if (designated && !seek_designator(x, &cursor, root)) break;
        InitTarget part;
        if (!cursor.depth || !current_subobject(cursor.levels + cursor.depth - 1u, &part)) {
            fail(tok[pos].offset, "excess aggregate initializer");
            break;
        }
        U64 end;
        if (cur() == '{' || string_for_array(part.type, pos)) {
            select_union_members(&cursor);
            if (designated && aggregate_initializer_type(part.type) && part.offset < high)
                init_entry(part.offset, 0, object_size(part.type), part.type, INIT_CLEAR);
            const U32 completed = plan_initializer(x, part, depth + 1u);
            end = part.offset + object_size(completed);
        } else {
            const U32 node = initializer_expression(x);
            while (!errmsg && aggregate_initializer_type(part.type) &&
                   !(agg(part.type) && ast[node].ty == part.type)) {
                if (!open_subobject(&cursor, part) ||
                    !current_subobject(cursor.levels + cursor.depth - 1u, &part)) {
                    fail(tok[pos].offset, "initializer requires a complete subobject");
                    break;
                }
            }
            select_union_members(&cursor);
            end = record_initializer_value(part, node);
        }
        if (end > high) high = end;
        if (!errmsg) next_subobject(&cursor);
    } while (!errmsg && take(',') && cur() != '}');
    need('}', "expected } after aggregate initializer");
    if (errmsg) return type;
    if (word_pair(type) && active_initializer->count == plan_start + 2u) {
        /* The existing ABI carrier can load two positional integer fields at once. */
        const U16 next = before ? initializers[before - 1u].next : active_initializer->first;
        Initializer *a = initializers + next - 1u, *b = initializers + a->next - 1u;
        if (a->kind == INIT_EXPRESSION && b->kind == INIT_EXPRESSION &&
            a->offset == target.offset && b->offset == target.offset + 4u &&
            ast[a->node].ty <= TY_UINT && ast[b->node].ty <= TY_UINT) {
            a->node = op_ast(A_PAIR, 0, type, a->node, b->node, 0);
            a->ty = (U16)type;
            a->bytes = 8;
            a->next = 0;
            active_initializer->last = next;
            --active_initializer->count;
        }
    }
    if (array_type(type) && array_extent(type) == ARRAY_UNSIZED) {
        const U32 element = pointed_type(type);
        const U64 width = object_size(element);
        return derived_type_id(element, (high - target.offset + width - 1u) / width);
    }
    return type;
}
static U32 plan_initializer(Body *x, InitTarget target, U32 depth) {
    if (errmsg) return target.type;
    if (depth >= AGGREGATE_DEPTH) {
        fail(tok[pos].offset, "initializer nesting too deep");
        return target.type;
    }
    if (aggregate_initializer_type(target.type)) return aggregate_initializer(x, target, depth);
    if (take('{')) {
        (void)plan_initializer(x, target, depth + 1u);
        (void)take(',');
        need('}', "expected } after scalar initializer");
    } else
        record_initializer_value(target, initializer_expression(x));
    return target.type;
}
