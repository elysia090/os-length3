#ifndef COZAIC_PREPROCESS_H
#define COZAIC_PREPROCESS_H
/* Three outcomes of one in-memory preprocessor state machine. */
enum { PP_ERROR, PP_NEED, PP_READY, PP_PATH_CAP=512, PP_FILES=64 };
unsigned char *pp_root(void);
unsigned pp_begin(unsigned name_size);
/* Optional user directory, staged in pp_dst() after pp_begin and before
 * the first input. Copies it once. No caller borrows the staging bytes. */
int pp_set_user_include(unsigned path_size);
/* Native seed only. Keep the option's name bytes valid and immutable until
 * the next pp_begin (the CLI's original argv satisfies this). */
int pp_define(const char *definition, unsigned size);
int pp_undef(const char *name, unsigned size);
const char *pp_needed(void);
unsigned char *pp_dst(void);
unsigned pp_limit(void);
unsigned pp_feed(unsigned file_size);
/* For a configured non-root PP_NEED only, report definite absence.
 * An empty provided file uses pp_feed(0); provider errors never use this. */
unsigned pp_miss(void);
unsigned pp_size(void);
unsigned pp_deps(void);
const char *pp_dep(unsigned index);
const char *pp_error(void);
void pp_locate(unsigned expanded_offset);
const char *pp_file(void);
unsigned pp_line(void);
unsigned pp_col(void);
#endif
