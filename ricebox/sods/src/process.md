# Process and host contracts

## Exact scope and limits

The implemented profile includes static ELF64 ET_EXEC and self-relocating static
PIE, the integer instructions, x87, MMX, SSE and SSE2, direct and indirect control
flow, initial Linux stack/TLS, bounded anonymous memory and read-only input files.
Unsupported instructions stop; unimplemented syscalls stop explicitly; invalid
uses of supported calls return Linux errors. A program can `fork`, `exec` the static
programs among its files and connect them with pipes: see
[processes](#processes). Threads, memory shared between processes, dynamic linking,
network sockets and code outside the programs' own pages need the full system.

Floating point is computed in software to the last bit where compiled code cannot
be exact: NaNs, denormals, 80-bit operands, the exception flags and every rounding
mode. Compiled code keeps the ordinary double operations and leaves the rest to the
interpreter. The unit tests compare both units with the processor they run on. The
transcendental x87 functions round once from twice the significand, so their last
bit can differ from a processor's.

A normal instruction costs one work unit. Each REP element costs one unit, while
its instruction retires only upon completion. Inspect both `units` and `retired`.
Stop is resumable; the adapter does not itself implement browser Worker termination.

An authorized placement hit reads zero code bytes and decodes nothing.
`placementHits` includes identical live placements reached through
[observed successors](jit/region.rs) in the current grant. Reusing a
rule at a new location reads the exact instruction length and separately acquires
that owner's mapping authorization. A new load currently creates a new owner and
new placement and dependency stores. Owned Images additionally share immutable
content knowledge and compiled preparations as described below.

Physical invalidation is output-sensitive in touched bytes and live memberships.
Executable dependency validation currently checks a region's captured guards on
its first entry after the index changes. It is not yet an output-sensitive module
subscription graph. Data access uses a page map, not a claimed constant-time TLB.
Region selection has fixed bounds and a sustained-use heuristic, not an optimality
or all-workloads speed theorem. No batch-compilation scheduler is assumed.

`work()` reports actual preparation, execution and region-build counts. `entry(pc)`
reports an artifact identity and publication generation; splitting a block view
must not change either. Work bounds and native-output agreement do not establish
end-to-end shell latency. That requires complete matching stock workloads.

`mmap` accepts `MAP_ANONYMOUS`, private or shared: no other process exists to
share with. It also maps a declared file with `MAP_PRIVATE`, up to the end of
the page that holds its last byte. `MAP_FIXED`, `MAP_FIXED_NOREPLACE` and the
flags without a visible effect (`MAP_STACK`, `MAP_NORESERVE`, `MAP_POPULATE`,
`MAP_NONBLOCK`, `MAP_DENYWRITE`, `MAP_EXECUTABLE`) are accepted. Other mapping
effects are explicitly unsupported, not silently discarded. `AT_EMPTY_PATH` resolves `AT_FDCWD` to the current
directory; ordinary descriptor arguments still select their own open input.

Input files have explicit virtual metadata: device 1, process-local stable inode,
owner/group defaulting to 65534, epoch timestamps, and an explicit size or the
length of owned input bytes. Standard
streams are nonterminal byte streams. These fields are not copied from host files.

## Owned program images

[The SDK](sdk/index.ts) exposes `createImageCompiler(compilerBytes)`, a synchronous returned
`translate(elf)`, and `runImage(image, write, options)`. Translation produces an
independent Wasm root containing the same Rust CPU and its owned input image.
Changing the caller's ELF after translation cannot change that image.
`image.module()` compiles the root once; each run creates separate process
memory. `runImage` also accepts the raw Wasm bytes or an already compiled root.

A direct Wasm consumer supplies only `io.write(fd, pointer, length) -> i32`.
The root exports `memory`, `lengths` (the address of 256 u32 byte lengths),
`strings(size)`, and `run(argc, envc, size, randomLo, randomHi)`. Strings include
one trailing zero each; lengths exclude those terminators. The two random
words supply exactly the 16 bytes used by AT_RANDOM. A direct call is
synchronous; its final register snapshots are `g0` through `g15` and `rflags`.
A direct raw `run` enters its own linked functions and continues in the same
resident CPU at effect boundaries. The JavaScript process adapter can compile
and install requested Tier-1 regions; neither entry uses a second CPU or a
fallback engine.
The optional clock is an explicitly installed I/O binding; an unbound root
does not invent a time sample. Ordinary JavaScript launches use Web Crypto
for fresh entropy and cache the image's compiled module.

The static process clock accepts `clock_gettime(CLOCK_REALTIME, destination)`
with Linux's signed 32-bit clock ID. Each request samples the current owner's
synchronous `realtimeMilliseconds` provider once (default `Date.now`). The
provider must return a safe-integer Number of UTC milliseconds; the Rust engine
normalizes signed seconds and nonnegative nanoseconds, including dates before
1970. Backward wall-clock adjustments are retained. The monotonic clocks use the
host's monotonic source, and `clock_getres` reports the millisecond both promise.
`nanosleep` and `clock_nanosleep` wait on the same clocks. CPU time is not measured:
`times` and `getrusage` report zero. A raw root still instantiates with only `io.write`; reaching
an unbound clock request traps rather than fabricating a timestamp.

The 16-byte timespec uses one checked copy in a writable page. At a page seam,
the already permitted byte prefix is committed before an inaccessible page
returns `EFAULT`; two adjacent writable mappings accept the whole record.
This is the declared, independently compared Linux copy-out behavior, not a
claim about every kernel's partial-copy granularity. CPU operands and saved-ID
words keep their existing complete-operand rules. Externally owned processes
continue to deliver their syscalls to their OS owner, not to this clock service.

Run `make check` for the native differential witness exercising owned images,
raw roots, and compiled roots. Static PIE accepts a page-aligned `loadBias`.
`userspace.mjs` exposes the external process boundary: `openUserspace` accepts
compiler bytes or their compiled Module, and `startUserspace` returns the next
syscall or requested compilation. A syscall owns checked `copyIn`/`copyOut`
and prefix operations until its one-shot `resume` or `exit`; old views expire
on consumption. The CPU does not perform the external process owner's syscalls.
The externally owned mapped-space entry is described below. The low-level
engine check remains the finite-budget entry;
the direct raw `run` is not a cooperative Worker Stop API.

The build appends one `sods.engine` custom section containing the same build's
unwrapped resident bytes. This allows an already compiled compiler Module to
produce the same independent root as the byte-input route. The payload never
contains itself, is generated rather than checked in, and is removed from
program roots. Wasm compilation and guest execution still use one resident CPU.
An arbitrary Module without this declared transport is not an admitted compiler.


### Owned input namespace

`translate(elf, {files})` embeds the declared namespace in the independent Wasm
image. Every entry has an absolute canonical `path`. An entry with `bytes` or
`size` is a regular file; otherwise it is a directory. Declare parent directories
before children. `mode` contains permission bits (default 0644 for files, 0755
for directories); `uid` and `gid` default to 65534. The standalone grant admits
at most 1024 additional entries, 64 KiB of UTF-8 pathname bytes including `/`, `/dev`
and `/dev/tty`, and 32 MiB of supplied content across all files. Name accounting
counts each complete canonical pathname once, without internal terminators or
duplicating its parent prefixes. Metadata-only `size` is not content and does not
spend that content bound. A metadata-only regular file can be statted but cannot
be opened; a file with `bytes: new Uint8Array()` is a genuinely granted empty file.
Mutating the caller's inputs after translation cannot change an image or process.
A file with `program: true` is another name of the program itself.

Guest pathname lookup separately accepts components of at most 255 bytes and
requires a NUL within 4096 bytes. These are byte limits, not Unicode character
counts. Traverse, missing-parent and non-directory errors retain their ordering.
`openUserspace` refuses standalone `files`, even an empty list: its external OS
owns namespace and descriptor services. No host pathname is consulted.

A directory with `complete: true` can be listed, and proves that undeclared children are absent;
otherwise an undeclared path is explicitly outside the admitted namespace.
The fixed `/`, `/dev`, `/dev/tty`, `/dev/null` and `/dev/zero` are virtual, not host
discovery. An entry for `/` describes the root, for example as `complete`.
Owned processes have no controlling terminal: opening `/dev/tty` returns ENXIO
without a descriptor, including read/write or nonblocking opens. This is the
headless process contract, not support for terminal sessions or other device
operations. Each process has its own descriptors and offsets. The root and `/dev` are open for declarations; an undeclared device is
outside this profile, not an invented ENOENT. The standalone root needs no host filesystem import.
`sendfile` additionally supports a declared readable regular file to an already
bound stdout/stderr stream with a NULL offset. It first checks the readable
input descriptor and the original nonnegative signed count/position range,
then caps the offer and checks the output descriptor. It borrows only the
available immutable bytes and advances the shared
input offset only by the accepted prefix. EOF, zero acceptance and negative
transport results never advance it. Explicit offset pointers and other source
kinds remain unsupported; there is no host descriptor, forced fallback, or
allocation proportional to the requested count. These are the admitted
[Linux sendfile semantics](https://man7.org/linux/man-pages/man2/sendfile.2.html),
not a claim of a complete sendfile implementation.



## Externally owned mapped processes

`openMapped(compilerBytesOrModule)` returns a synchronous CPU entry. The caller
supplies a `MappedSpace` and `{entry, stack, budget}`. The same Rust decoder,
execution engine and region compiler run the guest. The OS owns all guest data;
there is no whole-memory copy into a second process image.

Code bytes come only from `find(pc, generation).window(generation, pc, max)`.
The decoder asks for the next byte only when needed. A text-grant identity must
continue to denote exactly the same immutable executable bytes at those addresses.
A changed executable mapping needs a new grant identity. An unrelated generation
change rechecks captured grants before reuse, not every byte of the address space.
Reuse hints are not authority. Data accesses instead use the owner's `permits`
and `beginRead`/`beginWrite` contracts, independently of code generations. Multiple
memory actions are preflighted before the first effect; ordinary scalar transfers
copy only the requested width. The adapter obtains a fresh memory-buffer view
following `begin*`, including after a materializing memory grow.

A normal instruction spends one work unit; each REP element spends one unit and
the instruction retires only on completion. The default finite budget is 8192.
A `timeslice` exposes a copied context and one-shot resume/enter/discard. A syscall
exposes a copied post-syscall context with a caller-supplied result and checked
memory operations. `enter` validates the current executable grant; neither a
context snapshot nor a reuse hint grants code access. `need-code.prepare()`
consumes a parked compilation request and returns a `code-ready` receipt with
the same PC and paid units. Native compilation does not install a binding or
execute a guest instruction. Only `ready.run(grant)` may bind the exact reply
and give the CPU a new positive u32 grant. The execute generation and the
embedding's owner check must still hold. A direct caller can use
`need-code.resume()` to perform the same two operations with its configured
budget. Discarding an unconsumed request or ready receipt never reports guest
exit. While native compilation is outstanding, the caller retains the process
until that turn ends. Synchronous owner callbacks must not reenter the CPU;
a thrown callback is not a resumable Stop. Discard that process after a host
exception.

Current mapped limits are explicit: executable addresses must remain in the
entry's aligned 4-GiB window (excluding its final byte), although PCs and data
addresses remain 64-bit values. A maximum of 65,535 distinct grant/page identities
is admitted per process. External faults are reported at the failing operation's
start address, not a claimed full-system x86 exception model. The timestamp-counter
callback and nonzero cross-owner `cacheBytes` are not yet admitted. There is no
cross-owner retained code cache; its retention fields are zero. Cache statistics
count actual region successful compilations, bindings, instances and grant
rechecks, not a decoder call disguised as a Wasm compilation. These limits are
not completion of the full userspace, full-system or cross-owner reuse contracts.

## Output tickets

The normal synchronous output callback needs no shared memory. An embedder that
blocks a Worker for a host write can use `writeTicket` from `sods/write-ticket`.
Allocate one fixed eight-byte shared cell per offer. Reconstructing that cell at
the host permits one signed-32-bit `reply` or cancellation to settle it; later
settlements return false. `wait()` returns the reply, or throws `AbortError` on
cancellation. Cancellation is not guest errno, process exit or Worker retirement.
Wait for actual unwinding and physical Worker termination before reusing its
external resources. Never reset or recycle a ticket for another offer. Shared
memory/Atomics and browser cross-origin isolation are required only for this
optional transport, not for ordinary `run`.

A synchronous write callback must return an integer in the signed-32-bit range.
Any negative value is returned to the guest with exact sign extension and no
accepted bytes. A noninteger or wrong return type throws `TypeError`; an integer
outside signed-32-bit range or larger than the offer throws `RangeError`, before
Wasm conversion. A thrown callback error propagates.
Such an exception unwinds the run; it is not a resumable guest Stop.
Standalone descriptor 0 is a readable stream description, but has no input
transport. Reading that unbound stream refuses explicitly rather than inventing
EOF. An explicitly declared file duplicated onto descriptor 0 is still readable,
and the external userspace OS continues to own its independent input service.

On Linux with GNU as/ld, Node and Chromium, run the bounded transport checks with:

```sh
make transport-check CHROMIUM=/usr/bin/chromium
```

This runs genuine blocked writes in source and fresh offline installed Node and
isolated Chromium Workers. One case cancels the first offer; another commits
five bytes, observes the guest's actual eleven-byte suffix, then cancels it.
Both wait for the old Worker to retire before sending a late reply to its old
handle and completing a new owner with five, eleven and three accepted bytes.
Cancellation and acknowledgements never stand in for an observed Worker exit.
The broader `make browser-check` also exercises compilation scheduling and
fragment budgets; passing this bounded I/O gate does not establish that separate
browser gate, browser UI Stop or interactive signal delivery.

## Direct process control and memory-stack instructions

An independently instantiated root exports `run`, `resume`, `address`, and its
architectural stop observations `g0` through `g15` and `rflags`. Wasm
global *indices* are not an API. `Image.connect(root.exports)` attaches transport
to that exact existing CPU and memory. It returns an async resume function; no
second process is created. Direct `run` starts once. A genuinely prepared cold
entry returns `-2`; the connected resume compiles that nonempty unit, validates
its dependencies for the same owner, and continues that owner's current PC.
Each suspended request is consumed once. A fault traps after recording state.
The convenience `run(image, write)` manages this process lifetime itself.

Before a raw root can use the Image's shared preparation, `connect` checks its
placement and execution/record/binding contract, then compares its complete
immutable program input (compact ELF and declared file namespace) in 4 KiB
windows. The first mismatch rejects the connection before a reader, table slot
or work record is attached. This checks the issuing *artifact*, not the identity
of a JavaScript wrapper: independently translated byte-identical inputs with
the same placement and compatible contract are equivalent. With `run(image)`
the module is already known at instantiation; it does not repeat this comparison.

Roots without this evidence cannot join a newer Image's shared preparation.
They remain usable as standalone bytes or with their own matching adapter.


The static-process profile admits 64-bit memory PUSH and POP, not their 16-bit
or address-size-overridden forms. This is a supported-profile boundary, not a
claim that those encodings are invalid x86. Refusal happens only when reached;
the resident core's broader instruction tests remain separate. LOCK memory-stack
forms are not admitted. PUSH snapshots its source at the old RSP; POP computes
its explicit destination using the advanced RSP. FS applies to the explicit
operand, not the implicit stack. RSP and flags commit only after the complete
word operation succeeds. Source failure never probes the destination. Resident
and generated memory-stack execution call the same word-transfer primitive;
the mapping rule does not depend on whether a cold request occurred.

A supplied `address` callback is the real full-word lookup contract. It must
resolve through this owner's `address(virtualAddress, width, permission)` and
return that result. Permissions use ELF PF_R=4 and PF_W=2. The same authoritative
map supplies a one-use lookup receipt; successful execution consumes its frame
slices without another page lookup. The full width must fit one logical mapping,
including all crossed pages and their current permissions. Adjacent PT_LOADs do
not become one mapping merely because their permissions or backing are adjacent.
Synchronous callbacks may observe the requested lookup, but must not re-enter
execution or mutate the owner. A host exception terminates that instance's use.

Consecutive mapped pages have truly contiguous owned backing, so crossing a page
inside one PT_LOAD is an ordinary pointer span, not a fabricated address. Frame
identities and invalidation remain per page. Holes in the guest address space do
not allocate RAM. Loading copies PT_LOAD payload directly into final zeroed
frames, with no temporary page buffers or second whole-page copy. The allocation
owner releases each backing once; exported address views are weak and do not
keep retired owners alive. Admission diagnostics report the removed internal
composition/copy operations as zero rather than preserving historical counts.


### Dynamic mapping identity and backing lifetime

Anonymous `mmap` creates one logical reservation per successful call. `brk`
extends or shrinks one heap reservation; an unrelated `MAP_FIXED` replacement
gets a different identity even when adjacent pages have equal permissions.
`munmap` removes page membership and execute subscriptions, while `mprotect`
changes the current page permission without erasing its reservation. A missing
or replaced interior page cannot bridge two remaining pieces into an authorized
word span. A heap re-extension zeroes the remapped pages, preserving retained
bytes. This same policy applies to resident and generated memory-stack operations.

The page table indexes the union of occupied pages as maximal
half-open intervals by exclusive end. One successor search tests
intersection or full coverage in O(log(1+M)) for M occupied intervals.
On a collision, mmap rounds the end of the conflict up to the original
candidate grid. The search costs O(log(1+M) + k) for k encountered
intervals. Releasing a sparse range skips holes. Each removed page
still owes its frame release and invalidation.

Three more interval sets represent read, write and execute permission.
The minimum containing end among required bits is the first denied page.
A presence-only query uses occupancy. A check or prefix needs O(log(2+B))
work for B permission and occupancy boundaries, independent of backing
fragmentation. A failing check still distinguishes absence from denial.

After checking coverage, mprotect replaces each permission over the
entire interval. Removing b boundaries costs O((1+b) log(2+B)). Each
edit creates at most two new boundaries per bit, so the boundary work
is amortized logarithmic. The owner also revokes any live mapping
subscriptions, including on a same-rights edit. Consecutive mapping
IDs use one ordered seek per backing run plus one per observed ID.
With no subscriptions the owner advances the epochs of all pages at
once. Fragmented backing can still require one visit per explicit row
while subscriptions remain. Revocation itself pays for actual removals.

Each mapping retains its logical memberships. New anonymous runs of consecutive fresh frames share the
same affine representation as ELF loads and the stack. Materializing
a changed page preserves its original identities until replacement.
A read or ticket covering R such runs uses O(R log(2+D)) directory
work for D directory records including permission boundaries. Each run checks its permissions and exact
logical byte limits. Shared ELF pages retain the bounded list of
segment memberships. Initializing physical frame records and copying
payload remain separate costs.

A reservation's contiguous backing is separate from its logical identity and
current permissions. Heap growth may move that allocation. Before resizing, the
engine clears any one-use lookup receipt and unpublishes the old base; after
initialization it publishes the new base through a shared cell. Generated code
retains virtual addresses and calls the same memory imports, not cached physical
pointers. Callers must likewise reacquire `address` results after execution or
mapping changes; a previously returned pointer is not a permission token.

Fully unreferenced anonymous runs are indexed by size for reuse. If no free run
is large enough, a free run grows instead of accumulating all prior sizes.
Frame slots use non-wrapping generations; a retained alias prevents its run from
being reused. Heap storage stays reserved for that owner and reuses its high-water
capacity on shrink/growth. These are allocator ownership rules, not an assertion
that each `munmap` immediately returns physical bytes to the host allocator.
The owner frees each allocation once at destruction.


## Processes

[processes.rs](exec/processes.rs) keeps the processes of a run in one engine. The
running one owns the processor and the memory; a switch exchanges both with those of
the next one. A process runs until it waits, ends or has used 4 Mi units. The first
process has pid 1 and its end ends the run. One killed by a signal gives 128 plus its
number, as in a shell. When every process waits for time, `run` returns to the host.

- `fork`, `vfork` and `clone` without shared state copy all written memory at once.
  `vfork` lends the parent's memory. At most 64 processes exist.
- `execve` starts any executable static ELF among the declared files, the program itself
  under each name with `program: true` or `/proc/self/exe`, and `#!` scripts for them.
  It stops explicitly for a dynamic ELF.
- [programs.rs](exec/programs.rs) gives each program addresses of its own at the start,
  and their read-only pages stay mapped in every process. A new image needs only new
  writable pages, and a translation serves every process that runs the program. This
  needs a static PIE or distinct addresses. A program linked to addresses that another
  one has replaces the whole memory, and each switch of processes then drops all
  translations. The same happens when processes change their code pages.
- Signals reach handlers in an x86-64 signal frame, with `SA_SIGINFO`, `SA_RESTART`,
  `SA_ONSTACK`, `SA_NODEFER`, `SA_RESETHAND`, masks, `sigsuspend`, `pause` and `alarm`.
  A fault, a division error and an invalid instruction are signals too; without a
  handler in the first process they stop the run and name the fault. Job control
  stops are outside this profile.
- `wait4` and `waitid` select children by pid, process group or all children.
  `waitid` supports `WEXITED`, optionally with `WNOHANG` and `WNOWAIT`.
  A null information pointer still permits reaping a child. An orphan
  belongs to the first process.
- The launch's 16 bytes are `AT_RANDOM` of the first image and the key of one ChaCha20
  stream, from which `getrandom` and the images of `exec` take theirs. The key is
  replaced before output leaves. A program that reveals its own `AT_RANDOM` reveals the
  stream too, so draw long-lived secrets from the host.

Milliseconds per lap of a shell loop, from the difference of 300 and 1000 laps, or 200
and 700 for Bash. BusyBox and Bash are static PIE, and the external program is BusyBox:

| Lap | BusyBox | Bash |
|---|---:|---:|
| Empty | 0.40 | 0.80 |
| `$(...)` of a builtin | 0.90 | 2.71 |
| Pipe of two builtins | 1.08 | |
| External program | 0.86 | 1.86 |

[processes.test.mjs](../test/processes.test.mjs) runs one C program with all of this on
Linux and here and compares every line.

## Isolated process descriptors

Each owned process has exactly 64 descriptor slots, allocated from a free-bit
mask without scanning the table. A descriptor owns `FD_CLOEXEC`; duplicates share
the open description and offset, not that flag. The fixed standard streams are
one-way pipes, independent of host descriptor numbers and terminal state.
Pipes hold 64 KiB; a write of up to 4096 bytes is never split. Supported `fcntl`
operations are `F_DUPFD`, `F_DUPFD_CLOEXEC`, `F_GETFD`,
`F_SETFD`, `F_GETFL`, `F_SETFL` for `O_APPEND` and `O_NONBLOCK`, and
`F_GETPIPE_SZ`. Supported `ioctl` requests are `FIOCLEX`, `FIONCLEX`, `FIONBIO`
and `FIONREAD`; the last one stops on standalone stdin, which has no provider.
A terminal, socket or device request returns ENOTTY on a valid descriptor
without reading the supplied pointer. Unprovided controls, and the requests of
file systems and pipes, stop explicitly after validating the descriptor.
`socket` returns EAFNOSUPPORT, as in a kernel without protocol families.

Opening a name with a full descriptor table returns EMFILE before pathname
access. The no-controlling-terminal contract is independent of slots 0–2.
O_PATH is outside this profile. The UID, GID, effective and saved IDs are always
65534, matching the four entry auxiliary-vector tags. Three saved-ID output
words are authorized and committed separately, in argument order; each word
is all-or-nothing, including a page seam. An ordinary `/dev/tty\0` path uses one
nine-byte read authorization and reads only through its NUL; page seams advance
by accepted prefixes without touching the next page after a terminating NUL.


### File payload initialization and compiled-byte ownership

Each nonempty `PT_LOAD` payload is copied through one checked writable slice of
its owning contiguous allocation. The loader walks ordered segments and mapped
runs once; payload copying does not perform another page lookup for each page.
Mapped holes still allocate nothing, separate logical mapping bounds remain
separate, and the initial zeroed allocation supplies BSS and page padding.
The test-only linker-map observer records the actual initializer calls and their
widths. Byte totals alone are not used to establish this operation count.

A pending request borrows generated Wasm only during submission. Receipt
export runs first because it may grow memory. The native compiler consumes
or snapshots the input before returning. No completion reads the borrowed
view. A process with no learning cache can construct a module of at most
64 KiB in the submitting turn. This blocks the calling thread for that
single construction. Shared preparation and larger bodies keep the
asynchronous [WebAssembly.compile](https://www.w3.org/TR/wasm-js-api/#dom-webassembly-compile)
interface. Completion, cancellation and binding still occur separately.

For private submissions the existing [directory](cache/module_bytes.rs)
compares all generated bytes before returning a module id. A private
[queue](sdk/learning.ts) holds up to 512 ids in insertion order, subject to
the directory's 16 MiB limit. Removing an id leaves live instances alone.
The directory stores its own bytes and a miss submits the original view.
A compiler without a directory can still submit a private request. A load
or discard drops this owner's queue. Image receipts keep their own lifetime.

Reusing a module still requires a fresh instance and an owner-local slot.
A stale request cannot install that slot. Rust checks the captured code
and mapping dependencies again at publication. The work counters distinguish
resident emission (`regionBuilds`, `regionBytes`), native compilation
(`resources().compilations`) and successful binding (`regionBindings`).

Public `Image.bytes` and `pendingModule()` results, and Image-owned learning
receipts, remain owned snapshots. Memory growth or transport-input reuse after
the native compile call cannot change the submitted module. Test witnesses check
that boundary with actual compilation, generated guest retirement, and warm reuse.

## Synchronous execution

Raw Wasm `run` and the synchronous external process driver use up to
`0xffff_ffff` units per grant. Syscalls, faults, compilation and exit keep
their usual stops. Raw i32 residuals represent unsigned u32 values, so
JavaScript observers use `left >>> 0`. The mapped default of 8,192 units
and explicit low-level budgets retain their own contracts.

## When a process is translated

For its first 262,144 units a process translates each start on arrival, since
start-up code rarely comes back. After that a start has to return before it is
grouped into a region, and regions link to each other without the dispatcher in
between, as in the full system. A region whose links keep missing their target
is planned again from its newer observations.

## Cooperative asynchronous execution

`runImage` and `createElfRunner` retain one owner and CPU across finite work grants.
The SDK starts with the admitted entry size. The next ordinary grant grows
by at most twice the work just charged. Below the default 8,192-unit sample
this growth bound protects startup from noisy clock measurements. For
larger grants the SDK estimates throughput from elapsed dispatch time.
A compilation delay can trigger a host turn. After that turn the CPU
resumes the unspent grant. A checked register interval may supply a single grant through its
first proved observation. This excludes memory and I/O. Its speed does
not affect the next ordinary estimate. An explicit budget still bounds
every call, including calls that begin inside a repeated instruction run.
A completed
output always gets a task turn, even when it exactly exhausts a grant. The host
turn target is 4 ms of monotonic elapsed time, not a hard real-time bound: one
synchronous dispatch, syscall or host callback can overrun it. A task turn
admits queued Worker and MessagePort events; a resolved Promise alone does not.
Output remains synchronous: the callback result, x86 syscall registers,
next PC, and one instruction retirement are committed before the task turn. A
thrown output callback still aborts that invocation. Each run owns and closes its
scheduler channel; it neither handles another owner's messages nor pretends a
Worker has physically retired. The raw Wasm `run` and low-level `sods_run` remain
synchronous. `sods_run_cooperative` uses the same CPU and can return at the stated
I/O boundary; it does not perform task scheduling inside Wasm.
