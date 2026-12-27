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

The [resident prefix](jit/entry/resident.rs) groups consecutive instructions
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
[span](jit/entry/register_span.rs) at that PC. A countdown continues
inside that span after a taken direct or indirect jump to its verified
header. A uniform ADC or SBB body can compose whole laps when its source
is invariant and the loop preserves carry between laps. Other supported
mixed bodies keep their operation order in the same span. Short grants
can stop at every instruction. Real loads, syscalls, output and faults
still use the current owner.

For a reusable Image or Fixed input, the
[entry graph](jit/entry/mod.rs) visits up to 4,096 starts in the placed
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

## Linked regions share one module

A region that can hand off to another ends in a tail call to the link
function ([frame.rs](jit/frame.rs)). That function compares the 64-bit
PC and the owner's ticket with the cached resolution and enters the
successor through the table. A call from the middle of a region calls
the link function instead, so the caller stays on the native stack. If
the matching return comes back under the same ticket, the caller goes on
where the call stands. If no compiled target exists, nothing was
suspended and the region leaves by the ordinary exit. At most 32
callers wait at once.

The link computes the byte offset directly. For a 64-byte record and
14 slot bits, `((pc << 6) ^ (pc >> 8)) & 0xfffc0` selects the same
record as `Code::link_slot(pc) * 64`. Only a miss needs the slot number
for the owner. The link takes two full-width wrapping differences
(cached PC minus PC and cached ticket minus ticket) and tests their
bitwise OR for zero. A match loads the version and entry ID together.
Only the low word identifies a live version. The high word can also
be nonzero for a known miss. A successful owner lookup reloads the
pair from the original slot, even when the active table has changed.

The callee's table slot stays in a local until dispatch. A matching return resumes
the suspended caller in place, so the frame needs only the predicted
return address and the ticket from before a privilege change.
On a missing edge the owner may execute a prepared prefix. Only a
successful step retries the link by tail call, with the original grant,
the remaining credit and the actual next PC. This checks the live
ticket again without adding a suspended caller.

Every linked region has the same types and imports, carries the same
link, page lookup and string functions, and never names its own index.
The host can therefore copy bodies out of their modules and
[pack](sdk/linked.ts) them side by side into one, with one copy of
each shared function. A table slot keeps its meaning: the same body runs
behind the same index, so no binding, ticket or cursor changes.

[engine.ts](sdk/engine.ts) packs up to 256 new regions at the end of a
drive, when no guest code runs. A batch of 32 to 255 regions waits for
4,194,304 guest work units without a new binding, counting work across
replay. These are batching choices to amortize module instantiation
and bound each packing pass. Each body is packed once.
Later batches leave earlier modules in place so the host can keep their
optimized code. Releasing a slot removes its body from either set. A
saved machine combines all live bodies into a single module in table
manifest order.

## Dynamic compilation work

The [graph](jit/region.rs) visits up to 512 observed starts per
ordinary local region. It admits only live, reached successors. An open
paged region gets half that budget (256 starts) to bound the extra code
for grant checks. The walk can omit a branch arm when the other arm has
at least four times its observations after crediting the candidate one
extra visit. Closed walks keep both arms.
The portable format keeps its own 128-operation limit. An observed register
lap has one dependency per start and can use the whole 65,536-slot
window. Its [cursor](jit/register_block.rs) selects a group of
256 starts, then the exact start within that group. The grant can cover
many laps. The number of starts limits code size. Dynamic retirement depends on the grant.

A real exit from generated code counts once at its destination, even
when both starts belonged to the same earlier plan. A sequential
instruction that cannot chain also hands off to its successor. The
successor begins a new block even when the addresses are adjacent.

The exit counter is separate from the work budget. An open destination
without a scalar continuation is reviewed from exit 128, a chainable
one from exit 224. A waiting destination can be reviewed again when the
byte saturates at 255. A pending offer suppresses further exit reviews.
These thresholds control when to spend compilation time. They leave all
PC, permission and version checks in place.

