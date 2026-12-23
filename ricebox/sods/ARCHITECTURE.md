# Sods architecture

Sods runs x86-64 code inside WebAssembly. It is one engine with three
tiers and one mathematical core. Everything else is an adapter.

```
 host (TypeScript sdk) ── abi ── system (linux | pc) ── implements traits of ──┐
                                                                               │
 exec: Engine.run(grant) ──► interp ──► jit ──► solver                         │
          │                    │         │        │                            │
          └──── ir (one semantics over three domains) ◄── arch/x86 (decode, lower)
          └──── mem (Mmu trait, soft TLB, physical frames, journal) ◄──────────┘
```

## The model in five sentences

1. `arch/x86` turns bytes into instructions and lowers each instruction
   into a short list of `ir` operations. This is the only place that
   knows x86 semantics.
2. `ir` evaluates operations over a `Domain`. The concrete domain is
   the interpreter, the Wasm domain is the compiler, and the symbolic
   domain feeds the loop solver. The three never disagree, because they
   run the same code.
3. `exec` spends a grant of work units. Each step selects the fastest
   valid tier at the current PC: a solved loop, a compiled block or the
   interpreter. It stops at the first device deadline, fault or effect.
4. `solver` implements [`proof/Execution.lean`](proof/Execution.lean).
   A loop is a transition on a state vector with guards. Guards become
   polynomials in the lap number, and their roots become dyadic cosets.
   The first exit is found without running laps, and the state jumps
   there by doubling.
5. `system` is the outside world: a Linux process or a PC machine. It
   implements `Mmu` and `System`. The engine never imports it.

## Dependency rules

- `arch` depends on nothing. `ir` depends on `arch` types only.
- `mem` defines `Mmu` and owns physical frames. It does not know x86
  paging. Paging is a `system::pc` implementation of `Mmu`.
- `exec`, `jit` and `solver` depend on `ir`, `mem` and the `System`
  trait. They never name Linux, devices or Wasm exports.
- `system` depends on the core traits. The core never depends on it.
- `abi` is the only module that sees both `system` and Wasm exports.
  The `sdk` talks only to `abi`.
- One trait per boundary. There are no feature flags inside the core.

## Layout

Sizes are line budgets for the Rust and TypeScript, excluding tests.

