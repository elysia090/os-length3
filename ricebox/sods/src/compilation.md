# Compilation and execution ownership

## Initial direct code

For a deployment using only `openDirect`, `make direct-compiler` also writes
`sods-direct.wasm` in `BUILD`. This file keeps executable code and the catalog
directory, omitting the duplicate `sods.engine` template. Use the ordinary
`compiler.wasm` for `open` and `openFixed`. Reuse the runner or pass a
precompiled Module to avoid reopening the resident on every launch. Each
run still owns fresh memory, table, learning state and process inputs.

`createElfRunner` asks the resident CPU to prepare the first PC. A nonempty
sequence of supported register operations followed by a syscall can run
directly if all its executable bytes fit in one page. This path needs no
separate entry module. After a syscall completes, the owner can prepare
another such sequence from the actual continuation PC.

The [resident prefix](execution/entry/resident.rs) groups consecutive instructions
only when their bytes match. Each grant rechecks the executable bytes and
starts at a real instruction boundary. A budget can end inside a group.
Repeated register moves and independent overwrites need only the final
write, using the actual next PC for a RIP-relative address. The supported
register arithmetic reconstructs the inputs to the final instruction of
the grant. In particular, self ADC rotates the value and carry together;
self SBB leaves the borrow unchanged. The last instruction executes as
usual to produce the observable flags. The CPU handles the syscall
separately.

Direct starts with the same owner and no initial entry packet. Outside
the prefix, the ordinary CPU reaches the next instruction before
considering preparation. Repeated register operations can form a
[span](execution/entry/register_span.rs) at that PC. A countdown continues
inside that span after a taken direct or indirect jump to its verified
header. A uniform ADC or SBB body can compose whole laps when its source
is invariant and the loop preserves carry between laps. Other supported
mixed bodies keep their operation order in the same span. Short grants
can stop at every instruction. Real loads, syscalls, output and faults
still use the current owner.

For a reusable Image or Fixed input, the
[entry graph](execution/entry/mod.rs) visits up to 4,096 starts in the placed
image and produces a relocatable object. Sequential successors and both
direct branch destinations are queued independently, even inside another
instruction. An unsupported destination does not fault an untaken path.
Generated roots embed the linked functions in their Code section. Fixed
instantiates their compiled module in a fresh range of each owner's table.
Both forms use Wasm tail calls and the owner's checked read function. The
packet, staging and binding exports belong to this portable linker; Direct
does not read or bind that packet.

An entry checks executable bytes in this owner before granting a direct run.
Ordinary writes, syscalls, precise faults and cold successors leave at the
exact next PC and residual grant. A cycle with a resident-only effect remains
visible as a whole to the observed region builder. The explicit low-level CPU
API still supports stepping an unoptimized reference without opting into these
bindings; the ordinary SDK and bare root enable their own initial code.

## Dynamic compilation work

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
dependencies must still be valid. An exact continuation of a joined lap takes precedence over its older component entry. Otherwise, a ready entry takes precedence over the cursor. Other cuts use ordinary resident dispatch.

Public work separates `units` (real generated Wasm units), `emitted` (instructions
in those units), `compiled` (successful host Wasm compilations), and `links`
(successful owner-local publication). `requests` counts generated-unit requests;
the owned SDK's `decoded` counts extra preparation decodes, while the
engine's `decoded` includes resident work as well.
Creating an independent root does not increment dynamic units. The same-owner
entry cache avoids duplicate publication for repeated calls. A fresh process of
that same Image can reuse content preparation as described below; current-owner
byte/permission checks and binding remain mandatory. These are work counts, not
latency measurements or completion of the full cold-entry profile.


## Loops across linked plans

A taken closing branch can request one new region for an eligible register
lap. The compiler follows exact direct edges through plans already bound by
the same owner. It checks the instruction bytes and source versions before
publishing the replacement at the loop header. The other entry addresses
remain independently callable.

