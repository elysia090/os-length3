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
| x86-64 bzImage or vmlinux | The guest kernel | `startMachine` |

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

A program can start others. Declare each static ELF as a file. This runs
a shell pipeline:

```js
const executable = async (path, from) => ({path, mode: 0o755, bytes: new Uint8Array(await readFile(from))});
const files = [{path: '/', complete: true}, {path: '/bin', complete: true},
  await executable('/bin/tr', 'tr.elf'), {path: '/bin/sh', program: true}];
await runElf(await readFile('sh.elf'), write, {argv: ['sh', '-c', 'echo sods | tr a-z A-Z'], env: ['PATH=/bin'], files});
```

Prefer static PIE programs: each gets its own addresses, and translated
code then serves all processes. [Processes](src/process.md#processes) lists
what they can do.

- **Reuse an owned image:** `await createImageCompiler(compilerBytes)` returns
  `translate(elf)`, which builds an independent Wasm image.
  `runImage(image, write, options)` starts a fresh process.
- **Supply an OS:** `sods/userspace` exposes resumable syscall handling and
  a mapped-memory entry point.
- **Drive a finite grant:** `src/engine.mjs` exposes the source-level
  `instantiate` and `run(budget)` interface. Use it when the caller owns
  the stop and resume policy, not as the default SDK entry.

## Run a kernel

Use [the prepared Linux root](linux/ARCHITECTURE.md) for repeated commands.
With `rootfs`, `startMachine` boots to PID 1's first request. Keep this
object alive to reuse the checkpoint. Each later request restores only
the physical frames changed by the preceding one. The browser and Node
use the same API and require Web Crypto.

```js
import {startMachine} from 'sods';

const vm = await startMachine(compiler, {image, rootfs: [metadata, base, app]});
try {
  for (const text of ['alpha', 'beta']) {
    const input = new TextEncoder().encode(text);
    const r = await vm.runBatch(['tr', 'a-z', 'A-Z'], input, 100_000_000n);
    console.log(r.exit, new TextDecoder().decode(r.stdout), r.restoredPages);
  }
} finally {
  vm.discard();
}
```

Supply merged metadata and its immutable EROFS layers in manifest order.
The default RAM size is 32 MiB. Each standard stream holds up to 4096
bytes. Each machine accepts one request at a time. A work limit bounds
guest units and includes repeated instruction elements.

To skip the boot and the translation, save a machine that has already
served the requests you expect, and distribute the copy. Start it with
`copies: true`, which translates more and sooner, and run the requests 32
times first. A machine translates in its requests 1, 2, 4, 8 and so on,
so a request that compiles nothing does not mean that it has finished:

```js
const {state, code} = vm.save();          // two Uint8Arrays, between two requests
const copy = await resumeMachine(compiler, {state, code});
```

`code` is an ordinary Wasm module, and may be passed as a compiled
`WebAssembly.Module`. The copy accepts only the compiler build that saved
it. It runs with the compiler's authority, so take it from the same
source. The memory of the last request is rolled back before the copy is
made, but the translations tell which programs have run. Each request
still gets fresh entropy. A copy can be saved again after it has learned
other requests, unless it got `code` as a compiled module.

[pack.mjs](linux/pack.mjs) does all of this for a list of requests. It
checks that the copy gives the same results, and writes the compiler, the
machine, gzipped versions of both and a manifest with sizes and hashes:

```sh
echo '{"requests": [{"argv": ["sh", "-c", "tr a-z A-Z"], "stdin": "sods"}]}' > requests.json
node linux/pack.mjs compiler.wasm vmlinux rootfs/ requests.json site/
```

In a browser, compile while the bytes arrive. Serve `.wasm` files as
`application/wasm`, so that the browser can keep the compiled code for the
next visit:

```js
const wasm = name => WebAssembly.compileStreaming(fetch(name));
const [compiler, code, state] = await Promise.all([wasm('compiler.wasm'), wasm('machine.wasm'),
  fetch('machine.state').then(r => r.arrayBuffer()).then(b => new Uint8Array(b))]);
const vm = await resumeMachine(compiler, {state, code});
```

If only stdin differs between requests, prepare the command first. It
runs once up to its first look at stdin, and each input starts there:

```js
await vm.prepare(['python3', 'filter.py']);
const r = await vm.runInput(input);
```

To run many small Python scripts, prepare an interpreter that has its
modules and takes the script itself as input, up to 4096 bytes:

```js
await vm.prepare(['python3', '-c', `import sys, json, re, math, collections, os
exec(compile(sys.stdin.buffer.read(), '<stdin>', 'exec'))
sys.stdout.flush(); os._exit(0)`]);
const r = await vm.runInput(new TextEncoder().encode('print(json.dumps([1, 2]))'));
```

`os._exit` skips the interpreter's own cleanup, which the next request
does not need.

A prepared machine takes only `runInput`, and can be saved. The kernel
gets fresh entropy for each input. What the program itself drew before
that point, such as Python's hash seed, and the time it read are the same
in every run. Use `runBatch` where that matters.

For manual control, omit `rootfs`. A raw boot accepts a Linux protocol
2.12+ bzImage or a fixed x86-64 ELF vmlinux with a physical entry.
It starts with zero work charged. The [Debian test](test/debian/README.md) checks two real prompts,
PID 1 and a child process over COM1 using the original kernel and initrd.

For [direct boot](test/debian/README.md#direct-boot), omit `initrd` and
pass `memoryImage: {type: 'reserved', bytes: rootfs}`. It starts at
`ramBytes` and must be a multiple of 4096 bytes. The guest chooses the
driver and filesystem. Type `'pmem'` describes E820 type 12. Both images
are private RAM snapshots with no writeback. The optional `rngSeed` is
32 fresh bytes of bootloader entropy. Supply a separate seed per launch.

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
[standalone Lean file](proof/Execution.lean) to the program model.
Start with `Execution.runBatched_eq` for the observable result. Lean 4.37.0 checks the file alone. The Make target also runs the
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
