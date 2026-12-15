# Sods

A Rust-owned x86-64 execution engine for WebAssembly. A bounded direct graph
and resident effect handlers share one CPU. Hosted processes can specialize a loop
and owned processes can also compile prefixes at selected indirect entries.
Sustained observed paths may be compiled into immutable
Wasm regions; there is no module compilation per new instruction address.

## Build and run

Install the pinned Rust toolchain and `wasm32-unknown-unknown` target, Node.js,
GNU make and GNU binutils. The locked build then needs no network:

```
make -C ricebox/sods compiler package     # one resident compiler for source and npm
make -C ricebox/sods package-check         # ordinary installed consumer
make -C ricebox/sods package-acknowledged  # optional local acknowledged output
make -C ricebox/sods check-runtime         # Rust and engine acceptance tests
```

The default archive contains the regular compiler and its public JS. The optional
archive retains that compiler and adds an acknowledged-output export and a
separate feature compiler. To inspect the source package with `npm pack`, run
`make -C ricebox/sods compiler` first; the compiler is generated, not checked in.

`BUILD=/absolute/output/path` selects an independent build directory. Source and
output paths may contain spaces. `check-runtime` runs Rust tests and actual Wasm execution
against independently assembled GNU/Linux programs and expected state prefixes.
The `test/runtime/wasm.test.mjs` gate loads the ELF, engine, integer, vector, Linux
and region suites. `test/runtime/support.mjs` only assembles native witnesses and carries
bytes; it contains no guest implementation. Rust tests separately exercise memory
maps, preparation ownership and allocation bounds.

For a declared-profile static ELF, run the same built resident module from Node:

```js
import { readFile } from "node:fs/promises";
import { open, instantiate } from "./src/engine.mjs";
const module = await open(await readFile("compiler.wasm"));
const guest = instantiate(module, (fd, bytes) => {
  (fd === 1 ? process.stdout : process.stderr).write(bytes);
  return bytes.length;
});
guest.load(await readFile("program.elf"), { argv: ["program"] });
for (;;) {
  const stop = guest.run(8192);
  if (stop.code === 6) { await guest.compilePending(); continue; }
  if (stop.code === 0) continue;
  if (stop.code !== 1) throw new Error(`guest stopped: ${stop.code} at ${stop.pc}`);
  process.exitCode = stop.exit;
  break;
}
```

The JavaScript adapter exports `open(bytes)` and `instantiate(module, write)`.
An instance accepts `load(elf, {argv, env, random})`, optional read-only `grant`
entries and `run(u32_budget)`. Output is transported by `write(fd, bytes)`. The
resident module imports only byte output; physical time is an optional typed table binding. The synchronous `write`
callback must not reenter its guest instance. If the callback throws, or returns
an invalid result, discard that instance and instantiate a fresh one; execution
state after a host exception is not a resumable Stop. Guest instruction,
address, syscall and retirement semantics are Rust, not JavaScript.

`run` returns Budget (0), Exit (1), memory Fault (2), unsupported instruction (3),
instruction-length limit (4), capacity limit (5), compilation request (6), general
protection (8) or divide error (9). A request is serviced by
`await instance.compilePending()`, then execution resumes. Every asynchronous
completion is checked against its one-shot request and captured dependencies.
A failure to compile is not evidence that an instruction executed.

## Read the implementation

1. `elf.rs` validates the declared executable profile; `runtime.rs` constructs
   initial process state and dispatches finite work budgets.
2. `memory.rs` owns guest frames and mappings. `cache.rs` owns the sparse address
   index and exact physical-byte/mapping subscriptions. The last alias releases
   physical storage; generations prevent a recycled handle becoming live again.
3. `rule.rs` lazily fetches only required code bytes and interns prefix rules.
   `x86.rs` decodes the instruction vocabulary. `cpu.rs` defines integer state
   and flags; `execute.rs` commits one instruction or one REP element.
4. `region.rs` records observed control flow in dense arenas with live reverse
   edges. A basic-block split changes a view, not an executable dependency.
   The ordered block-boundary index splits without relabeling its tail.
   Region building visits a bounded reachable observed subgraph, not the entire
   history. Another valid entry is a symbolic handoff boundary.