A known interior entry needs 512 visits to request a bridge. A new root uses the ordinary
4,096 work threshold. An admitted root gets one observation on arrival
and one more for each complete group of four subsequent instructions
in its completed scalar grant. Each grant pays for at most 512 steps.
A full grant earns up to 128 units including the arrival, enough for a
review in 32 full visits. A start with no prior entry, an owned start
or a pending offer earns no bonus. Separately funded streams contribute
no credit to the scalar chain.

System instructions, syscalls and strings occupy a boundary row. A joined
prefix cannot enter that row. When the cursor reaches a boundary it settles
the pending work before any side effects and checks whether the remaining
grant can continue. Ordinary prefixes use their execution rows directly.

A reached instruction uses the rule id returned by the checked placement.
A replaced handle must resolve again. The graph connects direct branches
using the absolute target stored on the execution row. Indirect transfers
remain observations. The emitter keeps operands only for arithmetic that
can still consume them, including delayed flags and fused comparisons.
Logical status uses the result alone. A register or immediate already
masked to its lane does not need a second mask at the destination.

A bridge can hand off to a live loop. If the
graph was renewed, a short bridge ending in a direct call or jump can
still reach a live entry outside the current graph. Recheck the binding
when deciding whether to build the bridge. Dispatch at the destination
still checks the actual PC and permissions. A paid backedge can include
earlier fragments in its new immutable plan.
Open candidates without a loop or handoff need an estimated eleven units
of work. Count each distinct start once. Score a store, vector effect
or memory operand at three units in total. A control, stack control or
repeat effect takes precedence and scores four. Both observed arms
contribute. This heuristic scans at most ten operations. At eleven or
more starts the minimum score already suffices. The compiler stops
looking for loop summaries after filling the module's 16 offer slots.
The [emitter](jit/mod.rs) charges only actual execution.
A loop offer also records its header as requested. Continuing without
binding cannot trigger a second offer for the same header as a bridge.
A prefix below the dispatch threshold may lack a static successor.
Record only the missing arms on these short prefixes. A first observation
of a missing arm can reopen a waiting root. A pending or declined offer
cannot be reopened this way. Only watched sources consult the ordered
index. Renewal discards it before translating IDs.

Each address window remembers recent positive and negative entry
lookups by full PC and publication count. A collision or publication
falls back to the directory. Even a hit requires the normal live version,
permission and generation checks. The selector is valid only for that
publication. A cursor still needs its own exact PC and version.

A direct call has a static edge. A return or indirect transfer has only a
hint. A destination observed twice in succession can join the queue
even while another branch arm is pending. Each such transfer
uses the same visited marks and the same plan limit as a direct edge.
A repeated destination can close a cycle without duplicating its code.
A return can also be a checked entry in an open plan.
The [CPU](exec/interp.rs) reads a memory target using the old
stack pointer and checks the two accesses of an indirect call in order.
Both tiers commit the stack pointer and PC together after success.
After success the actual target must match the captured successor and the
epochs must still agree to stay inside the grant. A mismatch resumes at
the actual PC. A linked caller's origin hint can also be lost at this
point. No instruction fetch or stack read is skipped by this prediction.

The [frame](jit/frame.rs) follows the actual emitted local
accesses. Each local read or write sets one bit during emission. Composition
unions these masks. A call loads only the union of read and written guest
registers, then stores only the written subset. A write-only destination
still needs its original value on any path that stops before the write.
This includes alternate entries and read faults. The masks cost constant
space per buffer and do not add a run-time scan. PC, last PC and budget
always use the same ABI.

Each generated function receives a borrowed frame and its remaining
credit. Its dispatcher first follows local edges. Other targets use a
full PC and ticket lookup. A hit can tail-call a published function.
On a negative link, the owner may lend a checked prefix of the current
window. The generated dispatcher subtracts the completed work and
retries at the actual PC. A changed stamp, fault, exhausted grant or
missing receipt ends the attempt. Helper instructions count towards
retirement and are excluded from `compiledRetired`.

