# Sods architecture

Sods runs x86-64 code inside WebAssembly: Linux programs, or a whole
Linux kernel. This file describes the code as it is. Where the layers
are not yet separate, [Open structure](#open-structure) says so.

```
 host (TypeScript sdk) ── abi ── system (linux | pc) ──┐
                                                       │
 exec: spends a grant ──► interpreter ─► jit ─► solver │
          │                                            │
          ├── arch/x86 (decode, lower) ──► ir          │
          └── mem (translations, physical frames) ◄────┘
```

## The model in five sentences

1. `arch/x86` turns bytes into instructions and lowers the integer
   instructions into `ir`: an `Op` on registers whose source may be one
   word of memory, or an `Update` that reads, changes and writes a word.
2. `ir` defines one meaning for each of them. The interpreter evaluates
   it, the loop solver reads it symbolically and the compiler emits it.
   Stack, vector, floating point and system instructions are still
   handled by each tier from the decoded form.
3. `exec` spends a grant of work units. At each PC it uses the fastest
   valid tier: a solved loop, a compiled region or the interpreter. It
   stops at the first device deadline, fault or effect.
4. `solver` implements [`proof/Execution.lean`](proof/Execution.lean).
   Guards become polynomials in the lap number, the first exit is found
   without running the laps, and the state jumps there.
5. `system` is the outside world: a Linux process or a PC machine.

## Layout

```
src/
  arch/x86/   decoding, architectural state, flags, lowering to ir
              float: one software floating point; x87 and sse use it
              model: what CPUID says, for both modes
  ir/         the shared integer operations and their evaluation
  exec/       the engine: grants, the interpreter, finding code to compile
    blocks/   bindings of compiled code, its frame, handoff and returns
    profile/  observations that promote code
  mem/        guest accesses, translations, physical frames, write tickets
    index/    which code was fetched from which bytes, and its withdrawal
  jit/        regions and their Wasm: emission, linking, the encoder
    entry/    initial direct code, made before anything has run
  solver/     loop cuts, polynomial orbits, cosets, first exits
  cache/      learned entries and compiled bytes shared by one Image
  system/
    linux/    ELF loading, files, pipes, signals and system calls of processes
    pc/       boot, control registers, exceptions, timers, serial
  abi/        the Wasm exports and imports
  host/       a program image and its origin evidence
  sdk/        the TypeScript host API; the .mjs files are built from it
  build/      compiler and package build
```

Each file explains itself in its first doc comment.

## Open structure

- `ir` covers integer operations and their memory operands. Stack
  transfers, vectors, floating point and system instructions stay
  decoded, so their semantics exist once per tier.
- `exec` and `jit` depend on each other, and `exec`, `mem` and `jit`
  each name `system`. `mem` also names `exec`. The boundaries that are
  traits today are `Io`, `ExternalMemory`, `PageWalk` and
  `InstructionBytes`.
- One Cargo feature, `acknowledged-output`, changes the core.

## Where the time goes, and why it does not

| Cost | Structure that removes it |
|---|---|
| A region exit asks the host for its successor | [`jit/frame.rs`](src/jit/frame.rs): a link function in Wasm looks the PC up in a table in linear memory. Only a miss leaves Wasm. |
| A call loses its caller's registers and place | The caller stays on the native stack and goes on when the matching return comes back. Another return takes the table. |
| Every guest load and store asks the host | [`jit/words.rs`](src/jit/words.rs) reads a page grant inline. Only a miss reaches the owner. The full system fills grants from its page walks, a process from its page map ([`mem/pages.rs`](src/mem/pages.rs)). |
| Hot code leaves one region for the next | [`exec/blocks/returns.rs`](src/exec/blocks/returns.rs) fuses the regions behind the hottest edges into one tree and gives each followed call its own copy of the callee's return. A tree starts where control actually arrives, also in the middle of a region. It goes on behind a completed string instruction and to the most frequent target of a return or an indirect call. The proof's `tree_eq` shows that a wrong guess only ends the run early. Transfers between regions per warm operation fall from 36 to 23 for `pipe`, 185 to 64 for `open`, 354 to 131 for `mmap` and 251 to 96 for `pingpong`. Only `pipe` and `pingpong` also take less time: elsewhere a transfer is a small part of the operation. A process gets trees by the same rule as a machine. A tree waits until the transfers it keeps inside, scaled from the sampled share of the run, were as dear as writing its operations, and evidence an earlier tree used does not count again. |
| A context switch forgets the other process | [`mem/pages.rs`](src/mem/pages.rs) keeps page grants for each of the two recent roots, and [`system/pc/memory.rs`](src/system/pc/memory.rs) compares two kernel halves again only after a store to one of them. The entries behind both stay watched, so the proof's `generation_keeps_walk` is the condition. `FXSAVE` and `FXRSTOR` run inside generated code. A `pingpong` round trip of two processes falls from about 28–31 µs to 19–20 µs. |
| Compilation is repeated | [`cache`](src/cache/mod.rs) shares learned entries and compiled bytes between processes of one Image. |
| A request starts from a boot | [`system/pc/batch.rs`](src/system/pc/batch.rs) keeps one checkpoint and restores only the frames a request changed. |
| Repeated requests never stop translating | `exec/replay.rs` reviews evidence from earlier requests only at powers of two. The proof bounds the added wait by a factor of two. |
| A new process or a restored checkpoint expires what is known about kernel code | [`mem/external.rs`](src/mem/external.rs) counts changes to the upper half of the address space apart from the rest. Translated kernel code, its links and its interpreted runs depend on that count alone. A rollback leaves it as it is when every page-table entry behind such code comes back with its value. The proof's `walk_moved` and `generation_keeps_walk` are the condition. |
| A command repeats its start-up for each input | `prepare` moves the checkpoint to the command's first look at stdin. The proof's `prepared_eq` is the condition. |
| A new instance starts from a boot and translates again | [`sdk/machine.ts`](src/sdk/machine.ts) saves linear memory, the table slots and all linked bodies as one module. The engine keeps no other state between runs. |
| The interpreter decodes each instruction each time | A decoded rule is kept with its placement until its source bytes change. |
| The interpreter returns to its owner at every system instruction and every expired fetch | [`exec/run.rs`](src/exec/run.rs) goes on in the same grant after an instruction that changes only CPU state (`Rule::can_continue`), and fetches an expired target again in place. After `sti` it goes on only if no interrupt can arrive before the grant ends. Any other system instruction ends the grant. In the 136th `sh` request this cuts interpreter grants from 2,871 to 1,849 for the same work. |
| An instruction the emitter has no code for ends the generated grant | [`jit/emit.rs`](src/jit/emit.rs) emits every sequential instruction. Without code of its own it becomes `Effect::Step`: the owner runs it as the interpreter does, on the registers it names, and the region goes on. One step of a string instruction goes through its page grants instead, and [`jit/float.rs`](src/jit/float.rs) computes scalar doubles with the host's own rounding whenever the operands and the result are zero or normal; the owner keeps every other case. [`jit/extended.rs`](src/jit/extended.rs) does the same for loads, stores, sums and products on the x87 stack that are exact in its 64 bits, as integers are. `memcpy` in musl aligns its source with `movsb`, so `sort -k3` of 20,000 lines left generated code 3.41 million times. It now does so 93,000 times and takes 2.3 s against 4.6 s, and `sort -n -k3`, which also parses numbers on the x87 stack, 3.9 s against 8.3 s (medians of three runs). |
| A process waits for the code it asked for | Shared or private, [`sdk/engine.ts`](src/sdk/engine.ts) compiles a region in the turn that asks, since the guest stands still until then: a job in the background compiler of V8 waited about 40 ms for its turn. With this, the exact x87 stack and trees for processes, `sort -k3` of 20,000 lines takes 2.00 s against 2.42 s, of 60,000 lines 6.12 s against 7.01 s, and `sort -n -k3` of 20,000 lines 2.61 s against 3.90 s (medians of five, four and five runs, both builds in turn). |
| A lap moves every register through the dispatcher | The layout in [`jit/emit.rs`](src/jit/emit.rs) gives a tree its loops back. A backward edge goes straight to the head of its loop when nothing else enters the blocks between them, so a register which the loop does not write keeps one value and one place. Through the outer dispatcher V8 merged all of them twice in each lap. In `sort -k3` 43 of 50 backward edges are direct. 40,000 lines take 3.05 s against 3.34 s (medians of five runs, both builds in turn, with branch hints as in Chrome). |
| A loop runs lap by lap | `solver` jumps to the first exit of a loop whose observed state closes. |

## Correctness contract

- One grant, one owner. Work units are charged by what actually ran,
  whichever tier ran it. `units` and `retired` are exact at every stop.
- A cached or compiled entry is used only after checking the live PC,
  permission and epoch at entry. A failed check costs no work.
- The loop solver is exact or refuses. It never estimates a lap count.
  An uncertified guard is read lap by lap up to the earliest certified
  answer.
- Device and Linux effects belong to the owner. Compiled code itself
  changes only CPU state (such as `cli` or `swapgs`) and granted memory.

## Verification

- [`proof/Execution.lean`](proof/Execution.lean) proves the step and cut
  model, the reuse of a prefix that does not look at its input, fused trees,
  results kept while the cells they were read from stay the same, root finding, compressed root trees, the coset partition and
  the linear bridge. `make check-proof` checks it.
- Unit tests sit next to each module. Each solver is checked against a
  direct lap-by-lap oracle.
- Runtime tests compare every tier against native execution of the same
  ELF and against each other on identical grants.
