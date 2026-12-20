# One CPU, one grant, one owner of OS effects

[Engine::run](execution/runtime/mod.rs) has a single work counter and a
single retirement rule. A launch supplies the initial registers, memory
authority and one environment. A compiled rule and a scalar step have
the same observable boundary. A failed instruction leaves its PC at
the fault. A partial string operation can consume units without retiring.

| Environment | Input and memory | Action at SYSCALL |
|---|---|---|
| Local | ELF and Sods mappings | The embedded [process](process/syscalls.rs) handles its supported calls. |
| Delegated | ELF or explicit external memory grants | A pending call and its ticket are returned to the external OS. Only its matching reply resumes the task. |
| Guest | Kernel handoff, guest physical pages and CPU-controlled translation | Enter the guest handler using architectural state. No process service or callback can satisfy a guest syscall. |

[TSLinux](../../tslinux/README.md) is an external OS. It owns Linux policy,
the VFS, signals, task scheduling and any virtual address grants it supplies.
Sods owns instruction semantics, guest flags, accesses and retirement. In
a machine, guest Linux owns OS policy, while Sods implements the CPU and
board. A boot loader can prepare RAM and registers once. It cannot decode
instructions, grant work, supply a syscall result or synthesize console output.

A host chooses the environment before the first instruction. A failure
stays with that owner. Privileged instructions and changes to the address
space must never confer privileges on an ELF or a delegated task.

## Instruction fetch

The decode key is a mode and a byte string. An executable placement also
needs a full address, a live generation in the [span index](memory/index/mod.rs)
and rights to all of its source bytes. All windows and pinned leases
share 65,536 generation slots. One 16-byte placement stores the slot,
generation, decoded rule ID and the exact slice of that slot. Starts at
different offsets can overlap. Each retains its own rule and length.

The decoder requests a prefix only when it needs the next byte. The
default owner returns one byte. Ordinary RAM can grant the rest of the
instruction buffer up to the end of that page, at most 15 bytes in all.
Only bytes consumed by the decoder count towards `fetched` and enter
the placement. A refill across a boundary has its own permission check
and can fault at the first byte on the next page.

The owner determines the unit of invalidation.

* Local mappings use reverse links for precise byte writes and remaps.
  Only watched mapping IDs occupy the table.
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
offsets fit inline. Further lookups split an offset into 10 directory bits,
10 page bits and 12 bits within the leaf. Only visited directories and
leaves are allocated. The current window and three recent
ones each pair a placement table with a bounded control-flow graph.
The graph keeps two vectors indexed by start ID. One stores observation
and dependency records. The other stores each PC, decoded rule and
[scalar action](cpu/step.rs) together. An operand, fault or final PC
can use the row already being executed. Replacing a placement rewrites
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

Look up a start once, first by the pending edge if its PC matches, then
by the window's address index. Use that ID for both the rule and its placement handle.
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
returns every remaining slot once. A mode change releases every window
and clears the decode dictionary. There are at most three parked windows.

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
live. The [scalar loop](execution/runtime/scalar.rs) abandons the rest of
the slice on the first such change. Only system, host and string operations
need the whole engine. They always end a slice.

The graph assigns one bit to each observed fallthrough from ID i to i+1.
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

A direct branch chooses an arm already tied to an immutable PC. A return
or indirect branch compares its actual PC to the observed destination.
A current destination stamp or the still-active shared placement supplies
the grant. If neither applies, a slot lookup or a committed fetch receipt
must establish it. Failure hands off at the reached PC. A permission probe
alone cannot authorize an instruction. Arrival work and promotion checks
still run for real entrants, even on a shared placement.

The [general Wasm emitter](compiler/wasm/mod.rs) gives each basic
block a label. A forward edge branches to it directly. Backward edges
use the loop selector. In a self-contained observed region the same
table can enter a block from another binding or from ordinary dispatch.
The original binding owns every dependency and the one host function.
A table entry supplies its root and selector. Check the exact destination
PC in the current plan before validating its permissions. An independently
bound root takes priority. An authorized cursor retains its own operation
ordinal and scope.

The input PC is the actual destination. The displacement origin is
the plan entry, supplied in LAST until the first instruction retires.
A grant cut or failed guard materializes the exact retired prefix,
including the last PC and the next actual PC. An ordinary chain of
generated calls consumes one device grant. Each call validates the
next binding and pays for its own work. The graph observes only the
last paid edge before returning to dispatch. A refusal spends nothing.
An interrupt boundary, an explicit handoff, a window change or a fault
ends the chain. Outstanding owner obligations prevent grouping.

