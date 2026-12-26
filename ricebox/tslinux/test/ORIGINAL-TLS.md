# Original static-PIE TLS

This is an explicit, userspace-only entry. Sods executes checked original x86
code as Wasm. TSLinux resolves the main through its real namespace, authenticates
the source inode, maps its PT_LOAD bytes, BSS, permissions, argv/env/auxv and
stack, and answers syscalls (including ARCH_SET_FS). The original musl start
code performs relocation and initializes its own TLS. There is no alternative
standalone syscall route, DSO grant or prepared-AOT retry. This does not select
a new default engine for the existing product. The mapped file profile does
not implement general process control or Linux-machine boot. The separate [process ABI gate](PROCESS-ABI.md) measures the file profile's supported signal delivery.
The [separately selected dynamic file process](GRANTED-LIBRARIES.md) requires
authenticated interpreter and dependency grants. The glibc baseline feature set is not advertised.

Use the original AMD64 jq and ripgrep from the pinned Ricebox root. Their full
SHA-256 values are checked in the runner before any comparison. On AMD64
Linux, with GDB and Chrome installed, run the following in `ricebox/sods` (use
your SDK's real clang and actual fixture/Chrome paths):

```sh
make check-original-tls WASM_CC=/path/to/wasi-sdk/bin/clang \
  JQ_ELF=/path/to/original/jq RG_ELF=/path/to/original/rg \
  CHROMIUM_EXECUTABLE=/path/to/chrome
make check-mapped-fp WASM_CC=/path/to/wasi-sdk/bin/clang
```

Each pair uses one compiled CPU factory, VFS, mount, inode and root PID
namespace. Both tasks are live, with two real Wasm memories and independent
regular files. Real Linux outputs/status are the oracle for Node and a
dedicated Chromium Worker. Native GDB stops the programs it starts at their
own ARCH_SET_FS call and compares only the exact ELF-defined TLS block.
A hardware watchpoint confirms native ripgrep touches TLS offset 904; the
guest reads and writes the same offset and changes the block. Both runs start
from all 1,992 initialized bytes plus 136 zero bytes. The jq query's 4 BSS
TLS bytes match at setup; that query does not touch the module's four bytes.

The scalar floating-point check feeds actual x86 integer/SSE instruction
results and all six MXCSR flags to the built Wasm for 1,238,496 inputs across
14 operations and 16 rounding/DAZ/FTZ combinations. It is a correctness
corpus, not an SSE2 certification or performance benchmark.