```
src/
  lib.rs                      30  module list, public re-exports
  arch/x86/                        ISA knowledge only, no execution state
    inst.rs                  250  Inst, Operand, Width, Prefixes
    decode.rs                900  bytes → Inst in real, protected and long mode
    lower.rs                 700  Inst → [ir::Op]; the single x86 semantics
    state.rs                 200  register file: GPR, RIP, RFLAGS, segments, XMM, x87/MMX
  ir/                              one semantics, several domains
    op.rs                    300  operations: alu, load, store, branch, call, ret, rep, trap
    domain.rs                150  trait Domain: values, flags, memory, control
    eval.rs                  350  evaluates [Op] over any Domain
    concrete.rs              250  Domain over u64 (the interpreter)
    lanes.rs                 250  packed integer lanes shared by every domain
    float.rs                 450  x87 and SSE floating point
  exec/                            the engine, independent of the system
    engine.rs                450  Engine { cpu, mmu, tiers }; run(grant) → Stop
    grant.rs                 150  units, retired, deadlines, residual budget
    stop.rs                   80  why a run returned
    interp.rs                200  decoded-block cache executed by ir::eval<Concrete>
    blocks.rs                350  pc → tier entry; invalidation by write watch and epoch
    profile.rs               200  counters that promote blocks and loops between tiers
  mem/                             address translation and physical memory
    mmu.rs                   200  trait Mmu { translate, epoch }; Access, Fault
    tlb.rs                   250  soft TLB in linear memory, read inline by compiled code
    phys.rs                  450  frames, dirty bits, write watches on code pages
    journal.rs               200  copy-on-write undo log for batch rollback
    flat.rs                  250  Mmu for a user process: VMAs and permissions
  jit/                             the Wasm tier
    region.rs                650  observed control flow → region of blocks and edges
    emit.rs                 1100  ir::eval<WasmDomain> → function body
    module.rs                400  Wasm encoder: types, imports, tables, code
    link.rs                  300  function table, direct chaining, return stack in Wasm
    dispatch.rs              250  in-Wasm PC → function cache; no host call on a hit
  solver/                          proof/Execution.lean as code
    observe.rs               300  lap state vector and its transition
    linear.rs                350  A over Z/2^w: transient, period, degree; A^n by doubling
    guard.rs                 200  Newton rows g(A^s − I)^i → polynomial guards
    coset.rs                 250  dyadic root cosets of a polynomial
    partition.rs             300  punctured-coset partition of compound guards
    order.rs                 150  unsigned order on affine words by floor sums
    memory.rs                350  affine address effects: fill, copy, fold, scan
    cut.rs                   300  apply a solution: jump n laps, charge, verify
  cache/                           reuse across processes
    key.rs                   150  content keys for code and blocks
    store.rs                 350  compiled modules, publication, revocation
    wire.rs                  250  stable serialized records
  system/                          the outside world, behind traits
    mod.rs                   100  trait System { syscall, fault, interrupt, port, deadline }
    linux/
      elf.rs                 350  static and dynamic ELF, interpreter loading
      process.rs             400  address space, initial stack, auxv, TLS
      syscalls.rs            700  Linux system calls
      files.rs               500  descriptors and input namespace
    pc/
      machine.rs             300  boot protocol, RAM, setup header, initrd
      control.rs             450  CR, MSR, descriptor tables, mode switches
      paging.rs              300  x86 page walk as an Mmu; fills the soft TLB
      exception.rs           150  interrupt and exception delivery
      devices.rs             450  PIC, PIT, RTC, CMOS, serial, ports
  abi/                             Wasm exports, thin
    exports.rs               400  sods_* functions and marshalling
    imports.rs               150  imported callbacks
  host/                            native runner of the compiled Wasm
    program.rs               300  program contract checked from the native side
  sdk/                      1700  TypeScript host API
  build/                     350  compiler and package build
```

Total: about 17,000 lines of Rust and 2,000 of TypeScript and build.
This file is the only design document. Each module explains itself
in its first doc comment.

## Where the time goes, and why it does not

| Cost | Structure that removes it |
|---|---|
| A block exit asks the host for its successor | `jit/dispatch` keeps a PC-indexed function cache in linear memory. Only a miss leaves Wasm. |
| Call and return go through an effect callback | `jit/link` keeps a return stack in Wasm. A mismatched return falls back to dispatch. |
| Every guest load and store asks the host | `mem/tlb` is read inline by generated code. Only a miss calls `Mmu::translate`. |
| Compilation is repeated | `exec/profile` promotes once per region. `cache` keys code by content, so a new process reuses it. |
| Rollback invalidates everything | `mem/journal` undoes written pages only. Code is dropped only by a write watch on its own page. |
| The interpreter decodes each instruction each time | `exec/interp` caches decoded blocks. Decoding happens once per block and epoch. |
| Each loop shape needs its own recognizer | `solver` solves any loop whose observed state is linear with polynomial guards in O(log n). Memory effects are affine ranges. |

## Correctness contract

- One grant, one owner. Work units are charged by what actually ran,
  whichever tier ran it. `units` and `retired` are exact at every stop.
- A cached or compiled entry is used only after checking the live PC,
  permission and epoch at entry. A failed check costs no work.
- The loop solver is exact or refuses. It never estimates a lap count.
  An uncertified guard is read lap by lap up to the earliest certified
  answer.
- `system` effects happen only at stops. Compiled code never performs
  a system effect itself.

## Verification

- [`proof/Execution.lean`](proof/Execution.lean) proves the step and cut
  model, root finding, compressed root trees, the coset partition and
  the linear bridge. `make check-proof` checks it.
- Unit tests sit next to each module. Each solver is checked against a
  direct lap-by-lap oracle.
- Runtime tests compare every tier against native execution of the same
  ELF and against each other on identical grants.
