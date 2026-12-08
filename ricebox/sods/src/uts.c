#include "wasm.h"

/* x86-64 new_utsname is six 65-byte arrays. This machine has a real guest
   ISA and a kernel-less user-mode implementation; it has no kernel release
   or configured domain. The labels describe that machine, never its host. */
static const char *const fields[] = {"Sods", "sods", "user-mode", "unversioned", "x86_64"};
unsigned wasm_uts_segments(void) { return sizeof(fields) / sizeof(fields[0]); }

/* Fresh linear memory is zeroed. Instantiate only each nonempty prefix;
   its terminator, padding and the whole final domain field stay zero. The
   flat guest address space cannot reach this private record. */
void wasm_uts_data(Writer *w, const Elf *e) {
    for (unsigned i=0; i<wasm_uts_segments(); ++i) {
        uleb(w,0); i32(w,uts_offset(e) + i*UTS_FIELD); byte(w,END);
        name(w,fields[i]);
    }
}
void wasm_uts(Writer *w, const Elf *e) {
    wasm_user_record_out(w,7,uts_offset(e),UTS_BYTES); /* RDI: full guest pointer. */
    wasm_syscall_result(w,0);
}
