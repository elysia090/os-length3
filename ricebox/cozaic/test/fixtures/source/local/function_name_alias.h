/* The OSS alias names an ordinary C function, not a macro. */
#define SEQ_DUMPBUF seqbuf_dump
#define INVOKE(action) action()
#define INVOKE_DUMP() SEQ_DUMPBUF()
