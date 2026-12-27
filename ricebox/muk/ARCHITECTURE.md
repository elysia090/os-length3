# muk's architecture

muk turns two inputs into one process. `config.json` says what is wanted; the command line says what of the host may be
used. Reading, judging and doing are three separate parts, and only the last calls the kernel for the box.

```
 command line ──────────────┐
                            ▼
 config.json ─► bundle/ ─► floor ─► src/muk.c ─► box/ ─► the program
               json.h      floor.h   namespaces,  enter.h: files, identity,
               config.h              one clone,   filter, exec
                                     wait
```

## Layout

| Path | Holds |
|---|---|
| `src/muk.c` | The runner, top to bottom: command line, namespaces to join, the clone, the user maps, the wait |
| `src/bundle/input.h` | Arena and input limits shared by the runner and the parser benchmark |
| `src/bundle/json.h` | JSON, read in place |
| `src/bundle/oci.h` | Every member name OCI defines, by object, and what an unhandled one means |
| `src/bundle/config.h` | `config.json` into `box`, the one structure everything after reads |
| `src/bundle/floor.h` | What every box has: refuses requests below it, adds what was not asked |
| `src/box/enter.h` | The box's process from its first instruction to `exec`, as one ordered list of steps |
| `src/box/parent.h` | A box ends when its muk does |
| `src/box/lent.h` | `--lend` and `--ids`, and the only way a path of the host's is opened |
| `src/box/source.h` | What is taken of the host before the root changes |
| `src/box/tree.h` | The box's files after the root changed |
| `src/box/terminal.h`, `identity.h`, `filter.h` | Its terminal; its users, capabilities and limits; its system calls |
| `src/linux/` | The kernel's numbers and calls, text, failure, starting a program. Shared with `src/init/` |
| `src/init/session.c` | PID 1 of an interactive Sods machine; its protocol with the host is at its head |
| `src/init/command.c` | PID 1 of a Sods machine that runs one program |
| `test/config/` | The parser against a separately written model |
| `test/box/` | Real boxes: beside runc, hostile bundles, the filter, muk's death |
| `tool/` | The benchmark |

Each header includes what it uses and states its own part. Dependencies go one way: `linux` ← `bundle` ← `box` ←
`muk.c`, and `linux` ← `init`. The two PID 1s know nothing of bundles; in a machine, `session.c` starts whatever it is
told to, muk included.

## A run

In muk:

1. Read the command line, then `config.json`. Strings stay where they lie in the text, with a NUL over the closing
   quote. Lists grow by doubling in one 4 MiB arena, including the 1 MiB input buffer.
2. Apply the floor. Nothing of the box exists yet, so a refused bundle has changed nothing.
3. Join the namespaces that were lent, the user namespace first because it decides what is allowed in the others.
4. Block every signal and clone once, with all new namespaces and, if one was lent, the cgroup.
5. Write the user maps and send one byte over a pipe. The box's process does nothing before it.
6. Wait. Signals sent to muk are passed on. The box's end arrives as one of them.

In the box's process, in this order:

1. Ask to be killed when muk dies, then look at the pipe. If muk died before the asking, the pipe is at its end. Changes
   of user cancel the asking, so it is repeated after each.
2. Take what is the host's while its paths still mean the host's: the root, binds, new `proc` and `sysfs` mounts,
   devices, the connection to the console socket. They are held as descriptors.
3. `pivot_root`, and detach the host's root. **Only now is anything looked up in the box.** After `pivot_root` alone the
   old root still lies over the new one, so a link that climbs above the box's root would reach the host.
4. Put the mounts and devices in place, make the terminal, enter the working directory, hide and freeze paths.
5. Become the box's user, with its limits and capabilities.
6. Install the filter, last because the steps before it use calls it refuses, and `exec`.

## What takes the time

The time of a box is the kernel's. Reading `config.json` and applying the floor took 7.2 µs of the 1.7 ms that one box
took on the development machine (`tool/bench.sh`: median of 400, a program that does nothing, from muk's start to its
end). So the parser is plain, and the work went into asking the kernel for less:

- **Hidden paths.** A bind of `/dev/null` over a directory fails, and the failure is slow because the kernel waits
  before it frees the mount. Each path is looked at first, and all hidden directories share one empty file system.
- **The filter.** When it is installed, Linux runs it once for every call number to find the calls it always allows. Its
  cost is therefore the sum of all paths through it, not its longest. The search tree is split by the width of the
  ranges of numbers, so wide ranges with one answer are near its top.

The largest parts left are the new network namespace, the detaching of the host's root and `exec`. Every runner with the
same isolation pays them.

## Rules for a change

- A name OCI defines and muk does not handle is refused. When the OCI version is raised, update `oci.h`; the tests read
  their names from it.
- A check belongs in `floor.h` if `config.json` alone decides it, and beside the call if the host's state does.
- A step in `enter.h` moves only with a reason: its order is what the isolation rests on.
- A call the filter does not list is allowed below the last number it knows. When that number is raised, each new call
  has to be read first.
- `test/config/model.ts` is written apart from the C reader and must stay so. It is what makes `corpus.sh` a check.
