# Execution and file ownership

A root's programs run on Linux. On a Linux computer that is its own kernel.
In a browser page, and in Node, it is an unmodified Linux kernel running in a
machine that [Sods](../ricebox/sods/README.md) executes as WebAssembly.
[muk](../ricebox/muk/README.md) makes the container in both places from the
same configuration, so a program meets the same system calls, terminals and
permissions wherever it runs.

## Who owns what

| Part | Owns |
| --- | --- |
| [distribution](../ricebox/distribution/README.md) | Pinned packages, the root's layers and their digests, loading and cache policy, and the machine's lifetime |
| `ricebox/sods/` | Executing x86-64 instructions, the machine's devices, and turning code into WebAssembly |
| Linux, in the machine | Processes, memory, paths, descriptors, signals, sockets and terminals |
| `ricebox/muk/` | The container: namespaces, mounts, limits and the filter, set up through Linux's own calls |
| `ricebox/muk/src/init/session.c` | The machine's first program: mounts, one box at a time, and its control line |
| The page or the host | Workers, transport, clock, entropy, stored files and what is shown |

Nothing outside the kernel answers a guest's system call. If the machine
fails, the session ends with that error; no other engine or kernel takes over.

One thing runs without a kernel: a single static program of a release, on
files its caller lends it
([`runtime/program/`](../ricebox/distribution/runtime/program/packed-file.ts)).
It is given the calls that read and write those files, and any other call ends
it with an error that names the call. No page starts a shell that way.

`scripts/units.ts` and `scripts/runtime-boundaries.ts` check who may import
whom. They say nothing about compatibility or speed.

## A session in a page

1. The page loads the root's index and the five parts of the machine: the
   compiler, the pack decoder, the kernel, the first program and muk. Each is
   checked against the digest its release names before it is used.
2. A Worker starts the machine with them and boots Linux. The page may keep
   one booted machine waiting for the next program.
3. The page describes the box: its configuration, the files it is lent and
   its terminal. The first program has muk make it and reports its exit.
4. Ending the session ends the Worker, and with it the machine.

The root is mounted read-only over 9P. The kernel asks for a file when a
program first reads it, and the Worker then fetches that range of a pack and
checks the file's digest. Changes go to a layer above the root. What the
caller asked to keep comes back to the page as each write settles.

## Reused code

The compiler turns code into WebAssembly inside the machine as the code
becomes hot. A compiled block is keyed by the bytes it came from, so two
processes that run the same program share it, and a write to those bytes
retires it. No translated program is part of a release, and none is
associated with a file name.

## Failure

- A part or a file that is not what its release names is an error. The reader
  does not try another source.
- A lost Worker ends its session. What had been handed to the page stays;
  what had not is reported as not saved.
- Closing a session stops its Worker. Bytes that another holder of the same
  memory still reads are that holder's to release.

## Checks

| Question | Check |
| --- | --- |
| Do programs behave as on this Linux? | `node ricebox/distribution/verification/guest/programs.ts` |
| Does muk make the same boxes? | `sh ricebox/distribution/verification/guest/muk.sh BUSYBOX` |
| Do a root's programs give the same results? | `node ricebox/distribution/verification/programs.ts WEB ROOT_DIR` |
| Does a page run them? | `npm run selftest` |
| Does the machine itself hold? | `make -C ricebox/sods check` |
