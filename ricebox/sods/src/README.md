# Follow one Sods launch

Start with [ownership](ownership.md). A launch selects one OS owner,
initializes the CPU and supplies a memory authority. All three kinds of
launch reach the same funded [dispatch loop](execution/runtime/mod.rs).
The ordinary process entry passes through these functions.

| Question | Start here | What to follow |
|---|---|---|
| What are we launching? | [`createElfRunner` or `runImage`](sdk/index.ts) | Capture the source and seed before yielding. Read the selected argv and env elements on entry. |
| How much can run? | [`runProcess`](sdk/launch.ts) | Give this process a grant, charge the work actually done and handle the stop. |
| What crosses into Rust? | [`drive`](sdk/engine.ts) → [`run`](abi/mod.rs) | Service catalog replies within the same grant. Rust owns the CPU and reports why it stopped. |
| What can execute at this PC? | [`Engine::run`](execution/runtime/mod.rs) | Spend the current grant in one loop. Check authority at the live PC before using an entry, compiled code or a scalar rule. |

## Where a machine joins the same loop

1. [`startMachine`](sdk/index.ts) captures the input before yielding.
   [The loader](machine/mod.rs) checks the setup header, RAM, workspace,
   command line and initrd. Loading ends before the first instruction.
2. [RAM](machine/memory.rs) supplies the x86 page walk and permissions.
   [The physical store](memory/pages.rs) holds the committed translations,
   bytes and invalidation watches shared by the owner and the engine. The
   [decoder](cpu/decode.rs) distinguishes protected and long mode.
3. [System instructions](machine/control.rs) and [exception entry](machine/exception.rs)
   update architectural state. [PC devices](machine/ports.rs) only receive
   port transactions. The timer and TSC read one virtual clock.