A call, SYSCALL or INT3 can keep a return label on the Wasm stack.
The x86 stack, RCX and interrupt frame still have their normal effects.
RET, SYSRET or IRETQ first computes the architectural destination. A
matching class and PC can resume a caller with the same binding ticket.
The caller charges the callee once, restores the enclosing prediction
and tail-calls its own selector. A mismatch follows the actual target.
A cut discards the predictions. Nesting is bounded to 32 pending labels.
Fault delivery and asynchronous interrupts remain machine boundaries.

The [general emitter](jit/mod.rs) keeps observation order for
callbacks and resumes. An iterative reverse postorder traversal schedules
the reachable blocks in linear time. Acyclic joins follow their arms,
including the continuations of inlined calls.
Branch destinations, joins, backward targets and externally resumable
operations start blocks. Only a backward transfer or a resume needs
the loop selector. A single header needs no table without a cursor.

Scan blocks backwards and add each block's length to the maximum
cost of its forward successors. Edges leaving the graph or returning
to an earlier or equal rank contribute zero. The maximum H covers
every possible entry up to the next return or exit. A bound cyclic
graph can reserve floor(credit / H) such paths at once. This includes
a single block returning to itself.

A callable head records its operation ordinal and layout offset. The low
16 bits of the dispatch word select the head. The high 16 bits give its
offset. Only the external entry needs unpacking. The owner checks the
exact PC against the current binding. Each forward skip adds the omitted
length. Each return consumes one reserved path and corrects the offset by
the difference from the reference span. On renewal a short balance may
still cover the actual target even when it falls below H.

