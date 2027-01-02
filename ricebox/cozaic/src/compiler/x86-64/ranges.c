#include "ranges.h"
#include "../scope.h"
#include "../source.h"
#include "../statement.h"
#include "../tree.h"

/* A value is alive on every path from where it is given to where it is
 * read, and nowhere else (sods/proof/Execution.lean: related_run). So each
 * read is followed backwards through the blocks until a definition stops
 * it. That visits a block once for each variable alive in it. */
enum {
    LIM_MENTIONS = LIM_AST,
    LIM_BLOCKS = LIM_LABELS,
    LIM_EDGES = 2 * LIM_BLOCKS,
    NODE_SHIFT = 1
};
typedef struct {
    U32 position, calls, block;
    U32 node; /* twice the node that names the variable, and whether it defines */
    U32 weight, next;
    U32 local, stretches;
    U32 group; /* a mention that shares a value with this one, or itself */
} Mention;
typedef struct {
    U32 begin, end, calls_begin, calls_end;
    U32 edges; /* from the blocks before it */
} Block;
typedef struct {
    U32 from, next;
} Edge;
/* What the search for one variable has found in a block. */
typedef struct {
    U32 local;      /* plus one: the variable that this row is about */
    U32 definition; /* the last mention that defines it here */
    U32 entering;   /* a mention that reads the value it has at the top */
    U32 leaving;    /* the value at the bottom is alive */
} Found;
static Mention mentions[LIM_MENTIONS];
static Block blocks[LIM_BLOCKS];
static Edge edges[LIM_EDGES];
static Found found[LIM_BLOCKS];
Stretch stretches[LIM_STRETCHES];
static U32 nmentions, nblocks, nedges, nstretches, block, waiting[LIM_BLOCKS], nwaiting;
static U32 last_owner; /* the mention of the last stretch */
static int incomplete;
U32 position, calls_made;

void begin_ranges(void) {
    for (U32 i = 1; i < nblocks; i++) found[i].local = 0;
    nmentions = nblocks = nedges = nstretches = 1; /* zero means none */
    position = calls_made = 0;
    incomplete = 0;
    block = new_block();
}
U32 new_block(void) {
    if (nblocks == LIM_BLOCKS) {
        incomplete = 1;
        return nblocks - 1u;
    }
    blocks[nblocks] = (Block){0};
    return nblocks++;
}
void enter_block(U32 next) {
    blocks[block].end = position++;
    blocks[block].calls_end = calls_made;
    block = next;
    blocks[block].begin = position;
    blocks[block].calls_begin = calls_made;
}
void leads_to(U32 next) {
    if (nedges == LIM_EDGES) {
        incomplete = 1;
        return;
    }
    edges[nedges] = (Edge){block, blocks[next].edges};
    blocks[next].edges = nedges++;
}

static U32 group_of(U32 m) {
    while (mentions[m].group != m) m = mentions[m].group = mentions[mentions[m].group].group;
    return m;
}
static void join(U32 a, U32 b) {
    a = group_of(a);
    b = group_of(b);
    /* The first mention names the group. */
    if (a < b)
        mentions[b].group = a;
    else
        mentions[a].group = b;
}
void mention(U32 id, U32 node, U32 weight, int defines) {
    Local *local = locals + id;
    if (nmentions == LIM_MENTIONS) {
        incomplete = 1;
        return;
    }
    const U32 m = nmentions++;
    mentions[m] = (Mention){.position = position,
                            .calls = calls_made,
                            .block = block,
                            .node = node << NODE_SHIFT | (U32)(defines != 0),
                            .weight = weight,
                            .group = m};
    if (local->last_mention)
        mentions[local->last_mention].next = m;
    else
        local->first_mention = m;
    local->last_mention = m;
    /* A node that several expressions share names one variable. */
    if (node) {
        if (ast[node].c) join(ast[node].c, m);
        ast[node].c = m;
    }
}
static int defines(U32 m) { return mentions[m].node & 1u; }

/* Until the groups are settled a stretch belongs to some mention. The
 * search goes from a place to its neighbours, so what it finds mostly
 * lengthens the stretch before. */
