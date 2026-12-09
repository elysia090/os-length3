# What the transition proof covers

This is an executable specification, **not a proof of the C compiler or of
Linux boot**. Start with [the cache](Cache.lean), then [the two execution
rules](Transitions.lean). The reference reads current facts at each eligible
instruction. The cached machine can use an opaque result without rereading its
code and appends events individually to a reverse log. Its event emitter
does **not** call the reference instruction/receipt implementation.

## Checked by the Lean kernel

* A decoder is a terminating decision tree. It can read a mapping fact, then
  choose which physical byte to read based on its value. Disjoint changes
  leave its decoded result and footprint unchanged. A completed incremental
  read is equivalent to a single cold decode when all already-read facts
  still agree (`completed_prefix_is_compile`); a later unrelated write
  preserves that agreement.
* An arbitrarily populated cache has a candidate and indexed live slots.
  Capture/publish are separate; a relevant write or leaf invalidation drops
  the candidate and all affected slots. Hits check PC and context, **not**
  source bytes. Slot replacement/eviction need no assumption of unique code
  bytes. A context change can replace the entire semantic mapping. Stamps
  advance within `1…cap`, with all slots cleared before reuse of 1; choose
  `cap=2^64−1` for this CPU. `warm_after` proves a warm result equals a
  fresh decode after **any finite sequence** from an empty cache. No bound
  on the number of previous wraps, edits or surviving slots is needed.
* `trace_refines` proves equality of the **entire ordered observation list
  and architectural projection**, for every finite command sequence and thus
  every prefix, not merely matching final outputs. An output commits then
  offers; a held ticket cannot retire instructions, a mismatch or duplicate
  reply is silent, and exhaustion stops before reusing a ticket. A deliverable
  IRQ is observed before the next operation. A completed REP element survives
  the next element's fault; the failed element and the instruction do not
  retire. Register arithmetic, jumps, faults, REP and byte output are small
  abstract operations, not a second x86 implementation.

[Executable witnesses](Witness.lean) include real countermodels of **wrong
assumptions**: omitting a source or mapping dependency, publishing a stale
candidate, and reusing an epoch without flushing each produce a wrong warm
value. A two-epoch example makes wrap observable; the theorem uses any
positive cap. Reversing retirement/offer is observably different even though
the payload and event count stay the same.

## Where the implementation evidence stops

A physical key denotes a byte and a leaf key denotes an effective mapping.
The proof assumes that all facts affecting an instruction are captured,
changes are notified to every owner, and dispatch stops at the declared
external-event/fault boundary. It does not prove the C reverse-index, page
walker, x86 decoder/emitter, JS linker, LLVM, Wasm engine, device timing, or
Intel's interrupt eligibility calculation. A signal command already means
**deliverable**; handler instructions and IRET are not proved. The REP access
decision is an input, not a theorem that the real MMU grants the right byte.
There is no host-time bound, SMP claim, full memory-content refinement or
arbitrary RTL/x86 equivalence theorem.

[Two concrete bridges](../../../test/machine/cpu/transition-bridge.mjs)
check the distinction:

1. An assembled guest visits the *same x86 PC* three times, first cold, then
   after a disjoint store, then after rewriting its own immediate and
   synchronizing. Actual Wasm emission/link counts at that PC are (1,1),
   (0,0), (1,1). Both original and changed immediates reach COM1 from the
   guest's OUT. While each offer is held, no unit executes and the RIP is
   already past the OUT. The measured offers/accepted replies, including
   their IDs and bytes, are compared to the executed Lean projection. Real
   KVM executes the same binary and a private raw PTY observes the ordered
   wire bytes and final registers; a PTY does not provide model ticket IDs.
2. A real REP STOSD of nine dwords starts 15 bytes before a missing page.
   Three full elements commit, six remain and a fault retains the REP PC.
   The Wasm bridge checks pointer, fault address, status and the full 20-byte
   observation, not merely RCX. KVM supplies the CPU's saved #PF frame and
   guest RAM for independent comparison. This checks a final prefix/fault
   projection, not the timestamps of three individual hardware stores.

See [translation dependencies](../cpu/dependencies.c),
[cache publication](../cpu/cache.c) and [timing](../legacy/README.md) for the
product boundary. Their independent KVM and counter checks cover concrete
implementations, not general logical implications of the model.

## Replay

From the repository root, set `WASM_CC` to the existing freestanding wasm32 C
compiler; use upstream [Lean 4.27.0](https://github.com/leanprover/lean4/releases/tag/v4.27.0)
(commit `db93fe1608548721853390a10cd40580fe7d22ae`). No mathlib, third-party
proof library, solver or network access is needed.

```sh
make -C ricebox/sods -f src/machine/cpu/Makefile \
  LEAN=/absolute/path/to/lean BUILD=/absolute/build check-machine-proof
make -C ricebox/sods -f src/machine/cpu/Makefile BUILD=/absolute/build \
  check-machine-cpu check-machine-cpu-kvm
```

The first command rechecks source proofs with warnings as errors, checks the
listed dependency axioms (`propext` and `Quot.sound` only), runs the concrete
model, and directly compares its projections to the actual public Wasm
machine. Missing/wrong Lean or a trace mismatch fails, there is no skip.
The latter checks use the existing real machine gate and, separately,
`/dev/kvm` on x86-64 Linux. The ordinary portable suite does **not** claim
that it ran Lean or KVM.