The joined body keeps state in one Wasm call. A budget cut resumes at the
exact instruction. For independent ADD/SUB laps with a DEC32 or DEC64 counter, the
body may apply powers of the lap transformation and execute the final lap
to recover flags. Guest retirement is charged for the full completed
prefix, including the direct jumps. Short remaining trips do not justify
a new compilation; a late reply cannot replace the current execution.
A single-plan diamond may retain its actual branches and multiple exits.
An early comparison of a countdown register can bound the initial hot
work estimate; it does not skip the comparison in the generated loop.


Hot register-only ADD/SUB loops can read the countdown register when
only the final DEC writes it. For a one-lap transform `T`, apply `D = T - I`
to every relevant basis column using wrapping u64 arithmetic and the
actual instruction order. A polynomial is exact once the next difference
vanishes on each column. The number of writable registers bounds the
search; reaching that bound is not itself a proof. Higher-order or dense
prefixes must fit a code-size budget derived from the literal lap and the
maximum useful grant. When the proof or budget fails, the existing
matrix-power or ordered evaluation still runs the same loop. Initial
entry objects do not emit this polynomial.

When a Qword operand reads a DEC32 counter, execute the first lap
literally so its reads see the original high bits and any wrap. The
remaining prefix stops before the counter reaches zero. To compute
binomial weights modulo 2^64, cancel the powers of two before a wrapping
product, then multiply by the modular inverse of the odd factorial part.
Stage all polynomial outputs before writing any register. The last
ADD/SUB supplies CF, DEC supplies the other status flags, and the
ordinary cursor handles partial laps.

In a six-instruction forward Qword copy, each pointer may advance once
its address has been used. For example, the source can advance between
the load and store. The span keeps each ADD or LEA at its actual PC, so
a refused store sees only the earlier effects. Complete laps copy real
bytes within checked page bounds; DEC keeps CF from the last ADD, or
the incoming carry if both updates are LEA.

FP and packed register countdowns use the same observed linear lap as
integer registers. Each PC needs a current dependency, each edge must
have been taken, and only the final branch can return to the head.
The open-region limit applies to exploration, not to this closed chain.
NOPs retain their PC and budget position, including before the first
arithmetic operation. They do not split a scalar recurrence. A refused
FP operation publishes only completed work up to that exact PC.

A short visit can retain an observed countdown without generating a module.
Its later return uses the current counter and the actual cost of the proved
lap. Completed returns can also pay for generation across several calls.
The normal generation floor is unchanged. These candidates own no bindings:
preparation checks their live dependencies again, and an independently bound
version must still satisfy the ordinary owner and cut checks.

Register-only packed 32-bit addition and subtraction can keep XMM lanes
in Wasm locals through full laps. The body executes every lane operation,
then preserves the exact PC, flags, counter and registers at a grant
boundary. A signed 32-bit register conversion to binary64 is exact and
can run in the same loop. It changes only the low half of its destination
XMM register and cannot raise the precision exception. General floating-
point arithmetic and memory operands retain their existing rules.


## Preparation lifetime across process owners

A direct ELF launch has one process and no peer reader, even when the same
runner starts another launch. With owner-local preparation retention, it
still observes and exports rules and deduplicates generated modules, but
does not import its own directory after a write or compilation. The current
ticket retains the exact recipe; publishing a binding still requires the
owner's dependency checks. Shared Images keep their reader protocol.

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
nor copies holes, trailing sections, or a whole caller-owned container. All image
entries write the remaining load bytes directly into the final immutable
source. Finalizing admission moves that allocation without copying it.

`Image.source` is an immutable observation of that transport: `transferred` is
the sum of actual requested intervals, `headers` is the program-header count,
and `ranges` counts merged nonempty load-file intervals. `mapped` counts each
private mapping's initialized file bytes (including duplicate source mappings);
`zero` counts declared BSS. `staged` is the separate 64-byte header plus program-
header storage. `reserved` counts the exact bytes in the canonical owned
source, including metadata once. It equals `transferred`: neither duplicate
load mappings nor the largest original file offset inflate this allocation.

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