5. `tier.rs` emits arithmetic, branches and checked reads as actual Wasm.
   In a closed loop of 64-bit register adds, subtracts and comparisons, the last
   instruction’s operands and result remain in locals. Only a later carry input,
   the conditional branch or an actual exit asks for its flags. INC and DEC
   preserve carry. This specialization has no memory access or undefined flag
   result. Other regions retain instruction-budget checks and their normal guard
   or effect exits. Every return publishes the complete defined status and
   reports the number of instructions actually retired.
   An observed byte-copy-until-zero loop can reuse its source and destination
   page checks across several iterations. Their logical bounds and permissions
   are independent. The loop stops at the first zero, budget boundary or
   fault; a watched write returns to the exact store instruction. Page leases
   last only for the current synchronous call on ordinary, privately owned RAM.
   See `test/runtime/forward-copy.test.mjs` for the precise six instructions and exits.
6. `code.rs` owns request identities, entry slots and immutable executable
   versions. Publication rechecks all source authorizations. Dispatch validates
   a version after dependency changes; CFG view changes do not invalidate it.
   Released function slots are reclaimed by the adapter, including across loads.
7. `linux.rs` and `fs.rs` own the supported userspace contract and explicit input
   files. Open descriptions share offsets across duplicates; descriptor flags
   remain separate. Input replacement does not change an open snapshot. They do
   not perform host path lookup. `abi.rs` and `src/engine.mjs` are
   transport, loading and Wasm compilation boundaries.

## Exact scope and limits

The implemented profile includes static ELF64 ET_EXEC and self-relocating static
PIE, selected integer/vector operations, direct and indirect control flow, initial
Linux stack/TLS, bounded anonymous memory and read-only input files. Instruction
and syscall coverage is incomplete. Unsupported instructions stop; unimplemented
syscalls stop explicitly; invalid uses of supported calls return Linux errors. Dynamic linking,
complete unmodified Bash, Debian boot, consumer integration and release replay
are not yet established by these tests.

A normal instruction costs one work unit. Each REP element costs one unit, while
its instruction retires only upon completion. Inspect both `units` and `retired`.
Stop is resumable; the adapter does not itself implement browser Worker termination.

An authorized placement hit reads zero code bytes and decodes nothing. Reusing a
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

Anonymous mapping accepts `MAP_PRIVATE | MAP_ANONYMOUS`, optional `MAP_FIXED`,
and Linux's no-op `MAP_STACK`. Other mapping effects are explicitly unsupported,
not silently discarded. `AT_EMPTY_PATH` resolves `AT_FDCWD` to the current
directory; ordinary descriptor arguments still select their own open input.

Input files have explicit virtual metadata: device 1, process-local stable inode,
owner/group defaulting to 65534, epoch timestamps, and an explicit size or the
length of owned input bytes. Standard
streams are nonterminal byte streams. These fields are not copied from host files.

## Unmodified shell replay

The separate `stock-check` target requires the named original distribution inputs;
missing or changed inputs fail rather than skip or substitute a host shell:

```
SODS_BASH_ELF=/path/to/bash SODS_BUSYBOX_ELF=/path/to/busybox \
SODS_INPUT_GRANTS=/path/to/grants.json make -C /path/to/sods stock-check
```

The hashes are pinned in `test/runtime/stock.test.mjs`. Each actual native binary and the
Wasm engine receive the same empty environment and new nonce command. The command
writes stdout, temporarily redirects to stderr, restores stdout, then exits 37.
The second run reloads a new owner in the same resident module. This target is
Node acceptance, not browser Worker, complete syscall coverage or Debian boot.

## Owned program images

`src/index.mjs` exposes `open(compilerBytes)`, a synchronous returned
`translate(elf)`, and `run(image, write, options)`. Translation produces an
independent Wasm root containing the same Rust CPU and its owned input image.
Changing the caller's ELF after translation cannot change that image.
`image.module()` compiles the root once; each run creates separate process
memory. `run` also accepts the raw Wasm bytes or an already compiled root.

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
1970. Backward wall-clock adjustments are retained. This is not a monotonic
clock or a nanosecond-resolution source. Other clock IDs are explicitly refused
without sampling. A raw root still instantiates with only `io.write`; reaching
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
at most 13 additional entries, 256 total UTF-8 pathname bytes including the three
built-in names, and 16 KiB of supplied content across all files. Name accounting
counts each complete canonical pathname once, without internal terminators or
duplicating its parent prefixes. Metadata-only `size` is not content and does not
spend that content bound. A metadata-only regular file can be statted but cannot
be opened; a file with `bytes: new Uint8Array()` is a genuinely granted empty file.
Mutating the caller's inputs after translation cannot change an image or process.

