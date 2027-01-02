# One CPU, one grant, one owner of OS effects

[Engine::run](exec/mod.rs) has a single work counter and a
single retirement rule. A launch supplies the initial registers, memory
authority and one environment. A compiled rule and a scalar step have
the same observable boundary. A failed instruction leaves its PC at
the fault. A partial string operation can consume units without retiring.

| Environment | Input and memory | Action at SYSCALL |
|---|---|---|
| Local | ELF and Sods mappings | The embedded [process](system/linux/syscalls.rs) handles its supported calls. |
| Delegated | ELF or explicit external memory grants | A pending call and its ticket are returned to the external OS. Only its matching reply resumes the task. |
| Guest | Kernel handoff, guest physical pages and CPU-controlled translation | Enter the guest handler using architectural state. No process service or callback can satisfy a guest syscall. |

An external OS owns Linux policy, files, signals, scheduling and any virtual
address grants it supplies. The smallest is [the distribution's](../../distribution/runtime/program/process.ts):
one program, on files its caller lends.
Sods owns instruction semantics, guest flags, accesses and retirement. In
a machine, guest Linux owns OS policy, while Sods implements the CPU and
board. A boot loader can prepare RAM and registers once. It cannot decode
instructions, grant work, supply a syscall result or synthesize console output.

A host chooses the environment before the first instruction. A failure
stays with that owner. Privileged instructions and changes to the address
space must never confer privileges on an ELF or a delegated task.

## Instruction fetch

The decode key is a mode and a byte string. An executable placement also
needs a full address, a live generation in the [span index](mem/index/mod.rs)
and rights to all of its source bytes. All windows and pinned leases
share 65,536 generation slots. One 16-byte placement stores the slot,
generation, decoded rule ID and the exact slice of that slot. Starts at
different offsets can overlap. Each retains its own rule and length.

The instruction dictionary is a compressed radix tree. An edge borrows
its bytes from an immutable rule and stores the end position. Imports
and execution use the same search. The reader compares bytes in order,
stopping on a terminal, a mismatch or the first unavailable byte.
Matching L bytes through B forks takes O(L) byte work and O(B + 1)
table probes including the root. L is at most 15.

Only the root and real forks need a 256-way row (1 KiB each). A zero
child means absent. A miss records the row, its selected byte and the
length of the common prefix. After a successful decode, append a leaf
and, for an interior mismatch, split one edge with one new row. Indices
survive arena growth. This takes amortized O(1) index updates without
moving siblings. A shorter local decode can supersede a longer imported
hint. In that case retrace the bounded prefix to replace its endpoint.

The decoder requests a prefix only when it needs the next byte. The
default owner returns one byte. Ordinary RAM can grant the rest of the
instruction buffer up to the end of that page, at most 15 bytes in all.
Only bytes consumed by the decoder count towards `fetched` and enter
the placement. A refill across a boundary has its own permission check
and can fault at the first byte on the next page. Record a source and a
start bit once per supplied prefix. A contiguous placement uses the
first source and the exact consumed length. Only a split placement or
an explicit request for the public byte array expands the offsets.
Replaying a decoder prefix performs no additional fetch.

The owner determines the unit of invalidation.

* Local mappings use reverse links for precise byte writes and remaps.
  Only watched mapping IDs occupy the table. Each watched byte points
  directly to an interval. Identical intervals share a subscriber list.
  When distinct intervals overlap, each gets predecessor and successor
  links for its bytes, at most 15 pairs. Removing an interval follows
  those links without allocating or scanning other intervals.
* On uniform RAM, a contiguous decode within one fetched page looks up
  the triple of virtual page, physical frame and source generation.
  All such starts share the same slot and committed epoch. Adding a start
  takes expected O(1) time. The table contains only live page slots.
  Evicting one invalidates every slice by generation in expected O(1)
  time, without visiting the starts or allocating a dense page of rules.
* For a split or a nonuniform owner, the first run lives in the slot.
  Each additional run uses one forward link. Replay visits them in order
  and stops at the first refusal.

Each reusable slot belongs to one
of two rings. A new slot goes on the clock. An execution hit sets its
reference bit. After all binding checks pass, a plan containing a hit
moves its dependencies to the protected FIFO. Moving a slot preserves
its generation and subscriptions. A repeated dependency moves once.

At capacity the larger ring supplies the victim. A tie uses the clock.
The clock clears and skips up to four referenced slots. The FIFO removes
its oldest member. This bounds selection by O(1) even when every other
slot is pinned. A cold scan can reuse space without repeatedly breaking
the same plan. New bindings can displace older ones. Writes, remaps and
generation checks apply to both rings. Pinned cut leases stay outside both
and cannot evict an instruction or occupy the last ordinary slot.

A window holds the low 32 bits of addresses under one base. The first 16
offsets fit inline. Further lookups split a byte offset into 10 directory
bits, 14 leaf bits and 8 bits within a leaf. Each visited 4 MiB range
has a directory of one-based leaf numbers. Zero means absent. Allocate
256 entries per occupied range and pack 16 leaves in each storage block.
The last block may have unused leaves. A lookup takes constant work.
An insertion is amortized constant time, including storage vector growth.

The current window and up to seven parked windows each pair a placement table
with a bounded control-flow graph.
The graph keeps two vectors indexed by start ID. One stores observation
and dependency records. The other stores the PC, length, flags and
[scalar action](arch/x86/step.rs) together. A row holds a ready register
operation, a resolved direct branch or the decoded instruction and
its execution family. Each operand has one representation. The planner
can recover the original displacement by subtracting the wrapping
fallthrough PC from the branch target. Replacing a placement rewrites
its row and cuts both adjacent links.

On capacity pressure, the graph compacts these columns in place. Each
64-start group has a saturating byte counting repeat admissions. Keep at
most 4,096 starts, in complete groups whose byte saturated during this
cycle. Discard all links across group boundaries. Translate static edges
and dynamic predictions through the same map of old to new groups. An
evicted target maps to no edge, even after its old ID is reused. The
address index contains exactly the survivors. Promotion credit and
pending transfers expire. A retained row still needs a live placement.

For capacity C and K survivors, renewal examines C/64 words and repairs K
rows, in addition to retiring and rebuilding the sparse directory. At
least 15C/16 new admissions precede the next capacity renewal. The two
column allocations survive. This amortizes the work over admissions,
without promising that every recurrent PC survives a capacity cycle.

A pending edge for the current PC already records the result of looking
up the start, including absence. Admission consumes that edge before any
insertion. Renewal and window exit discard it. All other starts go through
the address index. Use the resulting ID for both the rule and its placement handle.
Refresh that handle with the memory owner before use. A retired handle
or a changed mapping goes through ordinary resolution. Static restrictions
apply to either result. Admission uses the same node ID and consumes the
predecessor only after successful resolution. A return or indirect jump
still checks its actual target.

Switching a window exchanges handles to its graph, placements and code.
The pending predecessor, stream, resume cursor and loop history end there.
The next interval can reuse the empty profile buffer. Only the active
window owns cumulative work and the list of slots to release. Restoring
a window reuses the same entry checks as a local dispatch. Eviction
returns every remaining slot once. On a miss with all seven slots occupied,
rank parked windows from oldest to newest, starting at zero. Evict the
first one minimizing `(live bindings + 1) << rank`. This gives recently
observed ranges time to earn their first binding and ages large ranges
as they move toward the front. Publication and revocation maintain the
counts. Eviction compares seven counters without scanning the graphs.
A mode change releases every window and clears the decode dictionary.

On a mapping epoch change, a fetch checks its physical frame, offset and
source generation again. Guest RAM also updates the page-table accessed
bits on that fetch. A speculative permission check cannot pay for that
update. The default owner checks bytes in order up to the first refusal.
RAM can check a consecutive run once because a translation preserves
the page offset and the frame version applies to every byte of the page.
A page boundary always begins a new RAM run. An owner that guarantees
uniform fetch rights for the page can reuse a successful committed
fetch. The committed epoch belongs to the slot. Only the actual start
that caused the fetch enters the graph. Subsequent starts on that page
can reuse the epoch if their slot generation still matches. The default external owner makes no such
promise. A permission probe alone cannot establish this fact.

Guest RAM and the engine share a read-only view of the current execution
epoch on the CPU thread. All changes still go through the memory owner.
An external owner without a shared clock supplies its epoch on demand.
The fetch stamp combines the epoch **before** fetching with the slot
revision **after** placement. If the fetch itself changed the epoch, only
the fetched instruction may run on that evidence. A memory effect can
revoke a later instruction even when the immediate successor remains
live. The [scalar loop](exec/scalar.rs) abandons the rest of
the slice on the first such change. Only system, host and string operations
need the whole engine. They always end a slice.

The graph assigns one bit to an observed edge from ID i to i+1. Both a
fallthrough and an arm of a forward direct branch can supply that edge.
Only a successful transfer to a chainable start without a higher-priority
entry can join this pair. Two disjoint masks encode the lifetime of a join.

- A shared slot and generation let the first placement grant both starts.
  This includes page placements only when every byte belongs to the same
  authorized page. A split fetch needs its own slot. After an epoch change,
  a successful new fetch of the first start can grant the shared slot again.
- Other joins require the recorded epoch and placement revision. Retiring
  any slot changes that revision. A stale word contributes no such joins.
  The first new join resets the expired bits in that word.

A replacement clears both links adjacent to that ID. A new compiled entry
closes the target and clears its incoming bit. The graph also cuts the
incoming bit when a stream observation is pending. An unretained start
is always admitted closed because an old binding can survive a rebuild.
A closed target passes the ordinary entry check before joining.

A grant can span multiple branches. At each interior branch the ordinary
condition selects a PC. Only a match with the next row can continue.
Each destination still pays for its actual arrival. On ordinary completion
the initial unowned entry receives a unit for every four additional
scalar instructions, up to 512 instructions per grant. A short plan
waiting for a new edge still earns this work toward its doubled
threshold. A real offer or an existing owner stops the extra credit.
The engine computes it once from the remaining budget. Internal branches
never redistribute the same work. A stream pays separately.
An active entry proof, another arm or an entry due for review ends the
slice on the branch. Forward transfers still update active loop exits.
Backedges keep their normal observation and scheduling point.

The [loop observer](exec/profile/exits.rs) remembers each
saved interval and its entry ticket. A streak survives if all subsequent
destinations lie inside that interval. For the header, keep increasing
pairs of endpoint and earliest surviving ticket. Use complemented values
for the inclusive upper end. On crossing a boundary, binary search for
the first failing bound and replace that suffix with one clipped bound.
Round down to a registered endpoint. Future profiles have newer tickets,
so no old exit can affect a new entry. Both tables take O(P) space for
P saved profiles. A transfer within the common bounds and an explicit
leave both take O(1). A partial exit and later membership test cost
O(log(2+P)) regardless of how many streaks ended. Only entries predating
the last restrictive transfer need a membership search.

A grant of up to 512 rows needs at most nine 64-bit mask reads, including
an unaligned first word. With a cut at a side exit it can stop earlier.
The bound for K attempted scalar instructions in S such slices is O(K)
for row execution plus O(S) bounded grant searches. A taken branch needs
its condition even when no separate successor lookup is needed.

A direct branch chooses an arm already tied to an immutable PC. A return
or indirect branch compares its actual PC to the observed destination.
A current destination stamp or the still-active shared placement supplies
the grant. If neither applies, a slot lookup or a committed fetch receipt
must establish it. Failure hands off at the reached PC. A permission probe
alone cannot authorize an instruction. Arrival work and promotion checks
still run for real entrants, even on a shared placement.

The [general Wasm emitter](jit/mod.rs) gives each basic
block a label. A forward edge branches to it directly. Backward edges
use the loop selector. In a self-contained observed region the same
table can enter a block from another binding or from ordinary dispatch.
The original binding owns every dependency and the one host function.
A table entry supplies its root and selector. Check the exact destination
PC in the current plan before validating its permissions. An independently
bound root takes priority. An authorized cursor retains its own operation
ordinal and scope.

For cyclic graphs, the [forward bound](../PROOF.md) covers any arm
up to the next return or exit. Reserve as many paths as the current
device budget covers. The return count and one signed layout correction
are private to the generated function. Straight-line operations make no
updates. On a fault, a clock observation or a transfer, recover the exact
remaining credit. After a range transfer, retain the paths still covered by the new balance.
A projection that prices its own complete laps keeps that authority.
A reservation grants time only. Each actual memory effect retains its
ordinary address, order, authorization and invalidation rules.

The input PC is the actual destination. The displacement origin is
the plan entry, supplied in LAST until the first instruction retires.
A grant cut or failed guard materializes the exact retired prefix,
including the last PC and the next actual PC. An ordinary chain of
generated calls consumes one device grant. Each call validates the
next binding and pays for its own work. The graph observes only the
last paid edge before returning to dispatch. A refusal spends nothing.
An interrupt boundary, an explicit handoff, a window change or a fault
ends the chain. Outstanding owner obligations prevent grouping.

An active code window with bindings has 4,096 direct successor slots.
The ordinary resolver and generated transfers use the same folded PC
and compare all 64 bits on a hit. A collision costs a fresh lookup.
The generated transfer also requires the current ticket before it can
borrow a version pointer. Cached misses and selectors expire on binding.

A graph observation may outlive its original mapping. When an open walk
first reaches a new start on a different grant, probe its executable runs.
If the probe fails, leave that edge as an exit to ordinary dispatch.
The graph keeps the observation for a future walk. Check the plan's captured
spans before offering it to the host and again when the asynchronous
reply arrives. A revoked binding can earn one new attempt at a subsequent
observed return. A failed compilation cannot repeatedly trigger that retry.
Binding an entry also resets its admission count. A live binding takes
priority over ordinary admission. If the binding is lost, fresh arrivals
can pay for a new bridge even when no loop returns to the entry.

[Generated code](exec/blocks/mod.rs) tracks two independent
changes. Binding marks each participating slot in the span index. Removing
a marked slot advances the placement epoch. Ordinary churn of other slots
does not disturb a plan. A mark may outlive a plan until the slot is
recycled, so a removal can still cause a conservative check.

Each plan retains d exact starts. For uniform memory its execution
rights are the union of two sets, kept in order of first occurrence.

* p distinct translations, keyed by virtual page, physical frame and
  source generation. A split contributes both pages. A virtual alias
  needs its own permission even for the same physical byte.
* s distinct slot generations. A shared page contributes one, even if
  reached again from another branch. Each independently tracked split
  contributes one more.

First capture takes expected O(d) time and O(p + s) extra space. The
compiler carries the cover with the immutable observed plan. Publication
checks both sets again after the asynchronous reply and retains each
slot once. It takes O(p + s) time, excluding emission and compilation.
For d ordinary starts inside a single uniform page, p = s = 1.

| Changed since last check | Work for a uniform owner |
|---|---|
| Neither epoch | O(1) |
| Memory | O(p) permission probes |
| Placement | O(s) generation checks |
| Both | O(p + s) |

Other owners keep the ordered O(d) run check on a memory change. Its
generation test also covers a simultaneous placement change. A run
can require up to 15 byte callbacks. `dependencyChecks` counts candidates
in each scheduled pass. The first failure can end a pass early.
An authorization probe never populates the committed fetch cache.

## Operand order

The local page map shares eight translation slots across reads, writes
and instruction fetches. Each hit checks the full page number and the
requested permissions. Mapping, protecting, unmapping or installing an
extent clears the slots. The cache holds frame and mapping IDs. Reads
still see the latest bytes, and writes still notify executable aliases.

The machine and the engine borrow [one physical store](mem/pages.rs).
A first write commits one 64 KiB bank of sixteen frames. Unwritten
banks read as zero. Pack the committed banks in arrival order inside
stable spans. A bank maps directly to a span and its starting frame.
The generated code continues to use the frame address. A sparse write
therefore initializes at most fifteen unused frames, including padding
in a short final bank. The physical limit and watches stay per frame.

When the last span is full, reserve another eighth of the committed
bank count, rounded up and capped at the remaining banks. Push only
within reserved capacity. Published frame addresses never move, even
when the vector of span headers grows. After B first writes to distinct
banks, this needs O(log(B + 1)) backing allocations and O(1) indexing.
Sharing Wasm memory makes this distinction observable. A memory growth
can require updating every instance importing the memory.

A transfer between different frames borrows distinct slices. An alias
within one frame preserves the instruction's ordering on overlap.

A word access compares the page, access class and mapping epoch in the
same translation cache used for byte access and fetch. A miss calls the
[owner's page walk](system/pc/memory.rs). Only a committed access fills
a slot. Probes leave guest accessed and dirty bits unchanged. No borrowed
address escapes a read or write. The store checks for code and page-table watches before
updating their metadata. A split read visits both pages in order. A split store
resolves both ends before writing either half. All RAM writes pass
through the same per-page watch updates. External readers and address
hooks keep their per-operand checks.

Resident permission checks query the maximal intervals for the requested
bits. Reads and writes also require runs of consecutive frame and mapping
identities. A run ends at the earliest of the original limit, a hole,
an explicit page or the loss of a required bit. An unrelated permission
change leaves the run intact. Every retired original page is a hole or has an explicit
row. The occupied interval and the next explicit key therefore suffice
even after an unrelated page changes. The first two run descriptors
fit inline. A store validates every run before the first effect.

Within a run the physical index seeks to the next watched frame.
Advance the skipped byte epochs together. After a watch fires, seek
again because its revocation can remove a later watch. Scalar probes
retain their hash lookup. For W watched frames and k visited ones,
this costs O((1+k) log(2+W)) for the ordered lookups plus revocations.
The actual copy still costs linear byte traffic. A syscall allowing
a partial copy commits only the accepted prefix.

Moves and scalar integer arithmetic use the same operand reads and writes
for register and memory destinations. Arithmetic computes the result and
flags together. A required write must succeed before the new flags are
visible. Comparisons and tests have no destination write.

A single memory operation uses the owner's normal read or write.
For a pair, [the interpreter](exec/interp.rs) checks both
permissions in instruction order before materializing the first external
access. This includes read-modify-write, stack transfers, indirect calls
and the two memory operands of a string element. A refusal leaves the
instruction at its original PC and counts one attempted unit.

## Authority for a repeated access

A [request](mem/repeated.rs) carries no reusable memory permission.
Both addresses are limited to one page, and the count is bounded by the
current CPU grant and the next device edge. Each owner decides while it
holds the memory. Failure leaves the original instruction to perform its
ordinary access checks and deliver any fault.

- Local mappings also limit each endpoint to its logical reservation.
  A store requires a complete account of destination aliases and no code
  subscribers. On a shared physical page the order of loads and stores
  distinguishes a staged group from alternating word copies.
- [Guest RAM](system/pc/memory.rs) first walks both translations without
  updating accessed or dirty bits. Neither endpoint can alias either
  walk. It excludes executable destinations and walks whose accessed or
  dirty bit updates could change code. On other pages, writes stop before
  the first element touching an entry watched for execution, in either
  direction. The ordinary store notification consumes the data watches
  in the committed span once. Only a confirmed transfer sets A/D bits.
  Unallocated RAM supplies zeroes. Only committed translations fill
  the translation cache. A hit requires the same virtual page, access class
  and translation epoch. Control and privilege changes invalidate both
  translations and execution rights. Transfers still walk both endpoints.
- External memory declines by default. Each mapped read, write and device
  callback remains under its owner's ordinary per-operand contract.

## Committed word translations

The [ordinary memory owner](mem/pages.rs) keeps 1,024 primary and
1,024 displaced 4 KiB translations, plus 64 translations of 2 MiB each.
Together the three arrays occupy 49.5 KiB per paged owner on wasm32.
A key includes the full virtual page, access class and translation epoch.
Only a committed walk can establish a translation. A permission probe
may use one but cannot fill the large table.

A large leaf covers a 2 MiB slice when the entire aligned physical
range is private RAM. A 1 GiB leaf can prove the same property for
its current slice. The owner checks the upper bound before publishing
and keeps image, I/O and sparse mappings on their ordinary checks.
A large hit combines the aligned physical base with the low 21 virtual
bits. This saves a walk without joining 512 small translations. Each
4 KiB frame retains its own backing, snapshot and code watches.

During a synchronous call the [emitted lookup](jit/words.rs)
can read the primary and large tables, the page directory and the execution
clock. It checks the primary entry first. Both hits select the physical
4 KiB frame. Cross-page operations still follow the owner's fault order.
A page invalidation revokes the covering large translation for each
access class. A watched page table write invalidates all affected slices
through the shared epoch.

A successful execute probe in [guest RAM](system/pc/memory.rs) watches
every page-table entry in its translation. RAM can answer another probe
for the same virtual page in the same execution epoch with the saved
frame. It recomputes the offset and compares the live frame version on
authorization. Only probe callers see this table. The first real fetch
still commits the accessed bits and installs the code watch. A failed
walk installs nothing. An entry collision costs one more translation.

A primary collision preserves the evicted translation in a slot chosen
using additional bits of the virtual page. On a secondary hit the owner
promotes the same committed translation. A failed walk leaves both tables
alone. A privilege or translation change makes both tables stale at once.
Both lookups are bounded. A stride of 1,024 pages can make every primary
access miss. If the displaced keys occupy distinct secondary slots,
one epoch needs at most one successful committed walk per key, independent
of the number of passes. Keys that collide in both tables can still
require a walk on every access.

A lookup checks the current translation and execution epochs, page
boundary and allocated backing. A write rejects a page with observed
code. For a page with live watches it checks the masks of the first and last
eight-byte entries touched by this word. A word has at most eight bytes,
so these two tests cover the entire write even when unaligned. Any
nonzero mask returns control to the owner before a byte is written.

The page owner keeps two banks for reads and writes. Each bank has
256 entries selected by the virtual page number modulo 256. Each
16-byte entry holds the whole virtual page base and a 32-bit bias
into the stable physical backing. The 8192 bytes of entries have two
64-bit masks, one per bank. Each bit covers four entries. A successful
whole-page refill marks its group. A hit reads no mask. Revocation visits
only marked groups and resets the mask. A page invalidation may leave
a conservative bit until the next revocation. An identity mapping may
use zero bias. An empty slot uses
page zero, except slot zero which uses page one. Neither empty tag
can hit at its own slot, including near the 64-bit wrap boundary.

The unsigned difference between the full effective address and the
base must be at most `PAGE - width` for a single grant. A split request
of up to one page may instead use two independent checks. The second
slot wraps within the same bank. A wrapped virtual address or a gap in
the backing makes the combined request fail. All reads load live bytes.
A range and a scalar share this test. A watched destination permits
only the exact scalar after checking both endpoint masks. Such a
permission cannot replace a reusable page. A disabled view supplies
empty tags and a zero cache pointer, which rejects every refill.

The owner revokes both banks on a privilege change, translation flush,
write to a watched entry or change of executable code. INVLPG clears
only the matching page in the two banks. A new code watch or the first
live table watch clears write grants before observation. Walking an
observed code page also clears grants before changing accessed or dirty
bits. A function return or a new budget alone preserves the grants.

For each permission, the region can retain a pointer to one range of
offsets from an unchanged register. Select the most frequently used
eligible base for reads and for plain stores independently. A partial
definition of a base excludes it. Include each access width in the
exclusive end. The first actual use must authorize the whole range
in contiguous backing. A store additionally requires a reusable write
bias. A page with live watches never supplies one, even if both ends of
the range are unwatched. An unsuccessful probe delegates only the actual
word at the original address. Read-modify-write operations retain both
of their word checks. A callback that can change the mapping clears the
local range pointers and any loop witness. Reads always load
live bytes, so a store through an alias is visible immediately.

Field reads in one funded block may share an ordinary word load
when their union covers every byte, including out-of-order fields. A 32-bit or 64-bit LEA between fields can use an earlier result
but must leave the address registers intact. Both the successful
extraction and the individual fallback preserve program order. A
failure at a later field includes the LEA in the completed prefix.

* A memory ALU, shift or bit update requires both the write and read slots to name
  the same live bytes. Both checks finish before the load. The same
  arithmetic emitter handles register and memory destinations. The
  write and flag publication cannot fault after the checks.
* A direct or register call writes the return address at the decremented
  stack pointer. A return reads the actual target before adjusting the
  stack pointer, including any immediate adjustment. Each produces the
  same stack pointer, destination and continuation decision as the
  ordinary owner. A different target ends the grant after the transfer.
* A miss, a split operand, a watched store, a linked transfer or an
  indirect call through memory goes through the owner. It checks each
  operand in order, updates accessed and dirty bits, delivers precise
  faults and reports revocation. Exchanges retain this contract too.

The engine keeps the page store alive for the grant. The directory has
fixed length, Wasm offsets survive memory growth, and the synchronous
CPU owns the memory until return. The two probes of an update run in
the same module and cannot mutate the translation table. Shared code
receives its current view from the frame on each invocation.

## Changes to a guest mapping

Each physical page used as a page table gets 512 bytes of access masks,
one per eight-byte entry. A committed walk marks the entries it used.
An execute permission probe also marks its walk so a later remap can
revoke the result, even if the probe set no guest accessed bits.
The number of nonzero masks fits in the existing 16-byte Wasm page
descriptor. Adding a second access class to one entry leaves this
count unchanged. Clearing an already empty entry also leaves it
unchanged. A recycled page with zero live masks can keep its allocation
and regain ordinary write grants without scanning 512 entries.

A store takes and clears the masks of precisely the entries it overlaps,
including partial writes. Any watched entry expires the translation cache.
Only a mask containing execute access also expires instruction placements.
Writing a page containing fetched code independently changes its source
version and the execution epoch. A later walk establishes fresh watches.
This keeps a recycled page from repeatedly invalidating unrelated code.