static void alive(U32 m, U32 begin, U32 end, int crosses) {
    Stretch *last = stretches + nstretches - 1u;
    if (last_owner && begin <= last->end + 1u && last->begin <= end + 1u &&
        group_of(last_owner) == group_of(m)) {
        if (begin < last->begin) last->begin = begin;
        if (end > last->end) last->end = end;
        last->crosses |= crosses;
        return;
    }
    if (nstretches == LIM_STRETCHES) {
        incomplete = 1;
        return;
    }
    stretches[nstretches] = (Stretch){begin, end, mentions[m].stretches, crosses};
    mentions[m].stretches = nstretches++;
    last_owner = m;
}
static Found *found_in(U32 b, U32 local) {
    Found *f = found + b;
    if (f->local != local + 1u) *f = (Found){.local = local + 1u};
    return f;
}
/* Mention m reads the value that the variable has at the top of a block. */
static void enters(U32 b, U32 m, U32 local) {
    Found *f = found_in(b, local);
    if (f->entering) {
        join(f->entering, m);
        return;
    }
    f->entering = m;
    waiting[nwaiting++] = b;
}
static void follow_back(U32 local) {
    while (nwaiting) {
        const U32 b = waiting[--nwaiting], m = found[b].entering;
        for (U32 e = blocks[b].edges; e; e = edges[e].next) {
            const U32 from = edges[e].from;
            const Block *before = blocks + from;
            Found *f = found_in(from, local);
            const U32 given = f->definition;
            if (given) join(given, m);
            if (!f->leaving) {
                f->leaving = 1;
                if (given)
                    alive(given, mentions[given].position, before->end,
                          mentions[given].calls != before->calls_end);
                else
                    alive(m, before->begin, before->end, before->calls_begin != before->calls_end);
            }
            if (!given) enters(from, m, local);
        }
    }
}
/* Give every group a variable, the first one the variable itself. */
static void separate(U32 local) {
    const U32 first = locals[local].first_mention;
    for (U32 m = first; m; m = mentions[m].next) mentions[m].local = local;
    locals[local].weight = locals[local].stretches = 0;
    for (U32 m = first; m; m = mentions[m].next) {
        const U32 group = group_of(m), node = mentions[m].node >> NODE_SHIFT;
        if (group == m && m != first && nlocals < LIM_LOCALS) {
            locals[nlocals] = locals[local];
            locals[nlocals].weight = locals[nlocals].stretches = 0;
            mentions[m].local = nlocals++;
        }
        const U32 id = mentions[m].local = mentions[group].local;
        if (locals[id].weight < 1u << 31) locals[id].weight += mentions[m].weight;
        if (node) {
            ast[node].value = id;
            ast[node].c = 0;
        }
        for (U32 s = mentions[m].stretches, next; s; s = next) {
            next = stretches[s].next;
            stretches[s].next = locals[id].stretches;
            locals[id].stretches = s;
        }
    }
}
/* The names are restored even when a table is full. */
int find_ranges(U32 local) {
    const U32 first = locals[local].first_mention;
    last_owner = 0;
    U32 before = 0, previous = 0; /* the last definition in this block, the last mention */
    for (U32 m = first; m; previous = m, m = mentions[m].next) {
        if (previous && mentions[m].position == mentions[previous].position) join(m, previous);
        if (defines(m)) found_in(mentions[m].block, local)->definition = m;
    }
    for (U32 m = first; m && !incomplete; m = mentions[m].next) {
        const Mention *at = mentions + m;
        const Block *here = blocks + at->block;
        if (before && mentions[before].block != at->block) before = 0;
        if (defines(m)) {
            alive(m, at->position, at->position, 0);
            before = m;
        } else if (before) {
            join(before, m);
            alive(m, mentions[before].position, at->position, mentions[before].calls != at->calls);
        } else {
            enters(at->block, m, local);
            alive(m, here->begin, at->position, here->calls_begin != at->calls);
        }
        follow_back(local);
    }
    if (incomplete)
        for (U32 m = first; m; m = mentions[m].next) join(first, m);
    separate(local);
    return !incomplete;
}