Guest pathname lookup separately accepts components of at most 255 bytes and
requires a NUL within 4096 bytes. These are byte limits, not Unicode character
counts. Traverse, missing-parent and non-directory errors retain their ordering.
`openUserspace` refuses standalone `files`, even an empty list: its external OS
owns namespace and descriptor services. No host pathname is consulted.

A directory with `complete: true` proves that undeclared children are absent;
otherwise an undeclared path is explicitly outside the admitted namespace.
The fixed `/`, `/dev`, and `/dev/tty` metadata are virtual, not host discovery.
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
context snapshot nor a reuse hint grants code access. An asynchronous compilation
request is one-shot and is rejected if the execute generation changes before
installation. Synchronous owner callbacks must not reenter the CPU; a thrown
callback is not a resumable Stop. Discard that process after a host exception.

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

## Offline installed package

```
make -C /path/to/sods package-check BUILD=/absolute/output
```

This builds `sods-0.0.1.tgz`, installs it in a fresh unrelated directory using an
empty npm cache and `--offline --ignore-scripts`, and uses only its shipped entry
points. The same independently assembled ELF must match native Linux's exact
stdout, stderr and exit status through owned images, external syscalls and mapped
memory, on both the main thread and an actual Node Worker. The mapped caller also
uses a compiled compiler Module transferred to that Worker. `make check` separately
covers finite contexts, ordinary owner memory growth and live grant revalidation.
This gate does not claim complete Ricebox/WHY integration or Debian boot.


### Output tickets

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

### Initial direct code

After successful ELF admission, the compiler visits up to 4,096 possible
instruction starts, once per PC in the placed image. It interns identical
typed prefixes without merging their PCs. Sequential successors and both
direct branch destinations are queued independently, even inside another
instruction. A missing or unsupported destination does not fault a different
path. Indirect transfers and calls end this graph; dynamic code preparation
still owns their subsequently selected targets.

Each supported register operation, direct branch, LEA or checked read gets
a real Wasm function. Its successors are statically indexed `return_call`
instructions, including back edges. This requires Wasm tail calls. The
independent root embeds these functions directly in its Code section.
`openFixed` builds the same relocatable object and synchronously compiles a
peer Module on its first hosted run; `openDirect` pays for one such Module
per launch with initial code. Each receives its owner's memory, fresh table
range and checked read function, never a JavaScript instruction dispatcher.
Wrapping a compact image relocates existing bodies, without re-decoding or
re-emitting its instructions. The entry packet, staging and table-binding
exports are a private linker interface within a single trusted build. Do
not supply custom packets, cross-build objects or guest-selected slots.
Only the ordinary Image or its complete root bytes are portable here.

An entry checks executable bytes in this owner before granting a direct run.
Ordinary writes, syscalls, precise faults and cold successors leave at the
exact next PC and residual grant. A cycle with a resident-only effect remains
visible as a whole to the observed region builder. The explicit low-level CPU
API still supports stepping an unoptimized reference without opting into these
bindings; the ordinary SDK and bare root enable their own initial code.

### Dynamic compilation work

Hosted static launches can select an actual taken back edge within the first
64 instructions. A linked graph can check the whole register-only lap at
once; the resident observer can use up to two laps. Both arms must be known,
flow forward to the
same decrement, and leave the count register alone until then. The
shortest path through the lap and the remaining taken returns must meet
the ordinary cold-work threshold. This estimate never credits the hot
counter or substitutes for guest state or a permission check. Other
loops retain ordinary measured promotion. Only a positive grant at the
chosen header can request code.
The compiler walks both local arms up to the observed branch, requiring a
separate current executable dependency for each exact PC, even for overlapping
encodings. Repeated launches alone do not trigger compilation of a
forward-only root. The bare synchronous entry and external syscall owners do not opt in.

