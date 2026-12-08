# Sods

Sods translates x86-64 instructions to WebAssembly. The CPU semantics belong to
the generated Wasm. The host instantiates modules and transports bytes.

The first runnable target is a static ELF process. The machine target is a
different contract: a real Linux kernel owns its system calls, processes and
filesystem. A user-mode system call adapter is not a way to boot a kernel.

- `src/` contains the ELF reader, x86 decoder and Wasm writer.
- `test/` holds independent guest inputs and observable expectations.
- `make check` builds the translator and compares guest output and process status.
  Use Linux/x86-64 for the native oracle, GNU as/ld, Node with Wasm tail calls,
  and Clang with its wasm-ld linker (tested with WASI SDK 34). Set
  `WASM_CC=/path/to/clang` if needed. By default the build writes outside
  this directory, to `../../target/sods`; override `BUILD` if desired.

The first profile accepts small, immutable, static ELF64/x86-64 executables.
It lowers register moves, integer addition/subtraction/comparison, RIP-relative
address formation, and direct branches into Wasm. Only a byte write from one
readable load segment to fd 1/2 and process exit are implemented. There is no
initial process stack, general guest memory instruction set or kernel boot yet.
An executable outside the profile can be rejected during translation or trap
at an unsupported instruction. The limits are explicit in `src/translate.h`.

`open(translatorBytes)` returns an ELF-to-Wasm translator; `run(moduleBytes,
write)` creates a fresh Wasm instance and returns the program's exit status.
The synchronous `write(fd, bytes)` transport returns the number of bytes
delivered or a negative I/O error. No browser or Node-specific API defines CPU
behavior.

There is no legacy engine, host-native escape hatch, second interpreter, or
special case for a particular kernel. BIOS, a general PC chipset, and universal
ELF compatibility are not claims of this package. Unsupported inputs fail
explicitly. A kernel banner alone is not a boot result.
