#ifndef SODS_NAMESPACE_H
#define SODS_NAMESPACE_H
#include "wasm.h"

/* References and descriptors never contain host addresses. Each directory
   owns a prefix trie of its children's byte names, including . and .. . */
enum { NS_NODES=16, NS_STATES=384, NS_PAYLOAD=16384, NS_RECORD=160, NS_STAT=144 };
enum { NS_DIR=1, NS_TTY=2, NS_FILE=3, NS_METADATA=4, NS_ROOT=1 };
/* Offsets in each immutable guest node record; the stat image follows its routing metadata. */
enum { NODE_TRIE=0, NODE_KIND=4, NODE_CLOSED=5, NODE_PERMS=6, NODE_BYTES=8, NODE_SIZE=12, NODE_STAT=16 };
enum { OFD_BYTES=24, OFD_SLOT=17, OFD_ADDR=18 };
enum { PATH_RESULT=13 }; /* service-local i32, physical offset of a node record */
static inline uint32_t ns_nodes(const Elf *e) { return timespec_offset(e)+16; }
static inline uint32_t ns_states(const Elf *e) { return ns_nodes(e)+(NS_NODES+1)*NS_RECORD; }
static inline uint32_t ns_edges(const Elf *e) { return ns_states(e)+NS_STATES*4; }
static inline uint32_t ns_bytes(const Elf *e) { return ns_edges(e)+NS_STATES*8; }
static inline uint32_t ofd_mask(const Elf *e) { return ns_bytes(e)+NS_PAYLOAD; }
static inline uint32_t ofd_rows(const Elf *e) { return ofd_mask(e)+8; }
_Static_assert(4*MAX_STRINGS+(SIGNAL_COUNT+2)*ACTION_BYTES+UTS_BYTES+7+8+FD_COUNT+
               16*IOV_LIMIT+PIPE_CHUNK+16+(NS_NODES+1)*NS_RECORD+NS_STATES*12+NS_PAYLOAD+8+OFD_BYTES*FD_COUNT+ANON_INDEX_BYTES <= 65536,
               "namespace fits in the existing private metadata page");
void wasm_path(Writer *,const Elf *);
void wasm_fd_file(Writer *,const Elf *,int seek);
void wasm_file_read(Writer *,const Elf *);
void wasm_file_seek(Writer *,const Elf *);
void wasm_dirfd_error(Writer *,const Elf *);
void wasm_open_before(Writer *,const Elf *);
void wasm_open_node(Writer *,const Elf *);
void wasm_namespace_data(Writer *,const Elf *);
#endif