4. A decode mode change clears the instruction dictionary and placements.
   Switching the 4 GiB address window ends relative plans. Returning to a
   recent window can [reuse a live placement](ownership.md#instruction-fetch)
   after checking execution rights. The work count stays cumulative.
5. Integer vector operations in both machine and ordinary ELF execution
   use [the same lane operations](cpu/packed.rs). MMX aliases the low
   eight bytes of each physical x87 register. XMM has independent storage.

## Choose the input once

- **ELF** — `createElfRunner` reuses the resident compiler. Each call admits
  the requested [file ranges](process/elf_source.rs) and [segments](process/elf.rs)
  into a fresh process with its own input files.
- **Image** — `createImageCompiler` fixes the program and files at translation.
  `runImage` can reuse prepared code and adds each owner's deltas to the
  [Image totals](sdk/work.ts). A fixed Image installs its entry at launch.
- **Wasm bytes or module** — `runImage` starts an independent root. A caller
  using [`image.connect`](sdk/image.ts) explicitly must prove the same program
  before connecting a raw instance. A closed instance stays closed.
- **External OS** — [`startUserspace`](sdk/userspace.ts) delivers one syscall
  at a time to the caller. The [mapped interface](sdk/mapped.ts) also delegates memory.

## Keep one budget until the next grant

Suppose code preparation starts after 3 of 8 units. The process still has
5 units when it resumes in the same turn. A write yields after the syscall
commits. Exit returns the status. A fault preserves the failing PC.

At a checked register loop, [the scheduler](sdk/launch.ts) can ask for a
single grant through the first observation. The [query](execution/runtime/checked_cut.rs)
spends no work. A caller can still choose any smaller or larger u32 budget.
Execution validates the live owner, bytes and position again. Only an exact
match of input registers and budget can reuse an interval from that query.
An unresolved observation leaves scheduling to the normal time estimate.

`units` counts paid work. `retired` counts completed instructions. For a REP
store crossing a missing page, the first byte can be visible with zero
instructions retired. A failed second attempt also costs one unit. Only the
successful retry of that last byte retires the instruction. See
[`run_scalar`](execution/runtime/mod.rs) and the [fault tests](../test/unit/machine.rs).

## Following a known successor

[Engine::run_scalar](execution/runtime/mod.rs) grants time up to the next
device deadline. The [graph](compiler/region.rs) keeps the observed
starts, one row with the PC, rule and [action](cpu/step.rs) per start, and one word of links per
64 adjacent pairs. Replacing a start also replaces its action and cuts
both neighboring links. Publishing code cuts the link into its entry.
No other entry loses its recorded fallthrough.

A bit connects two starts only after an actual sequential transfer.
Two rules in one live placement share its permission. A link across
placements instead carries the execution epoch and placement revision.
Starting anywhere in the middle, count consecutive set bits up to the
remaining budget and the planning window. This also works for a prefix
that ended at a missing successor or handed off to compiled code.

[Engine::execute_prefix](execution/runtime/scalar.rs) borrows the resulting
slice once. Each row applies one ordinary effect. A memory operation can
fault or change either owner. Check both before advancing to another row.
A direct branch selects its observed arm. A computed target must match
the actual PC. [Graph::arrive](compiler/region.rs) reuses the same grant
or a destination with a current stamp. Otherwise it checks the placement
at the reached PC. Closed entries, scheduling and deadline checks keep
their ordinary priority.

The endpoint ID minus the start ID counts completed predecessors.
Retirements are visible to each branch observer. The first attempt pays
before I/O. Settle additional attempts and placement hits at dispatch or
before asking the owner to run a group. A failed instruction still pays
one attempt and exposes its own PC. See [execution rights](ownership.md#instruction-fetch).

The interpreter and generated code share [control transfers](execution/interpreter.rs).
Calls write the real stack and returns read it. An indirect jump or call
always reads its current operand, even after a repeated destination. The [region
builder](compilation.md#dynamic-compilation-work) can join matching
successors and always materializes an unexpected destination.

A proposed memory transfer can use this same grant. A refused proposal
spends nothing and the CPU follows the already chosen edge. An entry,
preparation, host effect, string instruction, machine operation or
change of code can end the run. Both kinds of placement reuse contribute
to `placementHits`.

## One page at a time

[REP](execution/interpreter.rs) and [ordinary loops](execution/runtime/stream.rs)
use one [transfer](memory/repeated.rs). Each endpoint has a first address
and a direction. The owner clips the grant to whole groups within its
current pages and logical reservations. A scan tests a word against an
invariant or a second input. It includes the first stopping pair.

For a loop, the [branch observer](execution/loop_observation/mod.rs)
suggests at most one discovery per backedge in each aligned window of
128 retired instructions. Leaving the loop cannot reset that window.
A completed transfer also earns a single retry at its head so a long
copy can cross pages. Discovery checks each live instruction as it goes.
An unsupported operation ends the walk immediately. A later pass starts
from current placements and values. A plan covering the closing branch
keeps priority across budget cuts. A shorter compiled prefix still
allows a whole group. Sum the signed increments in each effective
address, including the index scale. Both endpoints must advance by
exactly one contiguous group per lap. A comparison or an arithmetic
update bounds the number of laps. The final group supplies the scratch
registers and flags. A partial lap remains ordinary scalar work.

## Follow an optimization only when needed

- [Fetch](cpu/fetch.rs), [decode](cpu/decode.rs) and [step](execution/runtime/scalar.rs)
  explain the ordinary instruction. [Memory](memory/mod.rs) owns mappings and
  the [span index](memory/index/mod.rs) holds the sources of each instruction.
  See [ownership](ownership.md) for revocation, revalidation and eviction.
- [Program admission](abi/program.rs) can install a [resident prefix](compiler/wasm/entry/resident.rs).
  [Entry dispatch](compiler/wasm/entry/mod.rs) rechecks the current continuation.
- The [graph](compiler/region.rs) and [emitter](compiler/wasm/mod.rs) prepare code.
  [Published versions](execution/compiled_code/mod.rs) require live bindings for
  this owner. For loops follow [handoff](execution/runtime/handoff.rs) and
  [source versions](execution/compiled_code/handoff.rs).
- [Register effects](cpu/effect.rs) describe one instruction and a run of
  repeated instructions. [Discovery](compiler/wasm/entry/register_span.rs)
  builds one tape in instruction address order. A conditional or direct
  return closes a lap. Two adjacent arms may share a header and a single
  subscription, with paid positions and invariant inputs for each arm.
  An inner return ends outer discovery. An ordinary tape checks the current bytes and stops at
  the next protected start. A [checked tape](execution/loop_cut/cut.rs) also holds
  the owner's live code subscriptions. Both use [one executor](execution/runtime/checked_cut.rs).
- [One lap](execution/loop_cut/polynomial.rs) gives [updates and observations](execution/loop_cut/polynomial/symbols.rs).
  [Independent updates](execution/loop_cut/polynomial/independent.rs) can be repeated
  separately only after checking their data and flag dependencies.
  The [orbit](execution/loop_cut/polynomial/orbit.rs) determines the first event:
  a certified guard is solved as [dyadic cosets](execution/loop_cut/polynomial/coset.rs),
  any other guard is read lap by lap.
  The executor skips only whole silent laps and finishes at the actual
  instruction boundary. See [costs](../PROOF.md#fixed-width-execution).
- [Linux calls](process/syscalls.rs), [files](process/files.rs) and
  [transport](abi/transport.rs) determine the result visible after I/O.

See the [process contract](process.md), [compilation rules](compilation.md)
and [test map](../test/README.md).