An owned process may also select a bounded prefix after an indirect CALL/JMP.
An earlier conditional can keep the other arm of a diamond reachable across
an unconditional jump. A zero-displacement jump alone does not authorize the
next placement. Both paths use the ordinary Rust lowering and Wasm backend.
Unreadable or unsupported code inspected during preparation does not fault
until execution actually reaches it. Publication rechecks all dependencies.

A generated exit materializes full guest state. For compatible loop modules,
a grant ending at an interior instruction can retain one owner-local cursor.
The next dispatch must match the exact PC and generation, and all executable
dependencies must still be valid. A ready entry wins over that one-shot hint.
Other cuts use ordinary resident dispatch.

Public work separates `units` (real generated Wasm units), `emitted` (instructions
in those units), `compiled` (successful host Wasm compilations), and `links`
(successful owner-local publication). `requests` counts generated-unit requests;
the owned SDK's `decoded` counts extra preparation decodes, while the
engine's `decoded` includes resident work as well.
Creating an independent root does not increment dynamic units. The same-owner
entry cache avoids duplicate publication for repeated calls. A fresh process of
that same Image can reuse content preparation as described below; current-owner
byte/permission checks and binding remain mandatory. These are work counts, not
latency measurements or completion of the full historical cold-entry profile.


## Preparation lifetime across process owners

An owned Image keeps a private, bounded content cache. Its first process records
canonical decoded rules and source bytes as new rules are learned; exporting a
delta does not rescan old rules. A generated region also supplies its exact
instruction/CFG/exit recipe and real compiled WebAssembly.Module. Neither CPU
state, RAM, mapping handles, function slots nor authorization crosses owners.

An Image can share one parameterized recipe for
several straight-line prefixes of up to three instructions. The Image, adapter
and receiving root must negotiate the same optional template contract. A
reader without it receives no template; ordinary plans stay compatible. The
template fixes the operations, widths and any final condition. The bounded
entry directory and exact rule records supply each PC's operands and exits.
Only the bound owner stages register, address and load values. The generated
Wasm checks the grant before every read and commits the results and next PC;
a failed load leaves that instruction to the ordinary resident path. Each
template counts against the same recipe and byte bounds as a dedicated plan.

A fresh process imports these typed content records once. When it actually
reaches a cached region entry, Rust checks every recorded instruction byte and
execute permission in that process, obtains new dependency handles and requests
an owner-local binding of the same compiled Module. The publication guard remains
mandatory. Matching records do not call the decoder, emitter or WebAssembly
compiler again. Initial record transport and new-owner byte/permission checking
are still work; this is not a claim of zero-cost startup or zero fetches across
owners. Budget and retirement rules are unchanged, including stops inside code.

Records are an internal channel restricted to the same Image and engine build,
not a user-supplied or persistent file format. Their explicit tagged encoding does
not serialize Rust memory layout. Cache misses, capacity refusals or a content or
permission mismatch do not authorize execution. Execution still uses the same
Rust CPU and its current owner's ordinary permission checks. An unvisited page's
cache-validation failure is not prematurely reported as a guest exception.

The Image retains at most 65,536 rule records and 1,024 compiled recipes, with a
16-MiB limit on retained record and generated-Wasm byte lengths. These are source
storage bounds, not a measured V8 native-code memory bound. Cache refusal counts
and real emitted bytes/compilation/binding counts remain separate. Different
Images, including the same PIE at different biases, have separate caches.

Content recipes remain available within a process after successful publication.
Evicting a placement subscription revokes the executable binding, not this
immutable content. A later reached entry rechecks its complete bytes and execute
authority, obtains new subscriptions and binds the retained Module without
regenerating it. Failed content authorization or publication disables that
owner's candidate; it neither changes the shared Image nor causes an immediate
retry loop. A live compiled entry that declines a data guard instead executes the
precise resident operation, without treating that decline as a missing binding.

With the same three pinned stock input paths used by `stock-check`, run
`make stock-image-check` to exercise the public owned-Image interface twice per
shell. Each launch uses fresh RAM and a fresh command nonce. The test compares
native per-stream bytes and exit status, verifies actual compiled-Module reuse,
and separates execution work from generated units and successful VM compilations.
New-owner fetch and permission work is measured, not claimed to be zero.


