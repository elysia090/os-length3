# Sods: x86-64 ELF → WebAssembly

Sods translates a guest's x86 instructions into a Wasm module. Node or a browser
starts that module and carries its I/O bytes; it does not interpret instructions.
Today the runnable target is a **subset of static Linux ELF processes**. The
packaged BusyBox and Bash are acceptance targets, not supported shells yet.
Sods does not boot a Linux kernel yet. That target needs a machine on which
Linux itself, not a host syscall adapter, owns processes and filesystems.

## Run a process

API example for a module in `ricebox/sods/`:

```js
import { open, run } from "./src/index.mjs";
const translate = await open(translatorWasm); // Uint8Array
const image = translate(guestElf);            // unmodified ELF bytes
const status = await run(image, write, { argv: ["tool"], env: [] });
```

`write(fd, bytes)` synchronously delivers output and returns its byte count or a
negative I/O error. Reuse the same `image` for fresh processes: its code is
shared, not its memory or registers. [Raw Wasm](src/README.md#runtime-selected-code) has no source linker.

## Verify and read

- **Reproduce from the repository root:**
  `make -C ricebox/sods check WASM_CC=/path/to/wasm-capable/clang` builds the
  translator and compares small programs to native x86-64 Linux. It needs GNU
  as/ld, Node with Wasm tail calls, a Wasm linker and the [test tools](test/README.md).
  The default output is `target/sods/sods.wasm` under the repository root. Set an absolute `BUILD` to redirect it.
- **Package for offline installation:** run `make -C ricebox/sods package-check WASM_CC=/path/to/wasm-capable/clang`. The output directory receives a local npm tarball containing the same compiler and JavaScript adapter; no registry is needed.
- **Implementation:** [process contract and source map](src/README.md) lists
  the admitted programs, instructions, failure boundaries and files to read.
- **Product acceptance:** [original ELF inputs and their oracles](test/README.md).
  There is no legacy engine, host-native fallback or guest-specific shortcut.
