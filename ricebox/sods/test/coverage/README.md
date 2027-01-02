# Coverage of the execution model

`scaling.ts` runs one loop per case in the Direct path at two sizes.
The register loops are in `register-cases.ts`, the memory operators in
`memory-cases.ts`, and the loops on stack cells, slices, arms, calls,
jump tables, vector registers, inner loops and small buffers in
`cell-cases.ts`.
Each loop must exit and write exactly like native Linux. A loop is
*solved* when the larger size costs no more than the smaller one plus a
fixed compile time; otherwise its laps ran one by one (*linear*).

    SODS_WASM=compiler.wasm node test/coverage/scaling.ts [filter]

The filter matches a case label, for example `memory` or `guards`. Each
area was checked against the Lean model
([`proof/Execution.lean`](../../proof/Execution.lean)), the Rust tests
and this runner. Every runner loop is exact. What is still open is
listed under [Open](#open).

`random.ts` looks for a wrong answer instead of a slow one. It writes
random loops, with nests, arms, cells, buffers, vectors, calls and moving
pointers, runs them with and without compiled regions, and compares
every register, flag and buffer with native Linux. It prints the first
program that differs. It found registers left stale after a loop, and a
stack pointer that generated code did not hand to a lap with calls, and a
doubleword below zero that added a carry to a whole word.

It had no search, a loop that leaves in the middle of its lap, and four
wrong answers hid there. A branch taken to stay was read as one taken to
leave, which made GCC ask for a negative amount of memory. A comparison of
two streams in the memory of a full system compared the first with zero. The
interpreter's group transfer ran on through the stopping lap. The carry after
a search came from an update before its comparison. Searches of all these
forms are now a part of the random programs. The first two need a whole
system to show; `linux/test/batch.mjs` with `gcc` and `mapping` runs GCC in it.

Instructions that generated code hands to its owner are part of the programs
too: single string elements in both directions and across a page, the x87
stack with exact and rounded results under five control words, rotates
through the carry, and scalar doubles with NaNs, denormals and results at
both ends of the range under every rounding mode. The first version of that
path read `paddq` between registers as a load from address zero.

    SODS_WASM=compiler.wasm node test/coverage/random.ts [seed] [seconds]

| Area | Lean | Rust tests | Runtime |
|---|---|---|---|
| Execution and skipping | `runBatched_eq`, `target_correct` | `exec` paid accounting, orbit budget windows; `test/unit/exec/stream.rs`: an arm entry as the short lap's exit | a fixed number of outputs or system calls over 2^20–2^26 laps costs the same: about 2 µs per event |
| Closure of the transition | `Formula.execute_eq` | `products_close_at_the_degree_the_lap_requires`, `a_quadratic_order_is_solved_by_monotone_pieces_in_every_window`, `polynomial_words_match_a_direct_walk` | affine, cubic and cross terms, an order on a quadratic, xorshift feedback (a GF(2) matrix) and x = x·x + c (a 2-adic contraction, found as a cycle) solved |
| Unobservable disturbance | `LinearBridge.observability_finite`, `unipotent_admitted` | `nonzero_leaks_first_at_the_last_recurrence_word`, `a_register_dead_after_the_exit_need_not_close`, `a_difference_closes_while_its_terms_do_not` | a register dead at the exit and a disturbance that cancels in the guard are solved: the orbit closes the span of what is observed |
| Transient, period, degree | `horizon_exact`, `loss_le`, `vanishing_prefix` | `transient_hits_inside_at_and_after_the_boundary`, `every_period_and_every_short_horizon_match_the_oracle`, `a_period_three_rotation_with_drift_skips_the_whole_budget`, `nonzero_only_needs_the_recurrence_prefix`, `an_ungated_period_falls_back_to_direct_reads` | LCG, reversal, `x = 3x` and an `xchg` rotation solved |
| 2-adic roots | `first_root`, `height_bound`, `Compact.leaves_bound` | `test/unit/solver/coset.rs`: every family against evaluation; cosets plus splits below 2d | |
| Compound guards | `CosetDiff.insertCoset_partition`, `collapse_length_le`, `firstMatchCollapsed_eq` | atoms combine by first exit; no partition is built | OR, AND, `jl` (SF ≠ OF), `jbe` (CF ∨ ZF), `test` against a low mask, and an unknown memory predicate solved |
| Memory operators | none | `test/unit/exec/stream.rs`: folds, compare, search and rotated scan against the interpreter at every budget | fill, byte copy, LZ77 copy, strlen, memcmp, byte sum and Horner hash run as page transfers at 1.8–2.9 ns/byte |
| Restoration and hybrid | | orbit restoration and budget tests | restored state exact at every size; warp, step, warp is solved between its arms |
| Cells, slices, arms and calls | `cells_run`, `cells_frame`, `slice_run`, `composed_run`, `held_run`, `claimed_run`, `low_bits_add`, `top_byte_add`, `top_byte_tests` | `test/unit/exec/stream.rs`: stack cells, a framed callee, a call through a slot, a byte cell, a division, a conditional move, a ring of cells, two cells and a jump table against the interpreter at every budget | a stack counter, a locked one, int locals compared with `jl`, a RIP global, a pointer read from a slot, a byte cell, a ring of four cells, a pointer between two cells, a callee with a frame, a call through a slot, a nonlinear, byte or divided invariant, three arms, a conditional move and a saturating add solved: 0.03–0.12 ns a lap at 2^26 |
| Jump tables, vectors, nests and buffers | `rewritten_run`, `kept_part`, `symbolic_run`, `affine_run`, `counted_run`, `triangle_add`, `claimed_run` | `test/unit/exec/stream.rs`: nests, inner counts that move with the outer lap, vector lanes, their shifts and products, a buffer filled, summed, copied or scanned every lap, a table walked from outside a region, and a dead counter the exit still reads | tables of period three and five, vector sums, xorshift and dword products, nests of two and three loops, a triangular nest, a sum of the inner index, doublewords from the outer index, five loops over a small buffer and a system call that only answers solved: 0.01–0.6 ns a lap at 2^24 or 2^28 |
| Complexity | `total_little_o_linear`, `liftWork_le_three` | `test/unit/exec/stream.rs`: a chase into a cycle and a null-terminated list walk | 2^28 laps in under a millisecond; a pointer chase over a ring costs its ring, not its laps |

## Open

The case of area `open` runs lap by lap; it is exact. Measured at
2^24 laps:

| Case | Per lap | What it needs |
|---|---|---|
| inner count from a multiply | 4.4 ns | the inner count is the high bits of a linear congruential generator, so it changes every lap and no polynomial or period gives their sum |

One step per outer lap remains. The engine used to answer each inner loop
itself, at 2 µs a time and 70 ns a lap. A loop that keeps gaining less than
its answer costs is now [left to translation](../../src/jit/entry/register_span.rs),
where 2^24 laps take 73 ms instead of 1,170. The same holds for two nests whose outer
lap changes a word by a product and an XOR. With a limit moved outside, 2^28
laps took 9.0 s and take 0.15. With a shift inside they take 0.78 s, 2.9 ns a lap
of six instructions.

Every other register loop is solved, the triangular nest with its outer
laps: 2^28 inner laps take 2.5 ms.

A proof is not free, and a program that starts runs most of its loops for
a few laps. A loop none of whose paths closes is never offered. A loop
around others is first proved at its 16th return. An offer that gains
fewer than 2,048 instructions makes its latch wait, doubling up to 4,096
arrivals, also across entries of the region, so a later long run loses a
bounded number of laps.

A memory loop reads or writes each element once, so it stays linear. What
can fall is the cost of an element. Fills, copies, scans, sums, Horner
hashes and compares run as page transfers: 1.0–2.5 ns per byte at 2^22
bytes. A small size hides this behind the fixed cost, so the runner
prints some of them as solved.

Every other form runs lap by lap. The list had no such case, which hid
that a process asked the host for each word: only the full system kept
the pages it had checked. Now compiled code of a process keeps them too
([page grants](../../PROOF.md#page-grants-without-a-page-walk)). Two runs
of each compiler, in nanoseconds per lap at the larger size, with program
start and compilation:

| Loop | Before | After |
|---|---:|---:|
| XOR of bytes | 18.3, 18.7 | 9.3, 9.1 |
| count of matching bytes | 20.1, 17.4 | 9.2, 8.6 |
| add to every byte | 119.8, 109.2 | 7.9, 7.8 |
| XOR into every quadword | 117.9, 114.9 | 20.4, 12.5 |
| increment one word in 64 bytes | 143.1, 142.8 | 82.8, 65.8 |
| copy by 16-byte vectors | 113.5, 114.9 | 37.0, 25.7 |

What else remains is a fixed cost: about
2 µs for each output, and about half a millisecond to set up a guard on
memory that the solver cannot read (measured at 2^12 laps only).

### Loops of the operating system

The cases above are not the loops a kernel spends its time in. An
instrumented build stepped `linux/test/bench.c` one instruction at a time
and counted every taken backward branch. The figures are shares of all
instructions of a request, with its process start. A run is at least four
laps in a row on one path.

| Request | In such runs | Largest loops |
|---|---:|---|
| 30 forks | 33% | REP copies and clears 18%, unmap_page_range 9%, start of the program 2% |
| 10 execs | 26% | REP 7%, unmap_page_range 7%, file_fault 3%, start of the program 2% |
| 300 first touches | 42% | REP clears 13%, start of the program 8%, freeing pages 7%, unmap_page_range 5% |
| 100 mmaps, 100 opens, 200 pipe transfers | 21–23% | start of the program 8–13% |

REP runs are single transfers already. copy_page_range, 13% of the forks,
is mostly missing from the first column: its path rarely repeats four
times in a row.

The others are still linear. A lap of unmap_page_range or copy_page_range
handles one page and writes that page's own table entry and counters, so
N pages need N writes, whatever the proof. The start of a static program
walks its exception table, whose records have different lengths and are
each read once. What can fall is the cost of a lap, 70 to 120
instructions a page. Taking one lap apart showed three costs that are not
part of it. Removing the first two did not make a warm lap faster. The limit
is the number of guest instructions, at about 1.2 ns each, and the kernel's
[configuration](../../linux/ARCHITECTURE.md#the-kernels-own-configuration)
lowers it: with folios one lap handles up to 16 pages. The three costs:

- **Transfers between regions.** The call to a helper such as
  vm_normal_page left the body ten times a page. Samples were taken only
  right after an entry from the host, so an edge inside a long loop was
  never seen, and cold edges filled the tree before hot ones. With even
  samples and hottest edges first, a request that forks over 1,000 pages
  64 times makes 236,000 transfers instead of 612,000.
- **The status word.** Shifts of page numbers rebuilt all flags, and kept
  alive the ones from before. A shift is now a recipe that is only read
  at an exit.
- **Page checks.** Each distinct address is still checked once per lap.

The operation `pages` of `linux/test/bench.c` measures this lap; see
[its results](../../linux/ARCHITECTURE.md#operating-system-costs). A run
of entries of one kind could still be handled together, as a map over the
table plus one count for each page. That is not done.

## Operating system patterns

`system.ts` runs the patterns a kernel takes on every system call as
kernel-mode loops on the bare board. The marginal cost of a lap is the
difference between 2^14 and 2^20 laps, the best of five runs each;
host transitions are counted between 2^12 and 2^17 laps. Cases that
make many calls per lap divide both sizes by 2^6. Each case must end
with the same registers, flags and data page as the scalar run. The
runner reports the marginal cost of a lap, the generated Wasm bytes per
emitted guest instruction (`B/ins`, deterministic; it includes the
loop's own budget and dispatch), and every host transition a lap still
takes: an owner effect, a region target lookup, a slow read, a stack
transfer, or an instruction retired outside generated code (`scalar`).
A case with none stays on the fastest path. Timings on this 4-core
container move by about 2 ns between runs.

    SODS_WASM=compiler.wasm node test/coverage/system.ts [filter]

| Area | Compiled | Falls off, per lap |
|---|---|---|
| control | register body 0.2 ns, memory update 6.0 ns, push and pop 4.7 ns | |
| calls | direct call 9.6 ns, chain of three 24.2 ns, indirect call in a register 9.2 ns, indirect call through memory 10.3 ns, jump through a register 2.4 ns, jump table in a called function 23.1 ns, function with a frame and two saved registers 21.4 ns, returned value tested 5.6 ns, call to another page 7.8 ns, stack frame locals 21.1 ns | |
| footprint | | one kernel-shaped function called 256 times: 28.3 ns a call; 256 distinct copies: 31.4 ns a call. Both in steady state |
| returns | exact: an inlined callee that ends in a compiled block, a callee that drops its return address, one that returns past its call, and recursion of 40 levels | |
| interrupts | cli and sti 6.6 ns, pushf, cli, popf 11.5 ns, irq save and restore 11.7 ns, popf restoring arithmetic flags 7.7 ns, nested popf with interrupts masked 15.1 ns | iretq to the same ring: one effect, 98 ns |
| atomics | lock xadd 4.6 ns, lock cmpxchg 4.7 ns, xchg 4.1 ns, lock bts and btr 4.5 ns | |
| per-cpu | gs-relative access 8.0 ns, swapgs pair 3.7 ns | |
| strings | rep stosq of 64 bytes 10.4 ns, rep movsq of 64 bytes 15.3 ns, a page clear 39.1 ns, rep movsb of a page 41.2 ns, 0 to 63 bytes 11.1–11.7 ns, a copy down over itself 14.6 ns, an SSE2 compare of 16 bytes 10.7 ns; one element without REP: movsb 9.6 ns, movsq backward 14.0 ns, lodsb and stosb 22.7 ns, cmpsb and scasb 22.5 ns | a copy that repeats its prefix, a backward copy, an operand across a page: one effect each, 131–248 ns |
| floating point | convert and compare a double 6.5 ns, x87 load, add and store of integers 28.9 ns | an x87 result that has to be rounded: one effect |
| boundaries | call to a function compiled first from another site 20.8 ns, jump to a compiled block and back through a register 20.4 ns, a kernel-shaped function compiled first 23.8 ns | |
| paging | page-table entry write 7.2 ns, load from a written page or from one never written 0.0 ns, a page first written on the way 4.7 ns | invlpg: one effect, 19 ns; cr3 reload: two, 30 ns |
| system | pause 2.5 ns, rdtsc 3.7 ns | |

POPF in ring 0 runs in generated code. It reads the stack word through
its page grant and writes the flags it may change; the owner keeps a
miss, a change of TF, RF or AC, and an IF that turns on before
interrupts were checked for the grant. The kernel saves and restores
the interrupt flag this way around every lock it takes with interrupts
off (`pushf; pop; cli` ... `push; popf`). Each restore used to be an
owner effect: pushf, cli, popf measured 30 ns.

An update of memory (`add`, `adc`, `inc`, locked or not, and the
exchanges) checks only the write grant. A paged write grant is a
present, writable leaf; x86 has no write-only page, so the same backing
also grants the read, and the separate read probe is gone. The hit arm
also keeps the flags in their local instead of storing them to the CPU
and loading them back; only an owner that retired the instruction
reloads them, and a fault exits with the flags from before it. Before:
memory update 10.0 ns, lock xadd 9.7 ns, xchg 6.5 ns, lock bts and btr
7.3 ns, page-table entry write 14.1 ns, measured with the same runner
at the earlier sizes. End to end the change is inside the noise of
`os-bench`: a fork makes a few thousand such updates.

What the footprint cases expose, and the loops above do not, is the
cost of a call between regions. A kernel path runs thousands of
distinct functions a few times each. A callee that already owns its
region is not inlined: each `call` leaves the caller's region and
enters the callee's, and each `ret` comes back the same way, so a
16-instruction function costs 28 ns hot and 31 ns across 256 copies.

These two cases once reported 33 and 48 ns, with 5.5 target lookups and
15.8 scalar instructions a lap. Most of that was the first thousand
laps, while code was still being compiled. The runner now warms for 700
grants and counts exits over the grants it times. In steady state the
same tree took 37–38 and 35–36 ns, and keeping the caller on the native
stack brought them to 28–31 and 31–32 ns. The cost no longer depends on
the number of call sites: 8 to 256 sites of one leaf function all take
18–19 ns a call. Fork time did not change measurably (six alternating
runs, mean 616 µs before and 634 µs after, fastest 561 and 554 µs).

The boundary cases isolate that transfer. The callee or block is
compiled first from another site, so the lap's own region reaches it
through the generated dispatcher. In the same run an inlined direct
call cost 8.2 ns and a jump through a register 2.3 ns, so a hot
transfer between regions, both ways, adds 15–16 ns: about 8 ns for each
entry into a region.

A fork enters a region 4,607 times. It leaves on a `ret` 2,090 times,
on a `call` 1,315 times and on a static edge 1,151 times; 2,469 of the
entries go through the dispatcher. It also calls the owner 254 times
for an effect, 140 times for a target lookup and 36.6 times for a slow
read. A V8 profile of 1,000 forks, with ticks mapped onto byte ranges
of each generated function, put 5.9% of all ticks in region
prologues, 14.0% in the exit and dispatcher, and 5.5% in block
dispatch and budget checks. At 8 ns an entry the transfers themselves
are about 37 µs of a fork, a small part of that share. The rest was
the cost of running code that is not in the cache.

Where the code sits turned out to be the limit, and three changes
follow from it. None of them removes a transfer.

- V8 places each module's code apart from the others, and a fork runs
  hundreds of regions that were one module each. The host now packs
  the bodies of all live linked regions into one module once the set
  has settled ([linked.ts](../../src/sdk/linked.ts)). Packing takes
  3–6 ms and happened four times from boot to the steady state.
- Misses, owner calls and refusals carry a branch hint, so V8 moves
  them and their register spills out of the hot path. Node 22 reads
  the hints only with `--experimental-wasm-branch-hinting`; without
  it the section is ignored.
- Every region carried its own copy of the dispatcher. After packing,
  the exit was the largest part of the time in generated code: 22.9%,
  against 15.3% for page-grant checks, 10.2% for the rest of a load,
  8.7% for calls and 8.4% for block dispatch and budget checks. All
  regions of a module now end in one shared link function. A fork took
  654–682 µs with it and 731–804 µs without (three runs each).

The shared function costs a tight loop something: a jump to another
region and back measured 13.4–13.9 ns before the three changes and
19.1–19.8 ns after (two runs each). It pays off once the regions no
longer fit in the cache, which is how a kernel path runs.

A profile of 12,000 forks after these changes splits a fork into 56.8%
regions, 12.3% link function, 14.3% engine code in Rust, 9.4% host and
1.5% page lookup and string functions. Within generated code, moving
between regions and calling are the largest part: link function 16.9%,
calls 8.7%, returns 5.7%, function entry, prologue and exit 13.4%.
Page-grant checks take 16.2%, block dispatch and budget checks 8.7%.
Half of the link function's time waits for one load, the cached
resolution of the target.

Four other suspects were tested on this tree and are not the limit.
All fork times are the best of 16 batches.

- Page-grant checks. A prototype without the safety proofs kept guest
  RAM contiguous and reached the kernel's direct map and image with a
  subtraction, one bound and an addition. Of the checked accesses, 96%
  took that path (35,698 a fork, 1,586 did not). A fork took
  595–688 µs, against 574–694 µs with grants (five runs each). The
  processor runs the checks beside the work, so direct access to
  Wasm memory was not built.
- Data TLB misses: 594–599 µs with guest memory on huge pages,
  602–709 µs without (three runs each).
- Instruction TLB misses. Moving all generated code to huge pages in a
  running process left the median batch where an untouched process
  also ended: 565–652 µs against 602–610 µs.
- V8's tiers. About a fifth of the time in regions is still baseline
  code, but tiering up 13 or 130 times earlier gave 516–594 µs against
  554–574 µs (three runs each).

Page grants are also kept per privilege. A system call used to clear
the whole table twice, and a fork refilled it 1,274 times, 1,227 of
them for kernel addresses. A switch now selects the other table, and a
new address space clears only the lower half. By itself this was
inside the noise for a fork, and a getppid went from 1.2–1.3 µs to
1.0–1.1 µs.

Two ways to make fewer transitions were measured and rejected.
Inlining callees and jump targets that already own a region cut
entries from 4,607 to 3,444 a fork, but the fork took 2,117 µs against
1,839 µs (one run each). Moving the TLB hit check out of line into one
helper per module made the code smaller, but the fork took
1,818–1,964 µs against 1,530–1,732 µs (three runs each). Both were
measured with one module per region. Repeated after packing, inlining
still gave no gain: 768–891 µs against 699–770 µs (two runs each).

A page that has never been written has no backing. Its loads go to one
shared zero frame through an ordinary read grant. The first store still
goes to the owner, which allocates the backing and revokes every read
grant. These loads used to be a slow read each, 16.3 ns.

`rep stos` and `rep movs` with flat 64-bit addresses run in one more
function shared by all regions of a module. It takes a forward REP that
fits the grant and one page per operand, checks both page grants, and
then writes everything; any other case goes to the owner before the
first element. A 64-byte fill took 115 ns as an effect. Counted at the
owner's imports, a fork went from 241 to 104 effects, an exec from 2,757
to 1,543, and an mmap with munmap from 36 to 5. In `os-bench` the
difference is inside the noise: at about 100 ns each it is about 14 µs
of a fork.

The comparison with the scalar run used to take 64 laps, which is below
the 4,096 arrivals that start a compilation, so it compared the
interpreter with itself. It now takes 8,192 laps, requires that the
first run used generated code and that the second never did, and covers
four pages. The string function had a wrong exit when only the source
page was missing. The old comparison passed it, the new one does not,
and a boot of Linux showed it as a corrupted user stack.

The footprint cases also show the admission threshold: a start that
is not in a batch image needs 4,096 arrivals before it is compiled, so
both sizes first call every function 4,200 times. Kernel text is not in
the batch image, but this threshold does not hold back a fork: after
2,000 forks a fork retires about 18,500 instructions outside generated
code, and after 6,000 forks the same number.

Locked updates of memory use the same single-word read, change and
write as any other update of a plain page: one CPU makes the lock
prefix an ordering no other observer can see. They used to take an
effect each, and a plan whose only memory access was an exchange had
no page lookup at all.

Indirect calls and jumps share the generated stack transfer of a
register call. A target in memory is read through its own page grant
first, and nothing commits unless that read and the pushed word both
hit; a miss takes the owner as before. Through memory they used to take
an effect each, 70 ns, and a jump through a register 19 ns.

The dynamic loader compares symbol names with SSE2. Its byte shifts
(`pslldq`, `psrldq`) had no generated form, so every region holding one
stepped each instruction on the host, about 2,200 instructions per
exec. Packed shifts now compile as Wasm shuffles and lane shifts with
the x86 out-of-range result, and 16-byte moves go through one page grant.
Host-stepped instructions per exec fell from 2,944 to 891.

Three admission states also held host-stepped code forever. A
fragment declined as too short waited only for a new edge, so a jump
table target such as `xor %eax,%eax; ret` stayed on the host however
often generated code reached it; another full count of those exits
now earns one more review, which may offer it. An offer whose walk found
no plan stayed marked as offered and is now open again. And `cld`, which
begins the page fault entry and string routines, had no generated form,
so the walk there found nothing to offer.

A jump table cycles among more than two destinations, so its jump
never showed a repeated target and its plan held none of them. An
indirect jump that reaches a third destination now counts up to eight
in a small table; every destination seen at least twice becomes an
in-plan label, and the generated code compares the actual target with
each in turn before it leaves.

`cli`, `sti`, `swapgs` and `rdtsc` no longer call the owner on the
common path. The word view's clock is the live execution epoch, whose
low bit is the privilege, so generated code knows it runs in ring 0
before it masks interrupts or swaps the GS bases (the kernel GS base
now lives in the CPU state). `sti` unmasks in generated code only when
the grant began unmasked and has already checked its interrupt
deadline, or interrupts were never masked, and only when the next
instruction runs before any boundary, which keeps its interrupt shadow.
`rdtsc` computes the same count from the grant's end and the remaining
credit. In the real kernel, owner calls per fork fell from 617 to 262
and per exec from 3,538 to 2,323: no `cli` or `swapgs` calls remain,
and 14 of 161 `sti` per fork still need the owner. Each call was only
tens of nanoseconds, so wall time per operation stayed within noise.

Resume flag. A page fault saves RF in its frame, and the `iretq` that
returns from it restores RF. RF shields only the next instruction from
an instruction breakpoint: the CPU clears it once that instruction
completes. The scalar step already did this, but a compiled run did
not, so RF stayed set until the next `sysret`. Grouping requires RF
clear, so every grant in between ran without a binding ticket and
returned to the dispatcher at each linked transfer. This was most of
the user-mode dynamic loader after each fault. A compiled run that
retires an instruction now clears RF, unless its last instruction was
the `iretq` that restored it. In the real kernel, compiled entries per
exec fell from 2,336 to 512, and per fork from 127 to 116. Exits from
generated code per exec fell from about 2,480 to 244, most of them now
the two of each page fault. Wall time per exec fell by 10–11%, measured
as the median and the fastest of 11 alternating runs on the same host.
Fork, fault, mmap, open and stat stayed within noise.

A page fault handler reads CR2 first. A CR2 read was not an effect, so
every fault left generated code before it and came back after one
scalar instruction. CR2 now lives in the CPU state, and generated code
reads it in ring 0. Ring 3 still reaches the owner, which raises #GP.
Compiled entries fell per exec from 512 to 457, per fork from 116 to
110, and per fault from 11.7 to 10.7. Wall time stayed within noise.

Link resolution. A link cell lived in the table of the window that
started the grant and carried that window's ticket. Kernel targets
reached from user code were therefore checked by the user ticket,
which changes with every new address space, and a Linux exec resolved
its kernel links again after each one. Now a transfer that enters
another window continues in that window's table under that window's
ticket. Generated code switches tables on a hit; `syscall`, `sysret`,
`iretq` and `int3` switch before their transfer. A link that crosses
from upper-half code into a lower window serves one transfer only,
because a new lower root does not advance the upper generation. Two
smaller leaks closed with it: the dispatcher hint no longer evicts a
live generated link for another PC, and the link table has 16,384
slots instead of 4,096, which had evicted about 900 live kernel links
per exec. Resolutions (`linkResolutions()`) fell per exec from 2,231 to
774 and per fork from 330 to 83; they rose per pipe round trip from 15
to 20. Dependency checks fell per exec from 23,795 to 12,337 and per
fork from 5,738 to 2,327. Compiled entries did not change. The fork
median was lower in three of three runs (by 1–14%); every other wall
time stayed within noise. Most of what remains per exec are user links
under a new address space (about 430), which the ticket must recheck.

What still falls off, and the nearest proved rule:

- `popf`, `iretq`, `invlpg` and `cr3` loads are owner operations.
  `popf` and `iretq` may unmask interrupts, which needs the deadline
  check; `invlpg` and `cr3` change translations.
- A REP string that compares or scans, runs backward, crosses a page or
  repeats its own output is one effect per instruction: the transfer
  is proved separately (ordered memory effects) and costs its bytes.
