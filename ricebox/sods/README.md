# Sods

Sods runs x86-64 Linux programs in WebAssembly. Each launch creates a
process that owns its guest CPU, memory, files, and current instruction.

1. Load the ELF into the process and set its initial instruction pointer and stack.
2. Execute guest instructions in Rust or as generated Wasm. Both update the
   same process, and generated code is usable only while its byte and
   mapping dependencies still match.
3. Return control at a syscall that needs the host, a requested stop, or
   process exit. The host handles I/O and compilation, not x86 dispatch.

The userspace package supports a declared subset of static ELF64 and
self-relocating static PIE. Unsupported instructions and system calls stop
explicitly. Running a userspace program does not establish full Linux boot
or dynamic-linker support.

## Run a program

From the Sods directory, build with the pinned Rust toolchain and
`wasm32-unknown-unknown` target, Node.js 22.18 or newer, and GNU make:

```sh
npm ci --prefix src/build/tools --ignore-scripts --include=optional --no-audit --no-fund
make compiler
```

The build generates `compiler.wasm` and uses the locked esbuild tool to emit
JavaScript from the [SDK's TypeScript source](src/sdk/index.ts). The installed
SDK has no runtime dependency on esbuild. Launch a program in a fresh owner:

```js
import { readFile } from "node:fs/promises";
import { createElfRunner } from "./src/index.mjs";

const runElf = await createElfRunner(await readFile("compiler.wasm"));
const elf = await readFile("program.elf");

process.exitCode = await runElf(elf, (fd, bytes) => {
  const stream = fd === 2 ? process.stderr : process.stdout;
  stream.write(bytes);
  return bytes.length;
}, { argv: ["program"] });
```

The callback returns the accepted byte count synchronously. For an npm
installation, import from `sods` rather than `./src/index.mjs`.

- **Reuse an owned image:** `await createImageCompiler(compilerBytes)` returns
  `translate(elf)`, which builds an independent Wasm image.
  `runImage(image, write, options)` starts a fresh process.
- **Supply an OS:** `sods/userspace` exposes resumable syscall handling and
  a mapped-memory entry point.
- **Drive a finite grant:** `src/engine.mjs` exposes the source-level
  `instantiate` and `run(budget)` interface. Use it when the caller owns
  the stop and resume policy, not as the default SDK entry.

## Read the source

In a source checkout, `src/README.md` follows one launch from ELF
admission through guest execution and the first write. The
[process contract](src/process.md) describes input, output, memory, and
syscalls. [Compilation and ownership](src/compilation.md) describes code
preparation, binding, and exact stop boundaries.

The shorter exports `open`, `openFixed`, `openDirect`, and `run` remain aliases
for the same implementations.

## Verify a change

The [affine observation proof](PROOF.md) describes the
[Lean proof package](proof/DyadicRoots.lean). It verifies observation admission,
first events, dyadic root search, and ordered cuts in an abstract interpreter,
not end-to-end refinement of the deployed x86 compiler, Wasm runtime, or
Linux ABI. Check the complete package with Lean 4.27.0 from this directory:

```sh
lake -d proof --no-cache --wfail build
```

The native and SDK regressions are separate:

```sh
make check-runtime  # Rust and Wasm execution; requires GNU as/ld on Linux x86-64
make package-check  # fresh offline SDK installation and runtime checks
make check-sdk-types  # requires the repository-pinned TypeScript compiler
```

In the source checkout, [the test map](test/README.md) separates source tests,
installed-package checks, original shell workloads and the full-system target.
[Measure SDK wall time](test/README.md#direct-sdk-wall-time) from a new
runner to the first output callback and to process exit.
`BUILD=/absolute/path` selects an independent output directory.
