#ifndef COZAIC_PREPROCESS_H
#define COZAIC_PREPROCESS_H
/* Three outcomes of one in-memory preprocessor state machine. */
enum { PP_ERROR, PP_NEED, PP_READY, PP_PATH_CAP=512, PP_FILES=64, PP_INCLUDE_DIRS=16 };
unsigned char *pp_root(void);
unsigned pp_begin(unsigned name_size);
/* Begin the hosted profile with a project-relative source path.
 * Compilation may replace comments with whitespace in the compiler input. */
unsigned pp_begin_hosted(unsigned name_size,unsigned compile);
/* Stage each optional directory in pp_dst() before the first file.
 * Hosted user directories are searched in registration order. */
int pp_set_user_include(unsigned path_size);
int pp_set_sysroot(unsigned path_size);
/* Native -nostdinc: only caller-supplied user directories are searched. */
int pp_disable_system_includes(void);
/* Install the x86-64 musl C17 profile before any -D or -U options. */
int pp_set_target(void);
/* Native seed only. Keep the option bytes valid and immutable until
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
int pp_dep_user(unsigned index);
const char *pp_error(void);
void pp_locate(unsigned expanded_offset);
const char *pp_file(void);
unsigned pp_line(void);
unsigned pp_col(void);
#endif
