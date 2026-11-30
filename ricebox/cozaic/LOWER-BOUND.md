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

## Object-mode integer `CPPFLAGS`

Consider a fresh CLI invocation and the same source containing
`int configured(void) { return CLI_NUMBER; }`. The two legal requests
`-DCLI_NUMBER=7` and `-DCLI_NUMBER=8` differ in one argument byte.
The linked caller must see 7 and 8 respectively. If the invocation
does not obtain information distinguishing those values, its state
and result cannot differ. This is an input-information bound, not
one extra machine instruction or one separate source visit per macro.
In the tested objects, `configured`'s actual `mov eax,imm32` at `.text`
offset `0xb` changes from `b8 07 00 00 00` to `b8 08 00 00 00`.
The encoding is a witness, not an ABI requirement.

Let `A` be the admitted arguments and `S` the source and headers.
The object route is `emit(PP(S, seed(A)))`: `pp_begin` clears the old
macro namespace, `pp_define` seeds it before the first `pp_feed`, and
the existing feed and `compiler_run` produce the object. `-E -P`
publishes `PP(S, seed(A))` instead. Neither branch invokes the other.
The additional number of source-processing passes needed to admit `A`
is therefore **zero**, a tight bound on that count. The existing
argument tokenizer, macro table work and normal file passes remain.
A trace of both `-D` spellings on a source and one header observed
one `pp_begin`, one `pp_define`, two `pp_feed`, and one `compiler_run`;
the control with the value defined in source visited the same two files.
`test/headers/compile_defines.py` tests the linked witness against GCC,
the unchanged depfile, a Make config prerequisite, and preservation
of old outputs on rejected definitions. No elapsed-time claim follows.

## One-shot browser object publication

The browser proof Worker uses the same one-request/one-result boundary as
the prepared GCC Worker. With independent page and Worker state, no
shared memory, and a source that can first be known by the sender, a
correct compile needs one source-dependent handoff into the Worker.
The parent cannot learn an independently determined object without one
result-dependent handoff out of the Worker. Zero in either direction
would make a distinguishing pair of requests/results indistinguishable
to the receiver. No separate startup acknowledgement is required.

The first compile request now starts the Wasm instance and includes any
startup observations in the single result. The old init-request/reply
route is removed; tests assert exactly one request and one response for
the first object, and that later requests do not restart the compiler.
This substitution is shared at the protocol level, not at the storage
level: Cozaic's object is in non-detachable reusable Wasm memory, so one
exact span snapshot into independent transferable storage is still
needed under this API. The GCC test can instead consume already-owned
file backing. No browser code loading, V8 physical copying, or wall-time
lower bound is implied here.