A self-edge returns directly to its body. A single transparent operation
leading straight back into the body can run on the returning edge after
funding. Its initial label remains available to other entrants. This
keeps the original guest operation, flags, and resume state. The
[accounting invariant](../PROOF.md#materializing-a-generated-prefix)
also applies to faults, observed stores, and clocks inside a block.

A taken edge can offer the [ordered transfer](../PROOF.md#ordered-memory-effects)
of an induction loop. Index immutable shapes by branch ordinal on the
first request per version. Read the current operands and page grants on
each use. An accepted transfer spends its actual cost and retains the
largest funded part of the original reservation. A partially funded
last lap publishes the exact reached operation.

A page-bounded copy includes the final funded group. The [emitter](jit/words.rs)
recovers its load results from the committed bytes and keeps the
original induction updates and branch. Earlier laps update the
registers by their combined deltas. An unbound transfer also earns
review credit for its completed work. When a review is due the next
observed entry can acquire a binding even if every page was covered.

One reverse scan propagates arithmetic flag demand through all paid forward
successors. A join needs the union of the incoming demands of the possible
successors. Remove definite writes and add bits read by the instruction.
A possible fault, owner effect or exit requires the full input state.
INC preserves carry, ADC reads it and a masked shift count can be zero.
The last arithmetic operation can supply a branch directly from its inputs
or masked result. When the next block overwrites the produced flags before
any observation, a forward edge needs no publication. On a backedge the
new traversal must first be affordable. An outstanding recipe is always
materialized before the generated call returns.

A short grant names its first unexecuted head in the [call
frame](exec/blocks/mod.rs). The owner restores the corresponding
PC even if the preceding edge spent the last unit. With credit left, it
uses the [ordinary actions](exec/scalar.rs) on the same validated
operations, selecting each conditional arm from live flags. It stops at
a system boundary, a fault, a change of generation or a different destination.
This costs one indexed lookup and no new search for the path. Work performed
within the binding, including this prefix, contributes to `compiledRetired`.
A standalone export has no owner for this continuation. Its generated
instructions retain every individual cut. A binding without independent
entry labels still uses block grants and operation ordinals.

For `N` scheduled operations and `E` edges, scheduling, path bounds and
flag demand take `O(N + E)` time and space. A batch with T paths uses
one funding division, up to T return updates and one extra i32 local.
Each successful continuing transfer recomputes the number still funded
in constant time. Finishing P short operations costs `O(P)`. Frequent
exits and short grants can still force one check per traversal. Guest
effects and their authorization retain their own costs.

Extensions, moves and flag consumers use local values. The [bit
emitter](jit/bits.rs) handles register shifts, rotates, bit
tests and updates, scans and population counts. It masks the shift count to
five or six bits and writes the same subregister and arithmetic flags
as the scalar step. For a bit string in memory, a signed register index
selects a word before address-size wrapping and segment addition. An
immediate stays in the addressed word. BT uses the ordinary read guard.
BTS, BTR and BTC need the same read and write checks as a memory ALU
update. SETcc stores the condition as one byte and preserves the flags.
A guarded read checks the address even for a conditional move.

A signed multiply with a single destination keeps the low word and
sets only CF and OF on overflow. Narrow operands fit a full product
in i64. For a 64-bit product, division of the wrapped result by the
second operand recovers the first exactly when the product fits. A
nonzero wrap changes the dividend by at least 2^64, more than any
possible remainder. The emitter handles zero and minus one before
division, including the minimum signed integer times minus one.

A region can import `engine.effect` for stores, stack transfers, repeated
strings, double shifts, wide products and division. The [owner](exec/blocks/mod.rs)
uses the bound operation and the ordinary memory or arithmetic semantics.
Memory XCHG, XADD and CMPXCHG use the same checked exchange as a scalar
step. Even a failed comparison requires write permission and writes back
the old value. The register result and flags become visible only after
the write succeeds. A failed store or divide leaves the exact PC, spends
one attempt and never retires. A store that revokes code retires once
and returns before executing another captured operation. Use the matching
SDK to bind these imports.

When the owner offers [committed word translations](ownership.md#committed-word-translations),
both the general graph and the acyclic schedule use the same operand guard.
The module defines one lookup after `run`. Each function receives a
pointer to the current owner's grants. The candidate indexed by the low
eight virtual page bits and access class must cover the entire word.
For a split operand of up to 4 KiB the lookup checks each fragment
independently. Only contiguous backing permits one operation over both.
On a miss the lookup checks the 4 KiB and 2 MiB translations. Both must use
the current mapping and access class. Either may establish a reusable
4 KiB grant or authorize only that word. A refusal delegates to the ordinary
owner before the effect. Only the owner can change the underlying
mapping, watch state or privilege. It revokes affected permissions
before generated execution can resume.
A read, a store, an arithmetic update or a single-word stack transfer
consumes its verified address immediately. A guarded CALL or RET keeps
the actual target and updated stack pointer in locals. The owner supplies
the same pair on a miss. Both arms check the predicted destination.

Half-vector transfers can share a checked range with other accesses at
constant offsets. XMM operations that preserve arithmetic flags also
preserve a pending flag calculation. A run of consecutive full XMM loads
or stores in a funded block can use one range check. A strict alignment
requirement anywhere in the run applies to the common fast path. If either
check fails, the original instructions run in order, preserving the
completed prefix and the exact faulting PC.

One or two low-half loads followed by the matching high halves can use
full vector loads. The generated code keeps both results on the Wasm
stack until all ranges pass. A run of register-only packed operations
can keep intermediate XMM results in local vectors. It writes each
destination back before control can leave the funded block.

A byte-table loop can read a byte, advance its pointer, mark the indexed
entry and repeat while the byte is nonzero. The generated loop consumes
extra prepaid iterations only when the input stays on a readable page
and the write grant covers all 256 entries. It reads and marks each
byte in order, even when the two ranges overlap. It leaves one funded,
readable byte for the original instructions to set the final index and
flags. A failed check runs the original block from the current byte.

A ring-zero CR3 read uses the live machine register in the word view.
Writing the identical value preserves every translation in this machine.
A changed value goes through the owner even when only the low bits differ.

An observed REP can continue to the next operation in the same region.
Generated MOVS and STOS check the entire funded prefix before storing.
The [ordinary transfer](exec/interp.rs) receives all remaining
credit, including the slot reserved for REP. It checks both operands
at every page cut and can accept a one-element fragment. Only completion
retires the instruction. A partial transfer resumes at the same PC.
The [frame](jit/frame.rs) keeps a prepaid suffix only when the
remaining credit covers it. Masking and restoring interrupts within an
already checked grant preserves its deadline. Enabling interrupts in a
grant begun with IF clear returns to the owner for a fresh check.

A linked caller retains the owner callback for origin tracking. The
bound frame supplies the current owner at every call.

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

A generated exit materializes full guest state. For compatible loop modules,
a grant ending at an interior instruction can retain one owner-local cursor.
The next dispatch must match the exact PC and generation, and all executable
dependencies must still be valid. A ready entry takes precedence over the cursor. Other cuts use ordinary resident dispatch.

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


## Protected instruction starts

The owner indexes disjoint checked spans by their first PC. An ordinary
span and a refused instruction keep their own start keys. Use predecessor
and successor queries for admission and lookup. Inserting a span into
an ordered map costs O(log n) for n existing spans, apart from the cost
of certifying its contents.

A protected run with width w and count n meets a query of stride d
only in a matching residue modulo d. Its residues repeat after
d / gcd(w,d) starts. Store one arithmetic progression per attained
residue, keyed by its last PC. A single point goes into the point
index, along with refusals that may occur inside an instruction.
For any one query phase the progressions are disjoint. Two ordered
lookups find the first point and the first progression ending at or
after the query PC. Round up within that progression and take the
earlier in-range answer. For x86 widths 1 through 15 this requires
at most 120 index records per encoded run, independent of n. Insertion
and query cost O(log(1 + M)) for M indexed runs and refusals.
A resident prefix clips each reached run before applying its effect.

The protected set has a unique revision. A new checked span or refused
start advances that revision. Every immutable list of generated starts
keeps its intersection result for just that revision. Repeated checks
are O(1). A new directory or a new version requires a fresh intersection.
The first intersection can still examine the entire list.

For an ordinary tape, each discovered interval maps the next protected
ordinal to the earliest ordinal known to reach it. The tape length
represents a clear suffix. A lower-bound query answers a covered resume
in O(log(1 + g)) for g intervals. An uncovered resume starts with a
binary search of the tape and only inspects the unknown gap. A revision
change retires all answers for the old directory. This index never
certifies the bytes or a mapping. Recheck executable bytes exposed to
host writes on each fresh grant.

## Loops across linked plans

An observed transfer consists of its last committed PC and its actual
successor. The owner can retain a bounded sample across grants, including
a transfer that spent the last available unit. The prefix function finds
a repeated suffix of the destination sequence in linear time. Another
review must see the same entry before the owner attempts a replacement. Collection starts
after a work interval and stores at most 64 edges. These are planning
limits. They do not constrain the number of laps a grant can fund.

For each occurrence, walk forward from the entry and backward from
the observed departure and all direct edges to its actual successor.
Their intersection retains both arms of an internal join. A shared return can occur twice with different successors.
Use a separate ordinal per occurrence and keep its original dependency.
A different dynamic destination still exits at its actual PC. Each walk
costs linear time in the visited source graph and its allocated index.
The resulting graph goes through ordinary permission checks, compilation
and publication. Samples carry no executable authority.

A frequent edge can also justify fusion without a recurring lap. The
machine samples up to 64 transfers after each 524,288 units of eligible
work following the first review. A bounded table tracks exact pairs of
source and destination PCs. A collision discards the older observation.
At a power of two starting at 32 samples, a source can nominate its
root. A review considers one candidate. The builder follows its existing
interior edges and hot direct exits with 16 or more samples. It indexes
each operation by its source plan and ordinal. The walk is expected
O(V + E) with at most 256 operations. The address distance and page
count impose no further limit. Each instruction keeps its original
dependency, including both halves of a split fetch.

The Wasm machine keeps the original region binding and its interior
selectors when the root gains a trace. Only the root link selects
the trace. On a ticket miss, a rejected trace stops receiving new calls.
The resolver selects the original table slot if its own receipt still
passes. A rejected original falls back to the ordinary resolution rules.
A running continuation may still refer to a retired trace, so its storage
is released at replacement, revocation of the original or window eviction.
A shared compiled body is never patched for one address space.

A new head clears cached resolutions of that PC across the bounded set
of windows. Entry storage stays stable on append. A small bitset can
reject a missing head before a sparse lookup. A set bit only justifies
the full lookup. Window recycling detaches the old directory and clears
reused storage before admitting new keys.

A cached target has to match the full PC and a ticket for the current
publication, code generation and execution context. Only the machine
execution clock supports reversible context bits. A root switch and
return can reuse a surviving slot within the same generation. A changed
generation invalidates every context, including the inactive ones.
An external memory owner's epoch is opaque.

At a taken return the binding can offer the remaining credit to a loop
summary. The register and memory proofs use the same generated call,
debit and continuation. A binding caches the shape of a reached return.
It never caches a prior grant's register values or memory permissions.
The last and next PC come from the actual funded prefix. Contiguous
register proofs index the last expression for each destination and
the last producer for each live flag class. At most four operations
recover one endpoint, including projected, bitwise and carry outputs.
Reuse a failed model only with the same read-only inputs. With
insufficient evidence the executing edge keeps its credit and inputs.
A failed register latch is suppressed until a different failure or
the next activation.

The body of a register lap keeps state in one Wasm call. A budget cut resumes
at the exact instruction. For independent ADD/SUB laps with a DEC32 or DEC64
counter, the body may apply powers of the lap transformation and execute the
final lap to recover flags. Guest retirement is charged for the full completed
prefix, including the direct jumps. A single-plan diamond may retain its actual
branches and multiple exits. An early comparison of a countdown register can
bound the initial hot work estimate; it does not skip the comparison in the
generated loop.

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

Each direct ELF launch has a private set of recipes and artifact numbers.
With private recipe retention, every launch earns and emits its own code.
The runner keeps a bounded directory of native compilation jobs, keyed
by the entire emitted Wasm byte sequence. Concurrent requests for equal
bytes can await the same job. Failed jobs leave the directory. The FIFO
holds at most 512 completed or pending entries within the 16 MiB retained
byte limit. An evicted module remains usable by a recipe that holds it.

Every launch instantiates the module with its own memory and table. The
current request must still pass the owner's dependency checks before
binding. Separate runners have separate directories, even when given
the same compiler. Shared Images keep their reader protocol.

A Direct runner also remembers a count of distinct starts per ELF input
object through weak keys. The optional `sods_hint_starts` export uses the
count to size the fresh graph and placement buffers. Rust caps the count
at one graph and rounds up to a whole link word (64 starts). To skip one
intermediate doubling, reserve a target of N starts once the new launch
has seen the power of two D for which 2D < N ≤ 4D. Wait for at least one
complete link word, so estimates of 128 starts or fewer do nothing.
For example, 4,420 starts give a target of 4,480 after 2,048 starts.
A stale hint can still waste space, but its target is at most four times
the demand seen so far. If the run outgrows its hint, the last growth
of the graph rows and placement slots stops at their respective limits.
All admission limits, input reads and permission checks remain independent
of the estimate. A refused reservation falls back to normal growth.

An owned Image keeps a private, bounded content cache. Its first process records
canonical decoded rules and source bytes as new rules are learned; exporting a
delta does not rescan old rules. A generated region also supplies its exact
instruction/CFG/exit recipe and real compiled WebAssembly.Module. Neither CPU
state, RAM, mapping handles, function slots nor authorization crosses owners.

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

A rule describes content and can occur at many addresses. The Image
directory holds at most 131,072 addresses across at most 65,536 sections.
This covers two placement sets so one full turnover can still reuse
earlier observations. A single process can publish at most that many
address observations. The Image retains at most 65,536 different rule
records and 1,024 compiled recipes, with a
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
