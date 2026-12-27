#ifndef COZAIC_X86_64_RANGES_H
#define COZAIC_X86_64_RANGES_H

#include "../tree.h"

/* Where the value of a variable may still be read. Statements are numbered
 * in the order in which code is emitted. Code that is entered only at its
 * top and left only at its bottom is a block, and blocks share no number. */
extern U32 position, calls_made;
void begin_ranges(void);
U32 new_block(void);
void enter_block(U32 block); /* the current block ends and this one is next */
void leads_to(U32 block);    /* control may pass from here to there */

/* One mention of a variable, in emission order. A definition replaces the
 * value whenever the statement runs; anything else may need the old one. */
void mention(U32 local, U32 node, U32 weight, int defines);

/* The numbers from begin to end, in which a variable is alive. Its first
 * stretch is locals[].stretches, and zero ends the chain. */
typedef struct {
    U32 begin, end, next;
    int crosses; /* a call is made meanwhile */
} Stretch;
enum { LIM_STRETCHES = LIM_AST };
extern Stretch stretches[LIM_STRETCHES];
/* Only for a variable that no pointer reaches. If its uses fall apart into
 * groups that share no value, each group becomes a variable of its own.
 * Returns whether the stretches are known. */
int find_ranges(U32 local);

#endif
