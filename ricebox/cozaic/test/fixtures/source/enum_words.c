#include "local/enum_words.h"

int dfa_is_fwd(int mode) {return mode == D_FWD;}
int dfa_boundaries(void) {return F_BOL | F_BOT;}
int default_open_flags(void) {return O_RDONLY | O_NONBLOCK | O_CLOEXEC;}
const int enum_noent=ENOENT;

enum { NEGATIVE = -2, NEXT, NIL, OTHER_NEXT = NEXT, PLUS_ONE = +1u, WRAP_ONE = -4294967295u, };
enum { WIDE_ANCHOR = 2147483647, OVERRIDE = 9, AFTER_OVERRIDE };
enum { MAX_LAST = 0x7fffffff, };
enum { SIGNED_BYTE = '\377', AFTER_BYTE };

int enum_signed(void) {return NEXT < 0 && OTHER_NEXT < 0 && NIL == 0;}
int enum_atoms(void) {return PLUS_ONE + WRAP_ONE + AFTER_OVERRIDE + (MAX_LAST == WIDE_ANCHOR) + (SIGNED_BYTE < AFTER_BYTE);}
int enum_parameter(int D_ANCH) {return D_ANCH + D_FWD;}
int enum_shadow(void) {int v=D_FWD; {int D_FWD=17; v+=D_FWD;} return v+D_FWD;}
int enum_array(void) {int r[AFTER_OVERRIDE]; r[D_ANCH]=17; return r[2];}

struct D_ANCH {int D_ANCH, v;};
int enum_separate_tag(void) {struct D_ANCH v={9,3}; return v.D_ANCH + D_ANCH;}
#if D_ANCH != 0
#error an enum constant is not a preprocessing definition
#endif
