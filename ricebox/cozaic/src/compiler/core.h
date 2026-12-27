#ifndef COZAIC_COMPILER_CORE_H
#define COZAIC_COMPILER_CORE_H

/* Per-instance raw compiler ABI. The caller fills the first n input bytes;
 * the compiler owns the storage and its private terminator. */
#define COZAIC_INPUT_CAP  (128u * 1024u)
#define COZAIC_OUTPUT_CAP (512u * 1024u)
/* An opt-in native build can translate larger hosted units without enlarging
 * the unhosted or WebAssembly ABI. Limits are per translation, not a
 * change to the C types, target machine, code generation, or ELF format. */
#ifndef COZAIC_WIDE_HOST
#define COZAIC_WIDE_HOST 0
#endif
#ifndef COZAIC_LARGE_HOST
#define COZAIC_LARGE_HOST 0
#endif
#if COZAIC_LARGE_HOST && !COZAIC_WIDE_HOST
#error Large native storage requires wide native storage.
#endif
#if defined(__wasm__) && COZAIC_WIDE_HOST
#error The WebAssembly host uses compact storage.
#endif
#if COZAIC_LARGE_HOST
#define COZAIC_HOSTED_INPUT_CAP  (4u * 1024u * 1024u)
#define COZAIC_HOSTED_INPUT_SIZE "4 MiB"
#define COZAIC_HOSTED_OUTPUT_CAP (4u * 1024u * 1024u)
#elif COZAIC_WIDE_HOST
#define COZAIC_HOSTED_INPUT_CAP  (384u * 1024u)
#define COZAIC_HOSTED_INPUT_SIZE "384 KiB"
#define COZAIC_HOSTED_OUTPUT_CAP COZAIC_OUTPUT_CAP
#else
#define COZAIC_HOSTED_INPUT_CAP  COZAIC_INPUT_CAP
#define COZAIC_HOSTED_INPUT_SIZE "128 KiB"
#define COZAIC_HOSTED_OUTPUT_CAP COZAIC_OUTPUT_CAP
#endif

unsigned char *compiler_input(void);
unsigned compiler_run(unsigned n);
/* The hosted profile admits the declarations from the pinned libc headers. */
unsigned compiler_run_hosted(unsigned n);

enum CozaicTlsModel {
    COZAIC_TLS_GLOBAL_DYNAMIC,
    COZAIC_TLS_LOCAL_DYNAMIC,
    COZAIC_TLS_INITIAL_EXEC,
    COZAIC_TLS_LOCAL_EXEC
};
/* The default is global-dynamic. A successful setting lasts until replaced. */
unsigned compiler_set_tls_model(unsigned model);

/* A positive result is the length of the current object. Both addresses
 * stay stable; the object borrows reusable storage, so copy before the
 * next run if it must survive. Zero means no new object: an early failure
 * leaves old bytes and a failure during serialization may leave a prefix.
 * Only the diagnostic, not an output span, belongs to that failed run. */
const unsigned char *compiler_output(void);
const char *compiler_error(void);
unsigned compiler_error_at(void);

#endif