An observed plan may outlive its original mapping. Check its captured
spans before offering it to the host and again when the asynchronous
reply arrives. A revoked binding can earn one new attempt at a subsequent
observed return. A failed compilation cannot repeatedly trigger that retry.
Binding an entry also resets its admission count. A live binding takes
priority over ordinary admission. If the binding is lost, fresh arrivals
can pay for a new bridge even when no loop returns to the entry.

[Generated code](execution/compiled_code/mod.rs) tracks two independent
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

The machine and the engine borrow [one physical store](memory/pages.rs).
A word access compares the page, access class and mapping epoch in the
same translation cache used for byte access and fetch. A miss calls the
[owner's page walk](machine/memory.rs). Only a committed access fills
a slot. Probes leave guest accessed and dirty bits unchanged. No borrowed
address escapes a read or write. The store checks for code and page-table watches before
updating their metadata. A split read visits both pages in order. A split store
resolves both ends before writing either half. All RAM writes pass
through the same per-page watch updates. External readers and address
hooks keep their per-operand checks.

Resident reads and permission probes visit each touched page once.
A store validates the entire operand before committing the first part.
The first two page descriptors fit inline. The index processes one
interval per page, visiting overlapping watches in address order.
A syscall that allows a partial copy still commits its accepted prefix.

Moves and scalar integer arithmetic use the same operand reads and writes
for register and memory destinations. Arithmetic computes the result and
flags together. A required write must succeed before the new flags are
visible. Comparisons and tests have no destination write.

A single memory operation uses the owner's normal read or write.
For a pair, [the interpreter](execution/interpreter.rs) checks both
permissions in instruction order before materializing the first external
access. This includes read-modify-write, stack transfers, indirect calls
and the two memory operands of a string element. A refusal leaves the
instruction at its original PC and counts one attempted unit.

## Authority for a repeated access

A [request](memory/repeated.rs) carries no reusable memory permission.
Both addresses are limited to one page, and the count is bounded by the
current CPU grant and the next device edge. Each owner decides while it
holds the memory. Failure leaves the original instruction to perform its
ordinary access checks and deliver any fault.

- Local mappings also limit each endpoint to its logical reservation.
  A store requires a complete account of destination aliases and no code
  subscribers. On a shared physical page the order of loads and stores
  distinguishes a staged group from alternating word copies.
- [Guest RAM](machine/memory.rs) first walks both translations without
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

The [ordinary memory owner](memory/pages.rs) keeps 64 primary slots
and 64 slots for displaced entries. During a synchronous generated call
it can lend the primary table, page directory and live execution clock to the
[emitted lookup](compiler/wasm/words.rs). A translation records the
physical base, the exact access class, the full virtual page and the
translation epoch. It never caches a loaded value. Only a committed
walk installs it.

A successful execute probe in [guest RAM](machine/memory.rs) watches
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
Both lookups are bounded. A stride of 64 pages can make every primary
access miss. If the displaced keys occupy distinct secondary slots,
one epoch needs at most one successful committed walk per key, independent
of the number of passes. Keys that collide in both tables can still
require a walk on every access.

A lookup checks the current translation and execution epochs, page
boundary and allocated backing. A write rejects a page with observed
code. For a page with a table it checks the masks of the first and last
eight-byte entries touched by this word. A word has at most eight bytes,
so these two tests cover the entire write even when unaligned. Any
nonzero mask returns control to the owner before a byte is written.

Within one invocation a hit can authorize the entire page for that
access class. Each class keeps a full virtual base and a Wasm address
bias in locals. The unsigned difference from that base must be at most
`PAGE - width`, including near the end of the 64-bit address space.
The bias converts the low 32 bits to the backing address. A zero bias
disables reuse, even for an identity mapping. A write to a page with a
table can authorize only the tested word. It leaves no reusable write
bias, even if both tested masks are clear.

A memory callback can install a table on a former data page, change a
mapping or revoke executable code. Before any such callback the emitter
either clears both biases or ensures the call exits the region. The next
lookup reads the live descriptor and epochs again. A register-only
operation cannot change this authority. Each read loads the current bytes,
including stores through aliases since the previous read.

* A memory ALU or bit update requires both the write and read slots to name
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

A store takes and clears the masks of precisely the entries it overlaps,
including partial writes. Any watched entry expires the translation cache.
Only a mask containing execute access also expires instruction placements.
Writing a page containing fetched code independently changes its source
version and the execution epoch. A later walk establishes fresh watches.
This keeps a recycled page from repeatedly invalidating unrelated code.
