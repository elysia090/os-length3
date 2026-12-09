# Externally serviced x86 regular files

`(await openUserspace(wasm))(elf)` compiles the supplied static x86-64 image with an
explicit external syscall profile. `runFileProcess(image, fds, {argv, env})`
executes it against inherited **TSLinux regular open files**. Its child has
independent close-on-exec slots and shared open-description offsets. Neither
the CPU nor a trap runs the standalone Linux service instead.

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

This runs Linux, Node and a dedicated Chromium module Worker on the same ELF
and binary regular-file input. It compares true/cat statuses and stdout/stderr across all three. It checks
descriptor offsets and cold-code activity in Node and Chromium. It rejects a different ELF and fails
if the requested tool or browser is missing; it does not use a synthetic
guest as a substitute.
