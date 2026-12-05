#include "local/comments.h"
#if 1 /* feature gate */ && defined/**/(COMMENT_CONTROL /**/)
int comment_value(void) { return 1; }
#else
int comment_value(void) { return 0; }
#endif
#if 0
#elif 8 /**/ / /**/ 2 == 4 /* preserve operators */
int comment_spacing(void) { return 7; }
#endif