### Admission and execution measurements

`Image.admission` is an immutable snapshot of the actual loader and CPU used by
that successful `translate` call, before that temporary admission owner is
discarded. It is not read from an unused execution instance. The engine's
`sods_admission_work` export returns an unavailable sentinel after rejection,
not a fabricated zero result.

The snapshot distinguishes the compact input record and original ELF container
sizes, any owned whole-ELF copy (zero on this public entry), actual PT_LOAD
file-payload copies, declared BSS size, and
page/frame initialization and copies. These counters record bytes at the source
operations, not physical memory-bus traffic or elapsed time; a compiler can
optimize redundant stores. Declared BSS is not added to the file-copy count.
The root Wasm's byte length is reported separately. Transport and packaging
copies outside these named operations are not included.

`initialStarts`, `initialFetchedBytes`, `initialDecoded`, `initialEmitted`, and
`initialGeneratedUnits` describe that admission CPU, before code packaging.
They do **not** include the subsequent work in `Image.entry`: successfully
decoded PC starts, bytes fetched, decoder calls after prefix interning,
emitted direct functions, linked edges, encoded body bytes including size
prefixes, and the number of distinct destinations beyond the bound. See
`sods_work(28..33)` for the first six fields on a loaded owner, and indices
34 and 35 for actual entry calls and guest instructions retired in them.
These are not Tier-1 requests. `Image.work` counts dynamic preparation, not
this initial object or V8 compiling the root or a peer Module.

### Necessary source bytes

`translate` asks Rust to validate the fixed ELF header first, then the program
headers. Only after the complete layout and initialized-image budget have passed
does it request the sorted union of nonempty PT_LOAD file ranges. Header and
program-header bytes already received are subtracted from those requests. The
embedding copies each requested contiguous interval once; it neither parses ELF
nor copies holes, trailing sections, or a whole caller-owned container.

`Image.source` is an immutable observation of that transport: `transferred` is
the sum of actual requested intervals, `headers` is the program-header count,
and `ranges` counts merged nonempty load-file intervals. `mapped` counts each
private mapping's initialized file bytes (including duplicate source mappings);
`zero` counts declared BSS. `staged` is the separate 64-byte header plus program-
header storage. `reserved` is the source payload staging allocation, rounded
from `mapped` to 64 KiB, not from the largest original file offset.

The public profile admits at most 32 nonempty load mappings. A per-mapping
initialized payload that alone reaches the 8-MiB initialized-image ceiling is
refused before payload transfer; nonempty image metadata also needs space.
This is not an 8-MiB limit on an ELF's file length, nor a charge on file holes.

The resulting raw Wasm root owns a versioned compact source. The same checked
loader maps it into fresh private guest memory; source aliases never become
shared writable guest pages. Caller mutation or detachment cannot affect later
runs or new code entries. Non-shared Uint8Array views, including Buffer and
subclasses, are read through intrinsic accessors rather than caller-defined
`buffer` or `subarray` hooks. SharedArrayBuffer inputs are not admitted.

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

Each page holds its logical membership, not a copy of a process-wide range list.
Ordinary anonymous pages have one membership. Distinct admitted ELF intervals
may share a page; its bounded membership list preserves each interval's exact
bytes rather than granting padding or joining adjacent intervals. Operand lookup
uses the page index and visits only the pages actually crossed. The current page
index is a BTreeMap, so lookup is logarithmic in resident pages, not a claim of
constant-time data access.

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


## Isolated process descriptors

Each owned process has exactly 64 descriptor slots, allocated from a free-bit
mask without scanning the table. A descriptor owns `FD_CLOEXEC`; duplicates share
the open description and offset, not that flag. The fixed standard streams are
one-way pipes, independent of host descriptor numbers and terminal state.
Supported `fcntl` operations are `F_DUPFD`, `F_DUPFD_CLOEXEC`, `F_GETFD`,
`F_SETFD`, and `F_GETFL`. Unprovided controls stop explicitly after validating the
descriptor. `TIOCGWINSZ` and `TIOCGPGRP` return ENOTTY on a valid stream without
reading the supplied pointer; other ioctl requests are not synthesized.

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

