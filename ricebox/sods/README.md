# Sods

Sods runs x86 instructions in WebAssembly. Start from an ELF, an
externally managed task or a Linux kernel. Each launch owns a CPU,
memory and a work counter. The same engine can retire an instruction
directly or use generated code while all its dependencies remain valid.

Choose the [owner of OS effects](src/ownership.md) at launch.

| Input | Who handles Linux calls? | Entry |
|---|---|---|
| Supported static ELF64 or static PIE | The embedded process | `createElfRunner` or `runImage` |
| Delegated userspace | TSLinux or another explicit OS | `sods/userspace` |
| x86-64 bzImage and optional initramfs | The guest kernel | `startMachine` |

A grant pays for the work actually performed. Memory authority, fault
handling and instruction retirement remain in the engine. A failure
never selects a second OS or execution engine.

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

## Run a kernel

`startMachine` implements part of a single-CPU PC. It takes a relocatable
Linux boot protocol 2.12+ image, optional initrd, command line and RAM size.
It leaves the first instruction pending. The [Debian installer test](test/debian/README.md)
checks the unmodified kernel and initramfs through two shell prompts,
PID 1 and a child process over COM1. To inspect a shorter prefix, supply
a finite grant as below.

```js
import {startMachine} from 'sods';

const cpu = await startMachine(compiler, {image, initrd, commandLine, ramBytes: 512 << 20});
try {
  const end = 2500000n;
  while (cpu.work().units < end) {
    const stop = cpu.run(Number(end - cpu.work().units));
    for (let byte; (byte = cpu.transmit()) !== undefined;) onSerialByte(byte);
    if (stop.code === 6) await cpu.compilePending();
    else if (stop.code !== 0) break;
  }
  console.log(cpu.mode(), cpu.context().pc, cpu.work().retired);
} finally {
  cpu.discard();
}
```

The caller supplies the Wasm bytes, input bytes, command string and
`onSerialByte`. A full COM1 input buffer makes `receive(byte)` return false.
Keep that byte until the guest can accept it. `run(0)` consumes no work.
Code 0 exhausts a grant, 6 requests compilation, 13 indicates a halted
CPU with no scheduled wakeup. Inspect other stops before resuming.

## Read the source

In a source checkout, `src/README.md` follows one launch from ELF
admission through guest execution and the first write. The
[process contract](src/process.md) describes input, output, memory, and
syscalls. [Compilation and ownership](src/compilation.md) describes code
preparation, binding, and exact stop boundaries.

The shorter exports `open`, `openFixed`, `openDirect`, and `run` remain aliases
for the same implementations.

## Verify a change

The [derivation and theorem guide](PROOF.md) links a
[standalone Lean file](proof/DyadicRoots.lean) to the program model.
Start with `Machine.step` and `Machine.runFast_eq` for the observable
result. Lean 4.37.0 checks the file alone. The Make target also runs the
[regression tests](test/proof.lean) with warnings treated as errors.

```sh
make check-proof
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
