#ifndef COZAIC_PREPROCESS_H
#define COZAIC_PREPROCESS_H
/* Three outcomes of one in-memory preprocessor state machine. */
enum { PP_ERROR, PP_NEED, PP_READY, PP_PATH_CAP=512, PP_FILES=64 };
unsigned char *pp_root(void);
unsigned pp_begin(unsigned name_size);
/* Native seed only. Keep the option's name bytes valid and immutable until
 * the next pp_begin (the CLI's original argv satisfies this). */
int pp_define(const char *definition, unsigned size);
int pp_undef(const char *name, unsigned size);
const char *pp_needed(void);
unsigned char *pp_dst(void);
unsigned pp_limit(void);
unsigned pp_feed(unsigned file_size);
unsigned pp_size(void);
unsigned pp_deps(void);
const char *pp_dep(unsigned index);
const char *pp_error(void);
void pp_locate(unsigned expanded_offset);
const char *pp_file(void);
unsigned pp_line(void);
unsigned pp_col(void);
#endif