Cold generated Wasm is borrowed from its owner only for the synchronous call to
`WebAssembly.compile`. That native call takes its stable BufferSource snapshot
before asynchronous compilation starts, as specified by the
[WebAssembly JavaScript Interface](https://www.w3.org/TR/wasm-js-api/#dom-webassembly-compile).
Receipt export happens before taking the view, because it may grow memory. No
application-side copy of the generated Wasm is required across the await; pending
request identity and current code dependencies are still checked before binding.
The native compiler's required snapshot is not described as zero-copy.
Public `Image.bytes` and `pendingModule()` results, and Image-owned learning
receipts, remain owned snapshots. Memory growth or transport-input reuse after
the native compile call cannot change the submitted module. Test witnesses check
that boundary with actual compilation, generated guest retirement, and warm reuse.

### Authentic namespace replay

Use the original published [Linux 0.6.5 archive](https://github.com/elysia090/os-length3/releases/download/os-length3-linux-v0.6.5/os-length3-linux-0.6.5-x86_64-ec84d6a4f34359f322726e323e294b03987a19b1aa544563c846ca1a83060ee3.tar.zst)
without modifying its contents. The offline input preparation verifies the whole
archive, the Bash/BusyBox/passwd member digests and modes, and the immediate `/usr`
children before declaring that directory complete. It writes only those three
input files and their fixed guest namespace; it never reads host `/etc/passwd`.
Python 3.11+, zstd, GNU as/ld, Node and native x86-64 Linux are required for this
optional artifact test, not for product execution.

```sh
python3 tools/prepare-inputs.py /path/to/archive.tar.zst /new/input-directory
SODS_INPUT_GRANTS=/new/input-directory/grants.json \
SODS_BUSYBOX_ELF=/new/input-directory/busybox make namespace-check
```

The test creates its native input files beneath a private temporary directory,
then compares exact mode, size, all 74 passwd bytes, EOF and exit 37 with two fresh
Wasm owners. The original BusyBox also reads that same declared file with `cat`,
matching native bytes and exit 0. It also requires unprovided and incomplete names
to refuse explicitly.
`make check` separately covers ordinary native file offsets, shared duplicates,
per-owner isolation, all original path/error assertions, UTF-8 byte limits, and
standalone admission boundaries. A Node pass is not a browser pass.


## Run the original packaged shells

The optional shell gate needs the original Ricebox 0.0.1 `payload/guest`
index and packs, Python 3.12+, zstd, Node and Chromium on Linux/x86-64.
The native oracle needs permission to create private user, mount and PID
namespaces. It does not change the host root or give host paths to the guest.

```sh
make shell-check GUEST=/path/to/Ricebox/payload/guest CHROMIUM=/usr/bin/chromium
```

The gate verifies the original index, compressed packs and exact Bash/BusyBox
members before running them. BusyBox receives an empty namespace; Bash receives
only the authenticated directory metadata and passwd bytes. Both execute the
same fresh-argument command with empty environment: stdout, redirected stderr,
restored stdout and exit 37. Native output is compared per stream; Node and the
real dedicated Chromium Worker also check the stream order.

The unchanged package driver checks source consumers and, in a second run,
the Worker code from a fresh offline npm installation. A separate Node witness
imports that installed package and checks two fresh owners per Image. The
compiler and every shipped module must match the built artifact. The public
entry and its relative JS bridge modules are all in `src/`; there is no
browser-only bundle, alternate runtime or checkout fallback for installed
execution. Only named `.mjs`/`.d.mts` modules are staged into the npm package,
not Rust sources or private test evidence.

The final native timeout check kills its owned harness child and observes the
namespace leader's pidfd and closed output. This checks the native oracle's
cleanup, not browser UI Stop, SIGINT handling, an interactive terminal, dynamic
linking or Linux boot. The browser cases retain their 12-second Worker and
18-second outer deadlines. A documented filter/missing-browser negative control
must fail rather than silently skip the package witness.

### Cooperative asynchronous execution

`run` and `openDirect` retain one owner and CPU across finite work grants.
The SDK sizes the next grant from work actually retired or charged during the
previous dispatch and the time left before yielding to host tasks. A completed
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
