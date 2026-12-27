# Repeated Debian commands on Sods

Pass `runBatch(argv, stdin, maxUnits)` repeatedly to the CPU that
`startMachine` returns. Each request returns to the point just before
PID 1 accepts a request, so later requests skip the initialization and
mounts Linux performed the first time. The instance owns the snapshot;
`discard()` or a browser reload drops it.

## Responsibilities

- Sods handles the x86-64 CPU, physical memory, page translation, the
  virtual clock, I/O and restoration. The snapshot contract is shared
  by Rust and Wasm. Browsers and Node also run generated Wasm. The
  native [example](../examples/linux.rs) declines further compile
  requests.
- Linux 6.12.117 handles system calls, the VFS, processes, COW and
  interrupts. It runs with 1 CPU, 100 Hz and NO_HZ_IDLE. UNIX sockets
  and IPv4 over the loopback device connect the programs of a request;
  any other address is unreachable. PCI, ACPI, initrd, the block layer,
  MTD, DAX, UART, TTY and network devices are not used. IPv4 adds
  0.3 MB to the gzipped kernel of 1.8 MB and 15 ms to a boot of 638 ms.
- [muk's small PID 1](../../muk/src/init/command.c) mounts filesystems,
  receives arguments, sets the child's credentials, and starts and reaps
  it. It shares PATH lookup and exit-status translation with muk itself.
  The child runs as UID/GID 1000 with no supplementary groups and
  no_new_privs, starting in /workspace.
- All work of the Linux booted here stays inside the guest. A program that
  delegates its calls to the host (`sods/userspace`) does not run on it.

## What happens once

1. `merge.py` reads verified uncompressed EROFS layers from the bottom
   up and resolves overrides, whiteouts, opaque directories and links.
   It rebases the start block of each regular file to its position in
   the concatenation. `0000` is the merged metadata; `0001` onward are
   links to the original layers. Regular files are not copied during the
   merge. Data of deleted files remains in the lower layers, so do not
   distribute a layer that contains secrets.
2. The SDK takes the bytes in this order at startup. Instances do not
   share host physical pages. It places the PT_LOAD segments of an
   uncompressed vmlinux and starts at the physical entry. EROFS from
   guest physical 1 GiB is read-only. The 16 KiB from 2 GiB are one page
   each for control, stdin, stdout and stderr.
3. `ramfs.c` reads a subset of flat EROFS with 4 KiB blocks. Regular
   file data is contiguous, without inline storage. mmap references the
   PFN directly through a special PTE. Linux performs COW for MAP_PRIVATE
   writes, and an ordinary read copies to the caller.
4. PID 1 mounts proc, sysfs, devtmpfs and tmpfs and reads fd 3 for the
   first time. When Linux notifies port 0x502, `startMachine` returns.
   Just before the first input is delivered, the CPU, control registers,
   clock and interrupts, and device state are saved, and direct write
   permissions are revoked.
5. Each request passes new arguments, input and 32 random bytes. Linux
   calls `add_vmfork_randomness` and erases the seed. PID 1 reaps the
   child, and execution stops at the 0x501 notification. The host checks
   the control page's format, state and lengths and returns the result.
6. On the next submission, only the frames written in the previous
   request are restored. For D changed physical pages the restore moves
   4096 × D bytes. What a frame held is copied at its first write after
   the checkpoint, once for all requests. Page-table A/D updates, bulk
   transfers and host input go through the same record. Changed code
   versions and stale access permissions are revoked. A request
   interrupted by its instruction budget also restarts from the same
   point next time.

## What is reused

Decoded instructions are keyed by the same CPU mode and the same
physical position in the same immutable image. On a page whose execute
permission is already checked, a known straight-line run of up to 64
instructions is registered at once. The next page is used only when its
execute translation is already established. An instruction crossing a
boundary checks both sides through an ordinary fetch.

Generated Wasm candidates are looked up by relative pc and instruction
length. A hash match alone never authorizes execution. The instruction,
branches and execute permission at the current virtual address are
checked before binding. On a writable page, the move to code watching
revokes write permission for every alias of the same physical page.

Each candidate position keeps up to 4 versions, updated in
least-recently-used order. When execution returns to the same page from
a different virtual address, the physical position of an existing
instruction can identify the candidate. Physical positions recorded by
real fetches remain after a TLB eviction, but they are never used as
execute permission.

A short loop is also planned once, the first time the work within its
iterations at the same placement reaches 4096. A plan may include parts
that branch outside the numeric loop range and rejoin it through an
observed single successor. Extra exploration is limited to 512 nodes
over all branches. Pending generated code is also tried again on the
first return from another page. Paths that cannot be proved run
normally at the real instruction position.

## Mapping and execution boundaries

- The first EROFS fault fills the empty PTEs of the surrounding 64 KiB
  aligned range at once, clipped to the VMA and EOF. Neighboring pages
  that were already COW-copied are kept. Control page offset 80 holds
  the fault count, and offset 96 the number of PTEs set.
- `placement.patch` reserves contiguous frames at exec: up to 4 pages
  from the top of the stack, and up to 16 pages at the first brk
  extension. The stack grows downward from the top. When frames are not
  available, and beyond that growth, normal Linux allocation applies.
  Linux still manages ownership, COW, protection and freeing of every
  page.
- Generated Wasm keeps, in a local, the difference between a virtual
  address and its linear-memory position over a verified contiguous
  range inside an iteration. It checks the next page's permission and
  extends the range only when the difference matches. Write permission
  for one word is never widened to the whole page. The same virtual
  address is not assumed across a restore or exec.
- A known executable successor can be a label of the same function,
  even across pages. Each new page has its execute permission verified.
  Another already generated body is inlined only within the first 16
  nodes of a plan; labels inside the same plan may be branched to any
  number of times. Moving to another function uses
  `return_call_indirect`. When the remaining budget runs out
  mid-iteration, execution resumes from the actual stop pc and the
  unconsumed budget.
- A guest `SYSCALL` saves RCX and R11 and resolves the real entry with
  kernel execute permission. In known immutable code, the point right
  after the call is a separate entry as well. `SYSRET` checks the actual
  return pc and the interrupt deadline. A path that switches privilege
  cannot reuse the user-side translations as they are.
- At a position reached by returning from generated code, EROFS
  relocation is retried when the arrival count there is 1, 2, 4, and so
  on. For instructions that cannot continue in sequential execution,
  ordinary compilation is also considered once the same position has
  been returned to 32 or more times with its entry still unhandled. The
  count only guides compilation.

## Reproduction

Prepare, on Debian 13 amd64, a Linux source tree for building, the
usual kernel build dependencies, erofs-utils, Python 3.13, jq, mawk,
GCC 14 with development headers, and Node 24. Run the following in
ricebox/sods. `kernel.sh` modifies a dedicated Linux source tree.

```sh
sods=$PWD
build=$(mktemp -d)
(cd "$LINUX_SRC" && KBUILD_OUTPUT="$build/kernel" sh "$sods/linux/kernel.sh")
GCC_LAYER=1 bash linux/debian.sh "$build/images"
cd "$build/images"
python3 "$sods/linux/merge.py" core base.erofs
python3 "$sods/linux/merge.py" py base.erofs python.erofs
python3 "$sods/linux/merge.py" cc base.erofs gcc.erofs
cd "$sods"
python3 linux/test/layers.py
kernel=$build/kernel/vmlinux
RUNS=12 node linux/test/batch.mjs compiler.wasm "$kernel" "$build/images/core" snapshot 32
for name in cli tools awk exec; do
    RUNS=1 node linux/test/batch.mjs compiler.wasm "$kernel" "$build/images/core" "$name" 32
done
RUNS=1 node linux/test/batch.mjs compiler.wasm "$kernel" "$build/images/py" python 64
RUNS=1 node linux/test/batch.mjs compiler.wasm "$kernel" "$build/images/cc" gcc 128
RUNS=2 node linux/test/batch.mjs compiler.wasm "$kernel" "$build/images/cc" mapping 128
cargo run --release --example linux -- "$kernel" "$build/images/core"
```

In a browser, call `snapshot(compiler, image, rootfs, 12)` from
[snapshot.mjs](test/snapshot.mjs) with the same bytes, where Web Crypto
is available. Timing starts after the inputs are fetched. The first
line is boot; each later line gives a request's elapsed milliseconds,
resources, work and restored pages, and its output. Subtract the boot
values from each line to get instruction counts. Compilation counts are
the difference from the previous line.

## Starting from a saved machine

[saved.mjs](test/saved.mjs) measures from the compiler and its inputs in
memory to the end of the first request. Each sample is a fresh Node 22.24
process with 64 MiB of guest RAM, and each number is the median of five,
in ms. A copy was saved after 32 requests. Each cell gives readiness + request = total; the medians
are taken separately.

| Request, with `sods` on stdin | Boot | Resumed | Resumed, prepared |
|---|---:|---:|---:|
| `sh -c 'read x; echo $x \| tr a-z A-Z'` | 593 + 209 = 802 | 52 + 202 = 254 | 52 + 190 = 242 |
| `python3 -c 'import sys,json; print(json.dumps(sys.stdin.read()))'` | 649 + 2626 = 3262 | 127 + 2012 = 2136 | 130 + 341 = 470 |

`prepare(argv)` runs one command to its first read or poll of stdin,
where `vmio.c` signals port 0x502 again. The checkpoint moves there, and
each `runInput(stdin)` replays only what follows. `prepared_eq` in
[the proof](../proof/Execution.lean) states why one run of the prefix
serves every input: no step of it looks at the input.

In one process, requests used to keep translating: starts used a little
by each request crossed their threshold one after another, and each new
region delayed the host's optimizer. Requests now share what they
observed only in requests 1, 2, 4, 8 and so on
([replay.rs](../src/exec/replay.rs)), and only for starts that repay a
module. `review_wait` and `review_count` in the proof bound the wait and
the number of reviews. When this was introduced, for the two prepared
commands above, three alternating runs each, with ranges over the runs:

| Prepared requests in one process | Before | After |
|---|---:|---:|
| Shell, all of the first 128, ms | 4579–4718 | 3034–3634 |
| Shell, median of 65–128, ms | 26–31 | 16–22 |
| Python, all of the first 64, ms | 4081–4908 | 3656–4074 |
| Python, median of 33–64, ms | 50–58 | 41–46 |

A review used to take the starts that were due in that very request, so
each one found others. It then took those that became due once in 16
requests, or 16 times. The rule has changed again since, see
[Starts that every request visits a little](#starts-that-every-request-visits-a-little).
Translations at each review for `exec 20` of
[bench.c](test/bench.c), and the time of 130 requests in two alternating
runs:

| Request | 1 | 2 | 4 | 8 | 16 | 32 | 64 | 128 | 130 requests, s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Before | 246 | 125 | 142 | 116 | 104 | 99 | 90 | 128 | 22.7, 23.3 |
| After | 246 | 125 | 216 | 218 | 339 | 29 | 39 | 22 | 19.1, 20.6 |

Few translations follow request 32, so that is when to save a copy. A
request that compiles nothing, the earlier rule, comes long before that.
Saving also drops the evidence for starts that are not worth translating
yet, which only the original has paid for (`copy_quiet` in the proof). The
first 40 requests of a resumed copy, fresh processes:

| Copy | Largest waves of translations | Total, s |
|---|---:|---:|
| `exec 20`, earlier rule | 104 and 99 | 6.0, 6.4 |
| `exec 20`, 32 requests | 24 | 5.3, 5.2 |
| `fork 60`, earlier rule | 55, 52 and 28 | 3.3, 3.2 |
| `fork 60`, 32 requests | 14 | 3.0, 3.0 |

A copy may learn other requests and be saved again. Right after it was
resumed, that gives back the same bytes.

A copy holds what a request needs and no more. Saving first rolls the last
request back, drops the rollback copies, which now equal the pages in
place, erases freed memory, and drops the graph of observed starts and the
table of their placements. Regions keep their own plans, so a copy
translates as much and runs as fast without them. MB after 32 requests of
the two commands above, state and code together, including the kernel and
the root file system:

| Copy | Before | After | Before, gzip | After, gzip |
|---|---:|---:|---:|---:|
| Shell | 93.1 | 61.4 | 14.6 | 10.0 |
| Python | 255.0 | 188.0 | 54.3 | 41.6 |

The two Python layers alone take 24.8 MB with gzip. [snapshot.mjs](test/snapshot.mjs)
checks that neither the arguments nor the input of the last request are in
the saved bytes.

[pack.mjs](pack.mjs) runs a list of requests, saves, checks the copy
against the original's results and writes the files to distribute. It
starts with `copies: true`, so that 8 visits over all requests repay a
translation instead of 512. A machine that is not copied would lose by
that: its second shell request took 920 instead of 250 ms. How often each
request should run before, one request, 20 requests on a copy in a fresh
process, median of five for the shell and three for Python. gzip counts
all files, the compiler with 1.5 MB:

| Runs before saving | Shell, ms per request | First, ms | Later translations | gzip, MB | Python, ms per request | First, ms | Later translations | gzip, MB |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 134 | 203 | 1474 | 9.1 | 1344 | 1857 | 2751 | 34.3 |
| 4 | 71 | 245 | 402 | 12.7 | 1004 | 1985 | 1670 | 39.2 |
| 16 | 56 | 261 | 61 | 13.3 | 989 | 2135 | 498 | 42.2 |
| 32 | 52 | 270 | 1 | 13.4 | 849 | 1993 | 305 | 44.1 |
| 64 | 49 | 281 | 0 | 13.5 | 916 | 2423 | 337 | 46.2 |

The default is 32. Without `copies` the same Python copy took 938 ms per
request, and 850 instead of 693 ms at the end of the 20.

Most of a Python request is the start of the interpreter. One prepared as
in [the README](../README.md) takes 47 to 86 ms for a script it has not
seen, median of 10 and 20 scripts in three processes, after 0.4 to 0.7 s
for the first.

In Chromium, from a server on the same machine, a copy that knows three
shell commands was fetched and compiled in 0.23 s and resumed in 49 ms, and
its first request took 417 ms. Chromium keeps the compiled code of a URL:
on the next three visits the first request took 42 to 58 ms. Later ones
take 19 to 36 ms.

Every copy has its own memory: Wasm has
no copy-on-write mapping, and writing the 79 MB of one `exec` copy takes
27 of its 45 ms to resume. Compiled code is shared within a
process: copies of `fork 60` started after earlier copies had served 6 to
12 requests ran their first at full speed.

The first request of a resumed machine in a new process still includes
the host's compilation of the Wasm code, because Node keeps no compiled
modules between processes. V8 compiles each function when it is first
called, one after another. With `--no-wasm-lazy-compilation` it compiles
all of them in parallel beforehand: the first Python request took 1.9 to
2.1 s instead of 3.1 to 3.2 s in two alternating runs, and resuming 0.5 s
instead of 0.3 s.

```sh
node linux/test/saved.mjs compiler.wasm "$kernel" "$build/images/core" '["true"]' 5
```

## Operating system costs

[bench.c](test/bench.c) runs N of one operation per request: getppid,
64-byte read of /dev/zero, 64-byte write to /dev/null, a write and read
of 64 bytes through one pipe, a one-byte round trip between two
processes, fork with exit and wait, fork with exec of /usr/bin/true and
wait, open with close, stat, the first touch of an anonymous page, and
mmap with munmap. `pages` forks 64 times over N touched pages, so each
page's table entry is copied and removed 64 times. Two user-mode operations separate compiled bodies
from transfers: `mix` is a data-dependent step the solver cannot close,
and `calls` runs the same step through a call and a return.
The `shell` case runs the Debian root's `sh` directly. It times the
difference between 1,000 and 10,000 iterations of a test and an
arithmetic increment, checking the final count, empty stderr and exit 37.

[os-bench.mjs](test/os-bench.mjs) reports boot to the first request,
then warms each operation with 130 small and three large requests and
takes the difference between two counts, so process start and exit are
excluded. Given a second compiler, it boots both machines in one
process and alternates them on every count, so host noise affects both
alike. Boot time is the median of fresh processes, alternating the two
compilers: the first boot in a process also warms the host, which
once made the first compiler look about 20% slower to boot.

Median microseconds per operation, interleaved in one process on the
same host (Node 22, tinyconfig 6.12 kernel, 64 MiB RAM), with the
fastest run of a fork and an exec in parentheses:

| Operation | Instructions | Before | After |
|---|---:|---:|---:|
| getppid | 201 | 0.22, 0.22 | 0.21, 0.23 |
| 64-byte read | 375 | 0.34, 0.34 | 0.34, 0.34 |
| 64-byte write | 332 | 0.37, 0.37 | 0.40, 0.42 |
| pipe write and read | 1,689 | 3.9, 3.9 | 3.9, 3.9 |
| pipe round trip | 6,164 | 26, 39 | 23, 34 |
| fork, exit, wait | 137,851 | 765 (507), 554 (512) | 704 (593), 552 (472) |
| fork, exec, wait | 611,618 | 4,319 (3,632), 4,156 (3,098) | 6,051 (3,932), 4,667 (4,037) |
| open and close | 5,370 | 9.2, 8.9 | 7.7, 8.3 |
| stat | 2,474 | 5.2, 5.2 | 2.8, 2.9 |
| first touch | 2,906 | 9.8, 7.9 | 8.7, 8.0 |
| mmap and munmap | 8,021 | 19.1, 19.3 | 18.9, 18.4 |
| mix | 16 | 0.007, 0.007 | 0.008, 0.007 |
| calls | 19 | 0.006, 0.008 | 0.005, 0.004 |

Five runs, with `--experimental-wasm-branch-hinting`, once with each
compiler first; the two numbers are the two orders. "After" samples
transfers at even distances of work, joins the hottest edges first and
leaves the status of a shift as a recipe. Only stat clearly gains, and
its fastest run falls as well, from 5.0 and 4.8 to 2.6 and 2.7.

A fork or an exec is too long for five runs: the wave of compilation at
every power of two of requests falls into some of them. So the same
request was repeated 40 times in a fresh machine, three times per
compiler, alternating:

| Request | All 40, seconds | Fastest, ms |
|---|---:|---:|
| 120 forks | 5.9, 5.8, 5.4 → 6.4, 6.5, 6.1 | 67, 65, 62 → 64, 61, 65 |
| 64 forks over 4,352 pages | 12.7, 12.9, 12.4 → 12.5, 11.4, 12.0 | 147, 146, 150 → 154, 152, 157 |

A warm fork costs the same. Its warm-up is about 10% longer, with as many
compilations: larger bodies wait longer for the optimizing tier. The
request over many pages warms up about 6% faster and ends no faster,
although it makes far fewer transfers between regions. So transfers were
not what limits a warm lap over the page tables.

### Short strings in a shell loop

The shell's string routines move eight bytes at a time into one half of
an XMM register. Generated code checks those eight bytes and leaves the
other half intact. A word, vector or string that crosses a page boundary
can use both grants if the second backing address immediately follows
the first fragment. Both checks precede every store.

REP MOVS and STOS can spend the available credit in either direction
for up to 4 KiB per operand. If the count exceeds that credit, RCX keeps
the remaining count and the same REP resumes on the next grant. Only
the last element retires the instruction. For MOVS, the distance between
backing pointers detects when stores feed later loads, even through a
virtual alias. A gap of at least one element lets each copy reuse the
seed and all bytes produced so far. A smaller gap requires one load
followed by one store per element, in guest order.

To compare two builds, use the same kernel and Debian base layer.
The second command compares generated code with scalar execution
and counts calls to the owner separately from timing.

```sh
node linux/test/os-bench.mjs compiler.wasm "$kernel" "$build/images/core" 9 shell "$before"
SODS_WASM=compiler.wasm node test/coverage/system.ts strings
```

### The kernel's own configuration

What limits a warm lap over the page tables is its number of guest
instructions. A page of a fork with its exit took 393 instructions and
0.47 µs, about 1.2 ns each, with a flat profile. A proof cannot remove
instructions that write a different counter for every page. The kernel can.
`kernel.sh` now builds with `-O2` instead of `-Os` and lets anonymous
memory use folios of 16 to 64 KiB. One fault, one reference count and one
unmap then serve up to 16 pages.

Both columns use the same compiler, five runs per operation, median
microseconds, in processes that ran old, new, new, old. No branch hints, so
they do not compare with the table above:

| Operation | Instructions | Time before | Time after |
|---|---:|---:|---:|
| getppid | 201 → 195 | 0.31, 0.73 | 0.27, 0.30 |
| 64-byte read | 375 → 328 | 0.54, 0.61 | 0.44, 0.45 |
| 64-byte write | 332 → 283 | 1.09, 0.51 | 0.57, 1.13 |
| pipe write and read | 1,689 → 1,433 | 4.8, 5.5 | 6.4, 4.6 |
| pipe round trip | 6,164 → 5,389 | 29, 27 | 20, 22 |
| fork, exit, wait | 137,851 → 101,382 | 1,024, 1,107 | 852, 959 |
| fork, exit of 64 processes, per page | 25,892 → 7,587 | 34, 35 | 12, 14 |
| fork, exec, wait | 611,615 → 525,516 | 6,878, 8,241 | 6,344, 6,903 |
| open and close | 5,370 → 4,835 | 28.7, 29.8 | 13.9, 14.7 |
| stat | 2,474 → 2,247 | 6.7, 9.9 | 6.2, 6.0 |
| first touch | 2,906 → 871 | 6.9, 10.0 | 2.6, 2.2 |
| mmap and munmap | 8,021 → 6,741 | 32.0, 33.5 | 19.3, 19.3 |

The write and the pipe are within the noise. Boot retires 17.4 instead of
22.0 million units.

Folios are not free. An exec alone in its machine takes 4.8 ms with `-O2`
and folios off, 5.2 ms with them and 5.7 ms before, since a short program
clears pages it never touches. A first touch takes 5.9–6.1, 1.8–1.9 and
6.9 µs in the same order. Folios stopping at 32 KiB cost an exec about the same. Guest
memory pays about 2 MB for the larger kernel. The Python images still run
in 24 MiB. A machine can turn folios off with `thp_anon=16K-64K:never` on
its command line.

### Returning to the checkpoint

A request ends by restoring the frames it wrote. The engine used to copy
each of them again at its first write in every request. The copy does not
change, so it is now kept (`rollback_kept` in the proof), and frames that
were zero need none. A request with 4,000 first touches went from 26.6 and
30.1 to 19.0 and 23.1 ms, and its saved machine from 99.2 to 84.7 MB.

### Starts that every request visits a little

A warm `exec` still ran 19,255 of its 487,435 instructions one at a time.
They began at thousands of places, each visited about once per exec. A
review only took a start after 4,096 visits, and from request 32 on it even
held back what it had just taken. It now takes every start that all
requests together visited 512 times. Work that begins late counts its own
requests: an `exec` that followed 80 other requests used to find its next
review at request 128.

Both compilers ran in one process and alternated after every request, after
130 requests of warm-up. Each cell is the median of 25 differences between
a long and a short request, once with each compiler first, for **one**
operation. No branch hints:

| Operation | Run one at a time | Time before | Time after |
|---|---:|---:|---:|
| fork, exec, wait | 19,255 → 479 instructions | 7.1, 6.7 ms | 5.6, 6.0 ms |
| fork, exit, wait | 496 → 108 instructions | 0.68, 0.75 ms | 0.63, 0.81 ms |
| A request that runs one short program | | 10.4, 9.0 ms | 7.6, 5.8 ms |

The fork is within the noise, and so are stat, open, pipe and getppid. The
price is a longer warm-up. The short program needs 868 instead of 121
translations. 128 requests of it take 2.5 and 2.7 s in all instead of 1.4
and 1.9, and 512 take 4.4 and 4.7 instead of 4.4 and 5.6. So the
rule pays after a few hundred requests, or in a saved machine that has
served them. Taking a start after 64 visits warmed up more slowly still and
ended no faster.

V8's baseline tier is not what limits a warm machine. It had 3% of the
samples in a fork and 7% in an exec. An exec took 4.9 to 5.1 ms with the
default, a tiering budget 10 and 130 times smaller, static tiering and no
baseline tier at all.

Two changes to the generated code made it shorter but not faster, and were
dropped: a link function without calls, which needs no stack frame and has
115 instead of 295 machine instructions, and shared page pointers whose
offset is part of the store. With both, stat took 6.8 instead of 6.0 µs,
open 15.8 instead of 16.4 and pipe 4.4 instead of 4.3, all within the
noise. Nearly a third of the time in that link function was one load that
misses the cache.

### Proofs and warm-up

The kernel gains nothing from the proofs of nests, calls and vectors
either, since its loops are short, and they must not cost it anything.
A first version did: it examined a
loop again on every entry of its region. Boot went from about 570 to
775 ms, a first touch from 8 to 50–75 µs, a fork from 530 to 795 µs
and an exec from 4.0 to 5.0 ms. The rules that
[bound the offers](../test/coverage/README.md#open) removed that.

The counts and shares in the rest of this section were measured on
earlier trees.

What the counts show: a compiled user body runs at about one
nanosecond per instruction (`mix`), and a call that stays inside one
region costs about ten more (`calls`). Kernel code costs about ten
nanoseconds per instruction. Per fork, about 45% of the time is region
code spread over hundreds of kernel functions, no one above 4%. Engine
dispatch between regions takes about 18%, page walks and other memory
owner work about 13%, and compilation, instantiation and garbage
collection about 10%. Page-table scans such as copy_page_range retire
many instructions but little time once compiled. Forcing every region
to the optimizing tier is slower than V8's default tiering, and
forcing the baseline tier is twice as slow, so the tier is no longer
the limit.

Recycled page-table frames were the largest avoidable cost. Each root
load watches the incoming kernel half for execution, and a freed root
kept those watches. pgd_alloc and clear_page then wrote over them, so
every executable entry stopped the bulk transfer and went back through
the interpreter, 640 elements per fork, each also expiring user code.
An upper-half entry read only at the top level of a table that is not
the active root cannot reach any current translation or proof, because
the next load of that root compares its half; such writes now cost
nothing. Interpreter dispatches per fork fell to 36. Transfers whose
translations are cached also skip the page walk unless the destination
page holds an entry of either endpoint's walk.

Exec discarded the code of the dynamic loader and the C library on
every run. The exiting process unmaps them, the next entry fails to
fetch, and the placement and compiled region were both dropped and
re-planned, 18 code pages per exec. Nothing executes at an
address with no execute translation, so a failed fetch there keeps the
placement and the binding while their byte sources stay live; the next
entry fetches again and compares the frame, and a different frame
retires them as before. Region requests per exec fell from 28 to under
one, and dependency checks from 8,838 to 2,959.

```sh
mkdir -p "$build/bench/usr/local/bin"
gcc -O2 -static -o "$build/bench/usr/local/bin/sods-bench" linux/test/bench.c
mkfs.erofs -b4096 -T0 -x-1 -E noinline_data --all-root \
    -U00000000-0000-0000-0000-000000000000 "$build/images/bench.erofs" "$build/bench"
(cd "$build/images" && python3 "$sods/linux/merge.py" ops base.erofs bench.erofs)
node linux/test/os-bench.mjs compiler.wasm "$kernel" "$build/images/ops" 5
```

## Current scope

Binaries extracted from official Debian packages are used without
recompilation. The kernel and PID 1 are specific to this setup.
systemd, interactive terminals, persistence and compatibility with
every package are out of scope. SDK startup inputs total at most
128 MiB. The default RAM is 32 MiB. One request takes at most 256
arguments and 3840 bytes of UTF-8 including terminators. Standard
input, output and error hold 4096 bytes each. One CPU handles one
request at a time.

To compare two Wasm builds in the same browser, use
`compare(before, after, image, rootfs, 12, reverse, minimal)` from
[compare.mjs](test/compare.mjs). Both must provide the same batch ABI.
Each round alternates which side runs first. `reverse` also swaps the
boot order. With `minimal` true it runs /usr/bin/true. Output lists the
before and after builds in that order.
