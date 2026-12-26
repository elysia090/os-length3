# TSLinux

File services for one static program that [Sods](../sods/) runs without a
kernel. The caller chooses the program and lends it its descriptors. TSLinux
answers the program's file and memory calls and checks its permissions.

It is not how a root's programs run. Those run on an unmodified Linux kernel
in a Sods machine; see [execution and file ownership](../../docs/runtime-foundation.md).
There is no process creation, terminal, socket or container here. A call that
is not answered fails with its Linux error; no launch falls back from one mode
to the other.

## Entries

| Module | What it gives |
| --- | --- |
| `files.ts` | Files, a tree of them, descriptors, and a tree that is filled in from an index as it is read |
| `file-commands.ts` | Runs one static program of such a tree with the descriptors it is lent |
| `file-process.ts` | Answers one program's file calls |
| `mapped-files.ts` | The same for a program whose files are also mapped into its memory |

The distribution uses the first two for
[one program of a release](../distribution/runtime/packed-file.ts). The others
are used by Sods' own checks of its [userspace interface](../sods/userspace.d.mts).

Sods presents each system call once, with the memory it may touch. TSLinux
decides which file it means, moves the data and replies once. What the program
writes is in the caller's files when the reply is given.

## Checks

From the repository root:

```sh
node --test ricebox/tslinux/test/runtime/*.test.ts
make -C ricebox/sods check
```

The second runs the programs of `test/` natively and in Sods with the same
artifact. `CHROMIUM_PATH=/path/to/chromium node --test
ricebox/distribution/verification/test/packed-file.integration.ts` runs one
from a release in Node and in a browser Worker.
