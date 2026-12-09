# Sods module-granularity prototype

Research prototype for translating x86-64 Linux ELF instructions in a Wasm
runtime. This snapshot is separate from the production Sods implementation.
It is not the Rust rewrite, does not boot Debian, and does not close any
production WIP item.

- `rules.c` and `x86_pic.c`: rule formation and ELF intake.
- `paged_vm.c`: bounded page/translation model.
- `runner_exec.c`, `runner_sys.c`, `jit_emit.c`: userspace runner and trace emission.
- `host.mjs`: the Node/browser host and I/O boundary.
- `*.S` and the test drivers: native x86-64 comparison and model witnesses.

## Build

On x86-64 Linux, install Node.js, GNU make and binutils, and a Clang with
the WebAssembly linker (WASI SDK also works). No WASI runtime or guest libc
is linked into the three Wasm modules.

```sh
make WASM_CC=/path/to/wasi-sdk/bin/clang
```

Build outputs, local fixtures, and private experiment data are not tracked.

## Run the tests

Supply the original packaged x86-64 Linux Bash/BusyBox ELFs and the Bash grant
manifest separately. The manifest is a JSON array of records with `path`, `mode`,
and optional `bytes` (an array of byte values) and `complete` fields; the test drivers do not discover files in
the host filesystem automatically.

```sh
export SODS_BASH_ELF=/path/to/packaged/bash
export SODS_BUSYBOX_ELF=/path/to/packaged/busybox
export SODS_GRANTS_JSON=/path/to/bash-grants.json
make test WASM_CC=/path/to/wasi-sdk/bin/clang
```

Use `node smoke_real.mjs` for direct shell smoke tests with the same inputs.
The optional `bench_node.mjs` and `bench_chrome.mjs` comparisons also require
`SODS_BASELINE_WASM`, the independently supplied baseline compiler artifact.
Do not read those measurements as cold Debian boot results.

The build recipe was exercised with WASI SDK 34. The three test drivers
passed on Node.js on x86-64 Linux; this validates the cases in the drivers,
not full ISA conformance or a Linux kernel boot.
