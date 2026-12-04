#include "local/lp64_transport.h"

extern u64 lp_truth_left(int);
extern int lp_truth_left_word(int);
extern i64 lp_truth_right(int);
extern int lp_truth_right_word(int);
extern u64 lp_truth_next(void);
extern void lp_truth_note(int);

int lp_not_u(u64 x) { return !x; }
int lp_not_s(i64 x) { return !x; }
int lp_truth_and(int a, int b) { return lp_truth_left(a) && lp_truth_right(b); }
int lp_truth_or(int a, int b) { return lp_truth_left(a) || lp_truth_right(b); }
int lp_truth_mixed_and(int a, int b) { return lp_truth_left_word(a) && lp_truth_right(b); }
int lp_truth_mixed_or(int a, int b) { return lp_truth_left(a) || lp_truth_right_word(b); }

/* The direct if and ! loop shapes from toolchain/word.h. The test
 * loop is bounded so a wrong Boolean cannot hang the replay. */
int lp_truth_while(u64 z) {
    int steps = 0;
    while (!z) {
        ++steps;
        if (steps == 2) break;
        z = lp_truth_next();
    }
    return steps;
}
int lp_truth_for(i64 x) {
    int steps = 0;
    for (; x; x = 0) ++steps;
    return steps;
}
int lp_truth_not_for(i64 x) {
    int steps = 0;
    for (; !x; x = 7) ++steps;
    return steps;
}
int lp_truth_branch(int mode) {
    if (!lp_truth_right(mode)) return 17;
    return 31;
}
void lp_truth_void(u64 a, i64 b) {
    if (a) return;
    if (b) lp_truth_note(2); else lp_truth_note(3);
}
int lp_truth_choice(i64 q) {
    return q ? lp_truth_left_word(11) : lp_truth_right_word(12);
}
int lp_truth_stamp(u64 x) { return x ? LP_STAMP : 0u; }
