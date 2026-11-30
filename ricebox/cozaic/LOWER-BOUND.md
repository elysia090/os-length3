# Proof contract for the independent compiler

This is the proof plan, not a claim that Cozaic already meets the bound.
The compatibility fixture is established against the existing release
before any substitution is eligible for adoption.

## Keep the product contract, not the old dependency

| Stage explored with the reference | Observable requirement in Cozaic | Not inherited |
| --- | --- | --- |
| Source acquisition and preprocessing | Consult the input and relevant headers; preserve the admitted language and produce dependencies for the supported driver mode | A WASI filesystem, a redundant source copy, a fixed arena reset, or an internal whole-source string |
| Parsing, typing and binding | Accept/reject correctly; preserve values, effects, evaluation order and linkable symbol behavior | A particular AST shape, a second symbol representation, or reopening the source |
| Lowering | Emit legal x86-64 code and the symbol/relocation information that a standard Linux linker needs | A Wasm target, WAT emission, WAT reparsing, or a second intermediate artifact |
| CLI publication | A complete independently usable ELF object, a mode-appropriate exit status, and no published object for a rejected compile | WASI stdout, gathering output snapshots, a final consolidation copy, or an old fallback |

The compiler's own browser build may be WebAssembly. That host bytecode is
distinct from the compiled program's x86-64 instructions in an ELF object.

## What an instruction-level proof must establish

- **Input dependence.** Fix all other inputs and the prior cache state.
  For each independently variable position in an admitted program family,
  exhibit two legal source programs differing only there whose linked
  behavior differs. A cold correct compiler must observe every such
  position in the worst case. Do not count bytes that are irrelevant or
  already represented by a trusted snapshot. A SIMD load may observe many
  positions, so this is not a lower bound of one CPU instruction per byte.
- **Publication.** A normal linker must be able to read the completed
  object without consulting compiler-private state. If the chosen proof
  fixture also fixes a section's N independent nonzero output bytes and
  an initially zero, disjoint destination, all N bytes must be
  materialized there. Do not infer the same N-byte bound for a different
  conforming object representation. Identify separately the stores
  required by this particular object writer, including relocation and
  section metadata.
- **Ordering.** A derived value cannot be published before its dependency
  is known. An ELF offset may be resolved before its slot is written, or
  installed later in a reserved writable slot. This does not imply a
  whole-file copy, an output-format round trip, a second parse, or a
  second pass over sections whose offsets are already known. If output is
  forced to a forward-only stream, establish the ordering again under
  that stronger interface rather than carrying it into the buffer API.
- **Independent linking.** A particular x86-64 PC-relative call or
  GOT load cannot encode a reference to an independently laid-out symbol
  before link time. With the displacement at P and the eventual target
  (or GOT slot) T, the hardware uses P+4+d; solving gives d=T-P-4.
  That is why a linker record for this encoding carries addend -4.
  Linking two different valid definitions in a compatible position is a
  distinguishing test. The record in this representation is necessary;
  neither the instruction encoding nor this object layout is universal.
- **Emitted instructions.** Capture matching native and browser runs of
  the independent compiler on the same source, not the generated
  program, old dependency, or future fallback. Record x86-64 compiler
  instructions, the compiler's Wasm instructions, and the browser
  engine's actual machine instructions. Separately disassemble and link
  the generated ELF. State the CPU, browser tier, instruction window,
  and whether a count is static, observed dynamically, or analytical.

## Substitutions to check after parity, not before

Treat these as candidates, not adopted optimizations:

1. Substitute a bounded immutable source view for a staging copy
   **only if** both phases have the same authority over source lifetime
   and byte boundaries. Count unavoidable ingress separately.
2. Substitute the chosen final ELF buffer for intermediary serialized
   representations. An offset recurrence for known records is
   `end = align(previous_end, alignment) + record_bytes`. Substitute
   the known lengths into the recurrence; write a slot at its final
   address or leave a narrowly bounded fixup. Do not add a whole-buffer
   pass merely to preserve an old output API.
3. Substitute one calculated lvalue address into both load and store,
   not the source expression into both operations. Short-circuit
   branches remain control dependencies unless skipped evaluation is
   proven equivalent, including faults and side effects.

For each adopted change keep the before/after expressions, premises and
instruction slices with a semantic regression and a matched wall-time
measurement. Compare the same start/end events and cache state. A
proved access or instruction bound does not imply a fixed elapsed
time or end-to-end speedup.
