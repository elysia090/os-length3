# Externally serviced x86 regular files

`(await openUserspace(wasm))(elf)` compiles the supplied static x86-64 image
for the external syscall profile. The caller uses the same SDK entry for
both the image and its start:

```js
const image = (await openUserspace(wasm))(elf);
const status = await runFileProcess(() => startUserspace(image, {argv, env}), fds);
```

The file owner starts the CPU only after its child descriptor table is ready.
That table has independent close-on-exec slots and shares open-description
offsets with the inherited **TSLinux regular open files**. The CPU leaves
the requested OS services to this owner.

The CPU presents a syscall ticket, a cold code request, or a completed status.
One ticket owns one checked memory view and one return/exit. Resuming the same
ticket twice, using its memory later, or supplying a standalone image fails.
The owner supports bounded read/write, positional transfers, sendfile, close,
FS-base and single-task identity for this profile. Unsupported syscalls fail
explicitly. A process with paths/pipes/TTY, fork/exec, an external interpreter
or a Linux kernel needs its own execution owner; this is not a desktop-shell
acceptance test or a replacement for the full scheduler.

Run `make -C ricebox/sods check` for independently assembled Linux/native and
Wasm programs, including binary file boundaries, bad descriptors, positional
and append operations, reentrant lazy loads and exhausted tickets.

For the original archived BusyBox (SHA-256
`5b10f1705ad5250b74aa56548d72263db52c9737061db005c8186c8c295e4d63`):

```sh
make -C ricebox/sods check-files-package BUSYBOX_ELF=/path/to/original/busybox \
  WASM_CC=/path/to/wasi-sdk/bin/clang CHROMIUM_PATH=/path/to/chrome
```

The offline npm witness uses the completed package archive in the build
directory and resolves its public `sods/userspace` and `sods/compiler.wasm`
exports:

```sh
SODS_PACKAGE_DIR=/path/to/build CHROMIUM_PATH=/path/to/chrome \
  node ricebox/sods/test/package/regular-file-execution.ts /path/to/original/busybox
```

Both witnesses run Linux, Node, and a dedicated Chromium module Worker on
the same ELF and binary input. They compare true/cat statuses and stdout
and stderr across all three, and check descriptor offsets and cold-code
activity in Node and Chromium. They fail on a missing tool or browser or a
different ELF; there is no synthetic substitute.
