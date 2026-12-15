# Sods

This local package ships the translator and its JavaScript adapter together.
It runs the supported subset of unmodified x86-64 Linux ELF in Node or a
browser Worker. It is not a Linux kernel or a dynamic linker. Importing it does
not fetch code or start a process.

```js
import { readFile } from 'node:fs/promises';
import { createImageCompiler, runImage } from 'sods';
const compiler = await readFile(new URL(import.meta.resolve('sods/compiler.wasm')));
const translate = await createImageCompiler(compiler);
const image = translate(await readFile('tool.elf'));
const exit = await runImage(image, (fd, bytes) => {
  (fd === 2 ? process.stderr : process.stdout).write(Buffer.from(bytes));
  return bytes.length;
}, {argv: ['tool'], env: []});
```

In a browser, stage the `src/` modules and `compiler.wasm` from the installed
package at the same origin. Import `src/index.mjs` and pass the bytes of that
compiler to `open`. Retain the image, not just its initial Wasm bytes, so code
needed later can still be translated from its original source.

The separate `sods/userspace` entry exports `openUserspace` and `startUserspace`.
Choose it **before** translation when your system-service owner supplies guest
syscalls and owns file descriptors. A stop belongs to one instance; resume or
exit it once. It is not a terminal, a Linux kernel, or a fallback after failure.

For a synchronous Worker write that can be cancelled, import `writeTicket` from
`sods/write-ticket`. Allocate one 8-byte shared reply cell per offer; only a
Worker may `wait()`. A late `reply()` returns false after cancellation.
Cancellation does not mean the Worker exited: the caller must observe the
actual run unwinding and join or otherwise confirm retirement before reuse.
The cell holds a reply, not the payload; ordinary `run` needs no shared memory.
