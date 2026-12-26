# Wasm CPU: when can an iteration start every clock?

WebAssembly is the program interface. The operand stack expresses which value
an instruction uses; it does not require a RAM push/pop or a clock edge at
every instruction. The first circuit checks and schedules **one class of
Wasm regions**. It is not yet a general Wasm executor. It does not translate
x86, boot Linux, run Cozaic, or implement a board memory controller.

## What limits II?

Let a region run repeatedly. If a value or ordered effect produced at node
`u` in iteration `i` is usable by `v` in iteration `i+d` after at least
`l` clocks, a fixed-phase schedule must satisfy

    phase(v) + d * II >= phase(u) + l.

This is the exact edge constraint for this scheduling model, not a bound on
all equivalent circuits. Every realized schedule must *also* reserve its
ports and functional units, retain each live value until use, and preserve
observable effects. One read plus one write per iteration fits a 1R1W data
memory at II=1 only if the addresses, values, port timings and ordering also
fit. An unknown pointer-chasing sequence is a useful falsifier: the next
address is the preceding load result. With result visibility after L clocks,
no alternative source of that address, and no prediction, that dependency
requires II >= L; when L=1 it does not prohibit II=1.

Use SSA names for stack positions and locals inside the certified region.
Only actual uses, possibly overlapping memory effects, and observable control
and traps impose ordering. Disjoint reads and writes can overlap without a
global instruction-order bottleneck. Spilling locals, crossing a word
boundary, calling an import or fetching per-iteration instructions from the
data memory would consume additional resources; none is quietly done here.

## First schedulable region

The input is a real module with one one-page, nonshared memory exported as
`mem` and a single function exported as `step(src: i32, dst: i32)`:

    local.get 1; local.get 0; i32.load
    [i32.const C; i32.add | i32.sub | i32.and | i32.or | i32.xor]  (0 to 2 times)
    i32.store; end

Loads and stores have zero offset and natural alignment in the instruction.
The loader validates the module and recognizes this precise body. A standard
engine executes those bytes unchanged. The circuit instead receives the two
decoded operator/immediate pairs once per batch. This is a checked fast
path, not a new map opcode or a claim of a full CPU. No per-element instruction
fetch is hidden in the throughput figure.

The reference workload invokes `step(src+4*i, dst+4*i)` in increasing
order for `0 <= i < count`. The batch interface explicitly supplies this
sequence; the circuit does not execute or time the caller's loop. Admission
requires word-aligned, in-bounds ranges and no pending older aliased write.
In words let δ=(dst−src)/4. A source read in iteration i can alias an earlier
destination j only when i−j=δ. That write reaches RAM two clocks after its
read. The only uncertain cases are δ=1 or 2 with δ<count: +1 reads stale
data, +2 depends on same-edge RAM behavior. These cases are excluded even
if coincidentally benign for a particular input. At δ>=3 the previous write
is already visible; reverse overlap and in-place are also safe. A
zero-element batch accesses no addresses. Layouts outside this contract
are refused *before* any memory access: this is **not a Wasm trap**. An
ordinary engine may legally execute an overlapping or unaligned region, or
commit earlier iterations before a later bounds trap. A future general
executor must preserve these semantics outside the fast path.

## Edge and resource contract

For an admitted nonempty batch, take the command acceptance edge as 0.
Read word `i` at edge `1+i` and write it at edge `3+i`. One registered,
32-bit aligned read port supplies the read word during the following
interval. The first ALU result is registered; the second drives the write
port. The destination and final-element tag travel with the data. The last
write is sampled and `done` becomes true at edge `count+2`.

* Unit: one **region invocation**, including one read and one write; not
  one instruction, byte or HDL micro-operation. Within a batch: II=1,
  read-to-write latency 2 clocks. This is not a rate for arbitrary Wasm.
* Hardware: one 32-bit 1R1W data bank; two programmable integer ALU slots;
  two operator/immediate registers, bounded pipeline registers and address
  counters. No unaccounted operand-store ports or instruction-port demand
  per element. No store queue, speculation, dynamic alias lookup or cache.
* Startup/admission is a separate command edge. The model assumes fixed read
  latency, no memory stalls and sole access to this memory during the batch.
  Variable-latency DDR, multiple agents, interrupts or imports need a different
  contract. Reset during a batch does not roll back already written words.
* No FPGA frequency or area claim: functional simulation counts edges, not
  nanoseconds. Clock speed depends on a device, constraints, place and route.

## Reproduce

Run `./check.sh` with Lean 4.27.0, OCaml 5.3 / Hardcaml v0.17.1 and
Dune, Node.js with WebAssembly, and Icarus Verilog on PATH. It does not use
the network. Set `TMPDIR` to a writable location with room for the build and
memory-image witnesses. Start with the Lean proof in [proof/](proof/), then
the module admission code in [tools/](tools/), [rtl/core.ml](rtl/core.ml),
and the edge assertions in [sim/compare.sv](sim/compare.sv).

For each admitted vector, a standard engine executes the module and supplies
the final memory. Icarus simulates Verilog emitted by Hardcaml and compares
every 32-bit word, every read/write address, the exact cycle, and the reject
flag. A rejected batch is checked for *no bus transactions*, not claimed
equivalent to executing that batch. This differential is finite testing;
the Lean schedule and memory proofs are not a formal equivalence checker
for the binary loader, generated RTL or board.

## Existing software witness

The separate [Cozaic executor](cozaic/) runs a pinned unchanged compiler Wasm
module in Hardcaml-generated RTL simulation and compares its ELF, memory and
executed instruction offsets against independent software references. Its
multi-cycle instruction execution is not this region engine’s II=1 claim.

## What remains for the fast region

Extend admission by measured coverage of actual code, not by adding
unexercised instructions. Next cuts are small straight-line integer regions
with live-value accounting; ordered loads/stores with explicit alias facts
or versioned forwarding; and an exact trap, branch and import boundary.
Control reconvergence, indirect calls, dynamic memory growth, stack spills,
unaligned cross-word accesses and concurrent shared memory are not admitted
by this witness.

Cozaic compiling C into an x86-64 ELF object and Sods translating a guest
are software jobs. A port must check their actual pinned binaries, memory
and imports. Running an import-free translator is not running a guest: see
the [Sods engine](../sods/src/sdk/engine.ts) for what a guest's code imports.
The reference for guest instructions is the [WebAssembly instruction
semantics](https://webassembly.github.io/spec/core/exec/instructions.html).
