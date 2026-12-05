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
`test/cli/compile-defines.py` tests the linked witness against GCC,
the unchanged depfile, a Make config prerequisite, and preservation
of old outputs on rejected definitions. No elapsed-time claim follows.

## Make's explicit dependency target: sidecar only

Scope: one local CLI `-c -MMD` invocation; an optional single `-MT`
names an ordinary literal `.o` rule target. The object and sidecar are
newly staged regular files. Let `S` be source bytes, `A` compile flags,
`O` the file passed to `-o`, and `P=(p₁…pₙ)` the ordered prerequisite
paths the preprocessor actually read. `Q` is the existing Make encoding:
in the admitted path alphabet only spaces and `#` acquire a backslash.
Writing concatenation as `||`, substitute in this order:

1. `(body,P) = PP(S,A)`; `E = ELF(body)`. Neither expression contains
   the rule target. Selecting a different target does not change `E`, the
   destination `O`, or the default sidecar name derived from `O`.
2. The rule prefix is `Q(O)` without an override. GCC's `-MT T` is
   **verbatim**, not `-MQ`. Validate the single-token subset first. On
   that domain `Q(T)=T`, so substitute the already supplied bytes, not an
   escaped or reparsed string. This specializes only the target. The
   existing prerequisite encoder is still necessary.
3. The sidecar is
   `D(T)=T || ":" || concat(" " || Q(pᵢ)) || "\n"`.
   For this serialization its exact logical output length is
   `|T| + 2 + Σ(1 + |pᵢ| + count_space_or_hash(pᵢ))`.
   A fresh sequential byte sink must receive this many logical bytes; a
   byte-copy loop, one instruction per byte, or any fixed physical I/O
   time is **not** an ABI lower bound. The payload is produced once.

**Distinguishing witness.** Hold everything but `-MTbuild/a.o` versus
`-MTbuild/b.o` fixed. A correct observer must distinguish the target
and publish at least one differing byte in this pair; otherwise the two
different Make rule names would be identical. In the live CLI the sole
change is `.d[6]`: hex `61 → 62`. Both sidecars are exactly 32 bytes:
`9 + 2 + (1+6) + (1+13)`. All 824 bytes of the Cozaic ELF are equal,
including `.text+0xb: b8 07 00 00 00` (`mov eax,7`). The pinned GCC
16.2.0 objects are likewise unchanged *within that compiler*. ELF byte
identity *between* the compilers is not required. With the staged object
renamed to a final target, GNU Make 4.4.1 leaves the object alone on
no-op and rebuilds it after a prerequisite header edit (linked value
`7 → 8`); the deliberate no-`-MT` control leaves the final object at `7`.

**Actual native driver window,** Linux x86-64, GCC 14.2.0 `-O2`, static
disassembly, not a CPU-cycle measurement. On the explicit arm `r13` is
the validated positive target length, `rbx` the sidecar buffer. The
linkage call and delimiter store (register allocation is build-specific):

```text
4d 85 ed                    test r13,r13
0f 84 0c 02 00 00           je   <implicit-target encoder>
48 8b b4 24 d8 6b 00 00     mov  rsi,[rsp+0x6bd8]  ; target
4c 89 ea                    mov  rdx,r13           ; length
48 89 c7                    mov  rdi,rax           ; buffer
e8 85 ec ff ff              call memcpy@plt
4c 8b 74 24 10              mov  r14,[rsp+0x10]    ; unrelated path prefix
42 c6 04 2b 3a              mov  byte [rbx+r13],0x3a
```

The `dep-target.py` regression exercises the unmodified release CLI, then
builds a diagnostic CLI with delegated application-call wrappers. One
source and header feed (59 and 16 bytes) and one 824-byte compiler
result were observed for both arms. Actual returned write lengths were
824/30 bytes for implicit `stage.o` and 824/32 for explicit `build/a.o`.
Hence **zero additional source passes, zero additional ELF builds** are
needed for this option, both tight incremental counts. The wrapper is
not a kernel tracer. Argument validation, allocations, short writes,
fsync and publication are separate costs. This is a host Make contract,
not new behavior in the browser Worker; the rebuilt Wasm was byte
identical. The old CLI rejected `-MT`, so there is no same-contract
before/after wall-time speedup to claim.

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

## One literal span for an unchanged preprocessor file

The existing interface owns two different buffers: `pp_feed` accepts
untrusted file bytes in the raw store (kept for diagnostics), and
`compiler_input()` holds the dense expanded translation unit. Neither
buffer is aliased or reinterpreted by this change. The result must keep
the same bytes, prerequisite order, literal source offsets and error
precedence. In particular, raw validation of the *whole* requested file
precedes directive execution or requesting another file.

Let `P` be this valid raw file with byte length `N`, and let `e` be the
expanded cursor just before entering its frame. The validation sweep
also recognizes a conservative edit predicate `B(P)=has('#') ∨
has('/*')` in the bytes it already observes. If `B(P)=0`, the live
macro table is empty and `N ≤ CAP - e`, then for every original line
`Lᵢ` (including its LF if present), `plain(Lᵢ)=Lᵢ`: no directive,
substitution or cross-line comment state is possible. For this frame,
substitute `concat(plain(Lᵢ)) = concat(Lᵢ) = P`, then
`end = e + N`. Each former adjacent literal map range obeyed
`fileOffset = outputOffset - e` and coalesced; substitute one
`(e,e+N,file,0,literal)` in the same span routine. The exclusive end,
empty files and the existing EOF separator on included files are
unchanged. If expansion might exceed capacity, use the ordinary
line semantics so that the exact first overflowing position is reported.

In the successful unchanged-file case, replacing any unobserved byte
with NUL would require rejection: a validator must observe the input
at every coordinate, possibly in wide loads. No **additional**
line-boundary/token scan is necessary once the edit predicate is
known. With an independent initially unspecified destination buffer,
all `N` literal output bytes must be materialized there; this requires
neither one machine instruction per byte nor a separate copy of an
already-owned aliased buffer. Borrowing bytes under a different buffer
contract is a separate question.

**Instruction and branch witness.** Take the 37 raw bytes
`int identity(void) {\n    return 7;\n}\n` through the real CLI
`-E -P`. In the uninstrumented x86-64 GCC 14.2.0 `-O2` build, the
old line search in `pp_feed` (inlined from `advance`) repeats
`80 3e 0a` (`cmp byte [rsi],0xa`) and `75 f0` (backedge on a
non-LF). With the same flags the new arm tests the cursor, ORs the
file flag and macro count, compares `CAP-nout` with the input length,
then calls the same `put` with `fileOffset=0, literal=1` and updates
the cursor to EOF. The line loop remains for inputs that require the
ordinary expansion or its error locations.

In the Clang 19.1.5-wasi-sdk `-O2` Wasm build, the old line search loads with
`2d 00 00` (`i32.load8_u`), tests LF with `41 0a 46`
(`i32.const 10; i32.eq`), and branches. The new arm's gates use
`i32.or; br_if` and `i32.gt_u; br_if`; the fallthrough calls
`put`, stores the EOF cursor, and branches past the line loop.
These are actual emitted instructions, not counts of V8 native
instructions or elapsed time. They can be inspected with the SDK's
`llvm-objdump -d --disassemble-symbols=pp_feed,put`.

The paired `gcov -bc` check of the real CLI, using `--coverage -O0`
for `preprocess.c` separately from the uninstrumented disassembly,
observes the following on the 37-byte witness:

| Source-level event | Before | After |
| --- | ---: | ---: |
| Initial raw validation visits | 37 | 37 |
| LF tests in the separate line search | 37 | 0 |
| Calls to the per-line scanner | 3 | 0 |
| Nonempty payload appends | 6 | 1 |
| Payload bytes written | 37 | 37 |

`test/preprocess/literal-file.py` compares original and revised exact
outputs, retained outputs on error, and GCC 16.2.0 mixed link values
and dependencies for the admitted inputs. Use its `--baseline`
argument with an executable built before this change.
`test/browser/chrome-compile-pipeline.cjs` also compares plain and expanded Worker
objects with native and checks original header line/column and raw
error precedence. GCC is the external reference, not a production
fallback. Code generation is unchanged.

**Not proved by this slice.** The raw validator still performs
CRLF, splice and trigraph lookahead where needed, and the conservative
predicate can overclassify quoted/commented markers. The lower bound
does not cover costs of splitting the editing case, macro lookup,
include resolution, nonliteral spans, or scan-on-error line/column
lookup. Nor does it prove an instruction minimum for the append copy,
the distinct-buffer API versus a borrow, the compiler's own lexing, or
end-to-end wall time including browser startup. Each needs a separate
contract and witness before further changes.

## Removing one object-like macro

The observable state is a finite map `M : identifier → integer token`.
Neither source preprocessing nor the CLI exposes table order. At a
source `#undef T` (or command-line `-U T` before reading the root),
substitute `remove(M,T)=M \ {T}` at that point in the sequence. Bytes
already expanded keep their values; subsequent lookup sees the new map.
In particular, `define(T,7); remove(T); define(T,8)` maps `T` to `8`,
whereas `define(T,7); remove(T)` leaves it unbound. A command-line
set/clear batch that loses ordering cannot implement both semantics.

With the current dense, unordered live prefix `[0,k)`, a miss does
not change either prefix or count. For a hit at `i`, substitute
`k'=k-1`: if `i=k'`, no live record moves; otherwise `M[i]←M[k']`
fills the one hole. The old slot outside the prefix is no longer
observable, and a later insertion overwrites it. Under this
representation a hit before the tail must fill at least one live slot
inside the reduced prefix. The minimal number of **record moves** is
therefore exactly zero on a miss or tail hit, and one otherwise. An
arbitrary table representation or minimal stores within an inline
record would be a different proof.

The operations are folded into command-line seeding or the original
directive traversal. Removal does not replay directives, reprocess
already emitted bytes, clear the dead record, or shift a suffix.
The incremental file passes needed for removal are zero. This bound
excludes the requisite identifier parse and lookup, and does not
assert a wall-time or full-preprocessor minimum.

**Instruction witness.** In the real x86-64 GCC 14.2.0 `-O2` driver,
`forget_macro` tests the lookup result with `83 f8 ff` and skips all
stores on the miss. The hit stores `k-1`; `39 c2` compares it to the
found index and the following `74 54` skips the move on a tail hit.
Otherwise five 16-byte load/store pairs and one 8-byte pair copy one
88-byte record, with destinations all in the single hole. This is
not a claim that copying the unused capacity within that record is
byte-optimal. In the actual Clang 19.1.5-wasi-sdk `-O2` Wasm,
`pp_feed` inlines the mutation: `i32.lt_s; br_if` exits on a miss,
`i32.store` writes the decremented count, then `i32.eq; br_if`
skips the same-slot copy. The reachable middle-hit arm passes
`41 d8 00` (`i32.const 88`) to the module's own `memcpy` (function
14 in this build). It is not an import, compiler fallback, or loop
over the remaining records.

One `gcov -bc` run through the real CLI built
`test/fixtures/source/undef.c` with an added `-DDEAD=99 -UDEAD`.
It observed three removals: tail `DEAD`, middle `VALUE` and absent
`UNSET`; two live-prefix decrements and one move, with two file
feeds (root and header). The resulting 960-byte ELF equaled the
Chrome 142 Worker object without the cancelling flags. Its
`before` function still contains `b8 07 00 00 00` (`mov eax,7`)
at `.text+0xb` after the header removed and redefined the name.

`test/preprocess/undef.py` drives GNU Make 4.4.1 and GCC 16.2.0 against
the real Cozaic CLI: editing the ordered flags changes the linked
result from `7 11 45` to `8 11 45`, with an unchanged dependency
rule and no-op on unchanged inputs. It also checks stdin expansion,
reuse after a full table, and fail-closed I/O and diagnostics.
The Chrome fixture covers source/header directives, not native
CLI argument parsing. Compiler-provided macros, conditionals and
full C preprocessing are outside this slice.

## Empty replacement and bounded conditional groups

For a macro with an empty replacement, its token sequence is the
identity of token concatenation. Text serialization must not
accidentally invent a token: for example, `x+EMPTY+1` has two plus
tokens, not an increment. An existing adjacent whitespace byte or a
line boundary already separates the surviving text and needs **no**
inserted byte. Without either, the implementation conservatively
inserts at most one space. For a pair that would fuse, a delimiter
byte is necessary under the retained-text interface and one suffices.
Not all pairs do fuse: this is a worst-case bound, not an exact
optimality claim for every nonwhite pair.

For the added subset `#ifdef` / `#ifndef` / `#endif`, with no
alternative branch or arithmetic condition, let `d` be the open
groups in the file and `s` the first inactive depth (zero if active).
Entering substitutes `d'=d+1`; retain nonzero `s`, otherwise set
`s'=d'` exactly when the live membership predicate fails. Leaving
substitutes `d'=d-1` and clears `s` only if `s=d`. There is no stored
stack of decisions within a file: after the first false decision,
nested predicates cannot affect observable output until that depth
closes.

Under a one-pass, online contract preserving output and unmatched
group errors, all states `(d,s)`, `0≤s≤d≤D`, are distinguishable.
Unequal depths are separated by the shorter balancing suffix and
EOF; equal depths with unequal `s` are separated by enough closing
directives to make only one active followed by an ordinary token.
Thus a representation needs at least `(D+1)(D+2)/2` distinguishable
structural states. The two bounded counters represent exactly these
states; that is not a bit-packing or machine-instruction minimum.
A live predicate must learn whether its name is bound: varying that
single bit changes admission. The implementation performs one table
lookup per live conditional and none below an inactive ancestor.
Finding a real closing directive still requires respecting comments
and nesting. It uses the existing pass, not a second file pass;
inactive ordinary text contributes no emitted bytes or source span.

With `D=64`, the contract has 2,145 distinguishable structural
states. The native `f` array is still 192 bytes (16 frames of 12
bytes); the two 1-byte counters fit in the old footprint next to
the comment bit, checked by a C static assertion in both builds.

**Actual command and machine-code witness.** With
`test/fixtures/source/guards.c` and its quoted header, one
`gcov -bc` real CLI build sees six group opens, two inactive
nested opens, four live lookups, two file feeds, and one separator
for `x+EMPTY+1`. The second include reuses the resident file bytes
and the guard suppresses the second definition; neither missing
inactive include is read. In the native GCC 14.2.0 `-O2` driver
`pp_feed` inlines the opener: `44 88 5b 08` writes the single-byte
depth, and `0f 85 d9 00 00 00` branches past the lookup when the
entry was inactive. The active arm calls `by_name`. In the actual
Wasm Clang 19.1.5-wasi-sdk `-O2` binary, `3a 00 00` (`i32.store8`)
stores the incremented depth, then `i32.and; br_if` bypasses
argument processing and lookup for the inactive arm. These are
static instruction windows with a separately instrumented source
event count, not a wall-time measurement.

The real Chrome Worker produced a 928-byte ELF equal to the native
CLI, with one `guard_value` definition and the expected linked
result 11. The native witness function still materializes 7 with
`b8 07 00 00 00` at its local instruction offset `0xb`.
`test/preprocess/include-guards.py` exercises pinned GCC 16.2.0 and GNU Make:
they see the same dependencies, no-op on unchanged inputs, and
change the linked result to 12 when only the header changes. It
also checks empty command-line definitions, spacing, depth, raw
validation, failures without replacing outputs, and a positive
64-level case. `test/browser/chrome-compile-pipeline.cjs` checks the narrower source
directive interface and that a header cannot close an outer
file's group.

Membership lookup cost, stronger lexical/line handling, exact
GCC diagnostic wording and location, conditional expressions, and
guarded include cycles remain separate work. The EOF error reports
the file's end, not the origin of each unclosed group. It does not
require storing opening locations.

## One alternative arm without re-evaluating a predicate

The next subset admits one optional `#else` per `#ifdef` or
`#ifndef`, including the duplicate-else error inside an inactive
outer arm. Ignore line offsets in this structural proof; diagnostics
still use the original file and directive position. Let `E` be the
set of open levels whose alternative has already been consumed.
Keep the previous meaning of `d` and `s`. At `#else`, a nonempty
group and `d ∉ E` are required. Then substitute

```text
E' = E ∪ {d}
s' = d - s,  if s=0 or s=d
     s,      if 0<s<d
```

If all groups were active, the alternative disables the current one
(`s'=d`). If only the current group was the first inactive one, the
alternative enables it (`s'=0`). An earlier inactive group masks
either arm. In none of these cases does macro membership need
another lookup: a `#define` or `#undef` in the first arm cannot change
that group's original choice. Entering a new depth inherits an
unused bit, and closing `d` removes it before that level can be
reused. No step rereads a predicate or makes another source pass.

Under the same single-pass, no-prefix-revisit contract, for each
open depth `d` every pair `(s,E)` with `0≤s≤d` and
`E⊆{1,…,d}` is reachable: to make an active level with a used
alternative, enter on false and switch; to make an inactive level
with a used alternative, enter on true and switch. To leave the
bit clear, enter directly with the desired result. Below the first
inactive level the chosen predicate cannot matter, but an alternative
can still be consumed. The same two preset macro names (present and
absent) suffice for all prefixes.

All these structural states are distinguishable by a future suffix:

- For unequal depths, close the larger depth and reach EOF; the
  shallower state rejects an unmatched closer.
- For unequal `E` at equal depth, close down to any level with
  different history and try its `#else`. Exactly one rejects the
  duplicate, even if both are inactive there.
- For equal mask and unequal `s`, an ordinary marker distinguishes
  an already active state. Otherwise close just the deeper first
  inactive level without closing the shallower one, then emit the
  marker.

So the number of structural states is
`Σ(d+1)·2^d = D·2^(D+1)+1` for `0≤d≤D`, by substituting
`(d+1)·2^d = d·2^(d+1) − (d−1)·2^d` and canceling adjacent terms.
At `D=64` this is `2^71+1`: at least 72 bits of information.
This is an observable state count, not a claim of minimum physical
storage or minimum instruction count over alternate encodings.

The implementation adds eight flag bytes to hold the direct bit
indices and narrows the verified 64-entry file index. A frame is 16
bytes (256 B for 16 frames), versus 12 bytes before. A successful
alternative tests and sets one current-level bit. A closer changes
a flag byte only if the occupied bit was set; no flag writes occur
on ordinary guard closes apart from frame initialization. Clearing
could be delayed with another representation; this proof does not
require an eager store at a particular instruction.

In addition, substitute the transition into the separator decision:
`(s=0) ∨ (s'=0)` is exactly `s=0 ∨ s=d`. The transition now returns
that result, so its caller neither reloads the new skip state nor
checks the same condition twice. Closing a group likewise returns
whether it left the file active. Error arms return no separator;
the former caller would have attempted a `put` that immediately
saw the recorded error.

**Actual code and count witness.** Native GCC 14.2.0 at `-O2`
inlines the alternate in `pp_feed`: `84 d0` / `75 32` test and
branch on the previous flag, `09 d0 88 06` sets it with one byte
store, and the unmasked arm uses `44 2b 4c 24 18` (subtract)
before `45 88 4d 06` (one skip byte store). In the actual linked
Clang 19.1.5-wasi-sdk module the corresponding update is
`72 3a 00 00` (`i32.or; i32.store8` at `0x105be`), with
`i32.ne; br_if` jumping over the `6b 3a 00 00` (`i32.sub;
i32.store8`) update when an outer group masks it. The compiled
intermediate with separate transition and separator decisions had
a second predicate at `0x1059c` after writing skip:
`local.get; i32.eqz; local.get; local.get; i32.ne; i32.xor;
br_if` (7 operators, 11 bytes in that path). The final code
reaches the emitter directly after storing the new skip at
`0x105de`, without that second predicate. The new functionality
nevertheless grows the whole module from 80,031 to 80,543 bytes.
These are emitted operations, not Chrome JIT cycles or wall time.

With `test/fixtures/source/otherwise.c` and its header, the traced
CLI sees five accepted alternatives, four skip-byte updates, one
masked alternative, five used-bit closes, four live opener lookups
and two file feeds. No alternate queries the macro map. The
existing ordinary guard fixture enters six closers and takes zero
flag-byte clear branches. The linked object returns 20, retains
its original macro decision after `#undef`, and records exactly
one local header prerequisite, matching GCC 16.2.0. The Chrome
Worker produces the same 992-byte ELF as the native CLI, reports
the original location for a duplicate under an inactive parent
and for a header trying to switch its includer's group, and can
compile again after a rejected input. Existing fixture ELFs are
unchanged; 100 seeded nested inputs and the 64-level bit reuse
case match GCC's emitted tokens. Trailing block comments on
directives, `#if` expressions, `#elif`, and full C/C++ are not
covered by this bound.

## Feature and version expressions before the first selected arm

**Contract.** Support the C11 feature-gate expressions used in
`ricebox/everyday/test/wayland/server.c`, the native reference's
`usr/include/features.h`, and its `usr/include/zdict.h`:
`defined(...)`, logical connectives, comparisons and ordered
`#elif` selection. `test/preprocess/conditions.py` extracts the actual
condition lines from those sources and compares their selection.
It does not claim complete Wayland, libc, or Zstd compilation.
There are no implicit compiler macros: the test specifies the
target variables on both versions. Issue #221's full C++ workload
remains a separate future gate, not a baseline for this fixture.

**No per-level second history vector.** Keep depth `d`, first
inactive level `s`, and the set `E` of levels that already consumed
an else. Introduce `t`, the earlier-arm-won bit, only for the first
inactive level before its else. At `#elif` at depth `d`:

- `d∈E`: reject before testing (even below an inactive outer arm).
- `s=0`: the current arm already won; set `(s,t)=(d,1)`.
- `s=d,t=0`: evaluate once. Clear `s` exactly on true.
- `0<s<d` or `s=d,t=1`: do not tokenize or expand this expression.

At `#else`, the same first-eligible rule selects the arm; the bit
can be discarded when `s=d` since no further alternative at that
level is legal. When the first inactive level closes, both `s`
and `t` are cleared. Active ancestors already selected their
currently visible arm. Inactive descendants cannot become visible
before closing, so their earlier selections need no storage.
`t` occupies the former spare top bit of the skip byte. The frame
remains 16 B, and the macro replacement view maintains its 88 B
record size.

Under the existing one-pass, no-prefix-revisit model, the prior
distinguishing suffixes for `(d,s,E)` still apply. When only `t`
differs, close down to `s` and try `#elif 1` followed by a marker:
only `t=0` emits it. Both forms are reachable by a failing opener
or by first selecting an arm and passing its following `#elif`.
For a fixed depth and else history there are `1+2d-|E|` choices:
one active, one inactive for each level in `E`, and two for each
other level. Summing over all histories and depths gives
`Σ[(d+1)·2^d + d·2^(d-1)] = (3D−1)·2^D+2`. For `D=64` this
is `191·2^64+2`, requiring 72 information bits (not a physical
bit packing or wall-time minimum).

**Evaluation and conversion.** One lookahead drives an AST-free
precedence parser: unary, relational, equality, `&&`, then `||`;
binary neighbors at equal rank associate left. Literal conversion
folds digits as `n'=base·n+digit`, checking the range by
`n≤⌊U64_MAX/base⌋` and the final-digit remainder on equality.
The base's cutoff is selected from constants, not calculated by
runtime division. This is an explicit 64-bit intmax/uintmax model.
An unsigned operand converts the other one modulo `2^64`. For two
signed operands, if the sign bit of `v` is set, substituting
`−1−(~v)=v−2^64` computes its signed view with only in-range casts;
otherwise it is `v`. Equality is bit equality in either
conversion mode. A sign tag is observable: `-1` and
`0xffffffffffffffff` have the same bits, but only the former is
less than signed zero.

For `L||R` and `L&&R`, the selected continuation needs the
RHS value only if `L` is nondeterminative. Substituting that
known `L` makes the selected continuation exactly `R!=0`,
not another test of both operands. A skipped logical RHS still
requires syntax. For a bare `X`, an empty replacement and an
absent binding differ at `#if 1 || X`: the first leaves no RHS
token (error), the second contributes numeric zero. In contrast
`defined(X)` consumes the same name token regardless of lookup
outcome, so a dead value omits the lookup altogether. Whole
unselected `#elif` tests and masked nested openers take neither
path. Their original byte/line and comment validation has not
been deleted. This is a semantic operation lower bound, not a
claim about globally minimal lookup structure, parser stack,
machine instructions, or memory copies.

**Actual gates and emitted code.** The real CLI on
`test/fixtures/source/conditions.c` sees eight `#if`/`#elif`
expressions and enters the evaluator four times. Only one of its
four `#elif` tests runs; two are after winning arms and one is
inside an inactive group. It parses four `defined` operands but
takes only three lookup branches. It also makes two replacement
views for ordinary identifiers and feeds two files. These counts
come from a separate `gcov -bc` build of the same CLI. In the
uninstrumented x86-64 GCC 14.2 `-O2` binary, `75 15` in
`primary` branches to the live lookup path; its direct call
`e8 89 d8 ff ff` is followed by a null-pointer test, not by a
replacement copy or length read. The corresponding Wasm compiler
branch leaves the lookup call in the needed-value arm only.

The initial sign-XOR implementation retained two `i64.xor`s
and two selections before unsigned relational comparison.
In the linked Clang 19.1.5-wasi-sdk build the final signed view
compiles away: for `>=`, `0x12e05: 59` is a single
`i64.ge_s` or `0x12dfb: 5a` is `i64.ge_u` in the other
type arm. The other three relational operators likewise emit
one width-correct comparison in their selected arm. This removes
the explicit sign rewrites without choosing a different GCC
promotional model or asserting a wall-time saving. The added
feature grows the whole module from 80,543 to 86,004 B.

GCC 16.2 in C11 mode and GNU Make 4.4.1 see the same dependency
and no-op rebuild decisions; changing only the header switches
the linked output from `4 7` to `3 7`. Browser Worker output
is an 880-byte ELF, identical to the native Cozaic object, with
no module imports. The GCC differential also checks the actual
feature-gate lines, 128 seeded groups and their nested cases,
64-level group and expression bounds, and typed token semantics.
Existing supported objects compare byte-for-byte. Full C/C++,
implicit macro predefines, ordinary macro replacement beyond the
existing bounds, live compiler extensions and warning recovery,
and end-to-end wall-time deltas are outside this witness.

## Additive conditions without a second evaluation pass

**Contract.** Extend the existing conditional parser with binary
`+` and `-` at one left-associative rank above relation and below
unary signs. This matches five actual feature gates in pinned
zlib `zconf.h` and ncurses `curses.h`, not the complete headers.
`8 - 3 - 2 == 3` distinguishes association, and `1 + 2 < 3`
distinguishes precedence. Signed calculations use a 64-bit
intmax model; unsigned ones wrap at 64 bits. See
[WG14 N1570 §6.5.6, §6.6 and §6.10.1](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf).
Live signed overflow is rejected, including negation of the
newly reachable signed minimum. A dead logical operand needs
syntax and macro substitution but no arithmetic evaluation.

**Required state.** Let `H=2^63` and `M=2^64`. To resume
an arbitrary admitted continuation without re-reading its operand,
the result must convey all `M` words and a signedness bit. Two
different words are separated by equality with a suitable unsigned
literal. For equal words with different tags, compare with `< 0`
when the high bit is set; otherwise compare with `< -1`, which
converts the other operand to `M-1` only in the unsigned case.
Every state is reachable using integer literals and signs, with
`(-9223372036854775807L - 1)` for signed minimum. Thus a
standalone compositional value summary without recomputation
requires 65 logical bits. The existing `Value` already carries that
information. This is not a limit on storage size, padding, registers,
or whole-expression formulas that avoid materializing results.

**Substitution and attainer.** A mixed expression converts signed
operands modulo `M`: substitute `u=a.uns OR b.uns` and take the
word result `r=(a.bits ± b.bits) mod M`. For a signed addition,
opposite operand signs cannot overflow; for equal signs overflow
is exactly `sign(r)≠sign(a)`. For signed subtraction the candidate
sign pairs are opposite instead. Thus only the high bit of
`(a XOR r) AND (b XOR r)` for addition, or
`(a XOR r) AND (a XOR b)` for subtraction, is needed for range
validation. This avoids signed host arithmetic and invalid signed
casts. Negation is `0 - a`, with its special signed case
`a.bits=H` the sole overflow. For a live generic pair, the local
result cannot be supplied from one operand alone, since changing
the other changes its observed word. The attainer computes one
value-producing word addition or subtraction and checks signed
range only when necessary, with no AST, second source scan, or
substitution-text output. Given a decisive `&&` or `||`,
substituting the known result makes the RHS value irrelevant:
zero reductions is attainable even for a would-overflow RHS.
`0 && (1 +)` still diagnoses invalid syntax.

**Instruction witness.** The actual native `-E -P -x c -` entry
consumes these guards:

```text
#if (8 - 3 - 2 == 3) && (-1 + 0U > 0)
#if 0 && (9223372036854775807L + 1)
#if 1 || (-9223372036854775807L - 2)
#elif (18446744073709551615ULL + 1 == 0)  [after #if 0]
```

The instrumented CLI executes four of the six binary arithmetic
nodes and the signed-range path for only two. The two live unsigned
nodes never check signed overflow. The other two nodes are parsed
but execute no binary reduction. In the uninstrumented GCC 14.2
x86-64 build the value instructions are `0x8b67 add` and
`0x8a40 sub`, with the signed sign-test edge at `0x8a57 test` /
`0x8a5a js` after the appropriate XORs. In the authenticated
Clang/lld 19.1.7 Wasm module the analogous instructions are
`0x13a90 i64.add`, `0x13aa2 i64.sub`; the signed-only block
uses `i64.xor`, `i64.and` and `i64.le_s` at `0x13ab6` through
`0x13abf`. The arithmetic reduction attains one word operation;
these particular emitted overflow checks are not asserted to be
instruction-optimal. For example, native hardware has its own
overflow flag. No wall-time claim is made.

**Independent checks.** The GCC 16.2 C11 oracle exercises the
actual header lines (including absent, empty and zero feature flags)
and agrees with 263 representable/mixed integer cases and 25
overflow rejects from a separate mathematical matrix. GNU Make
4.4.1 rebuilds only the additive translation unit and dependent app
on the new header edit, changing 64 to 32. The real Chrome Worker
produces the same 888-byte ELF as the native CLI with the same
ordered dependencies; the independently linked object returns
`64 7`. It rejects overflow at the source operator and rejects
malformed dead syntax, then recompiles the same source exactly.
Before this extension, the prior fixture artifacts already in use
were byte-identical; they remain so afterwards.

## Multiplicative conditions with one contributing cross term

**Contract.** The existing conditional parser adds only binary
`*`, `/` and `%` at the next rank, left-associative above additive
and below unary. Pinned `math.h`, `openssl/bio.h` and
`openssl/macros.h` use that ordering for actual version checks.
All three operators use the existing 65 logical result bits.
The observations are selected branches, original diagnostic
locations and unchanged prior outputs after failure. Decisive
logical tests still parse their dead operands, including malformed
syntax, but perform none of these arithmetic reductions.

**Product.** Substituting the usual conversion `u=a.uns OR b.uns`,
an unsigned operation needs just `(a.bits*b.bits) mod 2^64`.
For signed inputs let `x=|a|`, `y=|b|` computed in unsigned C,
and select magnitude limit `H=2^63` when the signs differ, otherwise
`H-1`. The low product word alone cannot determine success:
`2^32 * 2^32` and `0 * 0` have the same low word but different
signed outcomes. To check the range without dividing, set
`B=2^32` and substitute `x=x₀+Bx₁`, `y=y₀+By₁`:

```text
xy = x₀y₀ + B(x₁y₀ + y₁x₀) + B²x₁y₁
```

If both high limbs are nonzero, the result is at least `B²`
and cannot fit; reject before computing a product. Otherwise
`x₀y₀ < B²`, and at most one cross term contributes. If both
high limbs are zero, the low product already is the exact magnitude.
If one is nonzero, `h=x₁ OR y₁` is that limb, `s` is the
other magnitude, and `upper=floor(x₀y₀/B)+h*s`. Here
`h≤B/2`, `s<B`, and the carry is less than `B`, so `upper`
itself fits in 64 unsigned bits. If `upper≥B`, reject; otherwise
`(x₀y₀ mod B)+B*upper` recovers the exact magnitude. Compare that
word against the sign-specific limit before applying its sign.
This is a constructive limb-accounting bound: one product for a
valid single-limb pair, one extra contributing product for a
one-wide pair, and zero when both high limbs alone prove failure.
It does not preclude other implementations using hardware flags
or high-half multiplication.

**Quotient and remainder.** In the selected signed or unsigned
domain let `q=trunc(x/y)` and `r=x-qy`. Defined results require
`y≠0` and a representable quotient; the only nonzero-divisor signed
exception is `(-H,-1)`. The same gate precedes both operations.
Then invoke the one requested C operation, not a separately
calculated quotient followed by a second division for remainder.
This explicitly follows
[WG14 N1570 §6.5.5 and §6.10.1](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf):
the pinned GCC 16.2 preprocessor rejects `INTMAX_MIN/-1` but
accepts `INTMAX_MIN%-1` as zero even in strict mode. Cozaic rejects
both; the differential tests classify this one C11 undefined
case separately, rather than claiming exact GCC recovery behavior.

**Instruction witness.** The native CLI coverage run selects
`100*3`, `-17/5`, `-17%5`, `4294967296L*2`, and one unsigned
use of each operator. The two additional syntactically parsed
operators in `0 && (1/0)` and `1 || (INTMAX_MAX*2)` are not
evaluated. The three live multiplication nodes do four product
operations: one unsigned, two signed low products and one wide
cross term. A separate two-high-limb reject computes neither
product and emits nothing. In GCC 14.2 x86-64 the low/cross
`imul` positions are `0x8c28`/`0x8c3f`, and guarded signed
and unsigned division/remainder share `0x8aa4 idiv` and
`0x8de7 div`, respectively. Wasm uses the corresponding
`i64.mul` at `0x13b43` and `0x13b70`, and one selected
`i64.div_*` or `i64.rem_*`. An earlier source expression
selected between products, and the actual Clang 19.1.7 Wasm
emitted both cross multiplications. Substituting `h` and `s`
before the multiplication eliminates the extra executed multiply.
These are exact build witnesses, not all-ISA instruction or
wall-time minima.

Strict GCC 16.2 and independent arbitrary-precision calculations
verify the defined arithmetic matrix across sign, word and limb
boundaries. Make changes only the new translation unit and app,
with 303→302 after its header edit. The real Chrome Worker
produces the identical 904-byte native ELF with ordered dependencies
and linked output `303 7`, rejects both bad arithmetic and dead
syntax, and replays exactly after rejection. No existing fixture
object or preprocessed stringification output changes.

## Bitwise conditions without an extra value representation

**Scope and target.** The precise predicate from pinned OpenSSL
`ssl3.h`, `(x & (x - 1)) != 0`, admits zero as well as single-bit
words; do not replace it by a "positive power of two" convenience
predicate. This slice admits `&`, `^`, `|` and unary `~` in
conditional expressions, not system-header inclusion or extra
ordinary C operators. It follows [WG14 N1570 §6.5.3.3, §6.5.10–14,
and §6.10.1](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf)
under the existing 64-bit signed/unsigned representation.

**Hand bound.** For corresponding bit positions `aᵢ,bᵢ`,
AND, XOR and OR produce respectively `aᵢ∧bᵢ`, `aᵢ≠bᵢ` and
`aᵢ∨bᵢ`. Substituting either input's value after conversion
with the other input set to all ones (AND) or zero (XOR, OR)
changes the identical output position. Equality can observe any
of those changes. The complement is an involution on all 64 bits:
substitute `(~a)ᵢ=1-aᵢ`. Negative and unsigned words use the same
result bits; binary combinations use `a.uns OR b.uns` and unary
complement preserves the promoted tag. In particular
`(-1 | 0U)>0` and `(-1 | 0L)>0` differ with identical result
bits. The same 65-bit semantic summary remains necessary.
Outside constant/identity specializations, forwarding either
input without a word operation cannot compute the generic binary
result; a direct word operation suffices on both targets. This
is not a bound on dispatch, constants, storage or wall time.

**One existing traversal.** The existing precedence parser puts
`|` below `^` below `&`, between logical AND and equality, and
places `~` with the existing unary operators. `2 & 0 == 0`,
`2 ^ 1 & 0`, `1 | 2 ^ 3` and `0 && 0 | 1` distinguish adjacent
ranks from plausible incorrect orders. It consumes the same
single lookahead and retains no extra intermediate text or tree.
A dead logical operand permits zero bitwise reductions but
not skipping syntax: `1 || (1 &)` still fails at its missing
operand. A bitwise operator itself cannot suppress an operand's
evaluation: `0 & (1/0)` must reject even though valid results
would always be zero. `0 && (1/0)` does not. Compounds such as
`|=` remain rejected, including their source location.

**Actual instructions and entry points.** Native CLI block
coverage on `(((~0U & 15) ^ 14U) | 2U) == 3U` and a duplicate
subtree under `1 || ...` records one block execution per
operator, not two. In a separate invalid CLI run `0 & (1/0)`
enters division once, makes no AND result, reports the slash,
and writes no stdout. The GCC 14.2 native value instructions are
`0x8890 not`, `0x8c10 and`, `0x8d19 or` and `0x8d32 xor`.
Clang/lld 19.1.7 Wasm uses `i64.or`/`i64.xor`/`i64.and` at
`0x13b27`/`0x13b35`/`0x13b43`, and loads all ones at
`0x14559` before complement's `i64.xor` at `0x1455b`.
These are build-specific witnesses, not a claim about Chrome's
native JIT or measured wall time.

The pinned GCC 16.2 oracle runs the actual header line at eight
inputs and an independent 1,396-case typed word matrix with
isolated bits through bit 63. Make changes only the new unit
and app when the header changes from alignment 8 to 12
(fixture result 8→0). The real Chrome Worker returns the same
888-byte ELF as native with ordered dependencies and linked
result `8 7`. Eager rejection and dead-syntax failures preserve
prior artifacts; all retained fixtures and repeat compilation
after rejection remain exact.

## Same-line conditional comments without rewriting bytes

**Contract.** Pinned ncurses `curses.h`, `term.h` and `menu.h`
have real `#if` and `#elif` expressions with embedded or trailing
block comments. Within those expressions, a closed same-line
comment contributes only a lexical separator. This is the
admitted portion of [WG14 N1570 §5.1.1.2 phase 3](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf).
`1/**/2` remains two tokens, not 12, and `|/**/|` does not become
`||`. A comment before, inside or after a `defined` operand has
the same lexical effect as actual space. It cannot turn the
still-unsupported `FN/**/(1)` into a non-invocation.
Active comments crossing an unspliced newline remain explicitly
unsupported even though GCC can accept them. Existing handling
of comments in skipped arms is unchanged.

**Boundary observation.** Starting just after `/*`, let the
state be one bit `s`, initially zero. On the next byte `b`,
accept the boundary iff `s=1 AND b='/'`; otherwise substitute
`s ← (b='*')`. The same suffix `/` distinguishes histories
ending with `*` from others, so a forward cursor without a
history reread needs both states. In particular the opener's
`*` must not set `s`: `/*/` is not closed. For an arbitrary
run of stars followed by the closing slash, changing an interior
star after the first into `/` produces an earlier boundary
and may expose different tokens. Without a precomputed index,
an exact scanner must observe a linear number of independently
variable positions in the worst case. This is a logical
position-observation bound, not a byte-load or instruction
minimum for vector machines.

**Attainer.** The shared bounded terminator visits each body
and closing-delimiter byte once in that scan and involves no
allocations, copies or re-tokenization of comment text. The
condition scanner advances its existing cursor, including
in the `defined` parser and the lookahead after a bare function
macro name, rather than redoing the comment walk after lookahead.
A dead logical operand still observes lexical boundaries:
an open block comment there fails at its original slash.
This counts the expression lexer, not the earlier file ASCII
validation, physical-line framing, or separate inactive-group
comment state. None of those existing responsibilities disappears.

**Instruction and entry-point witness.** Native CLI coverage
on the condition
`/*s*/ defined/*d*/ (/*n*/ FLAG /*r*/) && !FN/*f*/ && 1/*t*/`
(with `FLAG` defined and `FN(x)` a function macro) reaches six
terminator scans and 18 byte-observation steps, including closing
delimiters. The uninstrumented GCC 14.2 x86-64 condition scanner
loads the current separator byte at `0x7ed0`, tests it as slash
without another load, and advances the body load at `0x7f12`
with the star/slash state checks. Clang/lld 19.1.7 Wasm uses
`i32.load8_u` at `0x13dcf` (outer) and
`0x13e38` (body). These exact builds do not establish wall time.

GCC 16.2 checks the four extracted ncurses conditions, 192
seeded placements and an accepted 64,000-star comment whose
same-size one-byte twin closes early and rejects. Native Make
changes only the new unit and app on the macro header edit,
switching the first result 1→0. The real Chrome Worker returns
the identical 888-byte object, with ordered dependencies and
linked result `1 7`. It preserves atomic rejection and original
locations for split numbers, blocked macro calls and the
multiline limit; all prior fixtures remain byte-identical.

## Leading block-comment trivia before a directive

This slice observes unspliced physical lines that start outside a comment.
Starting at the physical line start, discard horizontal separators and
complete block-comment spans as trivia for the first-preprocessing-token
observation. A sharp starts a directive only if it is that first token.
Keep the original coordinates of the sharp, name and arguments. Do not
add comment skipping after the sharp or allow new splice forms. Existing
preprocessing output may retain a comment on an ordinary line.

The prefix before the classifier's cursor contains no token and all its
closed comments leave the original outside-comment state. The existing
comment_end scan advances to the first physical closing pair after a
verified opener. After each such advance, the next iteration starts at
the first byte not classified as horizontal space or closed comment.
If no closing pair occurs within the line, the old ordinary scan would
reach the same line end in the open-comment state. Record that state
and the line-end cursor once. For a non-directive, pass the classified
prefix end to plain_line while keeping the original output base and
line start. This preserves bytes, insertion boundaries and diagnostic
origins without re-walking that prefix. The same resumption point is
valid for an inactive directive.

In an unindexed byte stream, the first live terminator and first surviving
token are necessary observations. For example, a change to a possible
slash after a star can leave the following sharp inert instead of active.
One forward classifier consumes each leading comment body once in this
pass, with zero additional logical source bytes or stored spans. This is
not a claim about separate file validation reads, machine instructions,
wall time, or the full phase-2/3 lower bound. The splice preflight does
not use this extension.

Replay test/preprocess/directive-leading-trivia.py with the previous CLI,
the revised CLI and pinned GCC/musl. A real arpa/ftp.h client plus LF/CRLF
equivalent witnesses preserve typed objects and dependency bytes.
Inactive groups, physical errors, midline hash tokens and prior-output
reuse are verified independently.

## Closed block trivia after a directive marker

For the same unspliced physical-line scope, a closed block comment
between the original sharp and an identifier is trivia, not part of the
name. Scan only the initial block-comment chain with the existing
same-line comment tail helper. Start the name at the first identifier
byte after it; the existing name extent prevents joining a name across
a comment. Keep the sharp's physical position for directive publication
and the name and operands' original physical positions for diagnostics.

Every token after the marker is either in a proved closed trivia span
or begins at the returned cursor. A skipped directive can resume at
that cursor: the markers and closed comments before it cannot change
comment state or produce output in an inactive group. An admitted
leading block-comment body is examined once in this classifier and is
not copied into another logical source buffer. No persistent state or
span is added. This is a bounded observation argument, not a wall-clock
or instruction-count claim. Do not admit a new null directive, an open
comment, a split name, comment-interior directives, or a new splice
here; retain the existing checks outside the stated case.

The leading-trivia test also replays actual typed arpa/ftp.h clients with
post-marker comments in the header, before an include, on both sides
of the marker, and in active and skipped conditional groups. Pinned
GCC/musl observes the same preprocessing tokens and value on LF/CRLF.
It checks previously unsupported compiled inputs, literal-state
counterexamples, physical operand errors and prior-output retention.

## Raw question pairs are not necessarily trigraphs

**Boundary.** C17 5.2.1.1 defines nine actual trigraphs. Cozaic
continues to reject them in the raw file, before any include or
preprocessing decision for that file. Neither paired question
marks with another suffix nor an incomplete final pair is one
of those sequences. All admissible bytes remain in their original
spelling; this is not trigraph replacement, more general splicing,
an encoding change, or an exception for comments and strings.
Phase-2 adjacency cannot create a phase-1 triple.

**Derivation.** When the raw cursor is at byte i, 0 <= i < n, so
n is positive. A three-byte candidate fits exactly when i+1 < n-1.
Compare the existing next-byte index to the last index, rather
than introducing an i+2 induction variable. Read the suffix
only when both marks and their complete physical extent are
known. Advancing normally after a non-trigraph keeps overlapping
candidates visible: in three marks followed by '=', the second
mark starts the true triple. A pair that crosses a file boundary
has no suffix in that file. Any real triple still sets the same
error at its first mark before later processing can observe it.

In the raw forward point-query model, for a complete known
pair, suffix '/' and suffix 'x' are otherwise indistinguishable
inputs requiring different outcomes. One observation of its
suffix is therefore necessary and sufficient at that query.
The existing pass does one such byte lookahead only for a
complete pair; there is no new scan, staging, copy or stored
state. The initial i+2<n forms both emitted another per-byte
index increment on GCC 14.2, including when put behind the
old pair check. The equivalent bound above is one loop-setup
LEA and uses the existing induction instead. The rare native
edge loads the tail once, guards its range and tests a bit in
the immediate mask 0x7000a38200000000. Clang 19 Wasm uses one
load8_u, subtracts 33, guards the range and tests a bit in
0x380051c1. These are inspected compiler instructions and a
scoped raw-observation bound, not an absolute instruction or
wall-time minimum.

**Replay.** The pinned untouched Linux pmu.h no longer fails
at its ordinary question marks (70:41). With the real three
nested ioctl headers, it still refuses at asm-generic/ioctl.h
39:21 on an independent grouped-macro limitation. Strict
GCC 16.2/C17 preprocesses and links the full header's client
to 212. The separate linked Cozaic constants witness borrows
only three original definitions, as explicit bounded evidence.
The replay in test/preprocess/trigraph-prefixes.py exhausts all 95
printable ASCII suffixes, tests LF/CRLF/end of file, preservation
of nine genuine failures and error locations through overlapping,
quoted, skipped and include-first contexts, and preserves the
owned ELF/dependency pair on refusal. Ordinary quoted pairs
produce the prior escaped-spelling ELF and the same bytes when
linked. Neither full PMU header support nor a timing gain is
claimed.

## Continued conditional expressions on borrowed physical spans

**Scope.** The actual pinned musl `locale.h`/`features.h`,
libevent `event2/visibility.h`, and liblzma `lzma.h` contain
continued conditional expressions. Admit strict backslash-LF or
backslash-CRLF after a complete `#if` or `#elif` name in the
first physical line, at a cut with a retained horizontal
separator immediately on at least one side. A following line
must exist in the same file. Other directives and ordinary
source, a directive name split in half, trailing whitespace
between the backslash and line ending, and token-joining
splices remain unsupported. All diagnostics use physical
file offsets.

**Boundary proof.** In [WG14 N1570 §5.1.1.2](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf),
phase 2 removes the backslash/newline before phase 3 observes
tokens or comments. For a cut `L + marker + R`, substitute
`L + R`. Outside a character literal, if either neighbouring byte
is a retained horizontal separator, the cut cannot extend a token or split a
`/*`, `*/`, or `//` pair. The old contiguous token scanner
is therefore sufficient; its gap cursor advances by the
marker width, with no inserted byte. Inside a character literal,
a horizontal byte is not a token separator, and the later byte
decoder requires a contiguous raw spelling. By contrast the exact
pair in `1\` followed by a physical line starting with `2`
can form `12`; the admitted path must not silently parse it as
two tokens. Distinct bytes at the last physical boundary can
change both the existence of the continuation and the next
directive to execute. The file framer must at least observe
the termination and marker distinctions, whether or not a
line is evaluated. Framing the entire logical range first
lets a `//` cover a following physical `#endif` as C requires.

**Cost of retaining early rejection.** A raw file first goes
through its existing ASCII and line-ending validation. If
it has no exact cuts, it has no contextual preflight and
does not call the logical continuation framer at runtime.
An affected file has one additional, forward contextual
preflight before any include request. It frames the prefix
through the last affected logical line and reuses the
inactive comment traversal on earlier lines in that prefix,
so an apparent directive inside an open comment cannot
authorize a cut. This checks the surrounding context once,
not once starting at file offset zero per cut. If `P` is that
framed prefix and `k` the cut count, the spans observed for
line framing, lexical context and directive heads total
`P+C+D`, where `C,D≤P`, plus bounded per-cut/per-line checks.
This is `O(P+k)`, not `O(kP)`; it counts traversal spans,
not machine loads. This is an explicit
additional cost for the pre-include contract, not a
universal work lower bound. The only expression evaluator
still reads borrowed raw bytes; zero bytes are written to
a normalized line, and no extra offset map is built.

**Actual entry and instruction witness.** The native CLI
trace with one LF cut and one CRLF cut in a tested expression
and one LF cut under `//` observes three cut boundaries
in validation, three in execution framing, and only two
lexer continuation skips. Coverage with 200 cuts in one
logical condition records one contextual preflight, one
logical line in that preflight, and 400 framing cut steps
(preflight + runtime), not a prefix restart for each cut.
GCC 14.2 emits cursor adds of 2 and 3 at `0x84a0`/`0x8497`.
Clang/lld 19.1.7 Wasm uses the corresponding `i32.add`s
at `0x14442`/`0x14465`; these successful edges write no
source buffer. The unchanged raw map gives original line
and column for both retained text and failed expressions.

Pinned GCC 16.2 agrees on the extracted real predicates,
LF/CRLF, active and skipped `//` boundaries, and the accepted
200-cut case. Make edits only the continued unit and app,
changing 3→0. Actual Chrome and native preprocessing agree
byte-for-byte, locate the retained statements at physical
5:1 and 12:1, and emit the same 888-byte object linking to
`3 7`. A syntax error after two CRLF cuts still reports
header 3:3. The fake `#if` in a comment is rejected before a
preceding missing include can be requested. Prior output
artifacts remain unchanged. No wall-time bound is claimed.

## Conditional choice with a routed value demand

**Contract.** Add ISO C11 `?:` to the bounded preprocessing-expression
grammar, not the ordinary C compiler. Linux `acct.h`, `aio_abi.h` and
`raid/md_p.h` use it for byte-order alternatives, ALSA `asound.h`
uses two independent byte-order gates, and pinned GCC's two
`limits.h` copies use it for strict/GNU mode selection. The test
extracts all ten predicates from the actual packaged headers.
GNU omitted-middle `?:`, comma expressions, and existing
unsupported tokens remain outside this corridor.

**Necessary observations and representation.** [WG14 N1570
§6.5.15, §6.10.1](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf)
require the usual arithmetic result type of both arms and the value of
only the selected arm, using the preprocessing `intmax_t`/`uintmax_t`
model. Distinguish three demands at the existing expression boundary:
syntax only, syntax plus type, or syntax plus type and value. A malformed
unselected arm, for example `1 ? 1 : (2 +)`, still makes the condition
invalid. Equal length and a common selected value also do not suffice:
`(1 ? -1 : 1 ) < 0` is true but `(1 ? -1 : 1U) < 0` is false. In an
enclosing value comparison, changing just the selected arm or changing
the selector can change the result. By contrast the valid
`1 ? 1 : 1 / 0` cannot require a valid quotient from its other arm.
These are dependence lower bounds at the local expression interface,
not claims about the instruction count of arbitrary whole expressions.

For already parsed children, write a value `(w,u)` where `w` is the
word modulo 2^64 and `u` is the unsigned flag. The common type is
`u_true | u_false`. Signed-to-unsigned conversion at this width maps
a negative integer `x` to `2^64 + x`, exactly the word already held;
there is no additional result-word conversion. Thus forward the
selected word and OR the two type bits once. In this uncompressed
interface the unknown flags both matter; the single OR realizes
their required combine. This does not claim that an enclosing
comparison cannot eliminate it, or that ABI traffic is free.

**Construction by substitution.** Let `t` be the type flag in a demand
and `v` its value flag. Valid states are `(0,0)`, `(1,0)` and `(1,1)`.
For selector truth `q`, substitute `v_true = v & q` and
`v_false = v ^ v_true`. If `v=0` both arms have no value demand;
otherwise exactly the selected arm has it. Both retain `t`, and
`v_false` also controls forwarding the false word; no second selector
test is necessary. Type-only arithmetic preserves the common type
without computing values. Relations, equality, logical operators,
`!`, and `defined` have signed result type. Where the parser already
knows a child's type will be discarded (for example a short-circuited
logical RHS), it requests syntax only. This is a local streaming rule
and does not require discovering future type erasure before seeing the
following operator.

The question mark binds below logical OR. Parsing the false arm again
at that same rank places any following choice inside it; parsing the
middle at that rank finds its paired colon, including after a nested
choice. The comma/assignment forms of the full middle-operand grammar
are outside this subset. Each arm uses the same existing forward
scanner and precedence evaluator, including gap and source-offset
handling. An induction over the admitted grammar equates syntax
acceptance, type when demanded, and value when demanded with the rules
above. There is no AST, copied arm or second type pass.

**Actual native and Wasm paths.** Exact CLI coverage with
`SELECTOR ? 14L / 2 : 8U * 2` records one division and no multiplication
when `SELECTOR=1`, and no division and one multiplication when
`SELECTOR=0`. The negative signed-vs-unsigned distinction using
`1 ? -1 : (1U / (0 / 0))` still observes the unsigned arm type and
executes neither divide. A choice inside a short-circuited logical RHS
executes no arm arithmetic and does not demand its merged type.

GCC 14.2 x86-64 emits one selector `test` at `0x910c`, false-demand
`xor` at `0x9383`, selected-word `cmovne` at `0x93ab` and type `or`
at `0x93b2` before the conditional type write-back. Clang/lld 19.1.7 Wasm
had two selector comparisons in the direct guard formulation; the
routed bit version emits one `i64.ne` at `0x1413b`, `i32.xor` at
`0x14183`, and the type `i32.or` at `0x141b2`. The word is forwarded
under the false-demand bit, without an integer conversion. These are
instruction witnesses for this binary; harmless speculative metadata
operations can remain even when no source operand value is needed.

Pinned GCC 16.2 agrees on the extracted predicates, 618 independently
specified typed outcomes and 96 seeded nested choices. Actual Make
rebuilds only the affected unit and application on the 4→0 edit.
Actual Chrome and native produce the same 888-byte ELF linking to
`4 7`. A missing colon, invalid unselected arm after CRLF splicing,
and selected division by zero retain original offsets and do not
clobber prior outputs. No wall-time or whole-parser optimum is claimed.

## Ordinary character constants on the fixed signed-byte target

**Contract.** Let an ordinary conditional character constant contain
one printable ASCII character, one C11 simple escape, or one octal
or hexadecimal escape with a value in `0…255`. The token occupies a
single raw physical span. [WG14 N1570 §6.4.4.4, §6.10.1](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf)
specify the escape bounds and the preprocessing character-value model.
The admitted profile is the pinned default x86-64 GCC target, not the
host C compiler's plain-char choice. Musl's actual `limits.h` uses
`#if '\xff' > 0`; pinned GCC takes the negative branch by default
and the other branch with `-funsigned-char`, an option Cozaic does not
implement. At this byte milestone, prefixed literals were outside the
subset. Multi-character literals, UCNs, other execution encodings,
and splices inside the literal remain unsupported.
This does not widen ordinary C or macro replacement operands.

**Necessary observations.** In the exact musl predicate, replacing the
first hex digit of `'\xff'` with `7` preserves input length but
changes the selected arm. The digit and the quote boundary also matter
when the branch is unselected: a missing quote or out-of-range escape
must still reject. More generally, use a valid same-width sequence of
zero hex digits in `#if ('\x000…0' == 0)`. Changing any digit to 1,
with all other input identical, changes the result or exceeds the byte
range. Every digit and the quote boundary must be observed on that
instance, irrespective of implementation. That counts distinguishable
token bytes, not instructions; one wider load could observe several.

**Attaining traversal.** The scanner does not first find the closing
quote with the opaque macro lexer. In the numerical case, for a
base of `2^s`, substitute digit `d` into the next prefix
`b'=(b<<s)|d`. With `0≤d<2^s`, `b'≤255` iff
`b≤255>>s`. If the next digit would violate that bound, no later
digit can make it valid. Otherwise one forward traversal keeps the
bounded byte and raw cursor, requiring at least one digit for hex
and admitting at most three for octal. An earlier close is also
checked by the same decoder. It writes no staged source, and on
completion hands off one validated byte via the existing token slot,
not a copied token or numeric value parse.

The character token fixes its signed type. A demanded word is
`(b^128)-128` modulo `2^64`: for `b<128` this is `b`, and
otherwise it is `b-256`. The existing literal slot holds an explicit
`uint8_t` with an `int8_t` signed view. [WG14 N1570 §6.5.2.3,
§7.20.1.1, §7.20.2.1](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf)
allow reading the other union member's representation and require
the exact-width type and complete two's-complement range here, so
all input bit patterns denote values; no out-of-range signed cast
or plain-char assumption is involved. Just checking syntax or type
does not need this representation load.

**Actual native and Wasm paths.** At this byte milestone (`fbfafb4`), GCC
14.2 x86-64 emits the guarded signed-byte load `movsbq` at `0x94a8`
and Clang/lld 19.1.7 emits `i64.load8_s` at `0x14e07`. The latter
fuses the byte load and word projection. Both skip it for an integer
token or a character token without value demand. CLI coverage of a
six-digit hex spelling in live, type-only, and syntax-only arms
records one decoder entry and six digit updates in each, but one,
zero, and zero signed-word projections respectively. The actual
compiler rebuilt with host `-funsigned-char` keeps these results.

Pinned GCC and Cozaic agree on the musl predicate and its one-byte
twin, every byte in both hexadecimal and octal spelling, printable
ASCII and simple escapes (616 typed results total), and a 32 KiB
leading-zero run and its overflow twin. The Make edit from hex
`ff` to `7f` rebuilds only the character unit and application and
changes 128→0. Actual Chrome and native produce identical 888-byte
ELF linking to `128 7`. A malformed escape in an unselected arm
after a CRLF continuation retains original header location 2:3 and
preserves old artifacts. This bounds only the stated byte
observations and value projection, not total parsing work or wall time.

## One token decoder for a signed 32-bit wide character

**Contract.** Musl's actual `stdint.h` and `wchar.h` both require
`#if L'\0'-1 > 0`. The pinned GCC 16.2 x86-64 default reports
`__WCHAR_TYPE__ int`, width 32, size 4 and max `0x7fffffff`; it
takes the signed branch. With `-fshort-wchar` the oracle instead
takes the unsigned branch. Cozaic admits only the default signed
32-bit `L'…'` profile here: one printable ASCII character, an
ASCII simple escape, an octal escape of at most three digits, or
a nonempty hex escape up to `0xffffffff`. This describes the
numeric code unit, not a Unicode conversion service. Changing
wide execution encoding or size is not admitted. `u`/`U`
prefixes, UCNs, multiple characters and token-internal line
splices remain unsupported, as do wider macro replacements and
ordinary-source compilation of these literals.

**Necessary observations.** The raw digit spelling does not
determine signedness or width alone: `'\xff'` is `-1`, while
`L'\xff'` is `255`; `L'\xffffffff'` is `-1`. The scanner
must distinguish an immediately adjacent `L'` from an
identifier `L` separated from a quote, independently of whether
an `L` macro exists. Word observations distinguish the exact
prefix width. The byte proof's single-digit witnesses extend
to any run of zero digits at this width: altering a digit
changes the selected comparison or invalidates the token.
This is a worst-case observation bound in token bytes, not
one instruction per digit.

**Substitution and attainer.** For bit width `w∈{8,32}`,
let `M=2^w-1` and let `b` be the prefix accumulator.
For the next hex digit `d`, `0≤d≤15`, substitute
`b'=16b+d`. Then `b'≤M ⇔ b≤M>>4`; the existing
loop just takes that bound from the prefix. Any later digit
cannot rescue an exceeded bound. Three octal digits reach
at most 511, which always fits wide, so only the ordinary
path needs the octal byte guard. Both token kinds share the
escape switch, raw cursor and required closing quote, with
no staging or second lexical pass. They occupy the existing
tagged literal slot. A syntactically supplied unit is stored
once, in its selected width.

The wide value's signed word is `b` below `2^31` and
`b-2^32` otherwise; represent it by the signed 32-bit view
of the exact unsigned unit. By [WG14 N1570 §6.4.4.4, §6.10.1,
§7.20.1.1](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf),
the escape range is that of the corresponding unsigned type
and the admitted `wchar_t` values are then interpreted in
the signed preprocessing domain. The projection uses fixed
`int32_t`, not host `wchar_t`. The token has signed type
even when the value is not demanded, and neither a logical
nor a typed dead arm needs a signed value load.

**Actual boundaries.** At this slice the x86-64 build executes
one `movslq` at `0x95c2` for a live wide value, or `movsbq`
at `0x96c0` for the prior byte value. Clang/lld Wasm uses the
disjoint `i64.load32_s` at `0x14eac` or `i64.load8_s` at
`0x14ea2`. In each artifact the guard bypasses both loads
without value demand. Exact CLI traces for an eight-digit
wide escape execute one decoder and eight digit updates in
each demand mode, sign projection only in the live one.

The reference compares the two actual musl predicates,
1,104 typed wide outcomes, the full octal range and a 16 KiB
hexadecimal leading-zero run with its one-byte overflow twin.
An isolated Make edit from `L'\0'` to `L'\2'` changes 32→0.
Actual Chrome and native emit the same 896-byte ELF linking to
`32 7`, and a dead-arm overflow after CRLF keeps its original
header offset 2:3 and preserves prior outputs. This is not
full-header acceptance or a wall-time claim.

## One-token object aliases resolved at the observation

**Contract.** A source object replacement can be exactly one ASCII
identifier of length 1–63, in addition to the existing integer or
empty replacement. The explicit macro map is observed at the point
of use in ordinary source or `#if`/`#elif`; `-D` remains integer/empty
only. Libevent `event2/util.h`, musl `limits.h` and `lzma/version.h`
contain real alias definitions and predicates of this shape. This
does not admit their whole headers, general token lists, implicit
predefines or `_Pragma`. Aliases to `defined` are rejected.

**Necessary observations.** An alias definition alone cannot fix a
target value. In `#define A B`, the suffixes that leave `B`
undefined, define `B 17u`, remove `B` again, or define `B` empty
give four different observations at uses of exactly the same `A`.
Nor is equal current expansion enough for a repeated declaration:
`A B` and `A C` are different replacement lists even if `B` and
`C` are both 1. Only `defined(A)` depends on the presence of the
`A` binding alone. The definition therefore retains the raw
target's offset and length in the existing 88-byte macro record,
without resolving or copying that token. The raw arena retains
those bytes through the translation unit, even after an include
frame returns; a command-line definition never borrows a span.

Under an on-demand current-map lookup interface with no cached
closure or dependency index, each traversed edge is necessary in
the worst case: changing any one intermediate alias binding to
a distinguishable integer can change the terminal result while
the other lookups are unchanged. This is an edge-observation
bound, not the cost of the existing linear name lookup or an
optimality claim against adding an index and paying its updates.

**Construction.** Freeze the map for one observation. Let `S`
be the alias slots already entered and `x` the borrowed next
identifier. Substitution says: return the selected integer/empty
span if found; retain `x` if undefined; retain `x` rather than
follow its edge if its alias slot is in `S\); otherwise add the
slot to `S` and follow exactly its one edge. Induction on the
path length gives the first residual of the restricted rescan
in [WG14 N1570 §6.10.3.4](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf).
The map cannot mutate during a token's walk. The visited set is
local to that invocation, and slot moves after `#undef` update the
stored slot. There can be at most 128 aliased edges in one walk.
A single hop to a terminal needs no stop-set clear or entry mark.

This baseline (`da2f50a`) is not a general hideset implementation. A repeated name
will not be presented to any second rescan: the plain source sink
emits it immediately, and the condition sink turns its identifier
into zero. Function-macro destinations and alias expansions
during function rescan reject rather than approximate ancestry
across cursors. Raw `#`/`##` uses still see original tokens
before rescan and may succeed if no alias expansion is needed.

One walker is shared by the ordinary line scanner and the
condition scanner. An integer or empty terminal enters the
existing sink directly; there is no temporary text, new token
scan, or eager lookup at definition. The source result maps to
the original invocation, not its definition. An original
literal prefix is not eligible as an alias name; a retained
identifier that would fuse with a following literal is
separated using the existing literal-prefix rule.

**Measured boundaries at `da2f50a`.** Native coverage records zero resolver
entries for direct integers and for an unused definition. One
single-hop alias in each of the ordinary and condition sinks
records two lookups total and no stop-set clear. The 128-slot
cycle performs 128 edge lookups, initializes the stop-set once,
and retains the first repeated name exactly once. On x86-64 the
old integer edges in source, conditions and function-rescan
each use one size-tag comparison, now `cmp 0x3fffffff` at
`0x592e`, `0x8a9c`, and `0xb773`; on Wasm the corresponding
unsigned guards are `0x12a97`, `0x1464e`, and `0x17b2e`.
Those literal edges never call the alias walker. Its native
first and loop lookup sites are `0x5650` and `0x5705`;
the stop-set stores lie only under the detected-alias branch
(native `0x5695`, Wasm `0xf283`/`0xf28a`). This checks the
operation boundary, not unchanged total machine code or time.

**Entry-point evidence.** Pinned GCC 16.2 agrees on the actual
header extracts, forward definitions, redefinition after
`#undef`, emptiness, undefined names, 192 independently
specified graph starts, and cycles. GNU Make rebuilds only
the alias unit and app on a target edit (41→42). Browser
and native produce identical 968-byte ELF linking to
`41 7 7`. Their expanded text agrees too, including raw
`"A"`, `A_tail`, `L 'a'`, and `L'a'`, and source locations
for generated words and original quotes. Cross-sink rejection
preserves old outputs and leaves subsequent requests usable.

## Scalar alias terminals in the existing function rescan

**Admitted case.** An eligible alias traversed during ordinary
argument prescan or replacement rescan may now end in an integer
or empty object replacement. Linux `capability.h`'s `cap_valid`
body uses `CAP_LAST_CAP` to name the current numeric limit.
`linux/soundcard.h` passes a scalar alias to `MIXER_READ`, and
`ncurses_dll.h`'s ordinary import marker is an alias to an empty
replacement inside `NCURSES_EXPORT`. These are extracted
consumers, not complete header builds.

**Substitution.** At a rescan point let `t` be the input token
and `M` the fixed explicit macro table for that invocation.
The existing eligibility test (`t.kind` is identifier and no
`BLOCKED` flag) is unchanged. For an eligible alias, the existing
walker returns `(raw_span, length, kind)`. If the terminal is an
integer or empty, substitute its span and length into the
same transition as a direct object literal. Both numeric paths
produce a `NUMBER` with the original `t.origin` and the same
padding composition. Both empty paths compose the same erasure
boundary and append nothing. No new token representation,
expansion tape, lexer, or alias walker is needed.

In this admitted case the walk only enters object slots and
completes before the surrounding cursor continues. Its result
cannot leave an identifier that might later become eligible or
stay blocked: a numeric preprocessing token starts with a digit,
and an empty result is not a token. The current function-disabled
set is neither consulted by the object-only walk nor modified by
it. An actual blocked function name keeps the existing
`BLOCKED` flag. Residual undefined and cyclic names and function
terminals, including currently disabled functions, still reject.
No general hideset claim is made.

By [WG14 N1570 §6.10.3.1–§6.10.3.4](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf),
raw stringification and paste operands see the original spelling
before any such prescan. An identifier *newly formed by paste*
is an eligible token to examine after that operation, not a
residual of its contributing alias. The differential case
`NEST(A1)` first expands `A1` to 1, passes that value to a
paste of `A` and 1, and resolves the new `A1` to 1 again.
A raw quote of `A1` instead produces `"A1"`, while a quote
after forwarding prescan produces `"1"`. This distinguishes
the required observation point; unconditional early resolution
or an alias-disabled residue would change the result.

**Actual path and costs.** Native coverage sees no alias walker
call for a direct integer or raw stringification; exactly one
call and one target lookup for a one-hop alias in either a
prescanned argument or a replacement body; and two for the
paste that forms the eligible name again. The empty case
takes the existing erasure path. `SELF` left by a recursive
function with an aliased scalar argument is still blocked.
The x86-64 direct-number guard is `0xb77e`; the alias-only call
at `0xbbd3` joins its scalar transition at `0xbbeb`. Wasm's
corresponding guard is `0x17b2e`, the alias-only call
`0x1829c`, and the shared transition `0x182e1`. This shows
one existing tag check on the direct scalar path and no alias
lookup there, not unchanged total instructions or wall time.

Strict pinned GCC 16.2 agrees on all three extracted macro
consumers and the admitted raw/ordinary/pasted cases. Make
changes the actual capability limit from 40 to 41 and rebuilds
only its fixture unit and app. Native and actual Chrome emit
the identical 1048-byte ELF that links to `40 1 0 12`.
Their matching preprocessing outputs map the generated body
numeric token to its invocation (2:42), and the prescanned
numeric token to its original argument (3:46). Rejected
cross-sink cases retain old outputs and do not poison the
next compiler request.

## Ordinary unbound alias terminals in the function rescan

**Contract and workload.** In the pinned Linux `soundcard.h`, the object
alias `SEQ_DUMPBUF` names the C function `seqbuf_dump`. Its use in the
function macro `SEQ_WRPATCH2` must still name that function after rescan,
including next to `()`. This slice admits one-token alias paths ending
in an ordinary identifier absent from the explicit macro table. An
unknown double-underscore or underscore-uppercase spelling, a repeated
alias, and a destination bound to any function macro still reject
inside prescan/rescan. The old ordinary-source and conditional behavior
for repeated identifiers is unchanged. The test compares the extracted
logical replacement list with pinned GCC's full header preprocessing.
It does not compile the whole header or implement general line splicing.

**Substitution and necessity.** Fix one root invocation and its table
`M`. A replacement may execute neither a new directive nor an include,
and its borrowed tokens cannot escape to a later invocation. For an
eligible input alias `a0` on a path `a0 → … → a(k-1) → u`, where
`u ∉ dom M`, put the terminal spelling, its length, and the original
source coordinate into the existing identifier token. Apply exactly
the old object normalization of its padding, mark the spelling as
requiring no further lookup, and use the existing sink. There is no
function-disabled slot for `u`. Every later examination of the same
token during this invocation obeys
`rescan_M(u) = u`, with or without a following `(`. Hence by induction
over the existing cursor transitions, forwarding, raw stringification
of a forwarded value, final boundary checking, and placemarker reduction
all preserve this result. Unexpanded raw arguments still expose their
original names. A reduction with two actual paste operands creates a
*new* token, not a forwarded occurrence of either name; its eligibility
must be examined independently. The pair `xx → x; JOIN(xx, xx)`
distinguishes these cases: the freshly pasted `xx` must resolve again
to `x`. It would not if the no-lookup mark leaked through paste.
Repeated aliases and function macro targets do not satisfy `u ∉ dom M`
and this argument makes no claim about admitting either.

In the lazy, uncached explicit-table interface, each of the `k`
successor observations after the initial hit is needed in the worst
case. Change an unobserved successor or change the final absence to
an integer binding, holding other observations fixed, and the required
spelling changes. The shared walker makes one query per traversed edge
and distinguishes absence from repetition in its existing result tag.
After it returns absence, the exact lower bound on *additional* queries
for that unchanged occurrence is zero. The existing token bit
establishes this without adding cache state or widening either record.
Intermediate spelling copies are likewise zero: one borrowed span
flows to the final writer, which must write the observed spelling
into its separate output. This does not bound all table comparisons,
all instructions or wall time; eager indexing or cross-use caching
could move observations to another boundary.

**Witnesses.** Native coverage sees zero alias walks for a direct
integer and for raw `#` or `##`. A one-hop name is walked once in either
a prescanned argument or a replacement body. With a two-hop prescan
followed by `()` there are exactly three lookup calls: the input name
and two successors, with none on the forwarded or final occurrence.
Both placemarkers retain the one walk. Genuine paste gives two walks
for the reconstructed `xx`. In x86-64 `expand`, the bit test at
`0xb799` can bypass the lookup at `0xb7a5`; the ordinary integer's size
guard at `0xb7b9` bypasses the alias-only call at `0xbba3`. The Wasm
equivalents are `0x17b12–0x17b1a`, `0x17b20`, `0x17b36–0x17b3d`,
and `0x182aa`. These are emitted compiler instructions, not browser
JIT timings.

**Entry points.** Strict GCC 16.2 agrees on the full-header extract,
raw versus forwarded spelling, genuine paste and both placemarkers,
the literal-prefix gap, a binding changed between invocations, and
alias paths of 1, 2, 9 and 127 links. GNU Make 4.4.1 rebuilds only the
alias example and app when its header selects `seqbuf_next` instead
of `seqbuf_dump`; the two calls change the linked result from 14 to
22. Native and sandboxed Chrome 142 emit an identical 976-byte ELF
with two relocations to the C symbol. Their preprocessed spelling
and argument/body coordinates agree. Rejected reserved names, cycles
and function destinations cannot replace the output pair or spoil
the next Worker request.

## Callable one-token aliases within one cursor

**Contract and workload.** The pinned OpenSSL header maps
`EVP_MD_CTX_type` to `EVP_MD_CTX_get_type`; the pinned name-server
header maps `PUTLONG` to `NS_PUT32`. Both are real aliases to
function macro templates, not aliases to ordinary C function names.
An acyclic one-token alias path to an enabled function macro is
admitted when that macro consumes a complete invocation in the
same existing cursor. The top-level physical-line limit is unchanged.
The case of a bare alias, a target already active in a replacement
rescan, or an alias to a function macro in `#if` is still unsupported.
An opener or closer requiring another cursor also stays unsupported,
as does an otherwise eligible call produced across the output
boundary after the alias has been replaced.

**Composition.** Fix the explicit table `M` and the active
function set `D` at the use of an eligible alias `A0`.
Write its acyclic path as `A0 → … → F`, ending at a function
record `F`, and the unread cursor as `( args ) suffix`.
Each traversed alias frame contributes exactly one token. On
reading the next real token `(` from the original cursor, all
those alias frames have been exhausted and popped. Thus the
state entering the existing call transition is `(F, args, D)`,
just as for a direct invocation of `F`. The [C11 rescan and argument rules](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf)
and the [pinned oracle's context model](https://gcc.gnu.org/onlinedocs/cppinternals/Macro-Expansion.html)
supply this boundary. The existing transition collects all arguments
in that cursor, prescans them before disabling `F`, installs
exactly the same disabled bit while rescanning the body, and
restores it on return. The original alias occurrence supplies
the input origin and left-edge padding. An alias destination
active before lookahead fails rather than reviving it. If the
body itself exposes an eligible function followed by an outside
opener, the old boundary check still decides. No claim is made
for carrying a bare alias's future eligibility into another cursor.

Raw `#` and `##` observe their operands before this transition.
They cannot see through the alias. Once a real paste re-creates
the name and its next token is `(` within the cursor, the name
takes the ordinary new-token lookup. A placemarker only forwards
its surviving token. These rules do not add a general hideset.

**Scoped work.** If a lazy resolver has no cached successor,
changing an unseen reachable binding can change the invocation,
output or diagnostic. It performs one successor query per
traversed edge (after the ordinary initial name lookup). The
last query has already yielded the needed function record,
making the exact lower bound on additional call-target queries
zero. One observation of the next token distinguishes e.g.
`A(1)` from `A + 1`; existing argument collection observes
the rest of the call. Substituting the borrowed record for a
walk result requires zero copied spellings, templates or alias
frames, and no widened terminal or macro record. The existing
function argument and replacement work remains, not optimized away.

Native coverage counts `pp_replacement` calls outside the
top-level initial table search: direct 0, one-hop alias 1,
three-hop alias 3; prescanned direct 1 versus one-hop alias 2.
Raw quoting and raw paste walk no alias; an eligible freshly
pasted call walks one. The direct integer guard remains
`0xb840` on x86-64 and `0x17ce2–0x17ce9` on Wasm.
Top-level alias resolution and shared call are
`0x599b / 0x6002` (native) and `0x12ae1 / 0x12c7f` (Wasm).
In a function rescan they are `0xbbd8 / 0xc777` and
`0x17d0d / 0x183d8` (the latter calls the existing substitution
after argument collection). On the direct Wasm function branch,
`0x17cf6–0x17d03` takes the original record in a local and
bypasses both the resolver and tagged-result stores from the
intermediate candidate. This is an emitted operation witness,
not a whole-program instruction or wall-time minimum.

**Entry points.** GCC 16.2 agrees on expansions from both full
pinned headers and the exact single-line definitions, bare and
cross-cursor oracle twins, and admitted nested, delayed-binding,
raw/pasted and up-to-127-edge cases. The Cozaic file fixture uses the
first header's actual macro definitions with independent scalar
stand-ins, not real OpenSSL declarations or linkage. Changing
only the alias target in Make 4.4.1 rebuilds only that object and
app; the linked pair changes from `16 19` to `27 32`. An
independent direct-spelling substitution compiled by the parent
compiler yields the exact same object and sidecar. The native
CLI and sandboxed Chrome 142 match the 1152-byte ELF and the
340-byte text, with original direct and body call-site coordinates.
Rejected requests retain outputs and the next Worker run still
produces the same artifacts.

## A grouped integer object replacement

**Contract and workload.** Pinned musl `stdint.h` defines
`INT32_MAX (0x7fffffff)` and `UINT32_MAX (0xffffffffu)`; its
`INT_LEAST32_MAX` and `UINT_LEAST32_MAX` aliases select those
definitions. Admit exactly a source replacement `(INTEGER)`,
with horizontal whitespace inside and the old bound on the
integer spelling and suffix. This does not admit a sign
(`ncurses.h`'s `ERR (-1)`), a nested group, an expression
(`INT32_MIN`), a wider integer spelling (`INT64_MAX`), or
comment trivia inside the pair. Command-line replacements are
unchanged. The grouped branch uses the existing integer spelling
recognizer; semantic integer validity remains the responsibility
of the existing consumer.

**Observation and ownership.** Let the admitted replacement be
`( w0 N w1 )`, with integer spelling length `n` and two bits
indicating nonempty `w0` and `w1`. This is exactly three tokens,
none naming a macro. It leaves the active set alone and preserves
raw `#`/`##` use of the original operand before replacement.
An ordinary argument must instead carry all three tokens and
their interior separator bits: forwarding to stringification
distinguishes `"(7U)"` and `"( 7U )"`; a surviving paste
placemarker also preserves the parentheses. Amounts of whitespace
inside a separator are not needed. Redefinition compares the
spelling of `N` and the two separator bits (not just numeric
value), so different whitespace amounts agree but newly added
separators do not. `FN G` with `G` the group must not make a
retroactive invocation; a later argument rescan of `ID(FN G)`
may see the opening token. The existing explicit token sink
accounts for this order without adding a replacement scanner.

A group stores three 32-bit offsets/lengths into the immutable
raw source (and its total span length in the existing size tag).
The normal alias walker returns the same borrowed replacement
record for an alias; this neither widens the 88-byte macro slot
nor stores a second copy of `N` or a plan. For a nonfinal
function sink the existing one-token-per-node tape receives the
three descriptors; the original macro occurrence supplies their
source coordinate. The lower bound on logical tokens is three,
not three physical stores in all possible tape representations.

At the direct final text boundary there is no subsequent lexical
operation on whitespace; neither outer parenthesis can fuse
with an adjacent C11 token. The required spelling has `n+2`
bytes in the distinct output buffer. Under that ownership
contract those bytes must be populated; required temporary
spelling writes are zero. The shared final emitter uses the
ordinary output allocator once for one source-position span,
writes `'('`, the borrowed spelling, and `')'` directly to their
destination, and does not copy physical whitespace. This claim
is per terminal group arriving at that sink, not for downstream
forwarding or all frontend work.

**Typed condition substitution.** For the condition grammar and
any of EVALUATE, TYPE_ONLY, or CHECK_ONLY, take
`decode(N)=(bits, unsigned)` with the existing error behavior.
The internal `(` and `)` are already proved at the definition
boundary. Thus `primary((N), continuation) = primary(N, continuation)`
with identical type, value demand and following token; no
condition operator associates through a one-literal primary.
Replace the proved group by the existing NUMBER primary and
call its typed decoder once on exactly the extent of `N`.
An invalid octal spelling still fails when the scan reaches
it, even in a checked dead operand; extra tokens following the
macro still fail on the outer grammar. This does not evaluate a
token list or add a second expression parser.

**Witnesses.** Native coverage records one final group emitter
call for direct, aliased and function-body final terminals.
A prescanned group adds three ordinary token nodes rather than
staging text. Raw stringification does not read the group;
forwarded stringification reads it once. A condition group
takes one parser entry and one integer decode, versus two
parser entries and the same one decode for literal source
parentheses. The plain integer and simple scalar alias controls
take zero group paths. The x86-64 final emitter calls the existing
allocator at `0x5a6c` and stores the left token, numeric bytes
and the right token at `0x5a76`, `0x5aa4` and `0x5ab7`.
Wasm has the corresponding stores at `0xf2f1`,
`0xf359–0xf389` / `0xf3c8`, and `0xf3fa`. The native
group view at `0x90c1` feeds the ordinary integer call at
`0x90ef`. These are emitted-operation witnesses, not global
instruction minima or wall measurements.

**Entry points.** GCC 16.2 on full pinned `stdint.h` agrees
with the four extracted definitions, including quote spelling
and unsigned comparison. Precise oracle twins cover raw versus
forwarded spelling, both placemarkers, delayed binding and a
group with 32 KiB of physical gaps. Changing one pinned integer
in GNU Make 4.4.1 rebuilds only the fixture object and executable:
`2147483647 4294967295 4` becomes `2147483646 4294967295 8`.
Native and sandboxed Chrome 142 agree on the 952-byte ELF,
158-byte preprocessed text and group token source locations.
Replacing parentheses by their scalar spelling in that linked
fixture only yields byte-identical artifacts on the parent
compiler; it is not a token-equivalence claim for stringification.
Failing cases preserve the prior object and dependency pair.

## A single unary minus inside the grouped replacement

**Boundary.** The pinned headers define `ncurses.h`'s `ERR (-1)`,
`eti.h`'s `E_BAD_ARGUMENT (-2)`, and `pthread.h`'s
`PTHREAD_BARRIER_SERIAL_THREAD (-1)`. Permit one leading
`-` before the same bounded integer token inside the proved
group. There is no unary plus, repeated sign, identifier,
inner comment, nested expression, or driver-flag extension.
The whole macro-only pinned `eti.h` is an actual consumer;
the larger ncurses and pthread headers are reference-CPP
witnesses, not whole-program Cozaic claims.

**Necessary spelling and metadata.** The minus is a separate
punctuator. A normalized numeric value alone cannot reproduce
`"(-1)"`, `"( -1)"`, `"(- 1)"` and `"(-1 )"` after forwarding
to stringification, or preserve a sign before the original
unsigned/octal spelling. For any fixed valid numeric spelling
the positive group has four separator patterns and the minus
group has eight. Thus the sign and three separator bits
distinguish all twelve shapes with four bits, and require no
trivia bytes at use. Pack those bits and the already bounded
length in the old size word; retain only the borrowed number
offset from the immutable source. The previous grouped raw
span/inner-offset record and its gap-reconstruction path are
removed. Neither macro records nor alias results grow.
Redefinition compares the packed shape and original numeric
spelling; new spacing amounts can agree, changed spacing sites
or a different sign cannot.

The alias walker still returns this single replacement. A
negative group has four logical tokens and the existing
intermediate token tape can carry the fixed minus and its
separator like the two parentheses. Raw `#` and `##` still
see the original argument; forwarding and placemarkers
preserve the separately observed punctuator. At the distinct
final-byte boundary the compact signed spelling requires
`n+3` bytes and zero temporary spelling copies. The shared
positive/negative emitter takes one ordinary allocator
reservation and writes the extra `'-'` only when present.
A positive group retains `n+2` bytes. Fixed punctuation and
the number share the original occurrence's source position.

**Typed condition substitution.** Let `v=decode(N)=(bits,uns)`
be the result of the ordinary bounded integer decoder. The
proved group has no continuation tokens before its closing
parenthesis, so `primary((-N), demand) = negated(v, demand)`
followed by the same outer token. The scanner borrows only
`N` for this one decode; a synthetic primary tag records the
proved minus. For EVALUATE the shared unary-minus helper
preserves `uns` and computes `0 - bits (mod 2^64)`, with the
same signed-overflow guard as explicit unary minus. The bound
on `N` makes that overflow unreachable here, not for the
general textual unary operator. TYPE_ONLY retains the type
without negation and CHECK_ONLY still checks syntax without
it. In particular the unselected `(-1U)` affects a conditional
common type, and a checked `(-09)` still diagnoses invalid
octal syntax. There is no second evaluator or expression
cursor. This 64-bit preprocessor rule is distinct from a
normal `unsigned` return value on the C target.

**Operation and entry witnesses.** Coverage observes one
final emitter call per direct, alias and body terminal; a
prescanned group contributes four token nodes. The live
condition uses one decoder and one negation, and type-only
and dead cases execute zero negations. In emitted native
code the allocator call is `0x5a00`, and left, conditional
minus, spelling bytes and close stores are `0x5a0a`,
`0x5a50`, `0x5a34` and `0x5a40`. The Wasm counterparts
are `0xf2fe`, `0xf317`, `0xf36d–0xf39d` / `0xf3d1`,
and `0xf3f4`. The typed subtraction is native `neg`
at `0xa09a` or Wasm `i64.sub` at `0x15bf7` only under
the live demand. These are per-path instruction/byte
witnesses, not a whole-program or wall-time bound.

GCC 16.2 agrees on the full pinned headers, extracted
definitions, all separator placements, raw/prescan and
placemarker cases, and signed/unsigned condition typing.
The unchanged full `eti.h` is compiled through a quoted
include by the native CLI. Changing only `E_BAD_ARGUMENT`
in that file from `(-2)` to `(-3)` rebuilds only its object
and the app under Make 4.4.1, leaving the unrelated unit
untouched. Native and sandboxed Chrome 142 yield the same
1032-byte ELF and negative token source coordinates. A
separate Worker replay with the full actual `eti.h` also
matches the object, expanded text and three dependencies.
Unsupported forms retain the prior object/sidecar and the
next request still succeeds.

## A grouped negative difference

**Boundary.** The pinned `stdint.h` minima take the exact form
`(-1-0x7f)`, `(-1-0x7fff)`, `(-1-0x7fffffff)`, and
`(-1-0x7fffffffffffffff)`. Pinned `limits.h` and `math.h`
have the same two-literal grammar. Extend only the existing
closed group to `(-N-M)`, not the identifier operands of
`LONG_MIN` or the third term in `WCHAR_MIN`. Each borrowed
grouped integer admits up to 24 spelling bytes, enough for
the leading-zero octal spelling of `UINTMAX_MAX` with `U`.
Usual rules still reject invalid octal or out-of-range values
at typed use. No new suffix modes, flags, ordinary C types,
or ABI are supported.

**Spelling and bytes.** Fix two spellings of lengths `n` and `m`.
Ordinary expansion and forwarding to `#` can distinguish every
byte of either spelling, even when a change preserves its
numeric value. It can also distinguish each of the five
inter-token gaps: for a non-joining pair all `2^5` possibilities
are realizable. Without reading the trivia again, the descriptor
must convey these five independent bits. The construction keeps
two offsets into immutable source, two packed lengths, and the
separator bits in the existing 88-byte macro slot. The second
length indicates the infix minus; there is no second alias map,
staged replacement string, or raw-trivia traversal at use.
Same-definition checks compare both spellings and separator
positions, not amounts.

The output token sequence is `(`, `-`, `N`, `-`, `M`, `)`.
For the distinct compact-byte output boundary, let `g=1`
when `N` ends in `e`/`E`, else `g=0`. The ASCII
[preprocessing-number rule](https://gcc.gnu.org/onlinedocs/cpp/Tokenization.html)
extends through a sign after these characters; the admitted
integer grammar excludes a trailing `p`/`P`. At least
`n+m+4+g` bytes must be written. With fewer bytes a spelling
or punctuation would be absent, or the two tokens at the seam
would fuse (e.g. `0xE-1`). Definition validation refuses that
fused pp-number. The final emitter reserves exactly this size
once, writes each literal span directly, and includes exactly
one seam space when necessary. It maps the result to the
ordinary expansion occurrence. The existing prescan needs
six logical token references to preserve the same grammar
and raw-vs-forwarded distinction. Those references have no
staged spelling, and later final accumulation still uses the
existing token sink and merges consecutive same-origin bytes.
Raw `#` and `##` do not expand operands. A newly pasted
name can still resolve to a group at the normal rescan.

**Conditional substitution.** Decode both spellings once with
the existing typed decoder. If the left operand is signed,
`0 <= N < 2^63`, so `-N` cannot overflow: the group uses
the shared word negation directly, while a general unary
minus still checks for `INTMAX_MIN`. The closed primary is
`sub(neg(N), M)` with the same additive helper as an explicit
subtraction. If either operand is unsigned, the result is
`(-N-M) mod 2^64` and unsigned. Otherwise
`0 <= N+M <= 2^64-2`, and a result is representable iff
`N+M <= 2^63`. For `N>0`, exceeding that bound is
equivalent to a sign change from the negative left operand to
the residue; the right operand is nonnegative. For `N=0`,
underflow is impossible. Thus the usual subtract sign test
remains exact, including equality to `INTMAX_MIN`. Two inputs
can share `N` but yield a different live value, type, or
validity through `M`; a valid right-hand parse cannot be
omitted. In TYPE_ONLY use the two suffix/type results, not
arithmetic; in CHECK_ONLY still validate both spellings without
arithmetic. This folds parsing of a closed primary, not all
arithmetic into an instruction-count theorem.

**Operation witnesses.** Dynamic replay shows one output reservation
for direct, alias and body output; six intermediate token
references only when expanded arguments are needed; and two
decodes followed by the additive operation only on the live
conditional path. The exact 128 KiB output is accepted; one
byte more gives no stdout. Native `append` call `0x5d11`
is followed by punctuation and copy stores at
`0x5d24/0x5dc0/0x5d45/0x5d63/0x5d86/0x5d98`, with the
space store at `0x5d5c` conditional. Wasm reservation is
inlined before stores `0xf351/0xf36a/0xf3ae–0xf412/
0xf456/0xf4a0–0xf510/0xf538`, and the space store is
`0xf447`. The typed path uses native `neg`/`sub`
`0xa658/0xa65e` and Wasm `i64.sub` `0x162e0/0x162ea`
with the existing signed-only guard. These are emitted-path
witnesses, not an all-ISA or wall-time optimum.

GCC 16.2 full-header CPP and the exact extracted definitions,
32 separator shapes and 114 typed cases agree. Make 4.4.1
rebuilds only the affected object and app after editing
one header operand. Native and sandboxed Chrome 142 match
the 984-byte ELF, 164-byte preprocessed text, dependency paths,
and use-site coordinates. The Worker also observes the raw
name and the forwarded `(-0xE - 1 )` and 64-bit spelling.
Native artifacts from the preceding 34 cases are byte-identical,
and malformed or out-of-scope requests preserve existing
object/sidecar files. These are header extracts on Cozaic,
not a full `stdint.h` compile or a 64-bit ordinary C claim.

## One operator token, with the complete C11 alternative-spelling header

**Boundary.** The complete pinned musl `iso646.h` is an unedited
267-byte quoted include in the fixture, including both guards.
All eleven standard alternative operators already have ordinary
C backend operations. Source objects may replace a name by
exactly one of those punctuators, independent of the name.
There is no builtin header lookup, general punctuator/list
replacement, operator driver flag, or new ABI. The three
compound assignments remain forbidden in `#if`.

**Minimal serialized segment.** Let the replacement have
length `n` (one or two bytes). At the final plain-text boundary
it must preserve its spelling and the two neighbouring tokens.
The [longest-token rule](https://gcc.gnu.org/onlinedocs/cpp/Tokenization.html)
forces byte separation on the left only when the original
last token is a single `&` or `|` matching the replacement's
initial byte. A last-byte check alone is wrong: `&X` with
`X=&` needs a space, while `&&X` does not. A prefix of three
ampersands ends in a single token again. The existing file
scan records the endpoint of a single token as it moves
forward; it need not go backwards over these runs.

On the right, a two-byte admitted token cannot extend, and
a one-byte operator needs a separator iff the following byte
would extend it. The admitted pairs are `&&`, `||`, `!=`,
`&=`, `|=`, and `^=`. A matching neighbour changes the
maximally-munched token if either necessary separator is
omitted. No other seam among these ASCII tokens can join.
Thus, with these original neighbours and a distinct final
buffer, the segment needs exactly `n + left + right` bytes.
One reservation writes the required spaces and operator
bytes directly; the one-/two-byte case has no resolved
text copy loop or staging buffer.

**Lookup, typed use and observation.** One spare tag in the
old size word distinguishes inline punctuation from inline
number/empty; existing macro and terminal records do not
grow. Direct and alias use take the same terminal. An alias
walk still sees the current macro table, and retains no
resolved target across `#undef`. The conditional scanner
feeds the borrowed spelling to its existing punctuator
dispatch; the source cursor advanced over the name, not its
expanded bytes. The same precedence, signedness, short
circuit and diagnostic rules then apply. The function macro
sink receives one ordinary punctuator, not a number or a
new lookup candidate. Raw `#`/`##` still observe the name, and
a genuinely pasted name can be resolved in the normal
rescan. For example `RAW(bitand)` is `"bitand"`, a
forwarded stringify is `"&"`, and two expanded `&` tokens
paste to `&&` only through a real `##`.

**Entry witnesses.** A dynamic trace records one replacement
reservation for each direct/alias ordinary use, one lexer
operator transition for each conditional use, one punctuator
in an ordinary function macro argument/body, and none for
raw stringification. Native `append` at `0x6533` and Wasm
`0x13a6c` reserve the complete segment. Native optionally
stores the left space at `0x655b`, the operator's first byte
at `0x6567`, then either its second byte or the right space.
Wasm uses `0x13a82/0x13a91/0x13ab7` for those three stores.
There is no byte-copy loop on this bounded writer.
The previous compiler refuses the real
header, but its backend produces the same ELF on the
expanded C, identifying the change as a preprocessor capability.
Pinned GCC 16.2 and 2,145 seam cases agree by tokens and
verify the exact necessary spaces. Make 4.4.1 rebuilds only
the affected object and app after changing one operator token.
Native and sandboxed Chrome 142 match the 1160-byte object,
268-byte expanded text, dependencies and use-site positions;
36 prior native object/preprocessing artifacts are unchanged.
Rejected sources never replace an existing object/sidecar.
These checks are not a wall-time or generic lexer optimum.

## Octal spelling in the ordinary 32-bit C lexer

**Boundary.** The real Ricebox rg declares `O_DIRECTORY 0200000`
and `O_CLOEXEC 02000000`. The unmodified pinned musl
`bits/fcntl.h` (940 bytes, 18 octal definitions) already
preprocesses in full through a quoted include, but the previous
ordinary lexer refused the emitted octal spelling. Admit the
same 32-bit values as already supported nondecimal hexadecimal
tokens. No pointer/syscall lowering, new flags, system lookup,
or broader `fcntl.h`/rg compile is implied.

**Necessary digit observations.** For a valid literal of a fixed
length, changing any octal digit changes its mathematical value
or the decision to admit it. A lexer that owns the numeric result
and validity therefore cannot omit a digit observation. It also
needs the first byte past the digits to distinguish an additional
digit, an unsigned suffix or a final boundary. If the leading
zero was already observed by dispatch, it contributes value zero
without loading it again. Pass the lookahead into the shared
power-of-two kernel, carry successive input bytes in one scalar,
and return the same final lookahead for the suffix and boundary
checks. A suffix itself needs a new lookahead. No translated
digit buffer, numeric backtracking or second scan is introduced.

For `k` equal to 3 or 4 and admitted digit
`0 <= d < 2^k`, the recurrence is
`r' = (r << k) | d = r*2^k+d`. It fits `uint32_t`
iff `r <= (2^32-1)>>k`, because the all-ones bound has
exactly `2^k-1` free low bits. A prefix that violates this
test cannot be rescued by more digits or a suffix, so reject
at the first impossible step, before unsigned wraparound.
Digits 8/9 are rejected as invalid octal, not accepted as decimal
tails. A valid unsuffixed nondecimal token has type `int`
when `r <= INT_MAX` and `unsigned int` otherwise.
`u`/`U` forces unsigned
without increasing the 32-bit bound; `L`/`LL`
and wider values still reject. The proven direct decimal
decoder and the independent conditional lexer do not change.

**Operation witnesses.** The native radix-8 guard and update
are `0x19b00` and `0x19b08` (scaled `lea`);
`0x19b0e` reads the next byte. Wasm specializes the same
source using `i32.shl`/`i32.or` at
`0xd7e/0xd81`, next-byte load `0xd8f`, and its
first-impossible threshold `536870912` at `0xda7`.
The hex specialization likewise guards `0xfffffff` at
`0x1a898` and shifts/adds at `0x1a89f/0x1a8a2`.
The 127 native instruction bytes of the direct decimal kernel
are unchanged. In dynamic coverage `0777` takes three
digit steps plus one tail classification; the first 32-bit
overflow makes ten successful steps and stops after eleven
tail observations even with another 32 KiB of digits. A valid
32 KiB zero prefix still consumes its digits exactly once.
These counts are for the lexer boundary, not whole-file I/O,
an all-ISA optimum or a wall-time result.

**Entry witnesses.** The complete pinned architecture header
is byte-identical to the fixture and checked against GCC's real
`<fcntl.h>`. GCC 16.2 independently agrees on values and
signedness for 164 cases; the Cozaic octal and hexadecimal ELF
files are exactly equal. The preprocessed header fixture also
equals the previous compiler's ELF on equivalent hex source:
it emits the existing `mov` operands `0x10000` and
`0x80000` and ORs their values. Sandboxed Chrome 142
and native produce the same 1288-byte ELF, 450-byte expanded
text, dependencies and source coordinates. Their linked host
driver actually opens its local directory with the emitted flags
and verifies `FD_CLOEXEC`. Under Make 4.4.1 changing just
`O_CLOEXEC` from `02000000` to zero updates the
observed descriptor flag and rebuilds only the object and app.
The browser compiler itself still makes no syscall; it produces
the object. Prior 38 native artifacts stay byte-identical,
and negative syntax/overflow cases preserve the existing
object and dependency pair.

## A file-scope name for an existing scalar type

**Boundary.** The real Ricebox word header defines
`typedef unsigned int u32;`. Cozaic's own sources declare
`typedef unsigned U32;` and `typedef int I32;`. The
pinned musl declarations of `uint32_t`, `mode_t` and
`pid_t` use the same two types. Take those exact declarations
through the existing quoted include, not LP64 types or full
system-header discovery. Single file-scope declarators of
`int`, `unsigned [int]` and their earlier scalar aliases
are admitted. Pointer, array, comma, block and shadowing
cases are outside this slice. Existing inline pair typedefs
remain supported. The full `bits/alltypes.h` header is not
yet admitted, notably its long literal predefinition.

**Necessary facts and order.** A type use must distinguish
whether its name is already bound, the canonical type of that
binding, and ordinary vs tag namespace. For example, changing
an underlying typedef from `int` to `unsigned` changes the
comparison of a defined 32-bit local with zero; the same name
can also denote a separate struct tag after `struct`. A future
file-scope typedef must not change parsing of an earlier body.
Bind the ordinary name once to the canonical type at its
declarator, not a chain to another typedef declaration. With
single-name declarators its visibility is the strict token
test `declaration_name < use`. The body pass uses that
order even though the declaration pass already filled the
table. A matching redefinition needs no record; conflicts
with a different type, function or data name reject.

There is one ordinary typedef table for both scalar and pair
names, replacing the old alias field on pair layouts. Tags
keep their separate table semantics. An ambiguous type start
can pass its resolved type to the same type consumer without
another name probe. No extra name observation is needed
during target lowering. This claims neither an optimal
dictionary lookup algorithm nor full C scoping.

**Zero emitted cost.** Substitute each admitted typedef
use by its canonical type, leaving its ordinary/tag names
and other tokens unchanged. By induction on the declaration
and expression readers, the same type codes reach the
parameter/return records, locals, pair members, operations
and object storage. The typedef itself allocates no target
object or symbol, and no codegen step consumes the typedef
table. Thus zero emitted bytes or instructions for this
distinction is attainable, including across mixed object
calls. This does not erase physical source dependencies or
assert zero cost to compile lookup.

**Operation and entry witnesses.** In native code the name/type
stores are `0x103d5/0x103d9` and the type consumer advances
the cursor and returns the already-resolved code at
`0x12987/0x1298d`. Wasm counterparts are
`0x8507/0x8515` and `0x99bf/0x99c6`.
A two-name chain plus identical redeclaration installs
two records and consumes six alias type occurrences; a direct
fixture installs and consumes none with identical target bytes.
A future name is not observed by an earlier body even when its
record exists. The signed/unsigned output retains `idiv` and
`div` at object offsets `0x24` and `0x50`;
neither is an alias conversion.

GCC 16.2 confirms the exact public typedef types and the
mixed executable's signed division, unsigned division,
ordinary/tag coexistence, aggregates, data and linked calls.
The alias and direct-spelling sources yield the same 1720-byte
ELF even against the preceding compiler on direct spelling.
Native and real Chrome 142 also agree on expanded text and
source locations. Make 4.4.1 changes only one local typedef
from unsigned to signed; only its object and app rebuild and
the comparison changes from 0 to 1. Conflicts, shadowing,
future use and a 49th distinct ordinary type name reject
without replacing the prior object and dependency pair.
Existing ABI/codegen gates and 40 previous artifacts are
unchanged. No compile wall time was measured here.

## Function macro prescan without staging the substituted text

**Contract and workload.** This slice supports same-line fixed-arity
source macros in ordinary active text. For CPP semantics it follows
GCC's [argument prescan](https://gcc.gnu.org/onlinedocs/cpp/Argument-Prescan.html)
and [context/disable rules](https://gcc.gnu.org/onlinedocs/cppinternals/Macro-Expansion.html):
the function is disabled during the body rescan, not during its own
argument prescan. A token blocked by a disabled binding remains
ineligible on another scan. A name without parentheses is not invoked.
Only preprocessing-token equivalence, not GCC's whitespace or exact
diagnostic wording, is promised here.

The actual workload extracts the Linux UAPI `ISODCL` definition and
`iso_volume_descriptor.id` endpoints from `linux/iso_fs.h`. The test
uses that expression in a quoted header and existing scalar C grammar
rather than pretending to compile the entire system header. It also
checks a higher-order call, a repeated argument, nested same-name
calls, recursion suppression, and an ignored argument containing a
wrong-arity macro call.

**Substitution and traffic model.** Let `A_i` be an actual argument,
`m_i` its number of occurrences in the fixed plan, `E_i` its token
prescan under the enclosing active set, and `B` the number of literal
plan tokens. The pre-rescan input is a cursor over the plan: a literal
token is read directly, and an occurrence of parameter `i` points to
the same `E_i`. Its virtual length is `B + Σ m_i·|E_i|`. The cursor
never builds that equivalent concatenated token array or renders it
to a byte buffer. A recursive call can borrow its already-tokenized
argument slices from a cursor.

Finding top-level delimiters still requires looking through arguments,
including unused ones: a parenthesis or a quote can change where the
invocation closes. Local expansion need not preserve or prescan an
unused argument: changing its macro bindings or introducing an
otherwise invalid macro call cannot affect the selected output.
The root splitter consumes each lexical token once and only stores
references belonging to used arguments. For a used argument, the
prescan must recover the distinguishable expansion, not replay it
`m_i` times. For example, `F(F(1))` cannot disable the outer macro
before finding the inner expansion. And `APPLY(F, 1)` must then
rescan the substituted `F(1)` to distinguish a macro call from an
ordinary C call. A separate textual substitution is not needed to
observe either distinction.

With an initially unspecified compiler-input buffer and a retained-text
interface, every final byte has to be defined there. The final sink
writes token spellings directly to that buffer, inserting separators
where fusion can occur (conservative for some punctuator sequences).
Plans and argument tapes store metadata, not spelling bytes. Joining
touching source-map spans is exact when their maps are continuous
linear offsets, or when both map to the same constant invocation
offset. Consecutive spans with those maps need not be stored twice.
The bound is for these copies, prescan distinctions and span joins.
It is not an instruction or memory minimum over all token encodings,
lexers, or consumers; this implementation still stores descriptors
for used argument tokens and does ordinary identifier lookups.

**Declared boundaries.** No variadics, stringification, pasting,
function calls in preprocessing conditions, multiline macro
invocations, or function calls assembled across the end of a
replacement and its surrounding stream. These unsupported forms are
diagnosed rather than passed to a second compiler. Limits are eight
parameters, 160 tokens per template, 16,384 template tokens per
translation unit, 8,192 token references per top-level expansion, and
32 nested expansion frames. The 88-byte dense macro record is retained.
Full C/C++, system include search, and GCC wall time are not implied.

**Observed work and emitted instructions.** On the real CLI fixture,
the five rescan entries and six used-argument prescans are unchanged
across the optimization. The root lexer observes 19 tokens including
closing delimiters; 8 are retained, and the unused wrong-arity
argument has 0 retained tokens and 0 prescans. With the intermediate
“tokenize then split” implementation as the control, tape appends
fall from 35 to 24 and source-map record initializations from 47 to
29 (`gcov -bc`, both builds). A linker wrap at `pp_macro_emit` counts
31 calls, delivering exactly 31 bytes directly to the shared
output buffer for this expansion. This is not a count of total
file reads, allocator bytes, or wall time.

The uninstrumented GCC 14.2 `-O2` x86-64 build uses
`0f a3 d8` (`bt`) / `73 e6` (skip) before the used-argument
prescan call. The linked Clang 19.1.5-wasi-sdk binary uses
`i32.shr_u; i32.and; i32.eqz; br_if` to bypass the call, and
stores only the 32-bit tape head (`36 02 00`) for that argument.
Avoiding unused result-slot initialization and the unused tail
fields reduces the Wasm substitute frame from 144 to 112 bytes;
other scratch storage remains bounded and is not proved minimal.
The Wasm module grows from 86,004 to 94,413 B with this feature
(96,172 B in the same-feature intermediate). These comparisons
do not equate instruction bytes and time.

With pinned GCC 16.2.0 and GNU Make 4.4.1, the real-header fixture
records only `local/range.h`, has the same no-op decision, and
changes linked output from `10 7` to `18 7` after a header-only
edit. The test also compares 192 generated nested inputs as
tokens and preserves both existing target artifacts on rejected
forms. Native and Chrome 142 Worker compile the same browser
fixture to identical 936-byte ELFs with no module imports. The
worker reports the original header location on failure and can
compile a valid file again. UBSan and byte equality of seven
previous fixture ELFs pass.

## C11 variadic arguments without a merge pass

**Scope.** Source-defined same-line function macros may have up to
eight named parameters and a final `...`. In [WG14 N1570 §6.10.3](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf),
an invocation supplies more arguments than there are named
parameters; a supplied argument may have no tokens. Thus
`F(7,)` is valid for `F(x,...)` but `F(7)` is not, and
`V()` for `V(...)` supplies an empty pack. No GNU named/omitted
pack, comma swallowing, C23 `__VA_OPT__`, stringification, or
token pasting is implied.

**Required information.** Suppose the body of `KEEP(x,...)`
does not refer to its pack. `KEEP(7,)` and `KEEP(7)`
still differ in validity. A correct split must distinguish the
separator, and it has to know whether the template is variadic
even when its body is identical to a fixed-arity template.
In an unindexed ignored pack of one-byte zero tokens separated
by spaces, changing any one zero to `(` changes the final
close into a nested close and leaves the invocation unterminated.
Failing to observe information about such a position would make
the two inputs indistinguishable. This is a worst-case
information bound, not one CPU instruction per byte nor a
separate pass if the same information is already trusted.
There is no lower bound on expanding an ignored argument:
the body can discard a pack containing an otherwise invalid
macro call.

**Attaining construction.** For named count `m`, concatenate
the remaining argument token ranges with their original commas:
`A_m || "," || A_(m+1) || … || A_k`. This is exactly the
original interval after the last named separator and before the
balanced close, or after the open when `m = 0`. The shared
split/arity operation follows this substitution by retaining
commas as content once all named slots are assigned. No second
join pass or spelling copy is required. The raw delimiter
traversal retains references only for used slots; an ignored
pack needs zero retained tokens and zero prescans. A used pack
is expanded once and referenced by every substituting occurrence.
This is not a claim that the entire tape or instruction sequence
is globally minimal. The mask fits the existing 16-byte union.

**Native instruction/accounting witness.** The actual CLI in
`-E -P` uses this input:

```c
#define PASS(...) __VA_ARGS__
#define DUP(...) [ __VA_ARGS__ ] [ __VA_ARGS__ ]
#define DROP(head, ...) head
#define ONE(x) x
DUP(PASS(3,4),5)
DROP(6,ONE(0,1),7)
```

Pinned GCC 16.2 strict C11 agrees on `[3,4,5][3,4,5]`
and `6`. A separate `-O0 --coverage` CLI plus wrapped
`pp_macro_emit` records 20 raw and four nested observations
including delimiters, nine retained raw references and 18
total tape appends, three used prescans, and 15 final macro
bytes. The eight ignored-tail content tokens retain nothing.
The uninstrumented GCC 14.2 x86-64 host build takes
`0f 83 86 fe ff ff` (`jae`, `0xa7b8`) to keep a pack comma
as content. At `0xa644`/`0xa647`, `test r10d,r10d; je`
bypasses raw tape writes for an unused slot. No wall-time
or instruction-count optimum follows from these observations.

**Regression.** `test/preprocess/macro-regression.py` compares strict tokens
including the real `__fortify_access` from the pinned headers,
192 fixed and 128 variadic seeded cases, a distinguishing byte
change in a 9,000-token ignored tail, and native artifact
retention on failure. GNU Make 4.4.1 recompiles only the required
object when its local header changes: 35→39 for the variadic
witness. The shared browser fixture uses the real Worker
preprocessor, compares the ELF and dependencies with the native
CLI, checks omission diagnostics at the original header location,
and repeats the valid request after rejection.

## C11 stringification to the owned output

**Observation and distinction.** Within the existing one-line
ASCII grammar, `#` and `%:` take a named parameter or
`__VA_ARGS__` and produce one ordinary string-literal
preprocessing token. See [WG14 N1570 §6.10.3.2](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf)
and [GCC stringizing](https://gcc.gnu.org/onlinedocs/cpp/Stringizing.html).
If `N` expands to `7u`, the direct quote `S(N)` gives
`"N"`, but a wrapper with ordinary substitution gives
`"7u"`. A quote-only argument requires zero normal prescans,
and can contain an otherwise invalid invocation. Exact
spelling matters independently of the later token value:
`S(7)` and `S(07)` differ. The same-length inputs
`S(a+x   )` and `S(a+ x  )` have the same preprocessing
tokens but different quoted text. A cold exact observer must
distinguish each independently variable spelling byte and
gap, not retain every comment byte or inspect already
indexed data a second time.

**Construction.** Keep separate quote and ordinary-use masks
inside the same replacement record. Retain the original cursor
for quotes and prescan only ordinary occurrences. Trim leading
and trailing boundary events; inside the string, collapse every
actual whitespace/comment run to one space. Synthetic printer
spacing is not whitespace evidence: an empty replacement can
leave `"a++b"` from `X(a+Z+b)` even though the printer would
separate two `+` tokens outside a quote.

Carry virtual spacing as a small boundary map: states 0, 1,
2 mean unset, selected no-gap, and selected gap. A boundary
selects only from unset; a fence clears selected no-gap, not
selected gap. The generating maps are
`I=(0,1,2)`, `N=(1,1,2)`, `Y=(2,1,2)`,
and `F=(0,0,2)`, with closure adding `Y;F=(2,0,2)` and
`F;Y=(2,2,2)`. This suffices to compose segment effects;
when still unset use the next token's lexical spacing. Only
two non-absorbing output states need encoding. Distinct maps
can be distinguished by entering a state where they differ
and consuming a token with lexical gap 0 or 1. This makes
no claim of minimal instructions.

**Byte bound and attainer.** A contiguous owned final span
has exactly `M = 2 + Σ spelling bytes + Σ internal gaps + Σ escapes`
logical bytes, where escapes count quotes/backslashes in
string or character tokens. The span must define all M bytes;
the bound is scoped to this textual output, not physical
instructions or a different borrowed representation. For
nested escaping before a quote or backslash, the count
`k_(j+1) = 2*k_j + 1` with `k_0 = 0` yields
`k_j = 2^j - 1`. Emit that run directly rather than constructing
each inner string and copying it again. The first final-only
render writes the actual compiler-output tail and commits its
source span; repeated references reuse the completed spelling.
A quoted token retained past its producing frame can require
one stable intermediate spelling in the existing contiguous
tape contract, occupying bounded 128 KiB scratch space with
no per-invocation clearing. A dropped generated token needs
zero spelling stores. Parsing, metadata, and source-map work
remain distinct. No wall-time claim is made.

**Witness.** The actual native `-E -P` entry uses:

```c
#define Q(x) #x
#define R(x) Q(#x)
#define D(x) #x #x
#define ID(x) x
#define F(x) ID(#x)
#define KEEP(x) 6
#define LAZY(x) KEEP(#x)
Q(a/**/+ "b\\c" '\n')
R(x)
D(N)
F(z)
LAZY(ignored)
```

The first interval has 12 original spelling bytes, three gaps,
five added backslashes and two delimiters: 22 bytes. The
second writes seven final bytes without an intermediate.
`D(N)` emits two three-byte strings and spells once;
`F(z)` uses three intermediate and three final bytes.
The discarded quote generates no string, and its parent
emits only the one-byte `6`. Native coverage and emit/span
wrappers see direct commits 22/7/3, normal emits 3/3/1,
five render entries, 35 freshly rendered bytes (32 final,
three intermediate) and seven additional emitted bytes.
In the uninstrumented GCC 14.2 native build, the fresh route
calls the destination, renderer and commit at
`0xa462`, `0xa4af` and `0xa4f4`; the escape-run shift is
at `0x8eb0`, and the run is filled by the write at `0x8ed1`
before the ending-byte store at `0x8e7a`.

Strict pinned GCC compares fixed/variadic raw and expanded
spellings, 192 seeded quote cases and real OpenSSL macro
bodies. The Make PP pipeline keeps the unexpanded label
and changes the expanded value 7u→9u; the external linker
and compiler consume the CPP result. The browser harness
uses the existing preprocessor exports and checks the same
bytes, locations and dependencies as the CLI. It also checks
that the later C parser still rejects a generated string
in object mode at its invocation.

## One disjoint C11 token-paste seam

**Observation.** This slice implements the disjoint function-macro
case of [WG14 N1570 §6.10.3.3–4](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf).
Observe preprocessing token spellings and their subsequent rescan,
source provenance, and rejection without changing existing object or
depfile outputs. An operand occurrence of a parameter sees its raw
argument, even if another occurrence of that same parameter sees a
prescanned one. A variadic pack contributes the raw sequence including
its comma tokens. This does not admit object-macro paste, connected
chains, GNU comma elision, or a directly shared `#`/`##` operand.

**Substitution and distinguishing inputs.** For two nonempty raw
sequences write `A = A' ++ [a]` and `B = [b] ++ B'`. Substitution
into the paste rule yields
`A' ++ [lexOne(spell(a) ++ spell(b))] ++ B'`.
The prefix and suffix do not enter the paste validity predicate.
`P([], B) = B`, `P(A, []) = A`, and `P([], []) = []` after
removing placemarkers. Thus an empty side does not require concatenation
or paste lexing. A same-length change from the right token `=` to `/`
with left `+` changes a valid `+=` into two tokens. An exact predicate
cannot replace observation at the seam with checking lengths or assuming
the whole expanded text would be legal. Rejection still matters when
a later macro would discard the token. The valid same-length pairs
`(a,b)` and `(a,c)` also prove that validity alone is insufficient:
their spellings, rescan names and potential subsequent effects differ.
Disjoint sites do not consume one another's new tokens, so their local
reductions commute before rescan. A generated `##` is data, not a
recursive invocation of a definition's paste operator.

**Bound and attainer.** A fresh, writable, contiguous joined-token span
must define exactly `J = len(spell(a)) + len(spell(b))` bytes. Write
each contributing byte once into that span, then use the existing
maximal-munch lexer at offset zero and require full consumption as
exactly one preprocessing token. The lexer may reject earlier; the
bound is for successful fresh joins in this representation, not for
all lexer algorithms, alternative borrowed representations, or a
particular instruction count. Wholly synthesized spellings carry the
invocation location; a borrowed marker survivor keeps its origin.
A lazy quoted endpoint, when admissible, writes directly into the join
span, not through another owning buffer. Both-empty joins define zero
bytes; single survivors borrow the spelling. The unchanged sequence
interiors are read through the normal token-reference cursor, not byte
staged. One definition pass records disjoint sites and classifies uses;
each invocation follows only those site links, obtains boundaries from
already collected lists, and introduces no extra ordinary prescan.
The metadata and argument-delimiter traversal are additional costs.
For a virtual input, the delimiter pass may retain token references in
a tape for pasted slots; this is not a proven bound on all reference
movement or stack work. Final append/source mapping and macro rescan
are separate. There is no wall-time claim.

**Actual native and browser witness.** With
`CAT(a,b)=a##b`, `N=3`, `N4=9u`, `XC(a,b)=CAT(a,b)`, and
`F(a,b,c,d)=a##b c %:%:d`, run `-E -P -x c -` on
`CAT(a b,c d)`, `CAT(,N)`, `CAT(,)`, `CAT(N,4)`,
`XC(N,4u)` and `F(,q,w,)`.
The instrumented native CLI sees seven sites, three new joins, three
single-token validations, and six splice-operand writes into those
spans. The copy loop has seven byte-store iterations for `bc`, `N4`
and `34u`; the other four sites do not enter the join path. Eleven
normal emits define 15 final token and separator bytes, a different
counter. The uninstrumented GCC 14.2 build loads and stores each
ordinary endpoint byte at `0x9ba0` and `0x9ba8`, calls the
operand writer at `0xb33a` / `0xb5a4`, then reaches the existing
lexer at `0xb5e4`. Those are build-specific addresses, not a universal
machine minimum.

The GCC 16.2 oracle compares raw token results, 192 seeded paste
probes, and the actual pinned `symcat.h` `CONCAT2`/`XCONCAT2`
bodies. The source-mounted Chrome Worker emits the same new ELF as
the native CLI, with ordered dependencies, and replays the fixture
after a bad splice. Independently linking gives 71; only the affected
Make translation unit and its downstream app rebuild after an edit
that changes the result to 79. Other macro contracts keep checking
their exact owned-output behavior.

## One three-operand C11 paste chain

**Scope and observation.** Add exactly one connected seam to the
previous pair, admitting two or three adjacent operands in each of
up to eight disjoint groups. C11 leaves paste order unspecified;
this slice chooses the left-first order exercised by the pinned
GCC 16.2 oracle, not every compiler's result on order-sensitive
input. Each new token, including an intermediate, must be a valid
token of the existing bounded ASCII preprocessing lexer, with the
existing reserved-name policy. The shared output, diagnostics,
origin/depfile guarantees and previous grammar exclusions remain.

**Derivation by middle length.** Let `A = A' ++ [a]` and
`D = [d] ++ D'` at the outer sides, using empty boundary markers
when needed. If the middle has at least two tokens, let
`B = [b₀] ++ B' ++ [b₁]`. Substituting the pair rule twice yields

```text
A' ++ P(a,b₀) ++ B' ++ P(b₁,d) ++ D'
```

Those two joins touch different tokens, so no combined intermediate
or traversal to rebuild `B'` is required. If the middle is empty
or a singleton `b`, substitution instead gives
`A' ++ P(P(a,b),d) ++ D'`. Apply the marker identities to remove
empty entries, then take the ordered list of zero to three nonempty
facing spellings `e₀,…,eᵣ`. Zero entries emit no token; one borrows
its spelling. Two require one successful join predicate. Three
require both
`validOne(e₀ ++ e₁)` and `validOne(e₀ ++ e₁ ++ e₂)`.

The prefix predicate cannot be inferred from the final predicate:
`(% , : , %:)` and `(%: , % , :)` have the same proposed final
spelling `%:%:`. The first prefix is a single token and the second
is not. Changing only the final entry can likewise make a valid
prefix fail late: `(a,b,c)` produces `abc` but `(a,b,+)` is
rejected. With `(1,e,+)`, left-first yields the preprocessing
number `1e+`, whereas right-first would fail on `e+`. The
implementation does not rescan a successfully formed intermediate
as a macro name until reductions are finished.

**Attaining the fresh-byte bound.** For a nontrivial collapsed join,
the defined bytes of the fresh contiguous result are
`Σ len(eᵢ)`, not `len(e₀)+len(e₁) + Σ len(eᵢ)`. Write the first
two operands into one extent, validate its exact current prefix,
extend that same extent once with the third operand, and validate
again. The split-middle case uses two such independent extents
instead, each with its own endpoints. No prefix move is needed.
The implementation reuses the bounded generated-token arena and
source/token cursor; failed validation never publishes a partial
result. A fused lexer could check both necessary logical boundaries
without two distinct call instructions; this proof does not bound
the number of byte reads, metadata copies, real instructions or
wall time. There is no old route or fallback for admitted chains.

**Instruction and integration witness.** Native `-E -P -x c -`
on `C(1,e,+)`, `C(a b,c d e,f g)`, `C(a,,c)`, `C(,,t)`
and `C(,,)` observes five groups, six reductions, four new
joined spans, five exact lexer entries and nine glue bytes.
The normal final emitter separately performs twelve appends
of seventeen bytes. The rejected `C(%:,%,:)` validates the
three-byte prefix, enters neither the third-operand writer nor
the final lexer, and produces no stdout. In the uninstrumented
GCC 14.2 native compiler, the two relevant lexer edges are
`0xa15f` and `0xa207`, with the guarded third append at
`0xa1d7`. In the actual Clang/lld 19.1.7 wasm module these are
`0x17d93`, `0x17e7b`, and `0x17e28`, respectively.
These addresses identify this particular pair of builds.

Pinned `symcat.h` supplies the actual `CONCAT3`/`XCONCAT3`
input definitions. The strict GCC and Make fixtures exercise
direct vs ordinary-wrapped expansion, placemarkers, an independent
middle span, literal prefixes and the two invalid boundaries.
The new 888-byte object from the browser Worker matches all
native bytes and links to 155, then Make recompiles only its
dependent translation unit and links to 159 after the header edit.
Earlier fixture objects and the quoted PP result stay identical.

## Ordinary 32-bit scalar casts with an established result word

**Scope.** Keep the existing x86-64 ABI and accepted 32-bit producer
semantics. The cast type is `int`, `unsigned [int]` or a supported
scalar typedef. An admitted operand has one of the already supported
scalar literal, load, member, unary, binary, or change roots. Follow the
producer's last write: integer immediates, loads, arithmetic, shifts and
changes write EAX; comparisons and logical operations leave an EAX
Boolean (or write an immediate in the skipped branch). A member extraction
either loads/retains EAX for the low word or uses `shr rax,32` for the high
word. Each ends with zero in the upper half. The proof does not assume
that a bare call, assignment, conditional merge, or future operation
establishes that state. Those roots are not admitted, and the cast does
not repair or change them. Pointer, void, wide, aggregate and scalar
compound-literal cases are outside this corridor.

**Derivation.** Let a successful evaluation of the operand produce
`(w, S', e)`: the 32-bit word, successor state, and ordered effects.
Treat any nonreturning evaluation as the same prefix under the cast.
Unsigned interpretation is `U(w)=w`; the signed interpretation on this
GCC/x86-64 profile is `I(w)=w` below `2^31`, and `w-2^32`
otherwise. Thus `I(w) mod 2^32 = U(w) mod 2^32 = w`. C gives the
unsigned congruence; the out-of-range conversion to signed is
implementation-defined and this choice is pinned by the GCC oracle.
Substitute into each admitted conversion: it keeps `(w,S',e)`, changes
the type for consuming operations, and always yields an rvalue. For
adjacent casts `C_T(C_S(E))`, the inner result substituted as the
outer operand is already `(w,S',e)` and cannot be written through.
The outer type supersedes the inner type; neither conversion can add
state changes nor require a second evaluation.

The consumer must distinguish `(int)x < 0` from `(unsigned)x < 0`
at `x=UINT_MAX`, and the parser must distinguish `(x)=1` from
`((int)x)=1` even when both words would otherwise be identical.
Neither the original lvalue nor a mere lexical erasure is sufficient.
One view in the existing AST keeps these two facts; adjacent casts
update the type in that same view. All parsed type names still obey their
normal grammar and declaration visibility. In emission, delegate
once to the original operand. The difference in the target instruction
sequence for the conversion itself is zero: operation count cannot
be negative, the register/state is already the required one, and no
conversion instruction is emitted. A different consumer instruction
(`sar` vs `shr`, for example) implements the newly exposed type, not a
conversion instruction. This is a bound on added target instructions
and effects at the cast seam, not on overall generated code, compiler
instruction count, cache use, or wall time.

**Instruction and integration witness.** In the GCC 14.2 host build,
the cast arm of the emitter at `0x16050` moves the child index into
the current slot and jumps to the same dispatch; it writes no target
bytes. In the actual Clang/lld 19.1.7 Wasm build, the child is loaded
at `0xa93b`, the cast-kind check at `0xa950` branches back at
`0xa953`, and an existing inner view updates its type at `0xef94`.
These are static compiler-code locations for these builds, not
browser engine instruction counts. An instrumented native run of
`return (int)(unsigned int)(int)global++;` observes one new view,
two type updates and one emit delegation; its entire 888-byte ELF
equals the previous compiler's ELF for `return global++;`.
The two extracted ripgrep operations also match their 952-byte
cast-free predecessor object on the defined comparison domain.

The sandboxed Chrome Worker and native CLI compile the same
`cast_words.c` fixture to an identical 2,160-byte ELF. Its signed and
unsigned shifts use `d3 f8` and `d3 e8` respectively, and its postfix
witness has one load, one increment, one store and one restore of the
old result. The same driver linked with the GCC 16.2, native Cozaic
and browser Cozaic objects checks high-bit signed conversion, shifts,
ordinary parentheses, member extraction and once-only mutation,
including a skipped short-circuit branch. The exact
`linux/typelimits.h` RHS is also tested as a fragment, not as a claim
that Cozaic supports the whole header. The GNU Make 4.4.1 rebuild
changes only the dependent object and application after the quoted
header changes. Native rejection preserves the existing object and
depfile; the Worker checks original locations and replays the good
input unchanged after rejection.

## Share the one-unit character decoder with ordinary C

**Scope.** Ordinary C already accepted unprefixed one-byte ASCII
character constants and the escapes for LF, CR, tab, NUL, quote and
backslash. Keep those inputs and use the existing condition grammar's
one-code-unit algorithm for C11 simple, octal and hexadecimal escapes.
The fixed target is x86-64 GCC's default signed-byte execution profile:
the ordinary token is a signed 32-bit int; a demanded ordinary
preprocessing value is its sign extension to the existing 64-bit
domain. The wide preprocessing token is unchanged. Source and
conditions keep their own previous raw-byte range and diagnostic
policy. A condition's raw splice errors are mapped at the offending
cursor; the common decoder neither uses a macro/environment table nor
interprets line splices. No ordinary prefixes, multi-character
constants, UCNs, other encodings or new macro replacements are admitted.

**Derivation.** At the decoder boundary, fix a valid spelling
with k zero hex digits and its closing quote. Changing just digit i
to 1 changes the word if it stays in range, and otherwise changes
acceptance. A wrong closing quote also distinguishes acceptance.
Thus no correct decoder can ignore any of these k digits or the
boundary on this family. Substituting the next digit d in radix 2^s
gives b' = (b << s) | d. With 0 ≤ d < 2^s and unit
max M = 2^w − 1, b' ≤ M iff b ≤ M >> s. Hence a rejected prefix
cannot later become valid. A one-way traversal reads each digit,
uses the first non-digit as the closing-quote candidate, and performs
no source staging, digit pre-scan or second value parse. Hex needs at
least one digit; octal stops after at most three. Bounds are for
logical byte observations in the literal decoder, not instruction
per byte, file framing or any global parser or compiler cost.

For a narrow raw unit b, substitute the exact signed-byte value
(b xor 128) − 128 into the existing typed token. It is b below 128,
and b−256 above that boundary. The exact-width union view realizes
that substitution without using host plain-char signedness. Ordinary
code creates the same signed token and target instructions as the
equivalent numeric word. The condition parser retains the raw unit
until evaluation needs a value; a type-only or skipped arm scans the
same syntax without extending its value. Neither evaluator calls the
other or falls back to an older decoder.

**Replay.** In a native CLI coverage run with an eight-digit escape
in ordinary C and one each in narrow and wide conditions, ordinary C
does eight accumulator updates and nine reads of digits/closing quote.
The condition instances do sixteen updates and eighteen reads in
total. The nonnumeric closing-byte load gets no visits for these
cases. In the GCC 14.2 native artifact the ordinary sign projection
is at 0x1a5c3 and the conditional byte projection is at 0xac80.
In the actual Clang/lld 19.1.7 Wasm build the corresponding ordinary
i32.extend8_s is at 0x144e; the guarded conditional i64.load8_s
and i64.load32_s are at 0x16ec9 and 0x16ed3. These are program
locations, not browser machine-cycle measurements. The resulting ELF
uses the signed immediate b8 80 ff ff ff and d3 f8 for the
fixture's arithmetic right shift of the byte 0x80.

The native oracle runs 616 printable, simple, octal and hex spellings,
seven prior raw-control forms and one 32 KiB zero-prefix spelling,
with identical Cozaic ELF under typed numeric substitution. Explicit
negative controls and old conditional diagnostics preserve prior
artifacts. Exact spellings from Muk's JSON control escapes, You's
regular-expression control escapes and musl's FTP record markers are
used; the full FTP header is opened only by the GCC 16.2 reference.
GNU Make 4.4.1 updates only the affected object and application when
its quoted header changes −1→127. The sandboxed Chrome Worker and
native CLI yield the same 2,056-byte object and the linked driver
matches the pinned reference. A host build with -funsigned-char
generates the same object. No total instruction-count or wall-time
claim is made.

## Same-line block trivia after #endif

The raw closing directive still takes no argument. Its tail may now
contain horizontal separators, closed same-physical-line block comments,
and the existing line comment. Only this directive changes. Multiline
tail comments, phase-2 splicing and changes to other directive grammars
are not admitted here.

A valid prefix and a valid first comment do not establish an empty
tail: appending a token changes acceptance. Also, the first closing
delimiter matters. In a tail with interior slashes, changing a byte
before an interior slash to '*' can close the comment there, revealing
ordinary tokens before the original closer. An exact recognizer must
distinguish those boundary observations. Substituting the existing
comment-end cursor into the tail scan advances immediately to the next
possible comment or extra token; the opener's '*' is not a closer.
No comment bytes or replacement spaces need emitting on the removed
directive. The conditional stack is not updated before validation.
This is a scanning and ownership argument, not an instruction-count
or wall-time claim.

The prior CLI rejected the full pinned linux/sunrpc/debug.h closing
line. This prerequisite now preprocesses the unchanged header token for
token against pinned GCC 16.2; ordinary enum parsing is a separate step.
The native guards suite distinguishes nested, adjacent and CRLF trivia,
a nontrivia token after a closed comment, an overlapping opener and
a multiline suffix. The actual Chrome Worker emits an identical guard
object before and after adding the comments; it checks original
diagnostic offsets and replays the healthy request after rejection.

## Anonymous file-scope integer enumerators

The observable declaration is an ordinary scoped name associated with
a C11 int, not storage with an enum object type. This slice accepts a
standalone anonymous file-scope declaration, with a trailing comma
allowed. An explicit initializer is one existing integer/ordinary
character token or an already visible enumerator, optionally with a
unary sign. No general integer constant expressions or enum types
are introduced. File-scope functions, data, typedefs and enumerators
share the ordinary namespace; tags and members do not. Local names
take precedence over these file-scope values, including in array
declarators, where a shadowing variable does not become a fixed length.

**Derivation.** Let R_i be the bindings before item i. If its initializer
is explicit, interpret the typed atom in R_i, apply unary sign at its
32-bit type, and require a value representable as int. Unsigned unary
minus is modular, but a remaining value greater than INT_MAX is not
an admitted enumerator. If no initializer is supplied, the first
value is zero and any later value is the previous value plus one,
with overflow checked at that successor. Substitute this recurrence:
only the previous value and the binding used by the current atom are
needed. INT_MAX at the end is valid, as is an explicit reset after it;
an implicit successor there is not. A changed explicit seed changes
the subsequent implicit values, and changing whether an initializer
is present after INT_MAX can change acceptance. Keep the name and
value only after processing the current initializer; reject a reference
to a future binding even though function bodies are compiled later.

The in-compiler binding table borrows the existing declaration name
span. For a bucket j carrying one-based entry i, its active predicate
is 1 ≤ i ≤ count and the current entry's backpointer equals j.
Substituting count = 0 makes every bucket vacant on a new request.
When an index is reused, only its newly inserted bucket can satisfy
that backpointer. Thus reset writes a single scalar and performs zero
table-clear writes, and insertion writes one record and one bucket.
There are always spare buckets; full spelling comparison, not the
hash alone, decides identity. This is not a minimum-complexity or
collision-free lookup claim.

Substitute the resolved int and rvalue into the existing constant
emitter. This requires no additional target instruction, symbol,
relocation or storage byte relative to the identical typed literal:
the differences cannot be negative at this binding seam, and no
other emitter is invoked for the enumerator. In particular it cannot
be assigned to even though a local object could have the same spelling.
The bound does not apply to the code that consumes the constant or
to the total cost of compiling the source.

**Replay.** A native coverage witness with two groups observes eight
record/bucket insertions, four visits to the implicit rule (one initial
zero and three increments), one count reset and one typed constant
use. Native GCC 14.2's compiler resets the count at 0x1911e and
compares the bucket's backpointer at 0xfe6c; in Clang/lld 19.1.7
Wasm the common lookup begins at 0x8212. The generated witness
uses the same 824-byte ELF and b8 ff ff ff ff immediate as its
cast-typed numeric predecessor, with no relocations. The capacity and
collision controls require exact spelling, and a later request
with a different enum cannot see names from a previous one.

The fixture uses real Ricebox DFA names and toolchain octal flags.
Pinned GCC 16.2 checks the int type and value of all 304 selected
constants. The complete sunrpc/debug.h is supplied unmodified through
the quoted-header path. At this enum milestone, the 296 SNMP declarations are extracted with
GCC -E, not claimed as a raw header success: raw linux/snmp.h was
rejected at its line 104 column 27 numeric define with block trivia.
Cozaic parses and evaluates those enum declarations. The combined
11,784-byte object matches the previous compiler's numeric spelling
and contains no enumerator symbols or relocations. GNU Make 4.4.1
rebuilds only its dependent unit and application after changing the
raw header's seed; the eight derived values move by one. The actual
Chrome Worker emits the same ELF, and the linked verifier checks all
304 values. No wall-time speedup is measured or asserted.

## Closed same-line trivia after a numeric source #define

**Boundary.** After the existing scanner accepts a nonempty single
integer replacement token in a source file, only its remaining physical
tail gains closed block comments. It may contain horizontal separators,
zero or more closed same-line block comments, and an optional existing
line comment. The token itself, its spelling budget and its validation
at consumption are unchanged. No comment before/inside the token,
non-numeric replacement form, command-line definition, multiline tail
or phase-2 extension follows from this change.

**Substitution and observations.** Substitute the existing token
end into the already used closing-directive trivia cursor. For each
block opener, advance to its first legal closer; then inspect the
residual tail. It is not enough to know there is a later closer:
changing a byte just before an interior slash to '*' can expose
ordinary trailing tokens. A following 'u' in 1/**/u must remain a
separate token and is outside this macro corridor. The same
comment_end and tail routine serves #endif and the numeric definition;
no comment string is staged, copied, or emitted. Validate the whole
tail before comparing or installing the single unchanged replacement
span. Two identical spellings with different comments denote the
same replacement, but 1 and 01 do not, even though their values
coincide. The surrounding inactive-branch rule still prevents the
definition from running.

**Replay.** Instrumented ordinary CLI on N=7 with two closed
three-letter comments, followed by the same N=7 with one comment,
observes two tail calls, three closer scans and 15 comment-body/closer
byte observations in the existing loop. Only the first definition
writes the one replacement byte; no comment bytes reach the map.
The 816-byte generated ELF is identical to the predecessor's
numeric 7 object. Native GCC 14.2 compiler calls at 0x57c4 and
0x8627 use the same routine at 0x4ca0; Clang/lld 19.1.7 Wasm
calls at 0x11747 and 0x13ce3 use its one routine at 0x126b7.

The complete hash-pinned linux/snmp.h and linux/sunrpc/debug.h now
run as raw quoted headers, without GCC preprocessing in the
candidate. The strict GCC 16.2 oracle checks the 296 SNMP values,
eight SunRPC values and two ICMP size definitions; the candidate
and native numeric equivalent emit the same 11,896-byte ELF.
The previous 11,784-byte selector is also unchanged when switched
from the formerly extracted SNMP declarations to the raw header.
Make 4.4.1 changes the IPv4 limit 512 to 513 with no change to the
IPv6 limit or any enumerator, rebuilding just its dependent object
and application. The sandboxed Chrome Worker matches native ELF and
dependencies and replays after rejected extra tokens, duplicate
spelling mismatch and multiline trivia. These are scoped
observations and byte identities, not a total compiler or
wall-time lower bound.

## Flat bitwise OR in an integer enumerator initializer

**Scope.** Extend the existing file-scope anonymous initializer with
only a flat sequence of supported signed atoms separated by bitwise OR.
There is no parenthesized subexpression, logical OR, additional binary
operator or general constant evaluator. The integer and character
tokens, optional unary sign, earlier-enumerator visibility, target
word width and int representability rule are the existing ones.
An enum declaration still introduces no enum-typed object or ABI.

**Derivation.** Write an atom as (w,t), with its 32-bit word w and
ordinary scalar type t. In the fixed representation, converting
either operand to the common type preserves its word. Substituting
this into bitwise OR gives (w_left | w_right, convert(t_left,t_right)),
where convert is the existing usual arithmetic conversion for int
and unsigned int. Fold this pair in source order with one
accumulator, using the same atom reader for singleton and chained
initializers. The folded result, not each atom, is where int
representability is required. A valid enumerator is then of type
int, even when the expression's type was unsigned.

No atom can in general be ignored: inserting or changing bit 1
among otherwise zero words changes the value, and a reference to a
future name must still reject. In particular, even an already
all-ones word needs the type of the rest: -1 | 0 fits int while
-1 | 0u has the same bits but an unsigned value outside int. This
is a lower bound on observing the relevant token/type distinctions,
not on doing an OR machine instruction for every mathematical input.
The implementation keeps only the current word/type and one atom;
there is no AST detour, source staging or replay evaluator. A resolved
enum word is substituted into the same existing typed-literal
emitter, so added target instructions, storage and relocations are
exactly zero relative to the identical direct-literal program.

**Replay.** With the complete unmodified pinned linux/hw_breakpoint.h
through its normal quoted include, the native coverage run observes
16 atom reads, two OR folds and 14 enum bindings. These are inert
numeric declarations, with no debugger or hardware interaction.
The actual host GCC 14.2 fold uses the word OR at 0x1b4c5, and
Clang/lld 19.1.7 Wasm has the word/type joins at 0x1b2e and 0x1b43
after reading the right atom. The fixture returning the derived
constant 7 has the same 816-byte ELF as the previous compiler's
typed literal, with b8 07 00 00 00 in the same function and no
relocations. Seven signed, unsigned, chained and saturation cases
(including Muk's 4 | 0x10 expression) share a 1,088-byte numeric
equivalent and reject unsigned overflow, missing operands and
out-of-scope syntax without clobbering previous artifacts.

The strict GCC 16.2 reference and native/Chrome candidate check all
14 constants in the exact new header together with the two earlier
raw headers (318 enum values, plus both prior ICMP limits). The
12,400-byte object is identical to numeric substitution and matches
the actual sandboxed Chrome Worker. GNU Make 4.4.1's W=2 to W=8
header edit changes the seed and derived values 3→9 and 7→13,
rebuilding only the affected translation unit and app. The previous
raw SNMP edit and old objects remain unchanged in their scopes.
This is not an all-ISA, compile-time or wall-time bound.

## Tagged file-scope enum definitions without enum type uses

**Boundary.** Admit the optional name in an otherwise existing
standalone file-scope enum definition. Keep the existing int
initializer and ordinary constant lookup. A tag fact is needed
for declaration validity, not for emitted layout: there are no enum
objects, parameters, typedef aliases, casts, references to an
incomplete enum or local enum declarations in this slice.

**Derivation.** Model a visible tag as its spelling, earlier
declaration position, and kind. For pair structs the kind also
carries the existing pair index. The ordinary namespace is
disjoint. Without observing spelling, a repeated definition and
a different name cannot be distinguished; without kind, a
reachable enum name could incorrectly satisfy a struct type lookup.
A same-name struct/enum collision is invalid in either order, but
the same spelling as an enumerator or typedef does not cause that
conflict. For a use at token u, admit only a matching tag whose
token position is less than u; the later whole-file declarations
pass cannot retroactively supply a type for an earlier body.

Within the admitted grammar there is no use of the incomplete tag
inside its own definition. The parser binds one record once the
definition is complete. Substitute the shared ordered tag table
for the old pair records' optional tag fields: the corresponding
pair index is unchanged, pair-layout data remains in the same
logical pair sequence, and an enum kind never becomes an object
type. In any translation unit with no new tagged enums, this
table visits a subsequence of the previous pair records in the same
order and compares exactly the same eligible spellings; anonymous
pairs no longer occupy lookup slots. One count reset on a new
request hides old records. The new mixed enum/struct case may scan
more names, so this is not a general lookup-complexity or elapsed
time bound.

**Replay.** Match the old and new parsers on a pair-only unit
with two anonymous pairs interleaved with two named pairs. Native
coverage records four lookups and four spelling comparisons on
both builds; record visits are 10 old, 4 new. The object bytes
are identical. The compiled native lookup uses its ordered check
and spelling comparison at 0x12f54 and 0x12f5c; its enum kind
store is at 0x1ade2. The actual Clang/lld 19.1.7 Wasm tag lookup
begins at 0xa890. These are host compiler observations, not
additional target work. With tag-only semantics, the lower bound
of extra target instructions, storage and relocations is zero:
an otherwise identical anonymous definition produces the same
ELF. The separate namespace fixture has this exact 904-byte
equivalence to the predecessor's anonymous syntax.

The complete unchanged Linux vesa.h now compiles as a quoted
header. This tests five inert numeric constants, not accessing a
device. The pinned GCC 16.2 reference compares those values
and int types together with the three earlier raw headers
(323 values total, plus two ICMP limits). The 12,576-byte native
object matches the numeric equivalent and actual sandboxed Chrome
Worker. GNU Make 4.4.1 changes the seed VESA_HSYNC_SUSPEND from
2 to 4, and the two derived values from 3 to 5, rebuilding only
the dependent object and application. Negative controls cover
both tag-kind conflict orders, name reuse, forward visibility
and no accidental enum types. A later Worker request reuses the
old enum spelling as a struct tag successfully and replays the
original good inputs after rejection. No wall-time speed claim
is made.

## Parenthesized enum left-shift terms

**Boundary.** On the existing 32-bit word profile, permit exactly
`(atom << atom)` as a term in the existing flat enum OR fold. The
atoms retain the literal, optional sign and earlier-enumerator
rules. There is no general grouping, chained or unparenthesized
shift, right shift, change to the preprocessor, or enum object type.
The complete unmodified pinned Linux `membarrier.h` uses this form
eleven times in two file-scope definitions. Tests consume only the
thirteen numeric declarations, not any system call.

**Derivation.** Let `x` be the left atom's unsigned word and `k`
the right atom's unsigned word. Signed negative counts encode at
least 2³¹, so for either right type the test `k < 32` is equivalent
to the C count constraint. Both atom types already have integer rank
at least `int`. The result's type is that of the left atom, never a
join with the count's type. For a signed left term the necessary
condition is nonnegative input and `left × 2ᵏ ≤ INT_MAX`, which
equals `x ≤ INT_MAX >> k` in this word model.

Substitute the exact product `p = (u64)x << k` (strictly below 2⁶³).
Since `2ᵏ ≥ 1`, `p ≤ INT_MAX` implies that the left word is
nonnegative and that the signed result fits. The converse follows
by multiplying the threshold by `2ᵏ`. For unsigned left, the result
is `p mod 2³²`; this is also the signed result when it fits. Thus
one product supplies the signed check and output; computing a
separate right-shifted threshold is unnecessary. The existing
per-OR conversion and single final int range check stay at their
original boundaries.

The operands, left type, operator, closing delimiter and count
validity are independent observations at this parser boundary:
`(1 << 1)` and `(2 << 1)` differ in value, while `(0 << 31)` and
`(0 << 32)` differ in validity despite the zero left. The result of
`(2 << 1u) | -1` fits as signed int; making the left unsigned makes
the whole word fail the final enum range. Changing `<<` to `>>` or
removing the closing delimiter changes acceptance independently of
the operands. These give necessity for the semantic observations,
not a claim of minimum host instructions. The parser consumes
each shift's two atoms and delimiters once, binds the resulting
word once and stages no token or AST copy for it. A bare atom
reuses the first kind already loaded for the opening-token
distinction and does not enter the shift frame.

**Replay.** Native coverage on the five-header unit records eleven
shift entries, 22 atom parses inside them, eleven count guards and
eleven products. The same candidate on the previous four-header
unit enters no shift frame and emits its original ELF. The native
GCC 14.2 build checks the count at 0x107cd, computes its only
semantic product at 0x107d6 and checks its signed range at 0x107df.
The Clang/lld 19.1.7 Wasm checks `i32.lt_u` at 0x9720, uses a single
`i64.shl` at 0x976b, checks `i64.lt_u` at 0x977c and keeps only the
low word with `i64.store32` at 0x97c3. These measure the compiler,
not the generated program. The target's minimum added instructions,
storage and relocations are zero for this constant evaluation: the
new 13,048-byte full ELF and 1,232-byte typed fixture are identical
to their numeric counterparts on the predecessor and current
compiler. The typed fixture simply emits, for example,
`b8 00 00 00 40` for 1 shifted left 30, with no relocation.

Strict pinned GCC 16.2 checks the types and values of all 336 enum
constants and the two preceding ICMP limits; actual sandboxed
Chrome 142 emits the same bytes as the native candidate and
checks the invalid shift diagnostics. An isolated GNU Make 4.4.1 edit
changes only the shift count in `MEMBARRIER_CMD_GLOBAL` from 0 to
10, raising that constant and its alias from 1 to 1024; only
the dependent object and executable rebuild. Invalid counts
(including signed negative and unsigned oversized), signed-left
overflow, unsigned final range, missing tokens and unsupported
syntax preserve previous outputs. This is not a wall-time or an
all-ISA lower bound.

## Same-line block trivia after #else

**Boundary.** Once a physical line has been framed and its `#else`
keyword observed, the tail may contain horizontal trivia, any number
of same-line closed block comments, and one optional terminal line
comment. A closing delimiter terminates the first opened comment;
it does not include the opener's asterisk. Macro tokens, line
splices, multiline comments, and other directive-tail changes are
outside this slice.

**Derivation.** The existing scanner maps an admitted tail to its end
offset and otherwise returns the first nontrivia byte or unclosed
opener. Substitute its return for the old whitespace/end predicate
and error-position scan. Before any state change, reject an unmatched
group or invalid tail. The tail supplies no bit to the existing
transition: for a well-formed new `#else`, record the same per-depth
seen bit, keep an outer mask, or switch the current selected/unselected
arm subject to whether an earlier arm ran. A duplicate stays rejected
even under an outer mask. Thus stripping the admitted tail comments
while keeping the physical lines projects to exactly the same emitted
source, conditional state and dependencies. An unclosed comment or
a token after a closed comment cannot project to the bare directive:
they must report their retained source offset. Cozaic still diagnoses
extra tokens in an outer-masked group and cross-line block comments
here; pinned GCC accepts those two out-of-contract controls.

At this tail boundary, a long run of inert bytes before a valid closer
requires linear worst-case byte observations in its length. Partition
that run into disjoint pairs of ordinary non-delimiter bytes. If a
pair is entirely unobserved, replacing it by `*/` changes the first
close and exposes nontrivia later in the tail, yet leaves every
observation unchanged. The forward existing parser attains linear
work: it checks one payload byte per loop step, resumes from the
first valid close, and uses no intermediate source or token copy.
The existing line framing already supplies the end of a terminal
line comment; its payload needs no separate tail scan. This is a
tail-observation bound, not a minimum instruction count for the
whole compiler or proof that earlier framing can be eliminated.

**Replay.** The native GCC 14.2 build uses the known shared scanner at
0x4ca0, reached from the new `#else` path at 0x874c. In its payload
loop 0x4d52 loads one byte and the branch through 0x4d40 remembers
whether the previous byte was an asterisk. Clang/lld 19.1.7 Wasm
uses the same shared function (index 74); its payload load at 0x12e00
and loop record the same two-byte delimiter predicate. A native
coverage run on the twice-included complete header sees 87 total
shared-tail calls and 10 `#else` bit writes in both the raw and
stripped twins. Only four block scans are added to the scan count
(14 raw vs 10 stripped). The generated target has zero added
instructions, storage or relocations relative to its numeric
counterpart; each tested ELF is 1,584 bytes.

The unchanged pinned Linux `libc-compat.h` now works as a quoted
local header. Pinned GCC 16.2 checks all 21 feature values and types
under four source configurations, including forced libc/kernel
gate choices, not an actual build against two different libcs.
Native and actual sandboxed Chrome 142 agree byte-for-byte with
the numeric and comment-stripped twins. GNU Make 4.4.1 recompiles
only the owning object and executable for an isolated XATTR flag
edit (1 to 0) on a disposable header copy. One hundred generated
annotated/bare pairs, masked duplicate branches and invalid tails
check the transition and failure boundary. No wall-time claim.

## One inline byte character token in an object definition

**Boundary.** A source object replacement can be one unprefixed
character literal of at most 15 spelling bytes. Use the admitted
common printable ASCII and byte-escape range, one closing quote
and the existing same-line trivia rule. Do not add an encoding,
ordinary C type, general token list, string macro, wide macro,
command-line form or phase-2 splice. The default pinned arpa/ftp.h
has exactly three such spellings; its optional FTP_NAMES tables
remain outside the ordinary grammar.

**Derivation.** Let s be the original spelling and b its decoded
byte. Holding b fixed does not determine the text observation:
octal '\377' and hex '\xff' both supply 255 but differ under -E,
forwarded stringification and identical-redefinition checks.
Holding the syntax and length fixed does not determine the value:
octal '\177' instead gives 127. A definition must see its spelling,
the supported escape and the closing quote, and distinguish
trivia from a second replacement token. Apply the shared narrow
literal decoder once; its cursor defines |s| and its result already
determines b. Then store the original spelling in the existing
inline array and substitute the single word
P = (1 << 27) | (b << 8) | |s| for the old length on this tag.
The observations are length P & 255 and byte (P >> 8) & 255.
The 88-byte row, 128-row capacity and alias record are unchanged.
Packing the byte adds no storage to the pre-existing record.

Use follows the same macro table and late-bound alias resolver.
Conditionals substitute the cached byte into the existing
CHARACTER primary, with the same signed intmax_t interpretation
and value-demand rules, without reading the spelling again.
The text sink copies exactly |s| replacement bytes into the existing
output under that sink's byte/spelling contract, with the original
use-site provenance. Function-argument prescan and rescan borrow the
same span as a literal token; no expansion-local copy of a computed
replacement string is needed. Raw # and ## still see the original
argument token. A real paste creates an independently eligible token
and can find the character definition only when the pasted name
matches. A raw literal prefix cannot be expanded as an identifier,
and expansion of a literal next to '.' does not need the numeric
separation rule. Function rescan keeps its existing prefix separator
when two tokens would otherwise fuse. The ordinary C lexer decodes
the emitted literal through its existing path, not a parallel
frontend. These are bounds at the admitted definition, condition
and materialized spelling boundaries, not a proof that the general
frontend must own a copy or is host-instruction optimal.

**Replay.** Native coverage on the complete default header records
three definition decodes, three cached conditional reads and zero
conditional decoder calls, one plain and two function-rescan
literal emissions, and three pre-existing ordinary lexer decodes.
In the native GCC 14.2 build, 0x5b1e shifts the byte into its
metadata field, and 0x5b26/0x5b2d join length and kind. The
condition stores just that byte at 0x9fd1; its current source cursor
is not a replacement-text cursor. Clang/lld 19.1.7 Wasm performs the
join at 0x11d9b–0x11da3, reads it with the shift and store8 at
0x176c4–0x176c5 and later sign-extends with load8_s at 0x185f9.
The native macro table is 0x2c00 bytes both before and after.

Strict pinned GCC 16.2 checks all 26 int constants from unmodified
arpa/ftp.h and the compiled consumer checks the signed branch.
Each 1,800-byte native/actual sandboxed Chrome 142 object matches
its recorded case; the default also matches the prior compiler's
numeric spelling exactly, with no relocations. For example its
-1 immediate is b8 ff ff ff ff at target offset 0x2b6. An isolated
GNU Make 4.4.1 edit changes only REC_ESC's spelling from '\377'
to '\177', and only the dependent object and application rebuild.
The value changes from -1 to 127 and the conditional sign result
from 1 to 0. Equal-byte unequal-spelling probes, prefixed-literal
boundaries, raw vs forwarded operators and original diagnostic
locations preserve output on rejection. These tests use inert
constants, not FTP operations or the optional tables. No wall-time claim.

## Multiline closed block trivia after a source integer definition

**Boundary.** Extend only the tail after one validated integer token
in an active source object definition. A block comment may cross
physical lines in the current file, but its closing line must
contain only admitted tail trivia afterward. The next physical
line is read normally. Other directive/replacement classes retain
their bounds; raw ASCII validation, inactive groups and the prior
line-splice policy do not change.

**Derivation.** The scanner owns a cursor, current physical end
and immutable end limit. Before every iteration the cursor is at
or before the physical end, and that end is at or before the
limit. A block opener in the current tail calls the same forward
close matcher, with the relevant limit. A successful matcher
returns just after the first close. If that crosses the physical
end, the existing line framer starts at the returned cursor,
not at the original line or the comment body. Then skip
horizontal trivia and continue. Fixed-line callers pass the
initial end as the limit, so by substitution their physical end
never changes. Numeric source definitions pass the file end
instead. A terminal line comment stops at the resulting physical
end, never at the end of the entire file.

The close and its next physical newline are separate necessary
observations. Replacing an unobserved pair of non-delimiter bytes
by a closer can expose nontrivia without changing the preceding
token. Text after the close on its physical line is a directive
tail; the same text after a retained newline is new source and
may request an include. The shared matcher attains the linear
observation bound on comment payloads with one forward scan each.
It does not restart after seeing a newline. Existing file
validation and line framing are separate costs. The returned
state packs the physical end in the high half and the first
unconsumed byte in the low half of one 64-bit word. This avoids
an out-pointer and does not copy or phase-normalize source.
If both halves agree, the directive is fully consumed; advance
the existing frame once when its extent changed. Otherwise
reject, keeping the original position of a token on the later
closing line, or the incumbent diagnostic for an unclosed tail.
Inactive definitions still do not publish or request files;
directive spellings inside their comments are inert.

**Replay.** On the twice-included Linux header, native coverage
records 51 tail calls, 40 close searches and 879 payload-byte
reads at that matcher in both the raw and flattened twins. Only
the raw case reframes once and moves the source cursor once.
Both generate the same object. Actual GCC 14.2 and Clang/lld
19.1.7 have one emitted scanner body each. Native 0x4d77 reads
the next payload byte, 0x4dec observes the new newline and the
return packs the end with a 32-bit left shift. Wasm scanner
0x12f39 uses payload load 0x12fce, newline test 0x13022 and
packed return at 0x130d8–0x130dc.

The noinline annotation preserves the shared call boundary,
not a speed guarantee. With an earlier out-pointer, LLVM still
cloned the fixed-line case on the constant null even when that
annotation was present. In the matched candidate builds, its
inline/specialized and noinline/specialized Wasm artifacts were
134,757 and 134,770 bytes; the shared packed-result version is
134,481 bytes. All three native artifacts are 159,344 bytes.
The packed boundary uses shift/OR and caller extraction instead
of the extent store, and retains a call instead of specializing
some callers. No wall-time comparison was made.

The complete unchanged pinned `linux/elf-em.h` now works by
quoted include, with all 49 inert int values checked on strict
GCC 16.2, the native CLI and sandboxed Chrome 142. Its 2,600-byte
object is the predecessor's flattened-comment/numeric artifact,
still little-endian ELF64, `ET_REL`, x86-64 machine number 62 and
no relocations. The constants do not add target architectures.
Make 4.4.1 changes EM_NDS32 from 167 to 168 in a disposable header
copy and rebuilds only its object and the executable. LF/CRLF
real-entry controls cover consecutive cross-line comments,
masked directives, no include on closing-line junk, preserved
outputs and fresh source coordinates after the close.

## More bindings without a second copy of each macro name

The exact pinned musl bits/errno.h has 134 simultaneous macro bindings,
including three one-token aliases. All its replacement forms were
supported; the preceding build stops on binding 129 at EKEYREVOKED.
This change admits the intact platform constant table as a quoted file.
Neither syscall behavior, the public errno access interface nor
the grammar of any replacement is part of this change.

**Hand bound.** At the end of the include, every name `s_i` may
be tested by `defined(s_i)` or subsequently expanded. Removing only
`s_i` or changing its value can change that observation while other
bindings are unchanged. Thus the live table must preserve all 134
identities and their replacements. This is a logical bound, not
a minimum number of bytes over all dictionary representations.

For a name at stable address `p` with length `n`, substitute
`name[i] = p[i]` for the previous copy at each `0 <= i < n`.
The existing length-and-byte lookup sees exactly the same sequence.
With names already retained by the input contract, the lower bound on
additional *name spelling bytes copied at insertion* is zero and the
borrowed span attains it. Source frames may return, but raw input is
append-only until the next `pp_begin`. Worker requests are serial and
all names become unreachable when the live count is reset, before the
raw storage is reused. The sole native seed caller passes an immutable
slice of the original argv string; its transient normalized seed buffer
is never borrowed. Its replacement bytes remain owned as before.
The bound excludes input admission and name lookup. In particular,
the equal-length case now loads one name pointer and the search
remains linear in the number of live entries.

In the dense prefix `[0,nmac)`, test capacity before insertion; each
new slot is initialized before it becomes observable by the next
lookup. A miss remains the signed lookup result -1. The count may be
256, but a valid slot is at most 255; it fits the existing byte in
both function and alias metadata. For slot 255, the existing bitmap
coordinates are word `255 >> 5 = 7` and mask `1u << 31`.
Replacement and removal never observe a stale slot. In a non-tail
removal the one tail move copies the span and replacement, and fixes
the moved alias or function's slot. The unused prefix tail is outside
all walks. There is no need to copy the pointed-to name during that move.
Both native and Wasm entrypoints observe state only between calls;
this is not a concurrent publication algorithm.

**Replay.** The old 128 rows of 88 bytes occupied 11,264 bytes.
Actual native ELF symbol sizes show 256 rows of 32 bytes (8,192);
the Clang/lld 19.1.7 Wasm link map shows 256 rows of 28 bytes (7,168).
The function-disabled bitmap grows from 16 to 32 bytes in each,
and the invocation-local alias cycle bitmap has the same growth.
Capacity checks do not truncate the count. GCC 14.2 native emits the
old name-copy load/store loop at 0x55d5–0x55e5, replaced by the
name-pointer store at 0x558b (object) or 0x5ece (function).
The non-tail move is two 16-byte load/store pairs at 0x4636–0x4645
rather than a copy of 88 bytes. Lookup uses the pointer load at
0x45d1. In the actual Wasm, 0x1214d–0x12150 test the count against 256,
and 0x121c5 and 0x1256d store the borrowed name addresses;
replacement bytes have their separate original copy path.
Coverage on the same accepted first 128 lines and same emitted object
observes 128 inserts in each build and 939 source-name bytes copied
before, zero after. The native binary size is unchanged; the Wasm file
is 314 bytes smaller. These are representation and emitted-operation
measurements, not wall-time or all-dictionary optimality claims.

Strict pinned GCC 16.2 and Make 4.4.1 verify all 134 original names.
Native and actual sandboxed Chrome output the same 5,736-byte
object as the numeric-spelling twin. One edit changes EAGAIN from
11 to 12 and therefore changes that value and its EWOULDBLOCK alias,
rebuilding only the dependent object and executable. The retained
tests exercise 255/256/257 entries, slot-255 cycle and disable bits,
moving a live row and reusing its old slot, then an unrelated Worker
request and an exact replay after a capacity failure. Native also
retains prior outputs on the failure and checks 128 long argv
names alongside 128 source names. The command-line option limit,
generated-code shape checks, and prior output/diagnostic contracts
remain unchanged.

## Compare borrowed macro names without replaying every prefix

**Scope.** Retain the 256-entry dense table and the same observable
macro map, slots, definition/undefinition ordering and input lifetimes.
Only change the per-row identity test. The existing 32-bit length word
has room for three original bytes in its high lanes; no new dictionary,
cache invalidation rule, second table scan or changed spelling grammar.

For a valid name `p` of length `n`, write `k=min(n,3)` and
zero-fill missing prefix lanes. Store

```text
key(p,n) = n | (p[0] << 8) | (p[1] << 16) | (p[2] << 24)
```

Here each present byte is unsigned and the length is in 1 through 63,
so the lanes are disjoint. For two names, equality is equivalent to
equal keys and equal bytes at indices `k` through `n-1`:
key equality fixes the length and every present prefix byte, and
substitution proves the reverse implication. A disagreeing descriptor
needs no access to the borrowed spelling. With equal descriptors,
a matching name of length at most three needs no suffix observation.
For a longer equal name, changing any unobserved suffix position would
produce an unequal name with the same descriptor, so every suffix byte
must be distinguished in an exact equality witness. The existing
left-to-right comparator observes each suffix byte once up to the first
mismatch, or all of them on a match. This is a bound for this comparison,
not the minimum number of table visits over different representations.

The query builds the key once only after confirming a live table and a
name length in range. It only loads the prefix bytes that exist. A
definition computes its key once for lookup and later inserts that same
word. File and argv names use the already-established immutable spans,
and one compaction move preserves the entire name/key/replacement row.
The count is stable over a lookup and is passed to the shared scan,
not re-read there. A stale word outside the live prefix is never looked up.

**Measured observations.** On the same 134-value pinned musl
bits/errno.h translation unit with identical 5,736-byte object:

| Source-level counter | Before | After |
| --- | ---: | ---: |
| Lookup requests, including insertion probes | 683 | 683 |
| Dense row descriptor reads | 73,305 | 73,305 |
| Candidate spelling comparison pairs | 13,231 | 961 |
| Additional one-time query/definition prefix bytes | 0 | 1,645 |

The old path enters the 8,669 equal-length comparisons. The packed
path finds 420 equal keys; 419 have a suffix. Counting one logical
input byte per side per compared pair, plus the prefix build, gives
26,462 to 3,567 name-byte observations. The entrypoint's other
lexing, validation, output and metadata loads are not in this metric.
Separate instrumented builds emit the same object. These are not CPU
load-instruction counts, cache traffic, or wall-time measurements.

In GCC 14.2 native code, bounded query prefix loads are at
0x4a94, 0x4aa1 and 0x4aaf. The row-key comparison at 0x45eb
branches around the remaining name loads at 0x4620/0x4625.
For a matching three-byte name, the compiler can load the in-bounds
stored pointer before the size branch; no borrowed byte is read there.
Clang/lld 19.1.7 Wasm guards the query loads at 0x10ee5/0x10efb/
0x10f0f and uses one dense scan at 0x10e13, comparing at 0x10e49–
0x10e4f before the suffix loads at 0x10e6a/0x10e6f. The noinline
annotation trades a shared call for the cloned Wasm scans: an
unshared prototype was 135,045 bytes versus 133,917 bytes here
(incumbent 134,167). The native executable is 32 bytes larger.
Native ELF and Wasm link-map table/bitmap sizes are unchanged.

Direct native lookup checks on exact 0/1/2/3/64-byte spans pass ASan/UBSan.
The retained CLI, pinned GCC 16.2/Make and actual sandboxed Chrome
tests cover distinct names sharing a prefix, short and case-sensitive
matches, a 64-byte miss/definition refusal, late aliases, condition
and function rescan, slot compaction, and equal-key 63-byte argv
names through -D/-U. The whole raw/edited errno artifacts, numeric
twins, earlier generated objects and negative output preservation
are unchanged.

## Scan one ordinary numeric macro replacement once

**Boundary.** Source definitions of a single numeric token keep their
exact spelling and previous ceiling of 15 bytes. Strip only the
preliminary alphanumeric sweep that used to find a candidate extent
before the actual numeral lexer. The existing identifier and ordinary
integer token parsers handle their respective leads; an empty
replacement still takes the same trivia check. This does not broaden
the grammar or change the command-line option normalization, value
limits, or supported source tails.

**Derivation.** Let `a` be the first value byte and `e` the physical
line end. The old source path finds the end of the alphanumeric run,
then tests the same text with the numeral lexer. A successful numeric
value by definition has length `1 <= n <= 15`, and it is followed by
admitted trivia or the end of that line. Invoke the same lexer directly
with exclusive end `min(e,a+16)`. For any admitted value, this includes
its whole spelling and its next byte when present: `a+n < a+16`.
For a numeral that would need more than 15 bytes, reaching the bound
leaves length 16 and is sufficient for rejection. The other failure is
the lexer's empty result. An adjacent identifier, dot, or sign that
continues a preprocessing number cannot become an accepted short token;
any other adjacent nontrivia still rejects at the value start. Pass the
original physical end and file end to the existing multiline tail
matcher, not the shortened numeral window. A nontrivia byte on a later
closing line keeps its original source offset. CLI normalization still
prevalidates its scratch input and uses the same numeral helper without
the source-frame window.

A digit may change the exact replacement bytes, or an ASCII nondigit
in its place can change admission. Either distinguishes spellings even
when the outer raw ASCII check succeeds. A forward grammar pass must
observe the candidate token, plus its boundary when present. The shared
numeral lexer supplies that pass; there is no second traversal to find
its ordinary alphanumeric extent. This is a scoped token-traversal
bound, not a count of individual loads for fixed head or boundary tests,
and excludes the earlier raw-file validation and subsequent copy.

**Replay.** With the same 134-binding pinned bits/errno.h consumer and
identical 5,736-byte object, the extra sweep made 287 successful
byte steps before and zero after. Each build still executes 131
numeral-lexer calls, 7,897 raw validation loop iterations and 287
copied numeral bytes. A 257-digit rejection illustrates the bound:
the predecessor sweeps the full value, the candidate calls its numeral
lexer with a 16-byte window, and both validate the same 290 raw bytes
and emit the same diagnostic without copying a replacement.

The actual GCC 14.2 native sweep used the load at 0x5123 and the
backedge at 0x514d. Now the digit branch and bound choice at
0x5fcc–0x5fee reach the same lexer at 0x4650 via 0x6002 or 0x603f,
one call per numeric definition. The helper's emitted native bytes
are unchanged. In actual Clang/lld 19.1.7 Wasm, the prior alphanumeric
loop loaded at 0x11d88; the numeral branch now forms the bound
at 0x11e7a–0x11e8b and calls the grammar at 0x11e8c. That Wasm
helper's 436 emitted instruction bytes are also unchanged. The native
executable size is unchanged and the Wasm file grows by 177 bytes.
These are stage counts and code witnesses, not wall-time measurements.

Strict pinned GCC 16.2 and Make 4.4.1 continue to verify the full
header outputs and existing ordinary macro cases. Retained CLI and
actual sandboxed Chrome 142 controls cover the 15-byte boundary,
16-byte rejection, adjoining pp-number text, invalid prefix, multiline
tail placement and failure atomicity. A separate matched replay compares
native exit status, stdout and stderr with the predecessor on 3,372
source cases and 286 command-line option cases. No generated language
behavior, ABI, or new limits are claimed.

## Dispatch fixed C keywords by the known identifier length

**Boundary.** Only the ordinary C lexer, after maximal munch has found an
identifier-shaped span. Preserve exactly the existing 15 token mappings,
the 29 recognized-but-unsupported words and their first error position,
and the ordinary identifier result for all other spellings. The
preprocessor, the identifier scan and capacity checks, and the special
return from a function named exactly `main` keep their contracts.

**Derivation.** Let `w` be the already-delimited source span of length
`n` and `K_n = { k in K : |k| = n }` for the fixed repertoire `K`.
Whole-word recognition is `|k| = n && bytes_equal(k,w,n)`. Substituting
the known length selects only `K_n`; candidates outside that set give
false without observing spelling bytes. Where `K_n` is empty, zero
candidate comparisons is both necessary and sufficient. Otherwise
there are at most nine candidate comparisons, each bounded by `n`,
not a scan of all 44 entries. Compile-time checks tie each spelling to
its bucket length. The comparison reads precisely within the two
spans, can stop at a mismatch, and needs no extra terminator read.

For an exact matching spelling, replacing any unobserved byte with an
allowed identifier character can make an ordinary nonkeyword of the
same length: even the first position has more permitted characters
than the largest bucket. Thus the observation must distinguish every
byte of the successful spelling. This does not require the candidate's
linear tests within a bucket to attain the minimum number of byte
loads; some positions may be reused or re-read. No general trie,
dictionary or hardware optimality is claimed.

**Replay.** Instrumented native classifier calls on the complete
pinned bits/errno.h consumer and the existing `core`, `peer`, `stack`
and `aggregate` translation units leave their objects byte-identical.
The 1,214 classifier entries are unchanged. Counting one candidate
trial per equality invocation, and one source byte per compared pair
(including mismatches), their trial counts are 31,192 to 1,584 and
their source-byte comparison counts are 34,195 to 4,134. For the
134-binding errno consumer alone: 411 classifier entries, 7,249 to
283 trials and 8,217 to 1,111 byte comparisons. These are stage
counters, not the lexer's earlier span scan, engine instructions,
cache traffic or elapsed time.

Actual GCC 14.2 native output replaces the reserved spelling pointer
sweep (0x1ad64, source comparison 0x1ada4, next entry 0x1adca–0x1add1)
with a length subtraction, bound and dispatch at 0x18ba1–0x18bb7.
Actual Clang/lld 19.1.7 Wasm removes the shared sentinel comparator
whose old source load was at 0x8409, and dispatches on the length at
0x53f. Some buckets are further specialized by that compiler; for
two-byte `if`, it reuses the first byte and checks the second at
0x80b–0x811 before selecting its token. The full native executable
goes from 159,376 to 155,168 bytes; the full Wasm module goes from
134,094 to 134,408 bytes. The Wasm code/data sections change by
+723/-400 bytes. These are emitted code witnesses and size tradeoffs,
not a measured browser JIT or wall-time improvement.

The native Make harness and actual sandboxed Chrome Worker cover all
15 admitted word uses, exact original location of all 29 unsupported
spellings, 122 ordinary adjacent identifiers, native old-output
preservation and clean positive replay. Pinned GCC 16.2 in strict C11
mode independently compiles and links the positive behavior and
rejects all 29 unsupported words used as identifiers. A separate
38,807-input UBSan lexical replay covers single-byte edits, prefixes
and length fences. The prior header objects and generated-word
conformance checks pass.

## Keep integer signedness in the existing token code

**Boundary.** This changes the ordinary lexer-to-parser record, not
the token grammar, accepted values, source mapping, capacity or
emitted ELF. It does not change preprocessing tokens. A character
literal remains a signed integer after decoding even if its 32-bit
representation has its high bit set.

**Derivation.** Write a former token as `(offset,value,length,kind,u)`.
Only the numeric-literal branch can set `u`, and that branch always
used `T_NUMBER`. Therefore encode `(T_NUMBER,1)` as the previously
unused `T_UNSIGNED_NUMBER` kind, and leave every other kind in place.
The inverse maps that one code to `(T_NUMBER,1)`, and every other code
to `(kind,0)`. Substitution gives the original tuple for each emitted
token, including the EOF record. Neither `value` nor the high bit
alone could encode the type: for example, `'\\xff'` and `0xffffffff`
have identical value bits and different division behavior. The
constant-operand and primary-expression readers reconstruct the type
from the kind already being tested, without a separate field. Other
token readers keep their existing kinds and offset/length/value fields.

With separate aligned direct fields of widths 4, 4, 2 and 2 bytes,
the fixed record needs at least 12 bytes. The implementation attains
that size directly, keeping the payload and source offset at 32 bits
and the length and code at 16 bits. This removes one stored byte and
three bytes of trailing padding per slot. The 48,000-slot table
therefore changes from 768,000 to 576,000 reserved bytes in native ELF
and in the Wasm link map. This is a bound for this field layout,
not a claim against other packed or indirect representations.

**Emitted work.** On the generic GCC 14.2 token write, the old
`index << 4` and base LEA at 0x18ea6/0x18eb3 become two LEAs for
`base + (3*index)*4` at 0x18bab/0x18bb2. The fifth field store
at 0x18ecd is gone. In Clang/lld 19.1.7 Wasm, the two scale
instructions change from `i32.const 4; i32.shl` at 0x1889–0x188b
to `i32.const 12; i32.mul` at 0x1860–0x1862; the old
`i32.store8` at 0x1897 is gone. The x86 primary-expression
dispatch gains tests for the two numeric codes at 0x13a30–0x13a49
instead of the old single-kind test at 0x139a0–0x139a7, and no longer
loads the separate type byte at 0x13b70. This trades dispatch and
different address arithmetic for one less field, not a uniform
instruction-count reduction. Native on-disk size stays 155,168 bytes
and its reported text falls by 180 bytes. The Wasm code section and
module both shrink by 34 bytes.

**Replay.** The actual sandboxed Chrome 142 Worker instantiates
64 versus 61 initial 64 KiB linear-memory pages while the same
typed-number source emits a byte-identical object. That is reserved
linear memory, not resident physical memory or measured wall time.
Native traces project to identical source offset, length, kind,
32-bit value and signedness on the complete pinned bits/errno.h unit,
the typed-number fixture, and all 48,000 records including the final
sentinel at the slot limit.

Pinned GCC 16.2 and actual native/Chrome entry points agree on
the signed/unsigned fixture, including arithmetic versus logical
shift, signed versus unsigned division, enum initialization, scalar
data, and an octal unsigned array count. The same emitted object
contains `sar`, `shr`, `idiv` and `div` at those defined uses.
The Make/Worker fixture accepts 47,999 tokens in a quoted header
whose first token follows 70,000 source bytes. One extra null
statement is still valid C but exceeds Cozaic's own cap. It keeps
the old artifacts and reports the original CRLF source position
at line 4, column 1; a good request after that failure still matches.

## Carry one plain object string through the quoted-token path

**Boundary.** One source object macro whose replacement is a single
unprefixed double-quoted token of at most 15 spelling bytes including
its quotes. Its payload is printable ASCII excluding the delimiter
and backslash, subject to the ordinary raw-file validation. A closed
same-line comment is trivia, not part of that spelling. This is a
preprocessing surface only: no new escape or token-list grammar, no
command-line strings, C string lowering or archive operations.

**Derivation.** Once the opening quote is classified, the result
depends on each payload byte and the closing quote. A different
printable byte can change the direct or forwarded spelling. A
backslash, early delimiter or missing close changes admission or
the extent. Thus an exact forward spelling validation needs to
observe the payload through the close, or through the first
decisive failure. The common quoted-token scanner does so in one
traversal with the exclusive cap `min(physical_end, opening+15)`.
Its function-token mode retains the old escape-aware delimiting;
the plain source mode refuses escapes. Both modes use the same
scanner source. The caller checks the unshortened same-line trivia
with the existing tail matcher. It never interprets a comment
marker inside the literal as a source comment.

The existing fixed-width quoted slot holds the spelling and length.
A spare tag bit distinguishes a string from a character; the latter
keeps its existing decoded byte. Direct and alias uses take the same
quoted emission path, while function prescan/rescan passes the existing
literal token kind and spacing rules. In raw `#` and `##` the spelling
is still the original argument, not the replacement; forwarding into
stringification sees the replacement and applies the existing quote
escaping. Checking a definition does not expand it. An evaluated
condition expression or a syntactically checked dead operand rejects a
string at its original macro use, rather than interpreting it as an
integer. An already masked directive still ignores its test.

**Replay.** On pinned raw `cpio.h`, the former path rejects line 4,
column 15. The new definition performs one validation call, seven
payload/closing-byte steps and one 8-byte slot copy for `"070707"`.
A 15-byte token takes 14 steps and copies 15 bytes; a 16-byte token
takes at most those 14 steps and copies none. These are observed
stage counts, not raw ASCII checks, output traffic or wall time.
GCC 14.2 emits the bounded source load at 0x4c68 and tail call
at 0x4f59; Clang/lld 19.1.7 emits the load at 0x11fbb with the
close and admissibility branches at 0x11fc0–0x11fdd, followed by
the existing same-line tail call at 0x12036. The native macro table
stays 8,192 bytes; the executable file size is unchanged and the
Wasm artifact grows by 380 bytes without changing its memory pages.

Strict pinned GCC 16.2, Make 4.4.1, native Cozaic and actual sandboxed
Chrome 142 verify all 20 mode constants and six direct/raw/forwarded
string observations in an external preprocessed-code test. Native
and Worker artifacts agree, including an expanded byte mapped back
to the original use at line 11, column 5. Editing just `MAGIC` to
`"070708"` changes the preprocessed spelling and its test consumer,
rebuilds only the Make dependents, and leaves the integer ELF equal
to both the raw-header output and a numeric twin on the predecessor.
Plain ASCII payload, 15/16-byte, original prefixed-token seams,
mixed character/string rebinding, invalid form, condition and
unsupported code-generation controls exercise the boundaries.

## Continue a function macro by skipping validated raw token gaps

**Boundary.** Only exact LF or CRLF cuts after a contiguous
`#define`, macro name and immediate opening parenthesis are new.
There must be a continued physical line and retained horizontal
whitespace on at least one side of each cut. A cut inside quoted
tokens or either comment form is outside this corridor. The existing
conditions and their diagnostics retain their previous grammar.
Macro invocations, other directives, joined tokens, and non-identical
raw layouts of repeated definitions do not get broader support.

**Derivation.** Let the disjoint cuts in a physical source frame be
`[s_i,e_i)`, of widths two or three. At a surviving physical byte
`x`, its logical coordinate is
`L(x) = x - sum(e_i - s_i for e_i <= x)`. A new seam may not
remove the last separator: `foo` followed by a cut and `bar`
would form one name without surviving whitespace, but two with it.
Cuts inside a quote can change its spelling and a continued line
comment can hide an apparent directive. Therefore all continued
frames must establish which cuts belong to token gaps, not just
whether the physical spelling contains a backslash.

For an admitted cut, each token interval lies entirely in one
surviving span. Substituting `cursor = e_i` at the gap gives the
same sequence as physically contracting the input, while token
length and original origin stay in the already borrowed physical
span. The same logical-space primitive is used by the old conditions
and by the macro lexer when it is reading a validated continued
definition. There is no normalized source buffer, per-byte map,
joined token, or copied template spelling. Existing final output,
explicit macro paste operations and source-map writes still occur.

An unindexed reader must distinguish each relevant splice from an
ordinary newline; otherwise one edit can move the following token
out of the definition. Keeping only normalized content would lose
the original line of a later parser error. The same inactive lexical
walk used during preflight checks the affected prefix; no macro
definition or include runs there. It sees an earlier hidden cut
even if framing finds a later invalid gap. Escape scanning also
checks the second byte it skips. Forward cursors advance through
the frame; validating multiple cuts does not rescan the prefix from
the start for each cut.

**Replay.** The original pinned `event2/keyvalq_struct.h` previously
failed at line 38, column 32. Preprocessing the unchanged header
now yields all 45 non-comment tokens of pinned GCC 16.2, using eight
raw continuation cuts. Chrome verifies the exact expanded bytes
and maps one generated member back to the invocation at header
line 59, column 2. This is not compilation of the pointer/structure
declarations in that header.

An instrumented run of the actual native entry records 2,637
raw-file validation iterations including the root, eight preflight
framing cuts, eight live framing cuts and eight logical token-gap
skips. The independent numeric fixture records 388 raw validation
iterations and three cuts in each of those three later stages.
These scopes distinguish repeated observations in separate stages,
not an optimal total count of byte loads. The actual GCC 14.2
macro lexer tests the raw backslash and newline at 0xb7a3–0xb7be
and advances the cursor on the CRLF path at 0xb995. Clang/lld
19.1.7 Wasm checks the delimiter at 0x19e5c and uses the +2 and
+3 cursor alternatives at 0x19e88–0x19eb0. These cursor blocks
read source bytes and update the index, not a second text buffer.
Native file size is unchanged; the Wasm module grows by 1,267
bytes. No wall-time or browser-machine-code claim is made.

Pinned GCC, Make 4.4.1 and native/actual sandboxed Chrome exercise
a continued formal list, body and existing three-token paste.
Both raw LF and CRLF emit the exact predecessor inline object and
preprocessed bytes. A header-only edit rebuilds only its object and
the final link (result 5 to 6). Nine shared controls cover joins,
hidden cuts, absent continued text, and original parser positions;
invalid cuts are caught before a preceding missing include and
previous outputs are preserved. Prior conditional, generated-code
and ABI receipts remain unchanged.

### LP64 scalar transport

**Observation.** In this corridor the two declarations from
`toolchain/word.h` name the x86-64 target's signed and unsigned
64-bit word, independent of the compiler host's own `long`. A
transfer initializes or assigns an ordinary nonvolatile scalar or
converts a prototyped argument or return. Each expression is evaluated
once, in the existing order. The position and result of the external
call and all required low or full value bits remain observable.
Signed/unsigned declarations must still compare as distinct types.
This does not admit long operators, other storage or explicit casts.

**Necessity and construction.** A typed identity on a long must
distinguish `0` from `0x100000000`, and every pair of distinct
64-bit inputs likewise. A private slot that can contain any such
value needs at least 64 bits (eight eight-bit bytes). With the
existing disjoint slots, ordered allocation and stack base aligned,
the first permitted start after occupied size `F` is
`ceil(F/8)*8`; the next end is that start plus eight. Old dword
objects retain four-byte slots, and pair layout is unchanged.
A required full read or write of an existing private slot transfers
all eight bytes with one qword MOV. Omitting the access under this
slot boundary leaves an independent input bit unobserved or an
independent old value unchanged. This does not require every private
slot in a different register allocator.

Let `L = x mod 2^32` and `b = L >> 31`. If a 32-bit signed
source widens, its representation is `L + b*(2^64-2^32)` modulo
`2^64`, for either long destination. An unsigned source widens
to `L`. No-op sign extension fails for `L = 0xffffffff`.
Zero extension is free once the producer wrote a dword register;
otherwise the upper bits are not known and must be cleared. At a
register-result boundary, MOVSXD establishes signed extension in
one instruction, and a dword register write establishes zero
extension in one. At a local-load boundary, substituting the load
into either formula gives one `MOVSXD rax, m32` or one
`MOV eax, m32` instead of load-plus-convert. A known dword
constant chooses the immediate form with the correct extension.
For narrowing, `lo(load64(A)) = load32(A)` in little-endian
ordinary storage, so projecting a nonvolatile local reads four
bytes, not eight, in one dword MOV. A dword destination of a
materialized RAX value needs no separate conversion to consume the
low half. Where Cozaic consumes a canonically projected word after
a narrowed assignment or return, a dword write clears the rest if
not already established. Same-width signedness changes no target
bits. Out-of-range signed destinations use
[GCC's integer representation rule](https://gcc.gnu.org/onlinedocs/gcc/Integers-implementation.html),
not a portable C promise about all implementations.

**Calls and replay.** The existing
[SysV AMD64 ABI](https://gitlab.com/x86-psABIs/x86-64-ABI/-/blob/master/x86-64-ABI/low-level-sys-info.tex)
GP order and stack spacing apply. With stack slot `j >= 6` (zero
based), the entry frame reads it at `rbp + 16 + 8*(j-6)`; an
integer long occupies one whole slot and returns in RAX. Dword
values still observe only their specified low bits at the ABI.
The normal GCC-built C driver exercises eight 64-bit and seven
32-bit inputs, same-low/different-high pairs, signed boundaries,
distinct live neighbors and selected values from register and
stack calls in both directions. A valid signed-to-unsigned producer
edit maintains the declared signature but changes widening at
`-1`; the independent behavior check and targeted opcode check
both reject the old expectation. The same driver checks only the
dependent object and final link rebuild after a header edit.

Native CLI and the actual Chrome Worker emit identical ELF objects.
Decoded target instructions include `48 8b 85 10 00 00 00`
for the full first stack argument, `48 63 85 fc ff ff ff` for
the fused signed local load, `8b 85 f8 ff ff ff` for projection
of a long at `rbp-8`, and `48 89 02` for a wide assignment.
These are target instructions, not Wasm code or browser-machine
instructions. In the actual Clang/lld 19.1.7 Wasm compiler, the
`frame_load` block at 0xb493–0xb4c1 stores the 0x48 prefix only
for full-width or sign-extending loads, and 0xb528–0xb531 selects
0x63 or 0x8b and writes that opcode. The native compiler's BSS is
unchanged; its executable is 4,160 bytes larger and the Wasm
module is 1,493 bytes larger. These are artifact sizes, not memory
traffic or timing. The generated instructions attain only the
stated transfer/slot boundary,
not the total function floor: the incumbent private frame, outgoing
staging, prologue/epilogue and repeated expressions still cost
instructions. No whole-compiler or elapsed lower bound is claimed.

### LP64 comparisons

**Observation.** For `< <= > >= == !=`, two ordinary scalar
operands must retain their side effects, be compared in the
common type required by C11 §6.3.1.8, and produce an `int` equal
to zero or one. All operands are already at least `int` rank,
so integer promotions change neither. At equal rank any unsigned
operand makes the pair unsigned. At different ranks, signed long
can represent every dword value, while unsigned long already
outranks both dword types. Thus the wider type wins at different
ranks. For the tags `int=0, unsigned int=1, long=2, unsigned long=3`
these cases substitute to:

```text
common(a,b) = (a | b)    if (a >> 1) = (b >> 1)
              max(a,b)   otherwise
```

Applying unsignedness without checking rank would make the signed
long value `-1` compare greater than `UINT_MAX`, where it is actually
less. In the same 64-bit rank, signed `-1` versus unsigned `1`
does require unsigned comparison and is not less. Testing only the
low words cannot distinguish `0` from `0x1_00000000`. The three
distinguishing requirements are independent.

**Construction.** The comparison uses the existing transport
for each operand once at the required type. Given two independently
variable values in RCX and RAX and no prior relation in flags, work
that ignores either value cannot distinguish all pairs. One full
`REX.W CMP rcx,rax` produces the necessary flags: ZF tests
equality, CF gives unsigned less, and `SF xor OF` gives signed
less. Remaining relations follow from these predicates and their
negations. The shared SETcc and MOVZX materialize an ordinary
dword result. For both operands dwords there is no REX.W or
conversion. This is a lower bound on the condition-establishing
operation at the two-register/flags boundary, not on complete
Boolean materialization, stack work, or a whole routine.

**Replay.** The signed comparisons `i > 0` and `i > 8` and the
full-width unsigned inequality reflect real use in `toolchain/word.h`,
not compilation of the header's pointer bodies. A range-based
oracle, pinned GCC 16.2 and each Cozaic entry check 4,704 predicate
results across all 16 ordered type pairs. Decoded ELF contains
72 qword and 24 dword matrix CMPs with the expected signed and
unsigned conditions and an established EAX result. The three
distinguishing functions each use `48 39 c1` for the comparison,
then `0f 9c c0` (signed less), `0f 92 c0` (unsigned less), or
`0f 95 c0` (not equal), followed by `0f b6 c0`. Three
same-signature, valid source edits change separately the rank,
comparison sign and high half; the driver catches each with a
distinct result. Two external producer calls are each evaluated
once per comparison. Make 4.4.1 rebuilds only the dependent
object and link after the header edit. The original dword-only
comparison object and prior transport object are byte-identical.
Native and Chrome Worker output is identical, not a claim about
browser JIT instructions or elapsed performance.

### LP64 truth and short circuit

**Observation.** Truth is `t(x) = [x != 0]` in the operand's own
scalar type. There is no usual arithmetic conversion between
logical operands. For each bit `j` of a long, inputs `0` and
`2^j` require different answers (the sign-bit pattern is negative
for signed long). Testing only EAX therefore fails on a real long
whose only nonzero bits are in the high half. Given the already
produced value in RAX and no pre-established flags, a test must
depend on those bits; one `TEST rax,rax` establishes the exact ZF
without writing the value. The same helper uses `TEST eax,eax`
for an existing dword. A branch can consume ZF; a demanded `!`
or logical result is a canonical zero/one `int`.

**Conditional acquisition.** If the left side is false for
`&&` or true for `||`, substituting its truth determines the
result before observing the right side. The abstract execution
must have no right-side effects on that path. Otherwise two
possible right-side values distinguish the result, and externally
observable right-side evaluation must occur once after the left.
The existing conditional jump skips the right-call relocation
and Boolean producer on the short path. On the live path it
evaluates that expression once and tests its own width. Similarly
only a selected arm of a dword-result conditional expression
executes. There is no requirement to add a long result type to
that expression. A `void` routine can branch or return early;
`void` is still not admitted as a logical operand.

**Replay and scope.** The bounded fixture uses the `while (!z)`
and direct `if(c)` shapes of `toolchain/word.h`, not its pointer
operations. A separate pinned GCC-built driver verifies zero,
high-half-only and negative long inputs, 36 logical cases with
exact left/right call effects, loop termination, void branches
and one selected conditional arm. Two independent valid-source
edits replace a full observation with a dword one or evaluate
the right side unconditionally; the driver catches both. The
current fixture decodes sixteen qword and three dword TESTs.
In each of four logical routines the decoded JE/JNE target
crosses the actual right-call relocation. The native CLI and
actual Chrome Worker emit identical bytes. Make rebuilds the
dependent object and link after the one-header edit; a standalone
dword-only control object is byte-identical to its predecessor.

**Branch-only negation.** A statement root `if (!x)`,
`while (!x)` or `for (; !x; ...)` needs only the edge.
The old path produced a Boolean and branched on `(!x)==0`.
Substituting `!x = [x==0]` gives the same edge as `x!=0`.
The subject is still evaluated once at the same expression depth,
before the branch, and neither successor observes the discarded
temporary Boolean or the old flags. Thus a full test and reversed
condition use `48 85 c0 0f 85`, instead of
`48 85 c0 0f 94 c0 0f b6 c0 85 c0 0f 84`.
The three removed instructions and eight target bytes per
affected routine are checked against the same source compiled
by the immediate unfused predecessor. Every other function body
is identical, including `return !x;` where the Boolean is observed.
The fused if condition evaluates a separately compiled effectful
producer exactly once for zero, positive high-only and negative
high-only values. A valid same-signature source change that
reverses the condition is caught by the driver and decodes the
opposite branch. Dword tests and nonstatement Boolean consumers
are unchanged. In the tested build the compiler's native text
grows by 136 bytes and its Wasm module by 151 bytes, with unchanged
native BSS. This is a local target observation/evaluation bound, not
a minimum for arbitrary condition code or wall time.

### LP64 bitwise values

**Observation.** For `& | ^`, C11 uses the usual arithmetic
conversions for the four admitted scalar types. Substituting the
same range/rank argument as for comparisons gives the exact
common type. This time the result has that type, not `int`.
Operands of unary `~` are already at least `int`, so promotion
does not change their type. The target is the pinned GCC
two's-complement profile. For width `w`, each result bit at
`j < w` is the corresponding Boolean function of the converted
bit(s) at `j`. No limbs, overflow intermediate or extra pass
are needed.

For AND, fixing the other bit to one distinguishes the two
possible input bits; for OR and XOR, fixing it to zero does.
Complement always distinguishes them. In particular independent
high-only values distinguish the full-width result from any
dword lowering. Common-type signedness is also observable with
identical bit patterns: `(-0x100000000L | 1U) < 0` is true, whereas
the same right value typed `unsigned long` makes it false.
The existing transfer helper evaluates each dynamic operand
once and applies its type conversion. Given converted RAX and
RCX, one full-width AND/OR/XOR (or NOT of RAX alone) attains
the necessary target word operation. The shared prefix writer
emits `48 21 c8`, `48 09 c8`, `48 31 c8` or `48 f7 d0`;
the dword instructions do not acquire a prefix. This is a
register-operation bound, not a bound on the rest of evaluation
or a portable signed-representation promise.

**Replay.** The `x & ~high` and the mask tail of `zeros` in
the pinned `toolchain/word.h` use these operations with dynamic
values. Its addition is performed only by the external
reference driver when preparing an input. Wide literals,
shifts and compound assignments are not part of this change.
The range model and GCC 16.2 agree with native and actual
Chrome Worker on 2,380 typed value observations across all
ordered type pairings and four unary types. ELF decoding checks
38 qword and 14 dword operations and the two signedness-sensitive
comparison consumers. Three valid same-signature edits
distinctly change rank, resulting comparison sign and a
high-half value. A separate effectful fixture observes each
operand once. Make 4.4.1 recompiles only the dependent object and
link after a header edit. Prior long transport/comparison/truth
objects and the separate dword-only fixture are byte-identical.
No JIT, whole-routine or wall-time result is inferred.

### LP64 additive values

**Scope and semantics.** The same usual arithmetic conversions
select the result type for binary `+` and `-`. At result width
`w`, unsigned results are `(a ± b) mod 2^w`. For signed results
the mathematical value must be in `[-2^(w-1), 2^(w-1)-1]`.
On the pinned two's-complement target the low `w` result bits
encode the mathematical value exactly in that defined domain.
This makes no claim about a signed overflow evaluation,
including any particular diagnostic, trap or wrap. It also
does not change the separate preprocessing expression rules.

**Necessity and placement.** Substituting zero for the other
operand shows that retaining only the low halves cannot
implement the full operation. Even where both inputs are
dwords in magnitude, `0xffffffff + 1` on long operands must
produce a high bit. A borrow from `0x100000000 - 1`
likewise affects the whole output word. The present emitter
evaluates each converted operand once in its existing order.
With left and right in RCX and RAX, one `ADD rax,rcx`
(`48 01 c8`) supplies the exact additive result.

For subtraction the left value is already in an owned
top-of-stack temporary and the right is in RAX after its
temporary frame has been released. Substitute
`[rsp] ← [rsp] - rax; rax ← pop([rsp])` for the separately
popped left, register subtraction and result copy.
The observed instruction bytes are `48 29 04 24 58`: one
full-width arithmetic operation followed by the required
pop in the incumbent staging. This does introduce one private
slot write; the slot has no source-level alias or observer.
It proves the arithmetic transfer at that boundary, not that
this allocation is globally optimal or faster than a different
register/stack arrangement.

**Replay.** With a dynamic `low7` argument the full value
expression of `word.h`'s `zeros` is admitted. The signed
`i-8` window of the same header uses a separate ordinary
statement guard, not a newly admitted wide conditional result.
GCC 16.2, the defined-domain mathematical model and both
Cozaic entries agree on 1,487 evaluations across all 16
type pairings. The model excludes all 81 signed-overflow
cases before executing either binary. A nested right-hand
call and addition preserve the old left spill and evaluate
each producer once. ELF decode checks 24 qword and eight
dword add/subtract operations. Valid same-signature
counterexamples independently change carry width, subtraction
order and the common-type sign. The native and actual Chrome
artifacts match; Make 4.4.1 rebuilds only the dependent object
and final link. Dword, bitwise, transport, comparison and
truth artifacts retain their bytes. Unary long negation, wide
compound assignments, literals, division and new address
semantics stay out. No elapsed result is inferred.

### LP64 shifts

**Scope and result.** Both operands undergo integer promotion
independently. In the admitted `int`, `unsigned int`, `long`,
and `unsigned long` domain no operand is below `int` rank.
The result type is the promoted left type, irrespective of the
right type. With left width `w`, the defined count satisfies
`0 <= k < w`. Unsigned left shift multiplies by `2^k`
modulo `2^w`. Signed left shift additionally requires a
nonnegative left value and a representable mathematical product.
For right shift, unsigned and nonnegative signed values use the
ordinary quotient; negative signed values follow the pinned
GCC x86-64 arithmetic shift. The compiler does not promise
behavior for an invalid dynamic count or signed-left overflow.
The preprocessor's separate conditional arithmetic is unchanged.

**Register operation.** For an unsigned input equal to one, each
defined count produces its own bit position. This requires five
count bits at width 32 and six at width 64; `k=32` is a live
discriminator for a long and is not a dword test case. A
high-half-only left value distinguishes full from dword
operation, and a negative signed right-shift subject distinguishes
`SAR` from `SHR`. Evaluating the independent count still occurs
once with all its source effects; no further widening of the
resulting count is necessary. With the existing register placement,
the exchange at left width puts the value in EAX/RAX and the
defined count in CL. For wide values `48 91 48 d3` plus the
ModR/M byte emits one exchange and one `SHL`/`SHR`/`SAR`.
For dwords the prefix-free sequence is unchanged, even if a
defined count is supplied by a long. The hardware mask is exact
on the stated domain, not a definition of invalid C shifts. This
is a shifted-word observation bound, not whole-function optimality.

**Replay.** The mask tail from `word.h`'s `lower8` and
the expression from `you/src/zoxide.c`'s `rotl` run as ordinary
value-only functions. The rotate fixture uses representative
counts in 1 through 63, not a modulo-count promise. GCC 16.2, the model and the two
Cozaic entries agree on 1,184 defined evaluations across 16
type pairings; 640 invalid-count and 192 invalid signed-left
cases are excluded before a function call. Decoding checks sixteen
qword and sixteen dword operations, and one independent effectful
operand fixture evaluates value and count exactly once. Three
same-signature valid edits distinguish the sixth count bit, the
signed right-fill behavior and the rank of a dword subject with
a long count. Native/actual Chrome objects match, Make rebuilds
only the dependent object and link, and old dword and LP64
receipts retain their bytes. Long literals, compound shifts,
division and new address semantics remain out. No time claim is made.

**Known-count substitution.** The wide result can remain in RAX
when the count is already a pure AST integer leaf `k` with
`0 <= k < 64`. Parens and unary plus on a leaf need no
evaluation; a variable, cast or arithmetic expression is not
made constant here. From the same evaluated left value `x`,
the former suffix was
`push rax; mov eax,k; pop rcx; xchg rax,rcx; shift rax,cl`.
Substituting its intermediate
states gives `RAX = x` and `CL & 63 = k` immediately before
the shift. RCX and the private temporary are not observed by
any C continuation. Both paths evaluate the left producer
once with the same incoming stack and leave the stack depth
unchanged. The opcode group still observes left signedness.
The immediate form uses the same effective count and defined
flag behavior; zero writes neither the value nor flags.

On this fixed-RAX suffix, zero instructions suffice for the
identity. For a nonidentity transfer a distinguishing input
requires at least one value-changing instruction; the immediate
or implicit-one shift attains that bound. For example, left at
`x = 1` wherever representable, unsigned right at `x = 1UL << k`, and
signed right at `x = -2` distinguish the result from the input.
Signed left at `k = 63` is defined only for zero, so the bound
is not a C-domain optimality claim for that case; the emitter
uses the same exact hardware transfer there. Invalid counts are
outside the substitution, including values that hardware would
mask to an in-range count. This is not constant folding or an
all-context minimum over allocations, byte encodings or wall time.

The observed suffix changes from five instructions / twelve
bytes to zero / zero for `k = 0`, one / three (`48 d1 /n`)
for `k = 1`, and one / four (`48 c1 /n imm8`) otherwise.
In the real `word.h` mask tail, the last case is
`48 c1 e8 02` (`shr rax,2`). The dynamic register-count
and dword forms are byte-identical on the unchanged inputs.
The replay checks all 256 constant suffixes and 1,755 defined
values against GCC 16.2 and the independent integer model. A
zero-count external call still evaluates once. The exact
pre-substitution compiler can be supplied to `lp64-shift.py`
as `--immediate-baseline` to replay the old encodings and compare
the complete dword and dynamic-only objects.

### LP64 multiplication

**Convert before multiplying.** Each operand is already at least
`int` rank. At equal rank a single unsigned type makes the result
unsigned. At different ranks signed long can hold every unsigned
dword, so the higher-rank type is the common type. Widening an
`int` sign-extends, even when the target is unsigned long;
widening `unsigned int` zero-extends. The product is still of that
common type and can be observed by a subsequent signed or unsigned
comparison. No new type or conversion path is involved.

**One low-product step.** Write the converted words as `U,V` and
`B = 2^64`. Interpreting either as signed changes it to `U-aB`
or `V-bB` for an appropriate `a,b` in `{0,1}`. Expanding the
product leaves `UV - B(aV+bU) + abB^2`, congruent to `UV`
modulo `B`. Thus the two-operand `IMUL` encoding supplies exactly
the signed representable result or the unsigned reduced result.
Signed overflow is outside the C contract; the tests omit all
such calls rather than assert wrapping for them.

After the existing once-only evaluations and conversions, the
left operand is in RCX and the right in RAX. A result that differs
from either resident word (for example `3*4`) needs at least one
result-changing instruction. Commutativity permits using RAX as
the two-operand destination; `48 0f af c1` attains that one-step
bound without exposing a high product or flags. A high input
multiplied by three detects an input truncation; two inputs equal
to 65536 require a high result even though both values fit in a
dword. The unchanged dword encoding is `0f af c1`. This is a
register-transfer proof, not an optimal operand schedule, compiler
size limit or elapsed-time claim.

**Replay.** Lift only `high` and `ONES` into parameters of
`lower8` and retain the whole arithmetic body from `word.h`;
the raw `ull` macro and its `u64` replacement have the same
unsigned width on pinned LP64, and both resulting sums are stored
in `u64`. The independent driver compares the extracted body
with the unchanged header under pinned GCC and a bytewise ASCII
calculation on 256 words that cover all byte values in every lane.
This does not compile the unchanged header with Cozaic. The type
matrix checks 714 defined values across 16 operand pairings and
four legal mutations independently exercise input width, product
width, extension, and rank. Make rebuilds only the dependent
object and link; the native and Chrome Worker objects match.
Each effectful operand is called once. Dword-only code is
byte-identical to the original compiler's output.
This multiplication slice did not add division, remainder, compound
assignment, or wide literals.

### LP64 quotient and remainder

**Typed inputs and defined domain.** The usual conversions give the
same common type as multiplication, retaining signed long when mixed
with unsigned int. Convert *each* operand before dividing; reducing a
signed quotient modulo the word would not implement unsigned division.
For nonzero divisor `d`, take `q = trunc(n/d)` with exact integers and
`r = n - q*d`. Then `abs(r) < abs(d)`, and a nonzero signed remainder
has the dividend's sign. Signed minimum with divisor `-1` is excluded
for both operators: the quotient is not representable, even though a
standalone calculation of `r` would give zero. Tests never call an
excluded pair at either width. No new run-time undefined-input check
or division strength reduction is introduced.

**One divide in the existing register placement.** After the two
ordinary once-only evaluations, the dividend is in RCX and the divisor
in RAX. `48 91` exchanges them without an additional spill.
Let `B = 2^64` and let `U` be the dividend's word. Unsigned
division needs RDX equal to zero; `31 d2` makes it zero through
the dword write, so the concatenation is `0*B + U`. Signed
division uses `48 99` (CQO): the high word is zero when `U` denotes
a nonnegative signed integer, or `B-1` otherwise. In the latter
case the signed 128-bit value is `(B-1)*B + U - B^2 = U - B`,
the original dividend. Leaving a stale unsigned high word of one
would turn `7` into `B+7`; using zero instead of a signed extension
would turn `-7` into `B-7`. Either gives the wrong quotient with
divisor three. `48 f7 f1` (DIV RCX) or `48 f7 f9` (IDIV RCX)
gives the required quotient in RAX and remainder in RDX. `%`
copies the latter to RAX with `48 89 d0`.
Any pending assignment owns its address on the separate temporary
stack, not in RDX across these instructions.

After this fixed placement, exchanging the roles, making the 128-bit
dividend and performing the divide are the three steps of this
DIV/IDIV lowering. A high dividend such as `(3UL << 32) + 7`
with divisor `3` distinguishes a dword projection, and divisor
`(1UL << 32) + 1` with dividend `(2UL << 32) + 5`
distinguishes narrowing the divisor. `-7 / 3` and `-7 % 3` check
truncation and signed remainder; `unsigned int` divisors of
negative `long` values additionally check the common type.
The observed target suffix is three instructions / seven bytes for
quotient, or four / ten for remainder, not a minimum over word
placements, library algorithms, multiple expressions or elapsed
time. The previously admitted dword bytes remain unchanged.

**Ordinary payloads.** The arithmetic expressions `rank * keep /
total` from `you/src/zoxide.c` and `i % n` from
`you/src/rg/wide.h` use dynamic quantities. The latter projects to
`u32` with a nonzero `u32` divisor, so implicit return narrowing has
the same value as the source cast. The replay checks extracted
arithmetic only, not either complete program, storage or system calls.
It checks 1,338 defined quotient/remainder values across 16 type
pairings, plus five rank-scaling and twenty turn cases. It excludes
112 zero-divisor pairs and three signed-overflow pairs before either
oracle or candidate receives them. Four legal mutations distinguish
the dividend, divisor, widening and common-type signedness. The
separate lvalue fixture checks both operand effects exactly once.
Pinned GCC, Make, native and actual Chrome Worker replay agree.
Long compound assignments, explicit casts, and wide literals remain
separate.

### Explicit long suffix on a dword-valued literal

**Token split.** Admit a decimal, octal, or hexadecimal numeral whose
nonnegative value `v` fits in `UINT32_MAX`, followed by exactly one
`L` or `l`. An optional single `U` or `u` can precede or follow
it. In LP64 every value in this range fits signed long, so the
type is `long` without explicit `U`, otherwise `unsigned long`.
In particular, `0xffffffffL` is still signed long even though
`0xffffffff` is unsigned int in the same target. This is not a
width inference for unsuffixed literals, a new preprocessing macro
rule, or a representation for larger magnitudes and `LL`.
Enumerators, fixed array extents and scalar global definitions keep
their existing literal corridor. A leading sign is analyzed by the
separate unary grammar, not stored as part of a literal.

For each base the previously checked digit scan already constructs
`v` and identifies the first following byte. Substituting that
lookahead into the suffix decoder observes one successor byte per
consumed suffix letter, including the necessary ending boundary.
It does not redo the digit scan or remove the legacy decimal
scanner/caller lookahead reacquisition. Replacing `L` by `U`,
adding an explicit `U`, or appending a second `L` can change the
program even for unchanged digits. Stopping before the distinguishing
suffix byte or its boundary would conflate these cases. The existing `U32` field
already holds all possible payloads; two new type tags in the same
`U16` kind field preserve the 12-byte token record. No per-token
enlargement, side table or re-decoding is needed for this domain.

**Value versus type.** A bounded literal, signed or unsigned, is
nonnegative, so its 64-bit carrier is exactly `zero_extend_32(v)`.
The existing `b8 imm32` writes EAX and establishes that full
RAX value on x86-64 in one instruction. Narrowing a constant
after this write does not require a second dword projection.
Under arbitrary incoming RAX, a different literal result requires
at least one value-establishing action; this one instruction attains
that bound at the existing register boundary, not a universal byte
minimum. The result type still controls the *next* operation:
`1L << 32` is a full-width shift; `~0xffffffffL` is negative
and `~0xffffffffUL` is not.

The scalar alignment expression `(n + 7) & ~7ul` from
`you/src/rg/ignore.h` and allocation-size arithmetic
`512 + (4ul << p2) * max` from `you/src/re/dfa.h` exercise
that actual difference. They do not bring the surrounding memory
or I/O paths into the subset. Old dword-only and LP64 artifacts
retain their bytes. GCC checks the nominal types of all thirty
base/case/order spellings; independent values and native/Chrome
objects exercise sixty value/type cases, nine alignment cases,
and twenty-eight allocation arithmetic cases. The Make edge, two
legal width/rank mutations and eighteen atomic refusals are replayed.

### LP64 unary plus and minus

**Promotion and category.** `int`, `unsigned int`, `long` and
`unsigned long` are already promoted in the scalar subset.
Neither unary sign changes type. Unary plus is identity on the
evaluated word, not a writable lvalue. Its just-parsed root has
not been attached to another expression. On a writable carrier
the existing unused operator field can record `+` without a
new node or change to the carrier kind. The writability predicate
therefore refuses the result while the emitter sees the original
value producer: no second load, call, or representation. Ordinary
parentheses alone still preserve writability. This also retains
the old constant-count shift and folded local-load carriers.

**Register suffix.** With the evaluated word in EAX or RAX,
identity needs zero instructions; the existing value is the result.
Negation is `0-U mod 2^w`, where `U` is the operand's bit
pattern. In unsigned C this is the specified result. In signed
C, replacing a negative `U` by `U-2^w` changes the mathematical
negative by a multiple of `2^w`, leaving the same output bits
when representable. The signed minimum has no representable
negative and is not executed by the replay. A general in-register
operand equal to one distinguishes minus from identity and forces
a result-changing instruction; `48 f7 d8` (NEG RAX) attains one.
The dword form stays `f7 d8`. This count starts after evaluation,
does not charge or optimize a literal's materialization, and is
not a function-wide or elapsed-time bound.

The replay uses the scalar `-e` in `you/src/rg/options.h` both
for its signed value and for the unsigned magnitude (implicit
return conversion, not a new cast). It does not implement the
surrounding switch, formatting, or I/O. The suffix examples
`-1L` and `-1UL` illustrate why the same negation bits may produce
different later comparisons. Prior valid dword encodings stay
unchanged. The only writability correction is rejection of
previously misadmitted unary-plus targets.

Thirty plus and twenty-eight defined minus values replay across
the four scalar types, plus seven signed and unsigned
error-magnitude inputs. The signed minima are used for identity,
not negated. The plus function bodies and three transparent
projection/shift/call examples are byte-identical to independently
compiled expressions without the unary plus. Width and rank
mutations separately fail. The unchanged dword object,
ten atomic refusals, Make header edit, and native/actual Chrome
ELF parity guard this scope.

## Borrowed wide hexadecimal spelling in source object macros

The complete unmodified toolchain/word.h preprocessing workload previously
stopped at the definition of ONES. Admit a source-only spelling consisting
of 0x or 0X, 1–16 hexadecimal digits, and U with same-case LL/ll in either
order. This is a bounded single-integer pp-token corridor, not the full
pp-number grammar, an ordinary C type, or an extension of -D or grouped
replacement syntax. Use one digit walk and the common integer-suffix
spelling reader; the existing pp-number-tail rule still rejects a following
identifier/digit/dot or a sign that continues a pp-number. Invalid input
and subsequent definition trivia use the incumbent order and origins.

**Definition boundary.** In a fresh lexical validation with no cached
facts about unknown spelling bytes, changing one such byte to a character
outside its accepted position (or the boundary to a continuing character)
can flip admission. At most w relevant byte observations per probe implies
at least ceil(k/w) probes in that worst case for k unknown relevant bytes.
The scanner crosses the input once, with a finite suffix and a bounded
final lookahead: at most 21 bytes of new spelling and one byte to
distinguish its boundary. This is not an exact lower bound on every
source load, the preceding raw input validation, ISA instructions, or
wall time.

The source cursor and spelling length describe a contiguous slice within
this defining file, with frame end checked before each lookahead. A macro
table record already stores a tagged length. Borrow its start as a raw
arena offset, rather than staging the spelling or decoding an integer.
The accepted projection therefore requires zero intermediate payload
bytes copied at the definition. Only source-file definitions get this
flag: pp_begin resets the live table before reusing the raw arena, and
the transient -D normalization array still uses owned compact bytes.
The macro-table record size is unchanged. The linked native and Wasm
definition branch stores the offset and skips the ordinary copy loop;
the lookup reconstructs raw + offset with no reparsing. Equal
redefinition compares the exact spelling before charging a live slot.
The representation is independent of the table index, including slot
compaction after #undef.

**Observation boundary.** Ordinary substitution and function-argument
rescan consume the same spelling and length, without changing use-site
origin or raw #/##. Aliases resolve through the existing terminal
path. If a consumer interprets the token in #if, the existing intmax/
uintmax parser still does that work; no typed numeric value is stored.
The ordinary C lexer and its support boundary are unchanged. When
materializing the result, the prior stable dense input view makes the
new expanded bytes observable; the existing one-span copy publishes them.
None of this proves a need for new output copies or a speedup per request.

**Replay.** Use test/preprocess/word-preprocess.py with built incumbent and
candidate CLIs, pinned GCC root and Clang tokenizer, then pass its result
directory as WORD_PREPROCESS_ARTIFACTS to test/browser/chrome-compile-pipeline.cjs.
The quoted wrapper and existing stdin mode compare all 874 tokens,
including five original 21-byte ONES spellings, with pinned GCC 16.2.
A named .h operand is not added to the CLI. Replay the physical EOF
sentinel, nested sibling/redefinition/capacity, raw vs forwarded
stringification/paste, high-bit conditional, dense fit and reject,
unchanged ordinary type failure, and same-size header edit/removal while
the Worker retains the earlier owned result. Full header preprocessing
does not imply full header compilation.

## Join one isolated logical operator in a continued condition

**Contract.** After a contiguous source `#if` or `#elif` head,
exactly one backslash-LF or backslash-CRLF may divide the bytes of an
isolated raw `&&` or `||` in normal source context. Disjoint pairs
in one expression are permitted. A run of three or more matching
survivors does not become an admitted pair, even across successive
cuts. A cut inside a comment or quote, a macro-origin token, a
different operator or identifier, an ordinary source line or another
directive does not use the new corridor. Prior retained-whitespace
cuts keep their meaning; the new pair is a token, not a whitespace
or an alias expansion.

**Substitution.** At physical offset `a`, the leading byte `c`
and a cut of size `q` (2 or 3) are followed by the same `c`.
The phase-2 projection removes exactly those `q` bytes. With no
matching surviving neighbor outside the pair, maximal munch yields
the old logical-AND or logical-OR token. Keep its origin `a` and
replace the old token-end addition by `(a + 1 + q) + 1`. The
conditional evaluator consequently receives the same kind and retains
its old type, binding, branching and checking-only RHS behavior.
It never materializes the two-byte spelling. Later diagnostics still
use their own physical cursors, including the original LF or CRLF.

**Ingress proof.** Framing can only nominate a raw twin. Before
any include request, the existing inactive quote/comment traversal
must consume it as a single pair in normal context. That traversal
consumes existing contiguous pairs first. If an earlier admitted
cut is a gap, its surviving whitespace separates this pair's logical
left neighbor. If it belonged to another joined pair, the traversal
already consumed its right byte; the previous pair's right-neighbor
check would reject any adjacent same leader through further deleted
cuts. A prior unrelated unsupported cut stops the proof. Thus the
direct physical left-byte check cannot hide an earlier matching
logical neighbor. On the right, skip consecutive exact cuts for the
neighbor proof only. Stop at the first survivor, an unspliced
newline or the defining file's extent, even when framing has
stopped at a later inadmissible cut. The token's end itself does
not move past the right byte. This distinguishes `&&` that
ends before a subsequent disallowed cut from a logical triple whose
first cut is the refusal. An unconsumed raw twin, including one
under an escaped quote or either comment kind, reports its own
backslash before a later invalid cut or include. Neither preflight
nor skipped conditionals evaluate operands.

**Scoped work.** In the fresh raw-cursor model, with leading
byte and backslash already held, changing either the unread newline
delimiter or right-hand survivor can flip the token's eligibility.
Changing an unread neighbor to the same leader can turn it into the
excluded run. Thus exact admission needs those observations unless
an earlier stage supplies them. A scalar branch checks the remaining
one LF byte or two CR/LF bytes, the second operator byte, and the two
applicable outside neighbors; only a run of further backslash
sequences extends the neighbor lookahead. Each such step advances
to the next physical cut end. Payload staging needs zero writes and
the cursor construction attains zero; only existing token/cursor and
output state is written. This does not give a whole-preprocessor
pass lower bound, nor assert that all current preflight byte reads
or processor instructions are indispensable.

The linked GCC 14.2 native scanner tests the cut delimiter at
0x9edc/0x9efb, the survivor at 0x9f13, previous byte at 0x9f27
and right-neighbor loop at 0x9f40. It commits the physical cursor
and existing token at 0x9f72/0x9f7b without staging bytes.
In linked Clang/lld 19.1.7 Wasm the same helper is called by
the inactive walker at 0x161d1 and the condition lexer at 0x187be.
The helper reads physical bytes at 0x19462/0x19498, 0x194c0,
0x194db and 0x19500, returning only the raw end. The scanner
writes the existing enum and cursor at 0x1888e/0x1889b.
No new module memory pages, exports, imports or target features.
The Wasm file grows from 137,373 to 139,075 bytes. These are
linked instructions and layout, not browser JIT instructions or
a wall-time claim.

**Replay.** Use test/preprocess/conditional-joins.py with pinned
GCC 16.2 / Make 4.4.1 and pre-join/candidate CLIs; pass its result
directory as CONDITIONAL_JOIN_ARTIFACTS to test/browser/chrome-compile-pipeline.cjs.
The unchanged pinned linux/libc-compat.h is the same-line twin.
Two inserted cuts produce identical expected preprocessing tokens
in all three profiles and byte-identical Cozaic PP/ELF/dependency
outputs against the matching-ending twin. A same-size operator
edit changes the selected output and only the Make dependent/link.
The selected libevent visibility directive retains its original
spaced cut beside a new joined one; replay the source map for its
chosen payload. Whole unmodified event2/keyvalq_struct.h remains an
unchanged earlier gate. LF/CRLF, logical overlap, hidden contexts,
early and late gap diagnostics, checking-only syntax, physical
origin and held output in the same Worker are checked separately.

## Join fixed formal names with borrowed physical spans

**Boundary.** Any existing fixed parameter position of a continued
function-like source macro can have one exact LF or CRLF cut inside
its identifier. Start with a contiguous directive, macro name and
opening parenthesis. Both name fragments are nonempty: the first
starts an ASCII identifier; the second can start with a digit.
The resulting maximal identifier must be followed by the old comma
or close after accepted signature trivia. If the delimiter lies
past a subsequent unsupported cut, the first name cut has no such
certificate and remains the first failure. A subsequent old
retained-whitespace gap does not prevent the certificate. Independent names may
have their own cuts, up to the old eight fixed names. A second cut
within one identifier is not certified. Body identifiers, macro names,
invocations, literal and number joins are not added. Definition
redefinition still compares the exact raw extent; logically equal
names do not make all physical definitions interchangeable.

**Proof before effects.** Raw framing only nominates a possible
name cut from adjacent bytes. One signature-only reader recognizes
the same parameter positions for active definitions and for this
proof. In proof mode it reads no body, performs no semantic binding,
allocates no plans, and publishes no errors. It records a sorted
stack list of at most eight certified slash offsets. The existing
inactive quote/comment walk matches these offsets once in order.
Its old hidden comment/quote checks take priority at their physical
slashes; an unapproved possible name cut still fails before an
include request. The framing stop on other unsupported cuts remains
authoritative after any earlier hidden or unapproved cut. No complete
second preprocessing pass and no new work on noncandidate frames
to classify their signatures. Duplicate/reserved-name checks still
belong to active parsing; a skipped definition does not bind or
reserve anything.

**Substitution and ownership.** At physical coordinates a < b < c < d,
the two surviving ranges are [a,b) and [c,d) in the same raw file,
and the cut [b,c) has width 2 or 3. A cursor that continues at d and
carries the original origin a has the same grammatical effect as
lexing their concatenation. For length n, equal split/contiguous
spellings must match both ordered slices of that length. For two
split spellings with head lengths h and k, take i=min(h,k) and
j=max(h,k). Equal length plus equality on the disjoint intervals
[0,i), [i,j), [j,n) is exactly whole-name equality. This covers
duplicate detection when the cuts appear at different places.
The ordinary body-token matcher uses the contiguous counterpart
directly. Reserved-name spellings use the same comparisons and
canonical reserved strings. Only existing parameter indices are
committed to plan records. Neither signature descriptors nor
untruthful contiguous pointers escape. The old invocation origin,
argument rules, stringification, token paste and plan limits hold.

In a fresh stage without retained lexical facts, an unread relevant
name/delimiter byte can distinguish an admitted split from a
different logical name or a wrong boundary. At most w relevant
bytes per probe requires at least ceil(k/w) probes for k unknown
relevant bytes in a worst case. Exact comparison of two held ranges
needs zero spelling stores, which this scheme attains. The bounded
certificates and active descriptors are metadata, not normalization.
Some raw bytes are re-observed between the preflight and active
signature phases; there is no claim this is an all-stage lower
bound or that adding durable remembered facts would have no cost.

GCC 14.2 native calls the same linked signature reader (0xc720)
from proof at 0xf949 and active definition at 0xfa23. It checks
the slash/newline at 0xc963, 0xc97d and 0xc9a1, and the bounded
right identifier at 0xc9c3/0xc9f9. Clang/lld 19.1.7 Wasm uses the
same reader from 0x19f51 and 0x1ae36, with the corresponding
bounded byte reads at 0x1a14a/0x1a17e/0x1a1b7 and
0x1a1e5/0x1a224, cursor store at 0x1a25e, and a certificate
offset store at 0x1a71c. Neither path writes a joined spelling.
The native plan table is still 262,144 bytes; the Wasm plan stride
is still 12 bytes. Wasm's active definition frame grows from
112 to 192 bytes (including local descriptor and call layout),
and the module from 139,075 to 141,191 bytes, with unchanged
61 initial pages, 20 exports, zero imports and the same features.
This is linked bytecode and layout, not a browser-JIT or wall bound.

**Replay.** Pass the pre-formals compiler to test/preprocess/macro-splices.py
using --formal-baseline and supply its formal-joins directory as
FORMAL_JOIN_ARTIFACTS in the existing Chrome test. Strict pinned
GCC 16.2/Make 4.4.1 match the original untouched libevent
keyvalq_struct.h (45 tokens) and derivatives splitting first,
later, or both formal names in its existing macros. The original
location 59:2 remains unchanged; inserting a physical cut before
that invocation moves the same generated token's source to 60:2.
Neither a compiled structure ABI claim nor arbitrary template
joins follow. LF/CRLF, all eight positions, duplicate and
reserved names, distinct split extents, hidden/earliest gaps,
fixed/body/total template capacities and held native/Worker
artifacts are replayed separately. A same-size split header edit
rebinds the ordinary scalar fixture from argument 3 to object 7,
changes exactly the dependent object and link, and preserves its
old owned outputs across edited/rejected/restored Worker requests.

## Join a fixed reference without making a new body spelling

**Boundary.** In an otherwise admitted function-macro replacement
list, exactly one LF or CRLF cut can connect two nonempty pieces of
an existing fixed parameter's identifier. Use the raw name before
expansion, not an object macro or an alias that later spells the
parameter. Independent references may have their own cuts.
The older signature, literal, number, free identifier, invocation
and variadic special-token contracts do not broaden. The former
body-reference refusal witnesses move from the declaration suite
to this suite, while the adjacent free-member examples remain
refused.

**Preflight.** Raw neighbors can nominate a candidate, not a token.
One bounded atom primitive gives the same maximal raw identifier,
pp-number, quote-prefix and punctuator extents (including digraphs)
to the original token reader and the candidate region of the
existing inactive context walk. An exact backslash in a quoted
token or comment is still handled by the old hidden-cut checks.
The shared signature reader gives a temporary view of at most
eight fixed names and the established declaration-cut offsets.
It certifies body positions only after a structural close.
There are no macro expansions, semantic parameter diagnostics,
template writes, or I/O in this phase. The existing monotone
walk uses atom extents only from that body start through the
last possible name cut, not a second pass or a list of body
certificates. Declaration-only and noncandidate frames do not
walk their bodies a second time.

The prefix of a number is not a separate name: both 0xE+ty and
.0e+ty reach the cut as pp-numbers, where 0xA+ty exposes an
identifier. Joining u and 8 directly before a double quote
would instead make a literal prefix; it is not certified as
the parameter u8. An adjacent raw literal backslash is not
proof of a separator, since it can introduce a universal
character name on either side. Reject that adjacency at the
cut without decoding it. A following exact cut is allowed as
a boundary only if the old retained horizontal gap proves it;
do not look beyond a stopped frame or certify a multi-cut name.
Earlier unsupported cuts prevent a surviving backslash crossing
the left boundary; any earlier accepted gap retains separation.
Spaced old spellings elsewhere keep their exact prior behavior,
not a new Unicode claim. The incumbent whole-file ASCII and
intact-trigraph checks still precede this step; phase-2 adjacency
does not create a phase-1 trigraph.

The walk consumes an eligible cut as part of its actual atom or
diagnoses its physical slash. Therefore a later free name or
hidden cut after a valid reference wins at its own offset, before
any earlier unresolved include. A candidate whose own boundary
lies across a hard cut is itself unproven. Ignored definitions
still validate raw seams, but never execute operator semantics.
Active duplicate/reserved-name/capacity failures and exact raw
redefinition checks remain in the original places.

**Substitution and work.** For [a,b) and [c,d) around the exact
cut [b,c), compare their logical concatenation to the available
fixed names with the existing two-span equality. The partition
at the union of the cut positions covers both split and unsplit
declarations, without copying either spelling. Preserve physical
origin a and the old leading space flag; substitute next = d.
The active body parser and its stringify-operand read use this
same slot check. Only the old parameter index and flags go into
the plan, with null text and zero length. Ordinary substitution
reads the prescanned argument. Stringification via # or %:
reads the raw quote argument, and ## or %:%: reads raw argument
tape edges, including empty operands and the supported chains.
Only the unbound path reads the plan's text or the punctuation
guard inspects a comma; a fixed reference cannot be that case.
No layout, argument mode or expansion-time code path is added.

For a fresh stage with no retained lexical facts, one unknown
relevant name byte can change the fixed slot or eligibility,
and one boundary byte can change atom class. At most w relevant
bytes per probe gives a worst-case lower bound of ceil(k/w)
probes for k such unknown bytes. The construction attains zero
joined spelling stores using borrowed spans and the fixed index.
Metadata, normal output/argument materialization, earlier reads
and wall time are separate. No extra unconditional pass is not
zero work: the active token retrieval has a logical-template
guard even for old tokens, the before-I/O view uses bounded
stack metadata, and candidate regions use the shared extent
checks. Neither instruction count nor elapsed improvement is
claimed for the full compiler or browser JIT.

The linked GCC 14.2 native cut walk calls the slot reader at
0x5b1b and the two template reads at 0x10e80 and 0x10fc6.
The reader tests the left/right boundary at 0x10081 and 0x10112,
calls fixed-name equality at 0x100e1 and stores only the raw
cursor at 0x100f3. The active per-token logical guard is at
0x1045c. Clang/lld 19.1.7 Wasm calls the same slot reader from
0x171a8, 0x1b724 and 0x1b9e1, reads the two outside bytes at
0x1a446/0x1a465 and stores the cursor at 0x1a5d8. Outputs
outside this scoped reader may still write their existing
text and plan metadata. The native plan table is unchanged
at 262,144 bytes and the Wasm plan stride at 12 bytes.

The linked files grow from 163,736 to 168,016 bytes native
and from 141,191 to 143,737 bytes Wasm. Wasm still has 61
initial pages, 20 exports, no imports and unchanged features.
Local Wasm stack reservations are 64 to 208 bytes in pp_feed,
32 to 96 in read_signature, with 192 unchanged in the active
definition and 80 in the new slot reader. Native sub-rsp
reservations (excluding pushes and callees) are 328 unchanged
in the active definition, 168 to 200 in read_signature, and
40 in the new slot reader; pp_feed goes 152 to 56 with a
separate 264-byte check_splices frame. These are linked frame
sizes, not peak stack across the call tree or timing claims.

**Replay.** Use --body-baseline in test/preprocess/macro-splices.py
and BODY_JOIN_ARTIFACTS in the unchanged Worker test. Strict
GCC 16.2 matches all 45 original libevent tokens after inserting
a cut into its bound type reference, alone or with a differently
split declaration. Both physical endings map the generated
member through the same original invocation; an earlier inserted
line only shifts the physical coordinate. The adjacent free
member still rejects. A fixed name type returns its argument
VALUE=41, not the outer type=73 macro. The same-size second-slot
edit changes that scalar value to 7, compiles to the same PP,
ELF and dependency bytes as the old uncut twin, rebuilds only
the dependent/link, and preserves the earlier owned Worker
output on failure and restoration. The case suite exercises
normal/masked definitions, raw #/##, both digraphs, empty and
three-way paste, and before-I/O nonbinding/hidden/adjacency
failures on LF and CRLF. This is not libevent structure codegen
or a general preprocessing token join.

## One explicit user include root

**Contract.** Admit one literal user include directory inside the current
project, on a named root source leaf. No implicit path, special header
name, system classification, macro-expanded include name, or change to
phase-2/3 trivia. For a normalized selected file, reuse the same exact
path identity, immutable raw extent, include/cycle/once rules and
first-discovery dependency order as before. The Worker adapter's Map
is the only browser provider. Neither it nor the native adapter makes
CPP search decisions.

**Necessity.** Let D/H concatenate a directory with the literal relative
header name, or just H for an empty directory. An angle is one
candidate, the configured D/H. A quote orders parent(current)/H before
it, omitting an exactly equal second name. Fix all other sources and the
configured root. Change only whether the first candidate is empty but
present, or absent. The first world sees no definitions from the second
root, the second can; resolution must learn the first candidate's
presence. With that candidate absent, change only whether the second
exists. This requires an observation unless the current request has
already loaded that same identity. A provider fault is neither outcome.
Positive cache entries are knowledge; this does not require redundant
reads of those bytes or a separate stat and open.

**Construction.** Offer one normalized path at a time in the existing
request buffer. An old raw caller can still inspect that key on a
cached hit or count error; forming those bytes is not a provider probe.
The first-miss record borrows the name in the suspended raw input and
pins its include site independently of diagnostic queries. A feed
commits one admitted identity and extent before existing physical
validation; a definite miss commits neither. Never probe after a
winner. At the file limit an uncached first choice is offered only if
its absence could reach a distinct cached second choice. Compare the
possible second key in directory and spelling ranges, without first
writing a speculative name. The owners only observe presence on that
offer; they do not read file bytes or feed a new slot. If neither
route is cached, the old count failure precedes provider I/O. With no
raw-byte capacity but a free file slot, a real empty file can still feed
length zero.

Configuration stages the directory in the vacant ingress pointer
before the root, copies validated bytes once to fixed request metadata,
and appends the separator there. No source is copied by configuration.
A dedicated write pointer could remove this small bounded copy at the
cost of another ABI entry; this is not a universal zero-copy claim. Only
the configuration and explicit miss operations are new. The configured
native provider reports only a descriptor-relative ENOENT without
intervening provider failure. Ordinary feed, stable file checking and
publication checks retain their behavior. The Worker reports only
missing Map entries. Reset clears eligibility and retry before reusing
inputs. This does not add raw memory quota, imports or memory growth.
The observation count and linked instruction shapes make no claim
about wall time.

**Replay.** Run test/preprocess/include-roots.py with the candidate,
native baseline and pinned GCC 16.2 / Make 4.4.1. Pass its directory
as INCLUDE_ROOT_ARTIFACTS to test/browser/chrome-compile-pipeline.cjs. Optional fixture
include-root-trace.c wraps actual open, feed and miss calls. Verify
the unchanged musl features.h, named local shadow, empty versus absent,
nested quote versus angle, and exact file and raw-byte frontiers.
Adding an unlisted previously missing local header alone is not
a Make invalidation event: the next requested compile sees it and changes
its dependency. GCC can print the same canonical path twice through
different requested spellings; this is one path and the same Make
prerequisite set, not exact duplicate text parity. Browser tests keep
an earlier transferred ELF through edits and rejection, exercise the
old unconfigured/raw callers, and retain the unshared memory buffer.
At this stage, neither full stdint.h nor the commented nested include
in limits.h was supported. The next slice only removes the latter
lexical barrier.

## Same-line block trivia after a literal include

**Contract.** After the literal header name and closing delimiter are
valid, accept horizontal space, complete block comments on the same
physical line, and the existing optional line comment. Do not admit a
leading comment, a splice, a multiline active tail comment or a token
after the trivia. Retain the existing invalid-include site at the closing
delimiter. Masked directives and whole-file input validation keep their
own sequencing and diagnostics.

**Need and construction.** In a raw block whose payload contains k
disjoint `*xp` groups and whose first closer is at its end, replace just
one x by a slash. The block ends there and exposes p as a nontrivia
token. A validator with no cached lexical facts must distinguish each
possible position in the accepted input. This is a scoped probe bound
(at least ceil(k/w) for at most w bytes per probe), not one mandatory
reload of every physical byte at each stage or a machine-global
instruction lower bound. The same forward first-closer scan already
used for other directive tails attains a linear walk. It keeps one
previous-star bit inside the block, and records no tail payload. The
include parser supplies the same physical end as both end and limit,
so even a present close on the next line cannot be seen. There is a
shared call/guard cost versus the old inlined suffix check; no speed
claim follows.

The existing append of the directive newline precedes validation as
before. Once the suffix is proven, the logical header, relative path
base, request slot, continuation and exact physical origin are unchanged
from a same-width blank suffix. There is no second lookup or new
output append, and a retry on definite absence does not see these
trivia again. A bad suffix never enters the resolver. Existing public
and private failure boundaries are kept.

**Replay.** The include-roots tests add the exact line 18 directive
extracted from pinned zstd.h as an equivalent same-directory quoted
wrapper. It preprocesses all 158 tokens of unchanged zstd_errors.h
in the explicit empty-visibility fixture profile. This is not whole
zstd.h or ordinary C code generation for that header. Unmodified
limits.h now reaches the existing failure at bits/alltypes.h:6:20
rather than its own include-tail diagnostic at 6:26. Same-width
blanks on the predecessor compare exact PP/ELF/dep bytes. The browser
locates both child tokens and subsequent source at their original
physical positions. The suite also covers both line endings, EOF,
quote bytes, a planted early closer, unchanged splice preflight,
and actual old, configured, and resident-owned browser outcomes.

## Borrowed hex single L

**Contract.** A source-backed object replacement can contain one
contiguous `0[xX]` token with 1–16 hex digits and one `L` or `l`.
For a parsed long suffix, `u` is the existing boolean U flag and
`l` is its long-letter count. Accept `l = 1 + u`: this adds
`(l,u) = (1,0)` and retains exactly `(2,1)`, including both existing
orders of U and the same-case LL pair. The shared lexer still checks
the next pp-number byte and the directive tail. The longest new
spelling is 19 bytes inside the existing 22-byte bounded scan
window (21-byte maximum old spelling plus one boundary byte).
No decimal or octal L, UL/LU, bare LL, phase-2 cut, grouped spellings,
command-line `-D`, or ordinary literal grammar is added.

**Necessity and construction.** With no cached per-position lexical
classification, changing any of the k hex digits to a non-hex
identifier byte, or appending such a byte at the candidate terminator,
can change acceptance. Replacing L by l preserves the number but
changes an observable forwarded spelling. For the validity check,
the digit edits give a `ceil(k/w)` observation lower bound in a
model that reads at most w source bytes per probe; whole-source
preflight does not retain those classifications. This is not a
requirement to reload a classification already available, or a lower
bound on all machine instructions. Reuse the single existing digit,
suffix and boundary scan. The spelling is already in the immutable
physical frame inside `raw`. A tagged length and offset attain zero
intermediate spelling writes; no type or parsed value is stored.
Rescan, expanded text, and forwarded `#`/`##` ask for the same original
span; materialization at their existing observable destinations still
happens. Raw `#`/`##` see the original argument spelling instead.
There is no additional source scan, buffer or substitute resolver.

A definition comparison still precedes the live macro limit. Raw
bytes and their extent survive cached frames and dense macro-slot
relocation, and `pp_begin` discards the table before reusing input.
The source map retains the expansion use site, not the raw storage
address. In a condition use only, the existing integer parser
computes `b = sum(d_i * 16^i)`. With this spelling and the existing
LP64 preprocessing model, `b < 2^63` remains signed intmax_t and
the high-bit nondecimal case remains uintmax_t. Thus `~x < 0` and
`-1 < x` both distinguish the low and high examples. No new
conversion or type inference is done by the admission test.

**Linked check.** The native and Wasm compiler both compare the
parsed count with the U flag plus one, then take the old
boundary-and-tag route. In the pinned Wasm, only the scanner's decoded
body changes (765 to 767 bytes, ten byte-load sites in both);
the definition, condition, reset and feed bodies are unchanged.
The tag is still the same single i32 metadata write. The native
scanner is 643 to 650 bytes, with the same linked definition body
and static data reservation. Wasm still reserves 61 pages, has
the same 22 exports, and has no imports or memory growth.
These are compiler instruction and storage observations, not a
wall-time measurement or an all-ISA lower bound.

**Replay.** The source-number test with `--long-baseline` gains the
untouched pinned `bits/alltypes.h` in both the no-request and exact
`stdint.h` lines 4–18 request profiles. An unused, same-width old ULL
definition permits a separate direct-L spelling control; it is never
the type oracle. Compare complete GCC token streams, not whitespace
formatting. Check macro relocation and redefinition, same physical
line ends, suffix limits and maximal-munch twins, both sides of the
conditional type cut, and earlier owned ELF across edit, removal,
refusal, and restoration in the same actual Chrome Worker. Compiling a
small expanded L literal still gives the exact old direct-spelling
object; the full-width one is refused by that same ordinary lexer.
The existing include-root Make fixture additionally exercises a
same-length edit of the actual header: only its dependent object and
link rebuild. Unmodified `stdint.h` and `limits.h` stop later at
`88:19` (`WCHAR_MAX`) and `28:18` (`LONG_MIN`) respectively; this is
not full libc header support.

## Borrowed literal groups

**Contract.** Keep exact compact forms first. A separate Group view
can borrow at most 128 physical bytes beginning with an opening
parenthesis, an optionally negated integer, one or two binary
plus/minus terms, and the closing parenthesis. Each later operand
is one integer in the same spelling lane or one delimited byte or
L-prefixed character token. A prefixed quote is not a name. There
are no identifiers, other operators, strings, nested groups,
interior comments, splices, or new numeric suffixes. Horizontal
gaps are retained in the new span; the old trailing space and
line-comment rule does not put the tail into it. This is source
preprocessing only, not a change to command-line or ordinary
C literal typing.

**Need and construction.** With no cached lexical information,
changing any of k controlling digit, operator, or quote-boundary
positions can change admission or the observed token spelling.
A reader of at most w bytes per probe needs ceil(k/w) such
observations in a worst-case valid span. Whole-file validation
does not retain these classifications. A single forward
definition cursor shares the old first-number scan, then consumes
the additive suffix without restarting at the opening delimiter.
For example, e immediately before a plus can form part of the
same pp-number; it cannot be normalized into a binary operator.
The argument is about the available lexical facts and a linear
construction, not an assertion of a globally minimal instruction
count or a requirement to observe any cached fact again.

Retain the shape and both numeric offsets for the exact old
groups, regardless of their physical whitespace extent. The new
tag and length fit the existing size word; the first old offset
word holds the raw start. This attains zero new payload writes at
definition. At a dense output boundary a different destination
must receive the admitted bytes. Both group views use the same
output entry; the new view needs just one checked copy of the
already admissible span via the existing emitter. It needs no
additional formatter. Interior comments cannot leak into that
copy because they are not admitted; comment-shaped characters
inside a literal are part of that token. Adjacent bytes cannot
join the parentheses into a different preprocessing token. A
source-group name that is already the prefix of a raw quote
must not be expanded. Use the shared prefix test only for the
new direct path, retaining the documented inherited legacy
mismatch as an exact prior-output control.

At argument prescan the observable is the ordered token view
with gaps, not a dense buffer. The existing token reader and
sink stream the new span into the old reference tape without
copying its bytes. Only emptiness or strictly greater progress
is observed for the final sink count; a whole source-group
append advances it once, with the closing parenthesis as its
last token. Argument tape nodes still record each actual token.
Raw #/## sees the original name; forward # normalizes horizontal
gap widths and escapes literal spelling, while the old paste
procedure keeps either placemarker edge or rejects a non-token
concatenation. Original macro redefinition equivalence in the
new view is token spelling and gap presence, not exact raw byte
length or arithmetic value. Compare only on redefinition,
before the live-table cap; keep the first spelling. Compact
group equality and output normalization are unchanged.

**Conditional substitution.** During one invocation, for every
fixed macro map and set of disabled names, expansion of a
certified group's interior returns its same tokens, since no
identifier token occurs. This makes a flattened alias to this
terminal sound without accepting names inside it. Replace the
name by its actual closed parenthesized sequence. The old
parser's OPEN rule consumes exactly that enclosed expression;
its result is independent of surrounding operator precedence.
A borrowed child cursor can run that same rule at the inherited
depth and demand before resuming the caller. It does not assume
atomic numeric bits, skip OPEN's level, store normalized text,
or eagerly evaluate. Short-circuited expressions still check
literal syntax; a type-only choice arm still contributes
signedness without computing its value. Map failures in the
borrowed range to the invocation; resume the original scanner
only on success, so an error in a later physical token keeps
its own position.

**Linked witness.** The native new branch tail-jumps into the
existing checked emitter, and the Wasm group entry has one call
to the old emitter, whose decoded body is unchanged. The
out-of-line selection keeps one emitted copy routine; this is
not a measured wall-time improvement. Only a source-group
operand allocates the new child cursor frame (64 bytes in Wasm,
88 bytes of native local reservation excluding saved registers),
and it calls the existing parser once. The older group paths
gain discrimination branches; their work is not asserted to
be instruction-identical. Native static data/BSS are unchanged;
Wasm keeps 61 pages, 22 exports, zero imports and no memory.grow.
There are no new macro, plan, tape or source-byte arenas.
The Wasm file grows from 146154 to 148156 bytes. These are static
storage and instruction facts, not browser JIT or elapsed claims.

**Replay.** Run grouped-objects.py with the exact pre-source-group
compiler and pinned GCC 16.2. The untouched pinned stdint.h and
its two actual included headers match 123 tokens, or 130 with
the signed WCHAR_MAX/WCHAR_MIN probes, exact quoted spellings
and all four *_C paste uses. This is not ordinary C type
compilation of that header. The same reader still rejects
name-bearing LONG_MIN in untouched limits.h. The corpus covers
legacy raw formatting and >128-byte spacing, 128/129 for the
new span, parenthesized-expression depth 64/65, true use-site
error order, live and dead evaluation, alias and quote-prefix
routes, paste boundaries, table and expanded-text capacity.
The existing Chrome Worker keeps the earlier owned ELF through
edit, removal, rejection, configured quote shadow versus angle,
and restoration, and the raw ABI checks a whole-span append at
the limit, without a partial group on overflow. The dependent
Make witness uses a valid ordinary int result selected by the
new conditional use, not a new -E dependency-file mode.

## Borrowed hex bare LL

The existing source-number classifier has a parsed count of long
letters and a U flag. Its hexadecimal digit walk and suffix lexer have
already excluded repeated punctuation and mixed-case long pairs. Refuse
one long letter with U, as before. This admits exactly the additional
pair (two long letters, no U); a new spelling needs at most 20 bytes,
within the previous 21-byte maximum plus the next-byte boundary check.
The pre-existing cached-fact model and worst-case digit distinguishing
inputs from **Borrowed hex single L** still apply. Reuse that lexical
walk and record the same borrowed span, with zero intermediate
spelling writes and no value/rank field. The spelling is available to
ordinary output, rescan and forwarded stringify/paste. Decimal, octal,
mixed-case LL, argv and ordinary literal parsing do not change.

Pinned GCC replays the exact `limits.h` literal and two extracted
`linux/ethtool.h` definitions as spellings. The latter does not make
the complete ethtool header admissible. The owning condition consumer
continues to distinguish signed and unsigned values using the existing
preprocessor rules; ordinary C may refuse those same spelled values
or suffixes. Source-map ownership and comparison-before-cap behavior
still come from the same raw-span view.

## Late leaves in closed groups

**Contract.** The earlier compact groups have priority, including their
space shape, source origins, and acceptance when their physical text is
longer than 128 bytes. The earlier identifier-free additive view also
keeps its exact grammar and output. In a source group of at most 128
physical bytes, allow identifier terms with the existing bounded
ordinary spelling; do not admit `defined` or the variadic operators as
leaves. When a name occurs, a later operator may be `+`, `-`, or
`*`. There are at most two binary operators, the leading term can
have one minus, and lexical integer terms accept bounded C11 suffix
spellings. No nested expression, function invocation, comment payload,
general replacement-list interpreter, or value evaluation is stored.
Raw or forwarded spelling, macro presence, ordered rebinding, precise
invocation diagnostics and dependency/output publication are observable.

**Necessity and attaining construction.** The digit/separator alternatives
in **Borrowed literal groups** still distinguish a worst-case valid
definition without cached lexical facts. The classifier shares its
digit, suffix, raw-token and quote operations, handles each atom in
one forward walk and stops within the applicable old or raw limit.
It decides only shape: replacing a name by its definition cannot be
sound. For example, define `MIN_L` as `(-MAX_L-1)`, use it after
defining `MAX_L` to 7, then 9 via an alias, then with `MAX_L` unbound.
The observations are `(-7-1)`, `(-9-1)`, and `(-MAX_L-1)`.
An algorithm with no current binding fact must distinguish the maps at
each differing leaf in that example; it may reuse an available valid
fact, so this does not require one fresh table lookup per repeated
occurrence or give an all-ISA bound. Dormant definitions and a raw
argument under `#`/`##` must not consult the leaves. A bare presence
test queries the outer binding only.

During expansion keep one immutable current macro map. Let `A` be any
wrapper alias path to the active group. If a leaf's chain touches any
member of `A`, it ends at the group, not at a numeric terminal or an
unbound name. Admit only the latter two terminals and reject all other
live chains. Thus flattening *an admitted leaf* cannot forget a required
active identifier. In contrast, if `A -> V` and `V -> (A+1)`,
pinned GCC distinguishes expansion starting at `A` from one starting
at `V`; neither is admitted here. Clearing/redefining a binding cannot
be masked by a previous expansion. Borrow the already retained source
span and reuse a spare shape bit. This attains zero intermediate
spelling writes at definition and needs no cache or new payload arena.

Substitute one terminal token at each identifier position and preserve
the operators, parentheses and original semantic gap flags. The
existing dense and reference-tape emitter both perform this same
stream. A dense separation byte is necessary when removing it would
retokenize the output: e.g. `(-0xE -1)` cannot become one pp-number
near `E-1`. Forwarded stringify sees `"(-0xE-1)"` when the
original token gaps were empty. It must not inherit the output-only
fence byte. Raw paste sees the outer spelling; the existing paste
operation also preserves whole-token order when one operand is empty.
The full dense output still must be written to its observable buffer,
and the tape still needs its own actual token references. Neither is
an intermediate normalized spelling. A refusal in the new incremental
dense mode can expose an already produced prefix via the raw
`pp_size()` export. It never reports READY, publishes no object or
dependency file, and does not change already owned Worker results.
Prior literal-group append/cap behavior is unchanged.

The same terminal decision, not the same dense string, drives a
condition. The existing condition parser scans the actual borrowed open
and close at the inherited depth and demand. An ordinary unbound token
becomes zero; a numeric spelling enters the existing intmax/uintmax
parser. Even check-only parses validate terminal shape, while dead
arithmetic keeps its existing value-demand rules. An operand failure
maps to the invocation; the following original token is still scanned
only by the caller. C compiled from dense output keeps its own typing.
For example, `TOP = 0xffffffffu` and `WIDTH_VALUE = (TOP + 1u)`
produce 0x100000000 in the preprocessor and wrap to 0 as an ordinary
unsigned int on the pinned target. The latter has the exact old
direct-spelling object.

**Linked and replay boundaries.** The linked Wasm has one
`stream_group` loop for dense and tape, and that loop and the
condition scanner call the same `pp_group_leaf`. It calls the
existing emitter, not a spelling formatter. Existing literal-only
dense expansion still uses the old single checked copy; a new
discriminator/call is not zero added work. The child condition cursor
still reserves 64 bytes in Wasm and 88 native local bytes excluding
saved registers. Wasm keeps 61 initial pages, 22 exports, zero imports
and no memory.grow; native static data and BSS sizes are unchanged.
The linked Wasm grows from 148156 to 150601 bytes. These are static
instruction and storage witnesses, not elapsed or browser-JIT evidence.

The source-number and grouped-object replays in the README compare
complete unmodified pinned `limits.h` in both the base and POSIX
profiles against GCC 16.2, plus all six bound values in conditions
and their authentic spellings. Raw API and same-worker edit/remove/
reject/restore checks retain earlier copies. A valid ordinary int
chosen by those conditions compiles to a byte-identical direct
object; the POSIX dependency fixture rebuilds only its own object and
link after a same-width header edit. This is not whole-libc or ordinary
long-long code generation, a new Make/CLI surface, general macro
recursion, or a global compiler lower-bound claim.

## Shift-bearing closed integer object replacements

**Boundary.** Use the same 128-byte borrowed spelling record for a
closed source object replacement containing an actual `<<` or `>>`
token. Parentheses can nest. The extension accepts the bounded
integer, character and ordinary-name atoms, a unary minus, and the
single-byte arithmetic/bitwise tokens `+ - * & ^ |`. No function
invocation, interior comment, logical splice, additional replacement
tokens, non-scalar terminal or shift-assignment is admitted here.
Older flat/compact encodings retain their existing range and output.
The shift grammar does not by itself admit a previously refused
non-shift spelling.

**Definition and rescan.** Before the extension starts, depth is one
and all consumed tokens are a valid flat prefix up to the next atom
or operator. Pass that cursor and its state, not another copy of the
prefix. At an operand accept a new opening group, the optional minus,
or a complete atom. At an operator accept a complete binary punctuator
or close a nonempty group. In no state can two adjacent atoms or a
call, unmatched delimiter or trailing operator stand for an expression.
The number of open groups and the expected token class suffice;
no value, precedence table, environment lookup, stack of partial
expressions or normalized text is stored at definition. The actual
operator spelling distinguishes shifts from `< <`, `> >`, `<<=` and
`>>=`. Physical gaps remain in the old immutable source.

Without a previously proved prefix, changing any unobserved payload
position to `;` in an otherwise valid padded expression can make the
definition invalid. Observing only the operator or its calculated
value would also lose the real parentheses/gaps needed by a forwarded
stringification. The borrowed representation matches the forward
observation bound in this model, up to bounded recognition lookahead
at token boundaries. It makes zero intermediate spelling writes.
At use the existing dense and reference-tape consumers resolve the
current scalar terminal, preserving the original token and origin.
Rebinding `_IOC_NRBITS` to an alias changes `_IOC_NRMASK` without
changing its definition; bare `defined(G)` still does not expand G.
An ordinary unbound terminal survives in the token stream, and the
condition interprets it as zero. An active wrapper or non-scalar leaf
cannot be flattened through this corridor.

**Conditional semantics.** C17 6.10.1 uses the effective
intmax_t/uintmax_t operands; 6.5.7 makes the result type that of the
promoted left operand, not the usual arithmetic common type. Bind a
shift between additive and relational terms and associate left.
For example `(1 << 1U) - 3 < 0` is true, and a dead typed shift arm
still supplies its left type to `?:`. A dead operand retains syntax
and literal checks, but does not execute the value shift or its count
check. An evaluated unsigned representation of count less than 64
is equivalent to a legal count: every signed negative count maps to
a word above that bound. For signed left shift, nonnegative and
representable is exactly `x <= INTMAX_MAX >> k` in the unsigned word
representation, so one threshold checks both failures. Then the
ordinary unsigned shift supplies the bits at the old width. For
signed negative right shift, write the signed operand as `-m`: its
bitwise complement is `m-1`, and
`floor(-m/2^k) = -1 - floor((m-1)/2^k)`.
Thus complement/logical shift/complement gives the pinned arithmetic
result for every legal `k` without relying on a host signed shift.

GCC 14.2 native emits one count comparison before the shift; the
unsigned left edge reaches one `shl`, signed left adds a shifted
bound comparison, and negative right takes `not; shr; not`. The
portable negative-right formula is not a claim of a one-instruction
machine minimum. The checked scope is the raw/token/binding model
and the observed lowering, not browser tiers or elapsed time.

**Replay.** The unchanged pinned PMU include chain advances from
`asm-generic/ioctl.h:39:21` to the first independent unsupported
unshifted singleton `IOCSIZE_SHIFT` at `103:23`. With only that one
line masked in a private positive fixture, the actual four _IOC mask
definitions give `255, 255, 16383, 3` in the condition and in the mixed
linked object. Only the dependent object and executable rebuild when
the first input changes; the new result is 127. Strict GCC 16.2/C17
is the reference for the defined cases. The LF/CRLF replay covers
all legal counts, result type, short circuit and exact token width,
raw/forwarded definition text, the 128-byte boundary, unchanged
diagnostics and prior-output retention. No full PMU/general CPP
or wall-time claim follows from this slice.

## Linear late-bound integer group chains

A closed physical `(NAME)` borrows the same bounded source span as
the other named integer groups. The old integer-token, character,
operator, splice and quoted-tail admission rules are unchanged. In
particular `(-NAME)` without an already accepted operator shape is
still outside this cut. At a use, a name's terminal may now be a
closed integer compound, reached directly or through the existing
alias walker. Keep its parentheses and token gaps. This is at most
one compound *occurrence* per expanded group, not general acyclic
graph expansion. Two reads of the same child also count as two. A
compact numeric compound is a valid terminating child.

**Invariant.** Every paused named parent has its slot bit set. The
only group not represented among its ancestors is the current one.
To follow a named edge, check its child against the ancestor set and
the current slot, mark the parent, enter the child using the same
consumer, then clear the parent before resuming or returning failure.
The table cannot change while expanding one invocation. The borrowed
source uses only its first offset for spelling; its second offset
holds the group slot, updated on the existing `#undef` swap. The old
compact encoding continues to use a second spelling offset. Group
and function records have distinct slots, so borrowing the existing
256-bit disabled set does not alias a function activation. Aliases
still have their own cycle check. No extra static table, normalized
spelling, or second expansion pass is needed.

At each step the lexical cursor either advances in its own span or
suspends once for its closed child. A second compound occurrence is
rejected before visiting it. Without this check, even the acyclic
definitions `G0=(N)` and `Gi=(Gprev+Gprev)` need exponentially many
expanded occurrences; a visited set that skips repeats would change
the output and is not an alternative here. A chain reuses the dense
or tape sink for every child; source origins and semantic gaps still
come from that invocation. A bare `defined(G)` need not inspect the
replacement. The conditional consumer instead enters the same
existing primary parser at the current depth and demand. Check-only
still checks syntax and active bindings, type-only still computes the
operand type, and neither implies value evaluation of a dead shift
or divide. The ordinary consumer has a 64-compound nesting cap; the
conditional parser continues to charge actual parsed parentheses
against its existing depth limit. Active cycles fail closed rather
than implementing general CPP recursive suppression.

**Observation bound.** Charge the bytes of visited spans, binding
observations (including existing alias hops), and tokens/bytes the
consumer must emit. An unseen replacement byte can invalidate a
lexical token or change forwarded spelling; an unobserved current
binding can change the value, type, or exhaust the one-child budget.
On accepted inputs that preserves the old validation contract, a
single forward pass plus one active-bit operation set per named edge
attains the linear observation bound up to bounded token lookahead.
This is not a bound on the cost of the existing lookup table, machine
instruction count, or browser wall time. The GCC 14.2 x86-64 replay
uses one indexed bitmap test and one indexed OR on a successful enter,
and a rotate-mask/indexed AND on leave; it does not copy the set.

`test/preprocess/group-chain.py` preserves pinned `asm-generic/ioctl.h`
as the witness, not the grammar: `IOCSIZE_SHIFT` is 16 and changes
to 15 after rebinding `_IOC_NRBITS`, with strict GCC C17 parity in
`#if` and both direct and forwarded stringification. In a mixed
GCC/Make build a header-only change rebuilds only the dependent object
and link; LF and CRLF produce the same objects. The pristine nested
PMU include advances to the separate function-call-shaped object
replacement, not to full PMU support. Native/UBSan adversaries cover
fanout, cycles, late slot moves, depth, type and value demand, and
retention of the previous object and dependency on failure.

## Quoted tails in borrowed replacements

**Contract.** Admit one source identifier followed by one existing
unprefixed ASCII string token, with its raw gap if present. The
identifier must fit the existing name grammar, and the literal's
closed spelling must fit the existing 15-byte limit. The borrowed
span fits 128 physical bytes in its defining frame. A raw prefix
such as `L"x"` is a single token, not an identifier and a string.
No interior comments, splices, additional tokens, alternate
encodings or command-line spelling enter this lane. Use the same
closed same-line tail check as for the single quoted macro.
The fixed string tail makes live conditional use invalid, even
if arithmetic would be short-circuited; the existing quoted-token
diagnostic applies at the name. A completely skipped predicate,
raw argument, or presence test still does not expand it.

**What has to be distinguished.** Replacing any of k ordinary
interior quote bytes by an early closing delimiter can expose junk
and invalidate a definition. The spelling used in forwarded
stringification cannot be inferred from its character value or
from an eager lookup, and an internal gap's presence can change
that observation. For a definition without cached classifications,
at least ceil(k/w) probes are needed on the validity witnesses
when each probe covers at most w bytes. This does not require
re-reading facts already proved, or bound the final instruction
count. Reuse the existing name extent and one forward quote/tail
check. The unchanged raw bytes already provide the ordered
spelling and gap. One offset, length, and semantic shape fit the
old compound replacement row. The construction makes zero
intermediate spelling writes and requires no more macro slots.

For one fixed definition, use its prefix when it is absent,
directly bound to `"l"`, changed to `""`, then an alias to
a different string, then absent again. The observable sequence
changes without any edit to that definition. Absent a current
binding fact, no complete computation can select the correct
terminal without observing that map distinction. This is not a
lower bound on repeated table probes or alias-walk implementation.
Resolve at use with the current read-only table and the existing
alias walk. A chain reaching an active wrapper ends at a
compound replacement, not a permitted leaf. Accept one quoted
terminal or a genuinely ordinary unbound name, and reject other
kinds at use instead of flattening a recursive or active chain.
There is no callable boundary: the lead is followed by a literal
and the last token is itself a literal.

**One stream and two observations.** The numeric-group and
quoted-tail shapes share the source cursor, terminal classifier,
gap logic and final/reference-tape emitter. Their leaf policies
are distinct; a flat quoted list never enters the arithmetic
parser. A dense sink must write the final bytes; a tape keeps
separate token references and semantic spacing. For `A -> L`
(unbound) and a raw pair `A"d"`, dense output needs
`L "d"`; without the separator it would be one prefixed
token. The forwarded # spelling has no semantic gap and observes
`L"d"` before quote escaping. The same span with `A -> "l"`
produces two distinct literal tokens without needing that lexical
fence. Raw #/## sees the argument name, not these replacements.
Forwarded paste uses the existing facing-token/placemarker rules,
including a legal `L` + first string; it does not merge the rest.
Observe byte spellings and raw gap presence on redefinition before
checking the live table limit, even when current prefix values
happen to agree. No intermediate concatenation is needed or
performed.

**Replay boundary.** The unchanged pinned musl `inttypes.h`
and all four transitive files yield 216 declaration tokens, or
326 with all 55 affected format macros. The controlled explicit
C11 LP64 profile fills all 256 Cozaic slots; an additional binding
fails without changing capacity. Native and the actual Chrome
Worker replay quoted, unbound and refused cases, both line endings,
edited/removed/restored input and old owned output, and exact use
positions. The raw dense fit/overflow tests reach the output limit
using source files below the ingress limit. A rejected stream can
observe the first literal through raw `pp_size()`; it is not READY,
publishes no output file, and retains existing Worker ownership.
Pinned GCC/Make tests for prior native capabilities still run;
this is CPP only, not new -E dependency files or C string codegen.

The current linked compiler adds the semantic dispatch and one
shared source stream, not a second arena or parser. Old literal
groups retain their single checked copy. Native static data and
BSS sizes and Wasm's initial 61 pages and 22 exports are unchanged.
The Wasm file grows from 150601 to 151364 bytes; the native text
column grows from 158878 to 159886 bytes. New branches on the
old compound/leaf paths are work, not elapsed improvements.
These are static compiler-code observations, not a browser-JIT
measurement or a global lower bound.

## Scalar typedef identities

**Scope.** In the target LP64 profile, explicit sign-first signed
forms of int and long denote the same existing 32-/64-bit scalar
types. A file-scope scalar typedef may also bind signed or unsigned
char (8 bits) and short (16 bits), including default-signed short
and an optional int after short. At this stage the four narrow
types were declaration identities only. Later guarded byte
pointers and the separate unsigned-short transfer below do not
follow from the alias proof. Plain char is a different type even
under an equal-width representation, and is not admitted here.
Neither new specifier orders, qualifiers, long long nor any narrow
value/ABI rule is inferred from these spellings.

**Necessary facts and attainable work.** These pairs have the same
name, but different observations:

- `typedef signed short T; typedef short T;` repeats one identity.
- Changing the second spelling to unsigned short or signed char
  conflicts. Following an earlier typedef must not erase either
  distinction.

An identity function that cannot distinguish signedness and width
cannot implement both equality and conflict, even when T is unused
at runtime. The existing lexer already supplies the specifier token
kinds. Normalize once in the type resolver; bind the result in the
same alias row and compare codes after the existing ordinary-name
lookup. There is no source-spelling re-scan, widened record, or new
name table. A repeated equal binding is checked before capacity.
The existing token-order lookup keeps the point of declaration,
even when a later alias has already been recorded in the
translation unit. Ordinary declarations still share the typedef
namespace and tags are independent.

The four narrow identities lie beyond the old maximum pair ID.
At this admission boundary only the scalar typedef declaration
consumed the corresponding resolver mode. The original runtime
consumers, including the alias branch,
casts, aggregate member declarations and for initializers, stop
at the same type-use guard before a narrow code can reach layout
or emission. An already validated struct tag supplies an existing
pair ID, never a narrow scalar. No runtime operation contains a
narrow type under this invariant. Deleting the new declarations
from an admitted object's runtime program therefore preserves its
existing typed operations, and zero new storage, relocations or
machine instructions are needed for the declarations themselves.
This is not a proof that the lexer or alias lookup is minimal.

**Replay and implementation cost.** The actual pinned `stdint.h`
and its two transitive files introduce 28 typedefs. In the tested
C11 LP64 profile, a client uses genuine `UINT64_C` and
`UINT32_MAX`, a dynamic high-half argument and a cross-object
call. Native and actual Chrome emit the same 960-byte object as
the predecessor's direct spellings, including the one PLT32
relocation to the existing provider. Pinned GCC links and checks
both calling directions, and pinned Make relinks only after the
dependent object is rebuilt. A same-length bound edit changes
that result and a failed narrow use cannot replace older native
or owned Worker output. Test duplicate and distinct identities,
shadow/visibility/cap limits, and raw-type and alias-type
refusals in every admitted old value context.

Recognizing these three specifier keywords can change the first
error in a previously rejected translation unit: lexing the
whole file still precedes type-use checks. For example, after
recognizing an earlier short, a later still-unsupported float
remains the lexer's error; the optional FTP header string table
is still rejected at its first string. Keep original offsets,
absence of publication, and unchanged diagnoses for unaffected
sources, not a duplicate lexer to preserve obsolete error order.

The linked compiler adds classification/guard work, not target
instructions for typedef metadata. Token rows remain 12 bytes,
alias rows 8 bytes and the table stays at 48 names. Native
static data/BSS and Wasm's initial 61 pages and 22 exports are
unchanged. The compiler's Wasm grows from 151364 to 151938 bytes
and native text from 159886 to 160514 bytes. These are static
compiler effects, not an elapsed measurement or a narrow ABI
claim.

## Full-width hex single L

**Contract.** The new ordinary-C width is only a hexadecimal
literal above UINT32_MAX with 9–16 physical hex digits and exactly
one L/l, with optional U/u in either order. Preserve the old
smaller-payload route, including more leading zeros there. Preserve
the old wider decimal/octal, suffix, LL/ULL and ordinary constant
initializer refusals. On LP64 the unsuffixed-in-U hexadecimal L
candidate order is signed long, then unsigned long: b fits the
first iff b <= LONG_MAX. An explicit U chooses unsigned long.
This adds no rank or change to conditional preprocessing, where
number tokens have the separate intmax/uintmax model.

**Attaining bounded representation.** At the first old 32-bit
hex overflow, carry the already folded prefix and classified
crossing nibble. Continue on the same source until a 48-bit
prefix would overflow. Thereafter validate at most q=4 tail
digits without folding them. At that split, the prefix took
at least 12 physical digits; the full token can have at most
16 in the new width. The other old number paths are not
subjected to that extent restriction. Record P in the existing
value/len lanes of the tagged token, and the physical digit
count D, q and type in its disjoint kind. The original offset
is unchanged. No extra row, intermediate spelling write or
shadow numeric table is required.

At materialization, the one constant node needs
`b = (P << (4*q)) | fold16(tail)`. The tail begins at the
original token offset + 2 + D - q, within the already admitted
span. No nibble already folded is converted again. The lexical
handoff carries the crossing nibble instead of loading or
classifying it again. For q=4, P and the type can be held fixed
while four unseen nibbles independently change the required
value. With no additional cache and the stated prefix
representation, a one-byte-probe consumer must inspect those
four bytes in the worst case, and this construction does so.
A model allowing w contiguous byte observations per probe
needs ceil(q/w) for that witness. This is scoped to the
chosen retention model: a different payload encoding or earlier
retained value can change the bound, and lexical and payload
observations are not one total elapsed lower bound. With only
L the top bit is set iff q=4 and P >= 2^47.

The length lane of this new token is not an input extent.
Every spelling reader holds a validated T_ID. In particular
the struct-tag and pair-member paths now stop at a failed ID
take before a spelling lookup, preserving the first error.
The remaining name comparisons, enum hashes and recorded symbol
spans already have the explicit or inductively validated ID
guard. Error offsets and the ordinary lexer continue to observe
the real offset, and token-capacity bookkeeping uses the real
physical length before storing the new view.

**Target witness.** A distinct full-width constant node uses a
previously unused limb and leaves the existing low constant and
shift-immediate rules unchanged. The direct one-instruction MOV
families into arbitrary RAX are: EAX imm32 (5 bytes, zero extends)
for a low value, REX.W sign-extended imm32 (7 bytes) when the high
word is all ones and the low sign bit is one, MOVABS (10 bytes)
otherwise. The folded raw value is not stored as an ELF symbol
or relocated data. For a supported unsigned dword result only the
low projection is observable, so it can use the existing dword
immediate. This is an encoding comparison for unpooled MOV, not
an all-ISA minimum; no general constant folding or new data,
array, or enum semantics is implied.

**Replay.** The unmodified pinned `limits.h` base and POSIX
profiles compile actual LONG_MAX, LONG_MIN and ULONG_MAX uses.
They match 46 preprocessing tokens and execute against independent
pinned GCC high-half drivers. A same-width header edit rebuilds
only the dependent object and link. The rank twin compares
runtime signed x=-1 on the left against signed 0x7fff...L and
unsigned 0x8000...L and observes true then false. Check all
five payload split classes, leading-zero boundaries, exact MOV
forms and the high literal passing through a real pinned GCC
call; test the numeric relocation-free data plus the existing
PLT32 call. The source position/old ownership checks run through
the same actual Chrome Worker and native path; the last token
slot still holds one token. Replaying unchanged old objects,
compiler ABI/caps, and native/Wasm linked work remains distinct
from these emitted-instruction tests. No compile-wall or
whole `word.h` claim follows.

## Distinct LP64 long-long ranks

**Contract.** Ordinary sign-first long long, with optional int and the
signed/unsigned specifiers, joins the existing scalar call/return,
automatic-object and operator corridor. Long and long long have the
same 64-bit storage and SysV INTEGER representation on this target,
not the same type. Distinguish incompatible declarations even when
both machine representations are identical. Type codes for signed and
unsigned int, long, and long long are the ordered six values
(rank << 1) | unsigned. The integer, void, pair and typedef-only narrow
ranges are disjoint. Global data, cast, aggregate, array, enum,
wide-result choice, compound-update and narrow-runtime fences do not
move. No CPP or Make protocol changes.

For h=max(type(a), type(b)) and l=min(...), either both have the same
signedness or h is unsigned, in which case h wins; or h is signed and
l is unsigned at lower rank. The signed higher rank can hold the other
operand's full domain exactly when its width is larger. Otherwise the
common type is unsigned at the higher rank. Thus
h | (unsigned(l) && wide(h)==wide(l)) on this ordered domain. It
reduces to the previous four-type result. LL with uint remains signed LL;
LL with unsigned long becomes unsigned LL despite the higher signed
rank. The shift result still uses its independently promoted left type,
regardless of the rank or signedness of its count. Two's-complement
qword payloads require no extra instruction merely to carry distinct
same-width nominal types. Signed 32-bit widening and unsigned 32-bit
widening still differ, as do selected signed/unsigned compare, divide
and right-shift instructions.

**Scoped lower bound and construction.** A typedef or prototype cannot
treat long and long long as interchangeable. Holding every other token
fixed while replacing its type by the equal-width alternative witnesses
the new observation. In a retained-code model without rereading
spelling, six observations need six distinguishable states (at least
three bits in an isolated encoding). They fit the existing type fields.
The ordinary lexer has already observed the first L/l and must at a
minimum distinguish a second same-case byte from end/U/invalid tails.
A valid second L changes the type, not the folded value. Continue on
that byte and the already required lookahead, recording the rank in the
same kind. No extra source pass, normalized spelling or value table.

Exact same-case LL/ll, optionally U/u in either order, admits the
existing up-to-32-bit magnitudes in three bases, plus the previous
full-width bounded hex carrier. Untyped wider decimal, octal or
unsuffixed literals stay outside the corridor. For hexadecimal LL
without U, the C11 candidate order is signed then unsigned long long;
signed fits iff the high bit is clear. Large and small paths keep the
same physical extent checks as their earlier L forms. Extend the
existing wide kind to four blocks (L, UL, LL, ULL) and the low constant
kinds to the same four types. In a wide block retain digit count D, at
most four deferred digits q, and the same 48-bit prefix. The largest
tag offset is 3*64+4*8+7=231 and fits the previous 16-bit kind lane.
The crossing digit, tail proof and T_ID-only spelling reads do not
change. No new token row, variable, AST node, function cell, type arena,
or transport storage. The incumbent carrier equality is checked
separately from type validity, not used as an oracle for nominal types.

**Replay.** The native and actual Chrome Worker paths use exactly the
unmodified pinned musl limits.h and its transitive prereqs for
LLONG_MAX, LLONG_MIN and ULLONG_MAX, including the actual small 2ULL
inside the latter. The base and POSIX cases match 50 reference CPP
tokens and link the same emitted bytes against a pinned GCC driver.
A same-size changed bound rebuilds only its object and link under
pinned Make, and cannot alter earlier owned output. The oracle checks
all 36 ordered conversion types; execute independently calculated
values including high halves and the nominal/type-conflict controls.
The object audit observes signed/unsigned SETcc, SAR/SHR, CQO/IDIV and
unsigned DIV, qword stack/call transport, and the existing one external
PLT32. The admitted inputs avoid signed overflow or undefined shifts.
No static inline, local const, general C type coverage, throughput
or elapsed-time claim follows.

The pinned linked native and Wasm compiler comparison preserves all
writable/static symbol sizes, 12-byte Tok and 96-byte AST rows,
the Wasm initial 61 pages, 22 exports and zero imports, with no
memory.grow. Linked Wasm prefix folding, decimal scanning and the
preprocessor feed, begin and leaf bodies are unchanged. The added
suffix and type choices change linked compiler code (native text
162034 to 162440 bytes, Wasm 153338 to 153523 bytes); these counts
are not generated-program timings or a compiler wall bound.

## File-scope static inline definitions

**Contract.** Admit the leading specifiers static inline on a file-scope
function definition with existing integer scalar parameters and scalar
or void return. Nothing changes about the caller/callee ABI. Reject
other specifier arrangements, static objects, prototype-only declarations
and every redeclaration of an internal function in this slice. Some of
these combinations are valid in general C; this is a subset rule.
An existing Fn definition field holds public/internal/none without
growing the row. Lookup of a local function also observes declaration
visibility: a later prescanned definition cannot justify an earlier
call, while a definition's own name is visible in its body. Old
ordinary prototypes and forward-call behavior are unchanged.

**Lower bound and attaining construction.** In a retained out-of-line
ELF model, calling the right body isn't enough: the final object must
not define an interposable symbol of that spelling. Two units with
different local rotl definitions, plus a third global rotl, separate
local binding from any global wrapper. Each retained definition
contributes one four-byte CALL displacement per direct call site and,
in the stated named-symbol contract, one 24-byte FUNC symbol record.
For the field byte position p and the eventually emitted callee start s,
both in .text, encode s-(p+4). Moving the whole section by B cancels B.
The 384-KiB section bound keeps the difference in signed 32 bits.
An earlier public prototype can order a caller before its lexically
visible local callee; zero is a valid function start, not a readiness
marker. Resolve all private sites after the successful body sweep.

The old 32,768-row Rel array now has two cursors. Outgoing ELF rows
occupy [0,E); private call fixes occupy [32768-K,32768). One collision
check observes E+K at the same append point as the old cap. Private
sites have disjoint four-byte fields; reverse discovery order is safe.
Every accepted local call records and fixes its one site in this path,
not a choice between direct, PLT and PC32 alternatives. Finalization
visits only K rows, no repeated outgoing scan or compaction. The output
has E linker-visible records, the same order/type/addend as before;
there are zero required local records in this same-section model.
A PC32 representation could delegate identical arithmetic to the
linker but would publish another 24 bytes per call. The independent
density witness has 7,600 private calls and 7,600 outgoing data uses
and produces a 365,696-byte linked-layout object. The corresponding
modeled PC32 artifact would be 548,096 bytes, above the existing
512-KiB output cap. No PC32 candidate is shipped or used in tests.

The first two reserved local symbol rows and .text stay unchanged.
With L internal definitions, the existing function and data index
arrays assign two stable partitions; first global in .symtab is 2+L.
Local rows have STB_LOCAL/STT_FUNC and positive .text ranges. The
string table may preserve original traversal order because offsets,
not name order, identify rows. A no-local input skips the local
symbol scan and fixup loop; E is then the original row count and
the section bytes, relocations, names and publication prefixes are
identical. With locals, there is an additional bounded scan of up
to 128 function rows to write the local partition. Existing error
and raw ownership rules apply: early failure skips output, a late
failure can leave only its serialized raw prefix, and no new
published object is returned on either error.

**Replay.** The original zoxide rotate definition and u64 typedef
pass all valid rotate counts in both cross-GCC directions and object
orders. An independent same-name local differs, an extern-only
consumer cannot use either local symbol, and a separate real global
supplies that consumer without steering the two local calls. Inspect
the real forward displacement, the backward and offset-zero recursive
sites, mixed outgoing PLT32/GOTPCREL mapping, all-local sh_info, and
retained unused local definition. GNU ld -r preserves distinct locals
and needs no relocation at their calls. Pinned Make rebuilds only its
dependent object and app after editing the rotate header. Native and
actual Chrome Worker objects match and run the separate pinned GCC
drivers; early failures/reuse preserve the older owned object.

The raw native and actual-browser tests also compare the full 512-KiB
window: unchanged prefix for a no-local late failure, untouched old
bytes after an early failure following a valid local call, and an
independent x86/ELF prefix for a newly admitted late cap failure with
a local fixup. The new state is one tail cursor, not an extra ledger,
cap increase or output path. These are scoped production operation
and artifact bounds, not universal instruction minima, elapsed time or
an optimizer/inlining guarantee.

In linked artifacts only the four-byte tail cursor is new static state;
the function and relocation tables remain 20,992 and 393,216 bytes.
Native data/BSS sizes and Wasm's initial 61 pages, 22 exports and zero
imports are unchanged; there is no memory.grow instruction. Native
text grows from 162,440 to 164,072 bytes and Wasm from 153,523 to
154,855 bytes. Existing callers also see the tail-aware capacity
check and reset. This is real extra compiler work, not part of the
byte-for-byte old generated-object claim. Linked preprocessing and
digit-scan instruction sequences retain their operations with relocated
static addresses and identical referenced diagnostic strings.

## Initialized automatic const scalars

**Contract.** A prefix const on a block or for-init declaration binds an
initialized object of an already supported scalar integer type. Resolve
a spelling or alias after the prefix, with the same value type rules.
Every comma declarator requires initialization. The old lvalue reads,
value widths, conversions, ordinary scope, frame size and call ABI
remain. No const array/Pair, parameter, cast, typedef, pointers or new
constant-expression grammar; file-scope const data is unchanged.

**Information bound and construction.** Hold the declared width, name
and value fixed, and compare a mutable and a const binding at the
same attempted assignment. Exactly one write is admitted. Distinct
live qualifications must therefore be distinguishable until use, or
the compiler must reobserve the declaration. Allocation still consumes
the true array extent. Subsequently we only need scalar, array or
readonly scalar; all three modes fit the previous extent field without
a new row, pass or allocation. On every binding, including parameters
and reused scope slots, write the complete mode. Primary distinguishes
exactly the array mode from a scalar; an allocated readonly A_VAR
sets the existing op lane. Reads use the existing A_VAR carrier and
ignore that marker. The existing predicate tests nonzero op on every
write, including parentheses and unary-plus forms, and AST allocation
still clears stale flags. No address/member bypass is added.

Bind the readonly name before its initializer; marking afterwards
would incorrectly permit a self-write inside that initializer. The
initializer evaluates and transfers once into the original frame slot
using the declaration's existing store, not an assignment exception.
Every expression update still passes the same writability test.
Preserve RHS-first errors and the incumbent width check before prefix
increments; postfix still checks writable first. The existing block
and for scope restore removes shadowing before the deferred update is
parsed, so a mutable body shadow cannot make the readonly initializer
binding writable. There is no extra scope, parameter or type data.

A defined program which only reads these bindings has the same target
types, frame offsets, initializer evaluations and loads as its
qualifier-erased twin. Its emitted ELF requires zero extra instructions,
storage, marker, section or relocation for the qualifier. This is
observable byte equality under this construction, not a compiler wall
bound or a claim to fold or remove the initializer. The compiler
itself still branches on the prefix/mode and carries the one
read-only marker on admitted uses.

**Replay.** Test the exact unchanged word.h u64/ONES and lower8/zeros
definition bytes, each with only its independent external test wrapper.
For b in one byte, a=b&127, neither a+63 nor a+37 carries between
lanes. Their high bits signal a>=65 and a>=91. Excluding original
high-bit bytes and shifting the selected bit down by two adds 0x20
exactly for ASCII A..Z. For zeros, a+127<=254, and the high bit of
(a+127)|b|127 is clear iff b=0, so complement marks precisely zeros.
An independently written byte oracle tests all 256 values in every
lane and 513 mixed words per routine, with native/actual Chrome
object parity and linked pinned-GCC reference drivers. Local symbols,
call displacement and lack of local relocations come from the existing
file-local construction. The exact older const-erased twins emit the
same full bytes. An isolated edit and restore of a disposable header
rebuild only its recorded dependent object and app under pinned GNU
Make and exercise a changed low-byte mask.

Scoped tests cover all six scalar identities, all assignment and
increment/decrement forms, effectful comma initializers in order,
nested mode/array/parameter reuse, post-block and for restoration, old
error order and held results through failure. Independent 96-binding
and 32-KiB frame frontiers remain unchanged, tested at fit and one
past fit. Full previous native/browser/ABI/regression and nonrecovering
UBSan replays remain distinct from these new behavior gates. No
whole-header ordinary C, optimization or speed claim follows.

The linked native MOV into the AST op lane and Wasm i32.const 266 /
i32.store in the inlined primary path show the same guarded marker,
not emitted target data. No new writable symbols or reserved data,
61 initial Wasm pages, 22 exports, zero imports and no memory.grow.
Native text changes from 164,072 to 164,285 bytes and Wasm from
154,855 to 155,274. Prefix checks and mode handling are compiler work;
the zero-cost statement above concerns the generated program only.

## Bounded automatic qword compound updates

**Retained observation.** For an existing modifiable scalar `A_VAR` of
type long, unsigned long, long long or unsigned long long, admit
`^=`, `*=` and `&=` with an already admitted integer RHS. Read the old LHS value,
evaluate the RHS with its effects, update the selected slot and
produce the assigned value (not an lvalue). Keep the emitter's
existing evaluation order; it is not an order guarantee for unrelated
C implementations. No other qword compound, dword target with a wide
RHS, pointer, increment, array, global, aggregate or const write is
admitted. The old first diagnostic wins on a bad target, a failing
RHS parse or a non-integer RHS; old dword operations use their original
narrow typing and emit the same bytes.

**Substitution.** Let `A` be the captured address, `x = load64(A)`,
and `y` the one RHS evaluation. Choose common type `T = UAC(L,R)`
with the existing six integer identities. Both `T` and `L` have 64
bits. Conversion of a dword RHS sign-extends signed `int` (the value
must remain its signed value modulo 2^64), or zero-extends unsigned
`int`. Conversion of either qword operand is bit-identical at this
width. XOR and AND are the pointwise operations on the converted bits.
For product,
writing the converted mathematical operands as `X = a + k·2^64`
and `Y = b + j·2^64` gives
`XY = ab + (aj+bk+kj·2^64)·2^64`; the observed low 64 bits are
`ab mod 2^64`. Signed multiplication has a C result only in the
representable range. Tests do not execute signed overflow or rely
on out-of-range conversion to a signed LHS. On the pinned two's
complement target the stored word and the result word are identical
at this width; the result still has **LHS type**. A signed-long
result compared with `-1L` distinguishes that from an erroneous
unsigned common result even when the result is only `8` or `9`.

**Work model and witness.** For an arbitrary dynamic slot in the
current frame model, an implementation which never consumes its
old value cannot distinguish two executions differing in a bit of
`x`: fixed XOR preserves every changed bit, and multiplication by
an odd RHS permutes the words modulo 2^64. An old nonzero/odd value
provides the same RHS discriminator; omitting or duplicating an
independent RHS call also changes an observed call count. Unless the
new value is published to the slot, a later read can still distinguish
an update whose result differs from `x`. This gives one necessary
old-value acquisition, one RHS evaluation with its effects, and one
logical update under the stated model. It does not require a machine
load if the value is already held, mandate spilling, or rule out
an instruction combining memory read and update.

The parser retains the common type in the already-zeroed
`A_ASSIGN.value` only on admitted qword nodes. It needs no extra
token, AST node, lookup, scan, or expanded RHS. The emitter shares
one `A_ASSIGN` capture/update path and existing conversion and
binary op. In the current register convention the acquired
`48 8b 02` loads RAX from the saved designator; `48 31 c8`,
`48 0f af c1` or `48 21 c8` updates in RAX after restoring the old
value in RCX;
`48 89 02` stores RAX at the restored address. No qword store
is duplicated to produce the assignment result. The two `h >> 32`
source expressions in `mix` have their own RHS reads; the single
captured LHS load is not a claim that these RHS reads were eliminated.
The new admission predicate and field update add bounded compiler
work. Neither this obligation nor the target encodings prove a
global instruction count or compiler/runtime wall-time gain.

**Replay.** Run `test/language/qword-updates.py` and the existing Chrome
Worker harness using `QWORD_UPDATES_ORACLE_ARTIFACTS` as in the README.
The fixture seals the 107 unchanged source bytes from zoxide's
`mix`, the original `u64` declaration, and the appended wrapper
separately. Pinned GCC 16.2 validates linked values and GNU Make
4.4.1 verifies the quoted-header edit/restore rebuild set. Independent
integer oracles and decoded ELF check the local direct call (no
relocation), all 64 one-hot inputs and mixed words, 48
typed operator/operand combinations, once-only nested and peer
effects, signed/unsigned dword transfer, and stores/results. Ordinary
dword compound/index evaluation uses an exact predecessor ELF
control; refusal fixtures check prior concrete diagnostics and
preserve the previous CLI object/depfile and owned Worker bytes.
This is not compilation of the entire zoxide translation unit.

### Exact AND update and the original line tail

The same wide selector now includes `&=` and otherwise keeps the
exact guards, nominal result and capture route above. The bitwise
operation after UAC is simply `bits_T(x) & bits_T(y)`. Each raw bit
can distinguish the value when the other input bit is one. At the
existing stage with independently live RCX and RAX and a full qword
result required in RAX, one combining operation is necessary and
`48 21 c8` (`and rax,rcx`) attains it. For the authentic line
mask with an active upper byte, a dword operation would erase a
possible result. A statically zero-high RHS is a different model:
the actual pinned GCC -O2 uses a dword AND for the independent U32
RHS case, and it can keep unescaped values in registers. This is
not a bound for the address, loads, RHS, spills, store, full
function, shorter encodings or elapsed time.

The authentic `line_in` uses an unsigned long slot and an unsigned
long long mask. UAC preserves both 64-bit carriers; assignment
keeps the exact unsigned-long type. The signed-result probe masks
a nonnegative signed long by an unsigned long long and compares
the result to signed -1LL. Its value always fits, so interpreting
the result as unsigned is tested without an out-of-range
conversion. Both signed negative and unsigned high dword
arguments verify the existing extension rules. A nested RHS
changes a different qword using the original XOR update and one
ordinary call; no unsequenced same-object updates are tested.

On each reached short tail let `r = n-i`, so `1 <= r <= 7`.
The shift count `64-8*r` is in 8..56, and shifting the all-ones
qword yields exactly `2^(8*r)-1`: only the logical low r bytes
are kept. `zeros` normalizes each byte by its low seven bits;
adding 127 cannot carry into another byte and sets the top
bit unless those seven bits are zero. OR with the full input
byte then excludes both high-bit bytes and nonzero low bits.
The OR of two zero-mask results detects exactly LF and CR.
Only the tail AND masks out candidates in the readable padding.
The caller provides complete eight-byte reads, even on a short
tail. A deliberately defined no-mask mutation (with all bytes
still readable) changes the oracle when the marker is outside
n. No invalid access, fault or fabricated ABI state is used.

The exact 637-byte gate contains untouched Ricebox `ld64`,
`zeros`, `line_in` and their actual typedefs/ONES, plus one
typed public wrapper. It is not the whole header. The formerly
refused exact `x&=2` fixture is archived, then compiled from
the same bytes and linked as a positive. A newly reachable
same-type non-lvalue diagnostic stays a refusal with the old
exact error and held outputs recorded. Other operators and
bad target/RHS contexts retain their original checks. Pinned
GCC 16.2, GNU Make and actual Chrome Worker return/relink
exercise 76,342 defined line cases and 256 typed mask/effect
tuples. The actual native/Worker ELF is 1488 B, .text 587,
four local CALLs, no relocation, with the shared AND at 0x1cc
and one existing qword store. Only the selector is new; the
linked compiler has no new persistent data or fields. Its
native .text is 137431→137271 B and Wasm 163046→163052 B,
unchanged 61 pages/22 exports/no imports or growth. These
are compiler artifact dimensions, not a timing claim.

## Explicit integer width casts

**Observation.** Between the already admitted 32- and 64-bit integer
types, evaluate the operand once at its actual type, keep its effects,
and return a non-lvalue of the exact destination type. This includes
either nominal qword rank and existing aliases, but not same-width
qword casts, qualified, narrow, pointer, void or aggregate casts,
or scalar compound literals. The legacy dword-only cast path is
unchanged; in particular its direct call, assignment or conditional
operand is still not an established canonical word.

**Substitution.** At width 64, a negative signed int as unsigned is
its value modulo 2^64, represented by the same sign extension as
signed widening; an unsigned int fits either qword signedness and
zero-extends. At width 32, project modulo 2^32 for unsigned int.
In-range signed int is unchanged. The pinned GCC x86-64 choice for
an out-of-range conversion to signed int is the projected low bits
interpreted in two's complement, not a portable ISO C guarantee.
The result type is the destination (e.g. for the next signed compare),
not the source or an untyped RAX value. Two opposite width casts
are not generally removable: the defined unsigned round trips
0x100000000 and 0x1ffffffff become 0 and 0xffffffff, distinct from
the original words. Likewise (-1) widened directly to unsigned long
is not (-1) first converted to unsigned int and then widened.

**Lower bound and production correspondence.** Two possible returns
from an effectful operand distinguish ignoring its result from
evaluating it, and counters distinguish dropped or duplicated calls.
One dword bit string can encode either -1 (signed) or UINT_MAX
(unsigned), requiring the source type or an equivalent proven
extension choice; the rvalue and comparison witnesses independently
require the destination type. The existing AST already retains both.
The extra kind uses the same node and one transfer dispatch, leaving
the old canonical dword view as its separate zero-op delegation.
No repeated parse, token/source read, second AST for the conversion
or new persistent state is needed in this model.

In the existing fixed RAX/EAX carrier, a dynamic wrong upper half
with correct low bits requires some representation-changing operation.
One is sufficient: `48 63 c0` sign-extends EAX for a signed return;
`89 c0` zero-projects a separately compiled dword call or a qword
return being narrowed. A sufficient observation of a nonvolatile
little-endian frame slot is one fused dword MOVSXD or MOV; a proven
canonical producer needs no extra normalization. These are local
conversion bounds, not a lower bound for all allocation, fusion or
consumer strategies. The compiler-host tag and branch work is
separate from those emitted encodings and does not imply elapsed time.

The wide target previously refused before inspecting any RHS.
Malformed target and compound literal, same-wide, and well-formed
void or pair operands still refuse as before. An unknown or missing
operand after a well-formed wide target now reports the visited
operand's actual error; nothing resets a sticky diagnostic to force
historic precedence. A successfully narrowed node guarantees canonical
EAX for either a legacy dword view or a later conversion, not for
unchecked low-only producers at the old cast boundary.

**Replay.** `test/language/width-casts.py` and the existing sandboxed
Chrome Worker harness (`WIDTH_CASTS_ORACLE_ARTIFACTS`) check the
unchanged extracted `mix` and `sum_of` definitions from zoxide. The
only appended source is a public calling wrapper, not a rewrite of
either routine. Both same-section calls directly resolve with no
relocations; two dword-to-qword loads feed the defined shifts,
and the returned qword projects once. A pinned GCC oracle and an
independent integer model check every input bit basis and mixed
vectors, including the harmless high 16 bits of `n`. The same replay
checks all sixteen ordered cross-width type pairs, separate portable
and pinned signed cases, runtime calls across GCC, exact legacy
dword/implicit-transport objects, both depth and AST capacity,
retained output and the GNU Make edit/restore boundary. This is not
whole-translation-unit support or a speed claim.

## Unsigned-word trailing zeros

**Observation.** After preprocessing, only an otherwise-unbound
direct call spelled `__builtin_ctz` gains one typed expression.
A local object, ordinary function or visible ordinary nonfunction
binding uses the old resolution/error semantics. The builtin's
single child uses the ordinary expression parser; no new lexical
keyword, function symbol or address, integer constant expression
or related builtin is introduced. See
[GCC Bit Operation Builtins](https://gcc.gnu.org/onlinedocs/gcc/Bit-Operation-Builtins.html)
for the effective `int (unsigned int)` contract.

Evaluate the child once with the original effects. If its value is
v, substitute u = v mod 2^32. The defined input is u != 0, not v !=
0 before conversion. The result is the least index of a set bit
in u, as a non-lvalue `int`. Signed input -8 yields 3 after the
unsigned conversion. No promise, fresh trap or normalization is
added for a zero word. A skipped expression under ordinary
short-circuit control is not evaluated.

**Local bound.** If dynamic u already occupies EAX, no additional
register or flags are observed, and the consumer needs a canonical
int in EAX/RAX, zero transforming instructions leave u unchanged
(e.g. 4 rather than 2). Baseline `0f bc c0` (BSF EAX,EAX) reaches
one; a defined 32-bit write also clears the upper half. For
i<31 the distinct nonzero words `2^(i+1)` and `2^(i+1)|2^i`
have different answers; the top operand bit need not independently
be distinguished if all lower bits are zero and nonzero is already
promised. This is not an arbitrary instruction or memory-read
bound for a statically known input, fused memory operand, or
whole expression.

A BMI1 decoder reads `f3 0f bc c0` as TZCNT; absent receiver
support it is BSF. On the specified nonzero inputs the result
agrees, but the flags differ (for 1, BSF clears ZF while TZCNT
sets it), and zero behavior is deliberately not used. See
[Intel SDM Vol. 2](https://cdrdv2-public.intel.com/835757/325383-sdm-vol-2abcd.pdf).
GCC's pinned O0/O2 output for the authentic witness uses a
prefixed encoding and zeroes a separate destination. Our
receiver EAX is already the true input, so a possible
dependency on the old destination is not a second independent
producer in this register form. The unprefixed encoding needs
one fewer byte here and no feature switch or zero guard. Neither
trace establishes pipeline cost or elapsed time.

**Compiler work.** Reuse the existing maximal identifier span
and exact match only after the old local/function lookups.
Without precomputed exact name metadata, each of the 13 spelling
bytes can distinguish a same-length ordinary identifier from
the builtin in a byte-inspection model. This does not imply 13
memory instructions. Visible nonfunction checks are specific
extra work only for the exact unresolved spelling. The appended
AST kind uses one existing record, type and child. Transfer once
to the low word with the existing typed emitter: a wide
nonvolatile frame slot need not read its high half; a call
returning RAX needs no canonicalization before a scan of EAX.
The emitter does not re-read the name, re-evaluate the input,
populate a synthetic Fn, retain additional call state or
emit a builtin helper relocation. Native/Wasm compiler
layout and backend switch size are distinct from these work
counts and from the produced x86 opcode.

**Replay.** Run `test/language/builtin-ctz.py` and the existing
sandboxed Chrome Worker harness with `CTZ_ORACLE_ARTIFACTS`,
as in the README. The 242-byte witness includes unchanged
typedefs and `tree_slot` plus only a public wrapper. For
slots = 2^k, 1 <= k <= 31, its independent oracle takes
the high k bits of `h * 0x9e3779b97f4a7c15 mod 2^64`;
the genuine code still evaluates `64 - __builtin_ctz(slots)`.
The suite checks every legal exponent, hash bit bases, mixed
words, true independent GCC references, actual returned ELF
and relocations, six source integer types, effect/order/skip, old
name and macro outcomes, physical diagnostics, limits, ownership
and GNU Make. No zero-input intrinsic or invalid source is
executed; GCC's reserved-name declarations are not used as
the parity oracle for incumbent Cozaic ordinary bindings.

## File-scope static definitions

**Observation.** An already admitted file-scope scalar integer or
void function definition may omit `inline` after `static`.
Both spellings have internal linkage, definition-before-use and
the same typed body, calls and symbol. This adds no static object,
prototype, extra storage/attribute spelling, aggregate/pointer
signature, redeclaration or static main.

**Substitution.** Insert the optional token in the plain definition
to obtain its previously admitted twin. For an insertion at
token index p, i maps to i + (i >= p); physical byte offsets shift
by seven at the equivalent insertion point. This preserves every
spelling and relative declaration/use ordering, including local
calls before or after the position of the caller's prototype and
the function's own recursive reference. Everything after the
prefix resolves to the same `FN_LOCAL_DEF` and its existing
type/frame/ELF path. Induction over the same ordered body
instructions gives the same call site P and symbol target T,
hence the same local `T-(P+5)` displacement. Output ELF contains
the symbol spelling and machine bytes, not the source offsets.
The preprocessing output and physical locations remain distinct
for the two input spellings.

**Compiler work and failure.** The next token distinguishes the
optional marker from the type that follows, so blindly skipping
it or never consuming it is not equivalent. One existing
`take(T_INLINE)` per local header and no retained distinction
suffice. The same header parser and metadata avoid any source
rescan or layout/emission fork. On a terminal header error only,
the adjacent token at `type_at-1` is either STATIC (plain) or
INLINE (old). Project a rejected plain header to the previous
legacy diagnostic at STATIC. The declaration loop entered with
no error, so this cannot replace an earlier preprocessor,
lexer or declaration diagnostic. The old inline and ordinary
errors retain their first location. A newly accepted plain
header can now expose ordinary later body/use or declaration
errors, matching its explicit-inline twin at the related token
rather than pretending the valid header itself failed.

**Replay.** `test/language/static-definitions.py` and
`STATIC_DEFINITIONS_ORACLE_ARTIFACTS` in the sandboxed Chrome Worker
harness check unchanged zoxide `small`, original typedef and a
public wrapper. Produced objects exactly match the old compiler's
`inline` twin; the original source and its same-length one-word
control also run with pinned GCC O0/O2 and a pinned driver.
The 66,053 results cover all 16-bit inputs plus explicit and
deterministic high words; this is not general Unicode case
folding. The separate test cases check local ABI, true PLT32 and
same-text fixups, collision/early use, unsupported headers,
diagnostic precedence, prior-owned outputs and pinned Make's
selective rebuild. This is one grammar/cursor bound, not a
compiler-host instruction or elapsed-time minimum.

## Opaque byte pointer parameters

**Observation.** A public non-entry function with a fixed arity or
an admitted file-scope static definition can
receive `const char *` and forward an existing parameter to an exactly
compatible positional argument of a source-visible direct call. The
observer sees the pointer's identity, the neighboring argument values
and the ordered effects of the call. The subject cannot dereference,
convert, compute with, overwrite, return or otherwise consume it. A
native caller may supply a valid pointer or null; the compiler does not
need the object's extent, lifetime metadata or string contents.

**Discriminator.** The old qualifier test is reused in the one
parameter grammar context. Both `const long *` and `const char p` distinguish
relevant tokens, and an extra `*`, `[` or `const` after the head makes
early acceptance unsound. One bounded lookahead on the live token range
decides the admitted shape without a new scan or spelling buffer.
Scope and type are independent of machine width: `unsigned long` has
the same carrier but must not match a pointer prototype or call. Reuse
the existing type slots with a distinct nominal code, disjoint from
integer, pair and narrow declaration types. Ordinary scalar/aggregate
matching, ranks, name resolution and first failure rules are unchanged
on old inputs. The only new value is the bound parameter root; the
ordinary type and writability checks, plus the discard check, leave
exact forwarding as its only successful sink. No AST kind, memory
area, target metadata or cross-TU linker type check is added.

**Substitution.** Freeze the current frame-home lowering, with no
cached carrier promised at expression evaluation. Let the existing
aligned eight-byte slot `S` hold the incoming representation `r`.
Ignoring the slot cannot distinguish two admissible values; a dword
load followed by zero extension loses a live high-address value.
One qword load reaches the one-source-read bound in this model:
`RAX := M64[S]; outgoing[i] := RAX = r`. For zero-based `i<6` the
existing register pop delivers the stage; for `i>=6` six pops leave
it at `rsp+8(i-6)` (`rbp+16+8(i-6)` in the callee after its prologue).
Existing slot padding keeps call alignment; old integer widths, pair
alignment and stack restoration stay unchanged. There is no
conversion or pointee access. The prologue spill, outgoing stage and
register pop are separate work. This is not a global ABI or
instruction minimum: pinned GCC O2 tail-jumps in the exact forwarding
witness without a stack frame. No elapsed claim.

**Replay.** Run `test/language/pointer-carrier.py` and the unchanged
Chrome Worker adapter with `POINTER_CARRIER_ORACLE_ARTIFACTS`.
The 152-byte source combines the original typedef and forwarding
definition with an external bridge matching the internal signature.
Its emitted ELF and a register/stack swap exactly match the previous
compiler's *unlinked* unsigned-long shape controls, including REX.W
frame loads and the same PLT32 calls. Separate legal GCC O0/O2 mixed
links use real pointers and verify two simultaneously live equal-byte
buffers with different identities and nonzero high bits, null values,
64 RDX forwardings, 256 register/stack pairs and 256 scalar effects.
A valid wrong permutation fails the observer. Also check the last
argument slot, shadow/restoration, same-width incompatible types,
physical errors, held outputs and pinned Make's selective header
rebuild. Actual Worker-produced objects are independently linked and
checked on Linux, not executed in the browser.

**Local composition.** The same parameter grammar and exact nominal
type apply to the existing `static` and `static inline` definition
path, not to a new declarator, return type or static prototype.
The local parameter test adds just that type; pairs still fail.
Scope, pointer sinks, frame transfer and local symbols are unchanged.
The local call must see the definition, even when another public
prototype changes the order in which function bodies are emitted.
For the chosen direct x86 out-of-line call at opcode address `P`
with target `T`, the five-byte E8 encodes `T-(P+5)`. The range is
bounded by the existing .text cap. The existing private relocation
row and one backpatch suffice; no local RELA or new metadata. The
two forwarding legs preserve the same identity with one backing
slot read per occurrence in the established frame model. This is
not an optimizer bound: GCC O2 removes the local call from this
witness and tail-jumps to the external function.

The local regression uses the intact rg `warn` definition and
an external test bridge matching `warn_as`, not the real diagnostic
body or a whole rg build. A typed peer checks high32 identities,
signed tags, flag zero and exactly one call per input; a separate
local inline witness checks stack slot seven and its scalar neighbors.
Native and Worker objects check both direct-call displacement signs,
one external PLT32 relocation, local/public name collision, exact
static/inline twins and header edit/restore. The prior two refused
static examples keep their historical failures and held files, and
their identical sources now pass as positive tests.

**Unsigned-char pointee identity.** A second distinct opaque
parameter type admits only `const unsigned char *` or `const` plus
a visible `unsigned char` scalar typedef and `*`. A raw `char`,
raw `unsigned char`, and typedef candidate have one shared
star/name/delimiter proof. Each lookahead follows an already live
token. Only a fully shaped typedef candidate needs a binding
lookup: `const T *` must distinguish the same visible name bound
to `unsigned char` versus `signed char`, a different width or a
missing type. Reuse the existing terminal typedef identity once,
with no new scan, copy, cache or retained row. Raw forms need no
typedef lookup. The fixed candidate shape and existing table
are not claims of an optimal symbol-table lookup algorithm.

The two types have the same frame/argument width and the same
blocked operations, but nominal equality is exact. In particular
`const char *` and `const unsigned char *` cannot substitute for
one another in an ordinary call or prototype. The family check applies to the carrier and fences,
not integer rank or return/storage permissions. Neither the
frontend grammar nor the emitted object creates a pointer
conversion or reads pointed-to data.

The exact Otter `first_line` definition forwards `(p,n)` to
the test peer iff `k=0`. Without an established fact about bit
`j` of `k`, discarding it cannot distinguish zero from `2^j`.
The existing dword guard skips the selected-arm loads and
external call for any nonzero `k`; on the selected edge the
two full frame words supply pointer identity and length.
Observed ABI words, prologue/staging, and elapsed time remain
separate. The compiled original, raw-spelling twin and chained
typedef twin match one prior *unlinked* plain-char shape
object; none of those unlike prototypes enter an actual link.
Typed GCC peers test exact identity and lengths with both
pointer kinds, live distinct equal-byte buffers, null, full
u64, and 28 calls/112 skips per main witness. Valid wrong
branch and length mutations are both detected. Use the same
native and Worker pointer suite to check historical output,
same-size typedef edit/missing/restore and Make dependency
behavior. This does not run the real `say_n` implementation or
its call to a `const void *` parameter.

## Borrowed unsigned byte reads

**Observation and type.** A subscript on a directly named
pointer-to-const-unsigned-char parameter, with an existing expression
of exact type unsigned int, produces a nonaddressable expression
value in this subset. Its C lvalue-to-rvalue result is a byte, and
integer promotion yields an int in 0–255. At integer initialization,
transfer, arithmetic, conditional/Boolean and explicit integer casts
the promoted value preserves the required observation. The target
must not infer unsigned int from EAX: at byte zero,
p[i]-1 is negative. No write, address-taking, type introspection
or narrow-object context is admitted. This proof is for defined
operations on live byte arrays; it does not promise bounds checks.

**One parse and one node.** The visible binding and bracket token
distinguish this operation from forwarding or old array access.
The existing bracket parser acquires the index once and retains one
child and the resolved base ordinal in an existing-size AST entry.
No separate address tree, scope row, new storage or extra lookup is
needed. The nominal base, exact index type and delimiter must still
be checked; conflating either the base with an integer carrier or
the index with a signed dword would admit a different contract.
The old array type rule, array address path and ordinary error
precedence remain in the shared parser. Once the new prefix is
recognized, errors can instead point to its index or the now-parsed
operation. Earlier sticky PP/lex errors do not move. This is a
construction and state bound, not a lower bound on all front-end
instructions.

**Substitution in the fixed frame model.** Let P be the full
pointer in its existing frame home and i the uint32 index after
its single evaluation (including effects). If a low-only
producer leaves h*2^32+i in RAX, writing EAX to itself projects
i exactly for every h. An index load or another established
dword producer has already done that projection. Evaluate the
index first: an index call may mutate the selected byte and
clobber RDX. This value expression cannot change the private
parameter binding, even though a separate for-update item can
change it before the read. Read the current home into RDX after
the index, then use
MOVZX EAX, byte [RDX+RAX] to compute the scaled-by-one address
and read/promote the byte together. No intermediate address
spill or architecturally widened load. This also establishes the
full zero-extended result. Widening this direct root alone needs
no MOVSXD because sign-extension equals zero-extension on 0–255;
its source type remains signed int.

For a demanded value, no guaranteed cached facts, two separate
frame homes and ordinary scalar one-memory-operand instructions,
two different bases can select distinct arrays at the same index;
two indices can select different bytes of the same array; and a
pair of arrays can differ only at the selected byte. Each of
these three independent observations is necessary. For an index
already homed as a dword the sequence attains three memory
observations in three instructions (6-byte dword frame load,
7-byte qword frame load, 4-byte indexed MOVZX, 17 bytes total). An already-established index
does not need its own frame load; a low-only call adds its own
projection. This is neither a global target optimizer bound nor
a statement about cache traffic, host/Worker cost or elapsed
time. Existing scopes may avoid the load on an unselected edge;
a general optimizer could also remove unobserved or known bytes.

**Falsification and replay.** The test extracts the exact Ricebox
skip_class routine with its typedefs and a single export bridge.
Nine emitted byte operands and two local E8 sites are checked
against instruction boundaries and ELF symbols, without helper
relocations. A separate typed probe checks low-only call →
projection → full base load → byte operand and distinguishes
the promoted signed result from an unsigned value. Pinned GCC
16.2 O0/O2 objects, native Cozaic objects and the unchanged
Chrome Worker adapter's objects are independently linked.
The test covers 79 bounded class cases through depth 64, byte
values 0/127/128/255, a valid byte-changing index callback
called exactly once on each live edge, index narrowing and
selection, scope restoration, valid wrong-source controls,
CRLF provenance, held outputs and Make's dependent-only
header rebuild. The index and length of each executed case
are bounded by a real allocated extent; no invalid access is
run. GCC O2 can use live ABI registers or fold a Boolean byte
load into a comparison, so the three-instruction kernel is not
a global minimum. This is a single routine's slice, not all of
the regex parser. See test/language/byte-index.py and the
BYTE_INDEX_ORACLE_ARTIFACTS replay in README.md.

**Unqualified unsigned-byte parameter.** A third nominal identity
uses the same star/name/delimiter proof and existing known U8 scalar
identity only in parameter mode. The unqualified raw spelling and
visible scalar typedef need no second scanner or binding. It has
the same SysV carrier, yet does not match either const identity,
nor become writable as an integer or pointer object. It admits
only same-type named forwarding and the fixed-size destination
below. A syntax-only prior refusal of the raw unqualified prototype
is archived before accepting those exact bytes. Bare subscript,
load substitution or general pointer syntax remain refused.

## Fixed-width byte copies

**Contracts and binding.** The existing call resolver handles
ordinary callables and diagnostics before recognizing the unbound
builtin. One effect chooses between two explicit ordered pairs:

    load:  & mutable scalar local, const-byte parameter, literal W
    store: mutable-byte parameter, & by-value scalar parameter, literal W

Resolve each direct identifier once in its own scope. Required
parameter prefix or local suffix, scalar mode and exact identity
are checked before constructing the single node. In both
directions the scalar is nominal unsigned short and literal 2,
unsigned int and literal 4, or unsigned long and literal 8.
The pointer must be exactly the direction's byte type. Matching
carriers with distinct types does not suffice. No role is itself
an address expression. W follows the target object identity,
not the host's sizeof or the target's ABI argument carrier.
Only complete already-decoded literal tokens are checked, not
a low payload, folded expression or runtime size.

Keep the first failure for an unproved former loader prefix:
a provisional dword local projects its earlier place diagnostic
until valid operands close; the old qword source/size ordering
is unchanged. Base failures outside the new nominal parameter
remain old. Accepted store type syntax can reach its own later
place, size and context errors. PP/lex or ordinary name failures
still win earlier. A single effect tag carries the two local
ordinals and origin, no operand AST, address, result or retained
direction field. Only a complete discarded ordinary statement,
optionally grouped, is allowed; it must consume the semicolon
before emitting any of the copy. For clauses and all value
consumers reject. The implementation does not expose the C
builtin's returned pointer or add a general void expression.

**Defined effect.** The x86-64 Linux LP64 target has no padding or
traps for these W-byte, 8W-value-bit unsigned representations.
The caller supplies at least W valid readable bytes for load or
W valid writable bytes for store. The private callee object
cannot be reached through that incoming pointer: its local or
by-value parameter home did not exist in the caller and no
allowed expression exposes it. The caller's destination can be
the same object supplying an argument value; its by-value callee
copy is still separate. Two subsequent destination ranges can
overlap, with ordinary source order and no restrict assumption.
There is no invalid/non-live/racy access in this contract.
A load fills the whole scalar local, not a definite-assignment
check on paths that skip it. A store takes the scalar parameter's
current value, including permitted earlier changes to it.

For load, X = sum_i b_i * 2^(8i) from the W caller bytes, then
STORE_W(X) into the exact destination home. For store, use X
from the scalar home and set b_i = (X >> (8i)) mod 256 only at
the caller destination. Little-endian MOV gives these exact
architectural reads and writes, even for unaligned ordinary
caller bytes; it does not add a typed C dereference. No claim
about physical cache traffic or elapsed time.

**Fixed-home floor and instruction witness.** With fixed private
homes, unknown values and ordinary scalar one-memory-operand
instructions, different live pointer bases and any observed
input bit can change the required output. The whole destination
must be replaced when it differs, and no adjacent bytes
may change. Each direction has three mandatory observations
in this model (two reads and one write), attained without
preclear, LEA, temporary staging or helper call. Load reads the
full pointer home and one m16/m32/m64 caller value, then stores
its frame home. Store reads the scalar home into EAX/RAX, the
full pointer home into RDX and writes one exact m16/m32/m64
value at RDX.
One host emitter selects exact width and direction, with no
extra target branch. With the disp32 helpers, four-byte
copies take 15 bytes and two- and eight-byte copies take
17 bytes in either direction. Prologues, ABI calls and later load return
reads are separate. Pinned GCC -O0 may use short displacements;
-O2 inlines the authentic routines and uses the live ABI
registers for one memory operation before ret. No all-encoding,
optimizer, host-instruction or wall-time lower bound follows.

**Replay.** test/language/ld64-copy.py extracts all six actual
word.h routines, each existing typedef and typed wrappers, and
runs strict pinned GCC and actual Chrome Worker objects linked
against an independent receiver. Preserved ld32/64 objects
check an adjacent live frame local. st32/64 probes check every
bit in a real writable extent, full pointer/stack carriers and
all sentinel bytes, including unaligned, overlapping and
caller-object/by-value-parameter cases. Read and write lanes
alternate in the same Worker without a new exported type
protocol or runtime copy. Pinned Make validates dependent-only
header rebuilds. The failures check preserved owned/raw bytes,
physical diagnostics and exact previously admitted artifacts.
See README.md for the predecessor binaries and Worker replay.

## Unsigned short transport and byte copies

The exact `ld16` and `st16` definitions in Ricebox `word.h`
require both real 2-byte objects and same-nominal arguments
and returns. No arithmetic or conversion is needed in either
body or its typed test wrappers. The original 307 bytes, which
include two actual typedefs and two wrappers, previously failed
at the first return type. A broader byte or signed-short lane
does not follow.

**Context before type rank.** Reuse the declared TY_U16 identity
and existing type/alias resolution. Admit it only for a proven
function head (not main or a qualified result), a bounded
parameter/name/delimiter shape, and the ordinary unqualified
automatic declaration of a scalar without an initializer.
The existing block/comma and namespace/duplicate rules apply.
Casts, array/aggregate/global/const/for declarations, ordinary
assignments, changes and significant operator/statement sinks
remain closed. The existing arithmetic rank predicates remain
unchanged. After transparent grouping, the only accepted value
producers are an already bound A_VAR or an A_CALL with a visible
exact narrow signature. Exact positional argument and return
consumers preserve that identity, not all same-width types or
any assignment conversion. A case such as `return 1;` in a
short-returning function needs conversion and is still refused.
C's prototype rules accept ordinary assignment conversion, and
integer promotions would give signed int for a real U16 operand
on this target. Neither rule is implemented more broadly by
this slice. See [WG14 N1570](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf),
6.3.1.1, 6.5.2.2 and 6.8.6.4.

**Storage and ABI are separate.** Given the existing occupied
downward frame F, object alignment a and extent e, normalize
first to F0 = F + ((-F) & (a-1)), then set F' = F0 + e and
home offset -F'. This is the least extent with the existing
ordered fixed homes: a smaller padding does not align the
new home, and a smaller extent does not hold its complete 2, 4
or 8 bytes. The occupied interval [RBP-F', RBP-F0) is disjoint
from earlier homes and naturally aligned. Old pair alignment
is 4; old ordinary dword/arrays remain multiples of four;
qwords round to eight. If no U16 is stored, F mod 4 is zero
at every step and these equations reduce exactly to the old
home and frame sizes, including the fixed cap. Local binding
rows, resolved storage metadata, outgoing slot count, ABI
stack alignment and frame cap are unchanged.

Per [x86-64 psABI](https://gitlab.com/x86-psABIs/x86-64-ABI/-/blob/master/x86-64-ABI/low-level-sys-info.tex),
U16 occupies one INTEGER argument position (the usual six
registers, then eightbyte stack slots) or the return register.
Only the low 16 bits belong to the value. The in-register home
store consumes its exact low 16 bits, and MOVZX reads just m16
from an incoming stack slot or from a bound home. MOVZX to EAX
also zeroes the hardware upper bits with no separate mask.
A same-type call result forwarded without a home is low16-only,
not a new upper-bit guarantee; the existing outgoing eightbyte
staging may hold unspecified excess bits and the consumer never
requires them. No register poisoning or malformed mixed ABI
tests are used.

**Copy and lower-bound models.** Apply the shared fixed copy
effect with W=2, not an extra memcpy routine, general address
operand or result. Load from two defined caller bytes into
x=b0+256*b1, store its low 16 bits to the exact local; later
reload or return observes x. Store from the current by-value
U16 home: write b0=x mod 256, b1=x div 256 to the two defined
destination bytes with no adjacent store. Change b1 with b0
fixed, or change the pointer with x fixed, to distinguish each
required read/write. With current private homes and the
ordinary explicit single-memory-operand instructions, each
direction needs two reads and one whole write. Exact target
witness in the authentic 1096-byte object:

- ld16: `48 8b 85 f8 ff ff ff / 0f b7 00 / 66 89 85 f6 ff ff ff`
  (17 bytes), then a separate `0f b7 85 f6 ff ff ff` return
  reload from the chosen home.
- st16: `0f b7 85 f6 ff ff ff / 48 8b 95 f8 ff ff ff / 66 89 02`
  (17 bytes). The preceding home store consumes SI, not ESI.

These are architectural two-byte accesses even to a valid
unaligned caller span. No assumption about cache traffic,
private-home optimization, runtime speed or compiler wall
time. With live ABI registers and no externally observed
private home, pinned GCC -O2 reaches a different floor:
`movzx eax,WORD PTR [rdi]` for load, `mov WORD PTR [rdi],si`
for store, then ret. So three is not an unconditional runtime
instruction minimum. Neither direction extends or reads more
than its proved object or incoming source. A separate caller
object may provide both an address and by-value argument,
or sequential destination ranges may overlap; the callee
home is distinct and no restrict or address-escape premise
is needed.

**Production correspondence and replay.** One existing
binding/type/AST/call path, exact-width frame/load/store
helpers and the same two resolved copy places. No retained
type/AST payload field, size normalization pass, second
lookup path or old fallback for this effect. Compile-time
checks and emitted host code size do change: this linked
native build has .text 136302→136599 and .rodata
20808→21112 bytes; Wasm 163310→162714 bytes (including
shared emitted helper layout changes). Reserved state,
61 initial pages, 22 exports and zero imports/growth
remain unchanged. None of this establishes a compiler
elapsed-time improvement.

The fixed-copy gate checks exact real source, old CLI and
actual sandboxed Chrome Worker refusal/held outputs, new
native/Browser ELF equality and pinned GCC 16.2 links in
both directions. Replay all 65536 uint16 values with true
two-byte arrays, offsets and sentinels, narrow ABI register
and stack slots 7/8, exact adjacent and aligned frame homes,
effects of nested calls, and defined overlap and by-value
caller alias. Only the existing compiler declaration scopes
and value-transfer gates open. Historical separate raw/alias
prototype cases and conversion rejections retain exact old
input/receipt, and demonstrate the intentional admission
or diagnostic transition. Pinned Make rebuilds the one
dependent object and successful same-Worker edit/reject/
restore replays hold earlier bytes. No whole-header,
signed narrow, generic ABI, promotions or arithmetic claim.
## Borrowed byte offsets at calls

The exact `lower` routine uses `st64(d + i, lower8(ld64(s + i)))`
for an unsigned 32-bit byte index i. The unchanged `ld64`, `st64`,
`lower8` and `lower` bodies, their original typedefs/ONES and a
typed test wrapper are 735 source bytes. The old compiler reached
its integer-type guard at the comma after the first offset; removing
both offsets only isolates that boundary and is not equivalent code.

**One typed root.** An ordinary direct call already has one resolved
Fn. By token order, only a visible declaration supplies an offset's
nominal expected type. Read that formal once for this positional
argument and reuse it (and visibility) for matching. The existing
Pratt expression parser receives that expectation only at the root
of this direct argument. Other expressions, recursive operands,
casts and whole-argument grouping use its ordinary mode. The only
enabled node is `p + i` at the argument's comma or closing parenthesis:
p is a resolved bound unsigned-byte parameter A_VAR, with exactly
the visible formal's const or mutable type; i is an existing exact
unsigned int expression in the original lower corridor.
The signed-long case below keeps this same root and fixed home.
Grouping either operand is fine; grouping
the entire offset as `sink((p+i))` does not enable the mode. No
pointer conversions, lvalue, chained address, result, general
subscript/dereference, arithmetic or computed memory builtin places.

The unattached A_VAR already holds the bound pointer slot and
type. Changing its tag and setting its single index child needs no
extra node, copied address, name lookup, parser pass or layout
field. If the token after the canonical RHS is another operator
or an invalid tail, the original integer guard wins at that token,
rather than admitting a provisional pointer and inspecting later
operators. A fully admitted argument followed by a bad argument
count is still rejected, but may report the later error; its exact
historical bytes and error are archived. The original copy/byte
read and plain forwarding remain on their existing paths.
A nested ordinary call can independently check its own direct
argument, not pass this expectation into an arbitrary expression.
No successfully built A_BYTE_OFFSET reaches outside typed call
argument evaluation.

**Fixed-home observation and substitution.** For valid C live-array
positions, let P be the full borrowed byte parameter value and u
the once-evaluated unsigned 32-bit index. The expected pointer is
P+zext64(u) (one byte per element); no memory behind P is accessed
by this expression. Canonicalize u through the existing typed
transfer to RAX. The original unsigned dword home load writes EAX;
a low-only typed call result uses the existing `mov eax,eax`
projection. No unspecified high register bits can change the
address. Fetching the pointer *after* index evaluation is valid:
the by-value home is not source-addressable or assignable during
that value expression, while the index may invoke an ordinary call.
A separate checked for-update item can change the home between
expressions; do not cache it across those items. Preserve existing call
staging order and once-only effects; C does not require argument
evaluation in that order.

Given this RAX value and P only in its fixed frame home, choosing
between two different valid arrays with the same contents and index
requires one observation of that full home. One ordinary instruction
attains the observation and addition together, `add rax,qword
[rbp+disp32]` (REX.W/opcode/modrm/disp32 = seven bytes in the
existing encoding family). No separate RDX load, LEA, live
register across the index call or intermediate spill is needed.
Flags are dead at this argument value boundary. In the actual
unchanged lower object, d+i at 0x1a8 and s+i at 0x1c1 use
`48 03 85 f8 ff ff ff` and `48 03 85 f0 ff ff ff`; each
follows `8b 85 e8 ff ff ff` for canonicalizing the index from
its original dword home. The 7-byte count excludes producing
u as a value, the existing ABI prologue/call staging and all memory
in the called copies. A short displacement or a live-register
allocator is a different model; this is neither a global x86
bound nor any compiler or target elapsed-time claim.

**Execution and replay.** Actual GCC -O0/-O2 and Cozaic objects
link with the typed independent driver. All reached loads and
stores act on defined full eight-byte chunks of live allocated
ranges, n=0 does nothing, caller slack is present even in the
last partial chunk, and the existing per-iteration read-before-
write behavior is preserved for disjoint, same or overlapping
ranges. This is not memmove. High-byte input bytes are not
folded as ASCII. The actual fixed loop and conversion body,
not a substitute helper, are checked on 455 such cases.
A separate typed bridge checks 64 pairs of addresses with
nonzero high bits, 128 index call effects and a seventh
argument with its preceding tags, without injecting register
bits or exercising undefined memory behavior. GNU Make
rebuilds just its dependent object and executable on header
edit/restoration; a valid changed conversion is distinguished.
The actual sandboxed Chrome Worker returns the same ELF,
retains old owned output through rejection/restore, and its x86
objects are linked and executed by the native test driver.

Native and target/Wasm dimensions are kept distinct. The
735-byte source produces a 1520-byte x86 ELF, .text 600,
four resolved local CALLs and no relocation. In the linked
compiler itself native .text is 136599→137431 bytes,
.rodata 21112 unchanged, Wasm 162714→163046 bytes. The
Wasm Pratt body 3407→3614 B and argument matching
341→320 B are compiler bytecode sizes, not instruction
counts for the emitted x86 or a speed measurement. Existing
mutable-state extents and Wasm 61 pages, 22 exports, no imports
or memory growth are unchanged. See `test/language/byte-offset.py`
and its existing Worker replay in README.md; no whole word.h claim.

## Backward byte search and scalar operations

**Accept the unchanged code.** The 681-byte test unit extracts the
original `last_slash`, `ld64`, `zeros`, four typedefs and ONES
from `ricebox/toolchain/word.h`, with only a test wrapper. Three
narrow closures remove its independent old refusals: the qword
arm of `i > 8 ? i - 8 : 0`, the exact signed-long direct call
argument in `ld64(p+s)`, and a direct unbound `__builtin_clzll(c)`.
No test-only source translation, linked stand-in, alternate compiler
or claim about the whole header.

**Choice.** If both arms have admitted integer ranks and one is
64-bit, use their common type T, regardless of the condition's
type and value. On LP64, (long, unsigned int) chooses long
because long represents all unsigned int values; (long long,
unsigned long) chooses unsigned long long because their widths
are equal, with the greater rank belonging to long long. The
existing branch evaluates its condition once at its own width and
executes one arm. Lower each arm with the existing `emit_as(T)`
in its own branch. From a dword, extend signed with sign and
unsigned with zero, including the modulo-2^64 view of a signed
value selecting an unsigned T. A full-width arm already
supplies every bit. No new runtime tag, store or merge temporary
is needed, and no lvalue is produced. A high-only condition
distinguishes dword truth from correct truth, and independently
observable calls in the two arms prohibit running both.
Zero-extending a selected signed −1 or sign-extending unsigned
0x80000000 produces the wrong result. This holds at the
branch/value interface, not a fixed instruction count for all
possible branch implementations. Old dword arms take the exact
old path; disallowed types retain the old first diagnostic.

**Offset.** The original direct typed argument guard now also
accepts an exact signed long index, not another integer rank or
expression context. If p is the q-th position in a live
L-byte array and r is the signed index, defined C requires
0≤q+r≤L and the consumer may not read a one-past result.
At this boundary the x86 address is `(p+r) mod 2^64`; keeping
the full signed-long bits yields that address for every valid
position, including a negative r. Evaluating r first cannot
change the private pointer home, even when r calls. One
observation of the full home and one addition are required:
same r in two live arrays, or unequal valid r in one array,
can give unequal results. With r in RAX, the existing
`48 03 85 disp32` fuses the home read and the add.
The authentic object has this seven-byte ADD at 0x124,
after the ordinary full-width read of s. No new AST row or
projection, and no new pointer sink or storage.

**Leading zeros.** The exact no-ordinary-binding spelling
`__builtin_clzll(x)` uses the same one-argument parser as CTZ.
The child is evaluated once and converted to unsigned long
long, then the result is int. For a nonzero converted input
x, BSR64 gives the top index m in [0,63]. Therefore
`63−m = m XOR 63`; the full RAX value was already in [0,63],
so XOR on AL leaves canonical EAX/RAX. A bare BSR or BSF fails
on x=1 (correct result 63); an AL-only operation cannot
observe high bits. In the fixed accumulator bit-scan plus
immediate-complement family, BSR64 requires four bytes and
`xor al,0x3f` two. Both execute here, at 0x1c6/0x1ca:
`48 0f bd c0 34 3f`. The ensuing source subtraction remains
a separate operation. Pinned GCC O0 uses BSR plus XOR with
a full destination; GCC O2 folds the surrounding 63−CLZ
consumer. Neither an optional LZCNT nor that fusion is
required or added here. No guarantee for zero inputs, all
instruction sequences, CPU throughput or elapsed time.

**Composition and replay.** If n>0 the caller supplies at
least max(n,8) initialized readable bytes, arbitrary alignment.
While i>0, s=max(i−8,0), so [s,s+8) is in that allocation
and d=i−s is 1…8. The count 64−8d is 0…56 and the mask
keeps only the lower d bytes. For each byte the `zeros`
low-seven-bit sum is at most 254, with no cross-byte carry;
after XOR with the slash word, flags at bit 8j+7 correspond
exactly to slashes. `if(c)` guarantees nonzero CLZ.
The highest flag divided by eight identifies the last slash
in that window. Windows move left until such a flag or i=0.
Nothing is read at n=0. A slash at index 0 and no match
both return 0, so even in a fixed max-eight-byte probe model
the whole worst-case search is not claimed tight.

Run `test/language/last-slash.py` and the real Worker replay
from README. The emitted x86 object is 1472 bytes, .text 574,
with three direct local CALLs and no relocations. Native and
Chrome emit the same bytes and 210 PP tokens match pinned GCC.
Independent typed GCC/Cozaic mixed links check 39,081 defined
buffer searches, 2,048 choice values/effects, 134 same-array
addresses and 1,088 CLZ/effect cases. GNU Make selectively
rebuilds and restores one changed header consumer; valid
changed delimiter and mask-less variants are distinguished.
Old admission boundaries, first diagnostics, CTZ/copy and
dword outputs are checked against the actual predecessor;
the same Worker retains its owned output through edits and
refusals. The new host checks and two simple target opcodes
reuse the current AST and output/storage paths, not a second
pipeline. Compiler-host binary costs are separate: native
.text 137271→138327 B, .rodata 21112→21208 B and Wasm
163052→163748 B in the pinned build. No added static mutable
storage, imports, exports or memory pages (61), and no
elapsed-time claim.

## Sequenced for updates and borrowed steps

**Exact contract.** The 1039-byte test unit extracts the original
`eq`, `eqi`, `ld64`, `lower8`, their typedefs and ONES from
`ricebox/toolchain/word.h` and adds two test entries. It changes
neither body or any header language. The old compiler rejected
the update list at line 14, column 24. Removing both pointer
updates compiles but fails the independent byte oracle on valid
buffers. Do not replace or modify the original as a compilation
strategy.

**Update ordering.** In the existing physically framed third
`for` clause only, admit nonempty top-level comma-separated
discarded items. If `E_j` is the jth item, the observed state
transition is `S_(j+1)=eval_discard(E_j,S_j)`. Each independent
effect can observe that the prior item completed. Skipping,
reordering or re-evaluating an item can change the trace even
when none of the result values is used. Emit each item once in
the same deferred slot after the body. The existing continue
edge targets the first update, the backedge follows the last,
and a break, return or false condition bypasses the updates.
No list AST, storage or runtime work for the comma itself.
One bounded re-entry per item uses the existing expression
arena. Keep the original parenthesis scan, body-first error
precedence, name scopes and for initializer/test. Call commas
are still consumed inside ordinary call parsing. A nested
comma operator and a fixed-copy statement effect in this
clause remain rejected. A newly recognized separator can
expose a later diagnostic; retain every prior error before
it rather than translating or masking the new first error.

**One private home RMW.** Only a complete discarded update
root can admit `p += k` with a bound const unsigned-char
parameter and an already parsed pure int or unsigned int
constant leaf k in 1…127. This type gives a const pointee,
not a const binding. No arbitrary compile-time folding,
general pointer assignment/value, other pointer type or non-update
clause is added. For p=&A[q] in a live L-byte array and
0≤q+k≤L, C assigns &A[q+k] to this binding. The machine's
full-address addition agrees on that defined domain; no
pointee is touched. Even an ordinary one-past result is
only forwarded for identity, not read. A nonzero step
changes the old pointer. Independent bindings and a later
observation of the updated home require observing and
updating the full scalar in this fixed-home model. A valid
aligned-array witness crosses a low-byte boundary, so just
changing the low byte is incorrect. This is not an
information bound on physical byte traffic. The side effect
has no expression result and reuses its unattached name
node. `writable()`, the per-function frame and general
value emission never gain a pointer assignment case.

Install parameters first. With F_0=0, slot widths ≤8 and
alignment dividing 8, F_j≤8j implies the next aligned start
is ≤8j and F_(j+1)≤8(j+1). At the historical 16-parameter limit the
eight-byte pointer home at negative frame end was therefore
at −128…−8. The current 127-parameter profile uses disp32
for any home outside the proven short range. Later locals do not move it. The current pointer
and given immediate need no register materialization,
temporary home or spill: `48 83 45 disp8 imm8`, 5 bytes,
is one non-atomic m64 ADD in the fixed RBP/immediate family.
The sixteenth-slot test really decodes `48 83 45 80 7f`;
0x80 means −128, not +128. No claim about another register
allocation or all-ISA instruction lengths (e.g. INC for a
specialized stride 1). This step never exposes the private
binding address. It may change between items, but not
inside a value expression that reads it, even if an index
calls out. An ordinary nested direct argument offset uses
the current home, not a value cached across updates.

**Composition.** For n=8Q+R with 0≤R<8, each input supplies
8(Q+[R>0]) live initialized bytes, including any required
tail padding. Chunk j begins with n−8j remaining and both
bases advanced by 8j. A mismatch returns before updating.
On success the exact n subtraction and two pointer updates
take the next state in order. At R=0, `!n ||` skips the
tail reads and would-be shift by 64; the bases may be
one-past, or n=0 may have been passed with null. At nonzero
R, 64−8R is 8…56 and the mask checks exactly the first R
bytes of the live final word. The existing lower8 folds
only ASCII uppercase bytes in the first input of eqi
without cross-byte carry. No claim for volatile, missing required padding,
or out-of-range inputs.

In a separate max-eight-byte observation model for two
disjoint input spans with no cached facts, each unseen
logical byte can distinguish otherwise equal inputs. For
eqi, lowercase equal letters and one different letter
witness that necessity as well. Thus at least ceil(n/8)
probes per side are needed on the equal path, which the
original source reaches in this model. Not a statement
about aliases, SIMD, the compiler's own work or elapsed time.

**Replay.** Native CLI and the actual Chrome Worker adapter
return the same 2096-byte x86 ELF (.text 1140); pinned GCC
has the same 348 preprocessed tokens, not necessarily the
same ELF. Independent decoding finds four 5-byte home
updates at 0x1c6/0x1cb and 0x31a/0x31f, twelve direct local
calls and no relocations. Continue targets the first item;
the zero-remainder jumps skip tail calls. On pinned GCC O0/O2
and mixed typed link combinations the byte oracle checks
36,420 comparisons plus 197 loop traces and 1,469 address
events, including signed displacement, an ordinary 16th
argument, one-past values and visible low-byte carry. Actual
Worker objects link under the same driver. Make rebuilds
only the affected object and executable on a one-byte
header edit and restore; folding B…Z instead of A…Z is
a defined, independently distinguished mutation. See
`test/language/for-update.py` and README for the replay.

The linked compiler adds host conditions, not zero work.
In this build native .text 138327→138999 B and .rodata
21208→21216 B; Wasm 163748→164385 B, with no added mutable
static state, pages (61), imports, exports or memory growth.
The generic emitter's Wasm body size stays 3000 B; the
discarded-statement body 1022→1285 B contains the new
single-step byte emission. These are static compiler
sizes, distinct from source-machine operations or timings.

## Plain-char reads and discarded increments

The test compiles the 178-byte `same` extraction from
`ricebox/toolchain/word.h`, with only a typed public test
wrapper. The old compiler refused its first star at 2:10;
a scratch-only read-call stand-in reaches the other blocker,
pointer postincrement. Neither the stand-in nor a source
rewrite is used to build the authentic object.

**A demanded signed byte.** A direct `*ID` can read only a
named formal of exact `const char *` type, using the current
scope and one byte. Check the live identifier before its
successor and do not accept a postfix prefix such as `*p++`
or `*p[i]`. This path produces a promoted `int` for already
admitted integer value contexts, not a char lvalue, pointer,
addressable object, bare discarded read or new narrow ABI.
Grouped or unary-plus forms of a bare discarded read remain
rejected. In this x86-64 signed-char profile, byte b means
b below 128 and b−256 otherwise; zero-extended data would
look equivalent in `same`'s truth/equality but not in the
signed-value checks. Writing all of EAX leaves the high half of RAX
zero; a real long conversion of this int still needs the
ordinary signed extension. The old unsigned-byte nonnegative
rule does not apply here. Explicit unsigned-int then long
views retain their projected unsigned bits.

With the pointer only in its private RBP home and no cached
address/data facts, distinguish two valid home values that
select different arrays, and two possible data bytes at
the same home. The selected scalar-accumulator construction
must read the full home and then the chosen byte; one ordinary
memory operand cannot indirect a loaded address by itself.
The existing at-most-16 parameter/8-byte-alignment proof
places each borrowed home at signed displacement −128…−8.
`48 8b 45 disp8` and `0f be 00` do the two observations in
seven bytes, yielding the signed byte in EAX. No wider
pointee access or new scratch carrier. This is a fixed-state
read bound; a register-held pointer, a separately demanded
wide result, or a context observing only the zero predicate
can have a different encoding (pinned GCC O2 uses such
freedoms). It is not a global speed or byte-length claim.

**A discarded binding effect.** Only direct `p++` on an exact
named plain-char pointer parameter, as a complete ordinary
statement item, updates the private by-value pointer home.
All other uses, including inside value expressions and for
init/condition/update, lack that context. The C postincrement
result is discarded; only &A[q+1] replaces &A[q] in the
binding on the defined same-array/one-past domain. The home
cannot escape or be assigned during evaluation of any value
expression, although a separate completed statement item
can change it. A later read uses the current home; no data
behind the pointer is written.

A standalone postincrement can be followed by more of the
same exact effect at commas, in source order, with a mandatory
semicolon. No heterogeneous or value-producing comma list.
The old fixed memcpy still requires its semicolon before
emission; a fixed copy in a later step slot is rejected
before calling its emitter. There is one shared home-step
sink with the old for-update form. Its previously unused
step immediate zero distinguishes the new implicit increment;
old `+= 1` still emits the prior five-byte ADD.

Two different live pointer states and a subsequent user of
the new value distinguish omitting the home observation or
update, and 255→256 within an aligned live array distinguishes
a low-byte-only change. For the specified current RBP home
and no already materialized pointer, `48 ff 45 disp8` is a
four-byte m64 INC, one ordinary logical home RMW. At the
sixteenth parameter it really uses displacement byte 0x80.
The adjacent INCs for two distinct homes follow the source
order. No universal byte bound, physical traffic guarantee,
or assertion that pure commuting or repeated updates could
not be combined in another implementation.

INC leaves CF unchanged, unlike ADD; this is harmless here.
A `jump_if` emits its own adjacent TEST and Jcc; no step
can occur between them. Fused negated-long statements still
call that helper. SETcc, ternary and short-circuit flag
consumers are inside the value expressions where the new
effect cannot appear. The exiting loop and else edges jump
unconditionally or recompute their condition. Each subsequent
step itself does not use CF. The admitted C/ABI has no
flag-as-value observation. The real object has INCs at
0x5a/0x5e, an unconditional backedge to the new condition
read, fresh TEST/JE at 0x20/0x22 and 0x52/0x54, and five actual
signed one-byte reads. No live flag is carried across either step.

**Equality and control checks.** Both actual input views are
live NUL-terminated arrays. Equal nonzero bytes are consumed in
pairs; either zero or the first mismatch stops the loop, and
the final equality uses only the two then-current live bytes.
An exactly one-byte empty array is valid. In a separate
arbitrary, disjoint, byte-probe model, each unseen byte of
an equal n-byte pair through its terminating zero can be
altered (choose an allocation with a spare later zero),
so 2(n+1) input observations are needed in that model.
The existing unoptimized routine can repeat reads; neither
full-loop optimality nor elapsed improvement is asserted.

Pinned GCC and mixed typed links compare 6,438 defined
string cases, all 256 signed bytes across 1,536 value/view
checks, and 22 step/control traces with no invalid memory
or nonstandard register assumptions. Native and the actual
Chrome Worker return the same 1032-byte ELF (.text 194);
64 preprocessed tokens match the GCC oracle. Make rebuilds
only the edited header consumer and executable, and restores
the original object; a valid same-length comparison edit
is separately observed. See `test/language/plain-char.py`
and its existing worker integration in README. Tests keep
the old unsigned read, fixed-copy and for `+= 1` objects
exact, and replay the new diagnostics from an owned object.
A narrow old test changes status only for its exact discarded CRLF
`p++;` source; the exact old naked `*p;` stays refused at the now
understood statement boundary. Both previous histories retain their
source, diagnostic and held products.

For the compiler itself, native .text is 138999→140407 B and .rodata
21216→21312 B, with unchanged mutable state. The linked Wasm grows
164385→165721 B; it retains 61 pages, 22 exports, no imports or
memory growth. The discarded statement's prior inline ADD is now
in the one shared step sink (linked Wasm 581 B, both encodings);
the signed-read case is in value emission. These are static linked
code measurements, not instruction execution counts or timings.

## Aligned byte cursors

**Carriers and scope.** The whole unmodified Ricebox word.h is
the acceptance fixture. The addition is one initialized automatic
const-unsigned-char pointer per declarator statement, with the
existing visible unsigned-char alias spelling as well as raw type.
The pointee is const, not the private binding. The parameter,
local and cast type heads share existing tokens, with respective
closed tails before alias lookup. Existing typedef order and
unshadowed checks apply: an earlier visible file typedef cannot
be the name of an admitted parameter or local; a later typedef
cannot be seen at an earlier token. Thus no second variable
lookup is needed at the type head. A live initializer-binding
name must hide an outer same name; reading its value early would
read an uninitialized home, not the outer address. The existing
mode field has a pending state until successful initialization;
all paths needing a value reject pending and scope/reuse assigns
the complete next mode. One existing 8-byte aligned frame home
and ordinary emission of the initializer produce one store,
without a new retained row or pass.

The exact value can be forwarded to a prior visible matching
formal, through the existing carrier. A different in-array pointer
or a distinct equal-content live array distinguishes a wrong
full-width pointer observation at a typed receiver. The new
views from a named const-char formal to ULONG or const-unsigned-
char pointer, and from an ULONG address expression to the latter,
keep the same 64 bits. This is the pinned x86-64 LP64 address
interpretation, not a general ISO C provenance theorem. The
integer-origin view refuses direct constant leaves (including the
two limb full literal), not all constant expressions. No implicit
integer/null conversion, arbitrary type compatibility, address
validation or pointer homes that escape. Any exercised read or
arithmetic must satisfy its pointee/range contract. Existing
parameter-only offset, subscript and copy places do not extend
to the local just because it has the same nominal forwarding type.

**Signed difference and views.** A matching byte pointer pair
can subtract when at least one root is an initialized named
automatic cursor. For live elements of one array (or valid
one-past) and a representable offset, element size one makes
the complete address difference exactly signed LP64 ptrdiff_t.
Both input values independently matter, and a zero-operation
identity cannot produce their difference in the fixed uncached
uncomputed-result model. The checked pair uses the existing
wide subtract lowering, including its temporary, not the
arithmetic-conversion rule on pointer operands. The old
formal-only subtraction still refuses. LONG to ULONG explicitly
converts modulo 2^64; a held qword needs zero *additional target*
instructions, but the typed rvalue must not be lost. A negative
signed difference compared to zero, and the logical right shift
of the unsigned view of that same value, distinguish wrong type
with otherwise correct address bits. No other same-width views
or pointer comparisons.

**Discarded step.** One complete ordinary statement admits
automatic cursor += with an existing pure dword leaf 1..127,
alone or with one final existing writable named automatic
integer scalar assignment. No step result or generic comma.
Validate the final assignment and semicolon before either new
effect, then perform the private home addition before the scalar
RHS. This can be observed by a typed call in the RHS. The parser
keeps only slot and stride across its existing expression arena
reset; an invalid arbitrary initializer/tail is not interpreted
as an assignment child. Fixed-copy, old parameter for-update
and old plain-char postincrement are still separate closed
contexts. Holding a pointer cannot expose or mutate its home
within an ordinary value expression.

Bounded RBP homes end in signed offsets -32768..-8.
The original 16 formals fit signed disp8 (16x8); locals and
formals outside that short range use disp32. With the bound private slot and immediate, a
following observer can distinguish before vs after, so one
home RMW is necessary in this concrete model. A single x86
m64 ADD achieves it: 48 83 45 disp8 imm8 is 5 bytes, or
48 83 85 disp32 imm8 is 8. The actual authentic slen uses
-16 and the 16-formal stress fixture uses -136. Old parameter
strides and postincrement packets stay byte-exact. No later
conditional branch observes a step's flags: the backedge goes
to a fresh value load and TEST+Jcc; the scalar RHS likewise
forms its own conditions. This is not a minimum over register
allocations, compiler instructions or elapsed execution.

**CTZ64.** Only exact fallback __builtin_ctzll uses the existing
bit-count argument/visibility route, after ordinary lookup.
Convert once to unsigned long long, require nonzero for defined
execution, and return signed int. BSF64 on RAX writes the first
set bit index 0..63 to the full register, already canonical in
EAX. A nonidentity map (e.g. RAX=2 must produce 1) requires at
least one operation in the fixed unknown nonzero RAX operand
model. The single 48 0f bc c0 achieves it without a BMI feature
or software fallback. No guarantee or evaluation of the builtin
at zero. The old dword CTZ and CLZ64 shapes stay unchanged.

**Composed caller contract.** Let s be a char view of byte a
in a live initialized 8-aligned byte array. There is a first
NUL at a+n. Every aligned word covering the range from a to
a+n is completely live and readable, including any bytes before
s or after that NUL within the first/last words. Reconstruct
alignment only under the pinned little-endian address model,
same array and representable delta. With r=a mod 8, the first
block starts at a-r. Count 8r≤56, so (1ull << (8r))-1 sets its
first r lanes to FF (ignoring any preceding zero). The zeros
low-seven-bit add has no carry between lanes and leaves just a
high bit for each zero byte. Subsequent iterations advance 8
then load one whole block. At the first nonzero mask, ctzll is
8k+7 and its signed int right shift gives the first zero lane k.
The signed byte difference d=p-s may be negative (including
n=0); casting and adding gives (d+k) mod 2^64 = n. An unread
earlier block can conceal an earlier zero; an unread terminal
block can conceal that its supposed first zero is nonzero, with
another live zero later. Thus in the fixed aligned-block model,
the subclass with padding for that alternative needs at least
floor((r+n)/8)+1 caller-word observations without cached facts;
this code takes exactly that many. Not a bound for
unaligned/SIMD/gather paths, or for private stack traffic.

Run test/language/slen.py and SLEN_ORACLE_ARTIFACTS through the
existing Chrome runner (README). The actual pristine 3,908 B
header and exact 641 B extract match pinned GCC's 1,170/212
tokens and typed x86 behavior for 5,040 padded lengths each.
The test-only blank of slen proves unchanged prior sibling
code (rel32 calls resolved by symbol); it is never a substitute
for compiling and executing the intact extract and header.
Test view bits/identity, signed versus unsigned difference,
ordered effects and reuse, nonzero high-bit scans, original
refusals, one changed defined shift through Make, and repeated
Chrome objects/diagnostics/retained output. The worker compiles
to x86 ELF; its output is linked with native oracle drivers.
No inference about arbitrary pointers, unsafe inputs or time.

## Direct ordinary string arguments

The admitted leaf is one unprefixed double-quoted token in a
complete positional argument of a visible direct call, with exact
const char * formal and comma/close immediately after the token.
The ordinary array is char[n+1], static duration; it decays to the
same object's address and adds pointee const in this context.
The existing direct-call sequence transports that full address
without an intermediate runtime copy or helper. No reading of
padding, mutation of the array, pointer arithmetic with the
literal, other pointer/vararg context, phase-6 concatenation,
numeric escapes or alternate execution encoding. C does not
promise different addresses for different literal sites; the
current layout allocates separate arrays and promises a stable
address for a given site during one execution, not across builds.

**Spelling and origin.** One 12-byte Tok holds the offset and exact
extent; no payload arena. Ordinary printable ASCII, the C11 simple
escape map shared with character literals, and the closing quote
must be certified before parser use. Without prior validated
facts, an unseen interior byte or escape can change admissibility
or extent; e.g. replacing an ordinary byte with a quote changes
the first close, an invalid escape changes acceptance. In the
scalar byte-query model this requires covering those bytes. The
forward scanner observes each byte up to that boundary once in
its C source traversal, not a universal lower bound on linked
loads, native instructions or cycles. The raw compiler consumes
already-preprocessed source; original-file pp_feed still rejects
intact trigraphs and unsupported splices before include I/O.

Original L/u/U/u8 adjacent to a double quote is not a name to
expand. Older plain-line replacements (including an empty
macro) could erase that fact. Check the same maximal name and
shared literal-prefix predicate before acting on a matched macro;
no new scan on a name miss, and do not touch old single quotes.
Macro argument/body/rescan and paste already preserve an actual
prefixed quote as one token, and emit a gap for independent
name and quote. The direct compiler lexer independently rejects
the prefix at its opening quote, only after the old ID row's
capacity check. A separate white/comment gap allows an actual
name macro to vanish; # creates a new ordinary token, not an
excuse to drop the old prefix. Existing no-expansion/old PP
grammar and physical mapping apply. This is not general CPP
lexing or different object-macro, conditional or phase-2 syntax.

**One live emit and final bytes.** The admission context cannot
pass through generic subtree recursion and the delimiter leaves
no second operator over this leaf. Each node belongs to one call,
each call visitor evaluates its argument subtree once, and
separate definitions/statement arms have separate token
occurrences. The declaration and for-update boundary sweeps
neither parse nor emit this leaf; the actual update parses and
emits once after the body. This is compile-time ownership, not
how often a loop uses an address at runtime. The new T_STRING
row's unused value links it to the prior live site only after
both the shared Rel limit and complete seven-byte emit succeed.
The head is reset before subsequent body emission; re-lex writes
every admitted row again. There is no index arena or read of a
failed or stale row.

Final ELF serialization extends the existing .rodata after old
readonly words, walking only the live sites. The representation
doesn't cache decoded content: an equal-size change from \\n
to \\t is invisible in the span fields but changes the payload.
Read the retained bytes to decode directly into the final
section, not as a second search for a delimiter or an intermediate
decoded buffer. Under an arbitrary old destination, an unshared
array needs n decoded byte cells plus one terminal NUL. This
does not count whole target memory stores, require no sharing
between sites, or prove a full compiler/cold/repeat latency bound.
Old alignment outside the section is not literal storage.
Only a completely written array converts its old live link to
the section offset. Early refusal preserves raw output; failure
during final serialization may leave a raw prefix, never a
published .o/.d or Worker-owned object. The latter's previous
owned result survives both error phases.

**Target packet and relationship.** With arbitrary incoming RAX
and the existing result carrier, zero operations cannot always
establish the linked address. One 48 8d 05 disp32 LEA suffices
without a payload read or flag effect. The sections' separate
link locations are unknown when compiling; unlike a private CALL
within .text, a fixed compile-time displacement in the hole
fails in a legal layout with a different .rodata placement. One
existing front-side Rela references an anonymous STB_LOCAL
STT_SECTION symbol only when literals occur, after old local
function symbols and before the global boundary. There is no
new section or name. For local section address S, literal offset
d and disp32 field at P, R_X86_64_PC32 writes S+(d-4)-P; RIP=P+4,
so the computed address is S+d in the same linked object.
Require signed-disp32 reach in the existing x86-64 small layout
(also normal PIE); no arbitrary large model, symbol interposition,
global encoding optimum, or instruction-count-to-wall claim.
No-literal objects keep old section indexes, symbol order and
old PLT/GOT/private-call bytes. The compiler adds a scalar head
and some bounded branches, not a zero-host-overhead claim.

Reproduce with test/language/string-arguments.py and
STRING_ARGUMENT_ORACLE_ARTIFACTS in the actual Chrome runner
(README). The authentic unchanged Otter callback definition has
one exact nine-byte array, one PC32 relocation, two PLT32 rows
and a private .text call from the test wrapper. Independent
readers observe bounded payload/terminator, address lifetime and
call order, not unpadded use of the product slen. Additional
outputs distinguish nonzero addends and old data/symbol rows,
seven-argument registers/stack, nested and loop sites, a
different payload of the same byte count through pinned Make,
old prefix/source-coordinate/cap outcomes and reused Worker
ownership. The optional FTP_NAMES still refuses its plain-char
array; passing the new lexer now reaches that earlier parser
site, rather than the old first quote. No indirect callback or
full Otter support is claimed.

## Borrowed typed callback calls

A named parameter may describe a borrowed compatible nonvariadic
void function target with an existing const-unsigned-byte pointer
first, followed by two existing integer ranks (I/U/L/UL/LL/ULL).
Use the existing parameter type reader and scope. No inner parameter
names, general declarator/typedef, storage, return, cast, address
formation, forwarding or other pointer/value use. Resolve a bare
statement call to the innermost lexical binding; an ordinary scalar
shadow keeps its previous rejection and a callback shadow never
looks up the global name. The semicolon must close the invocation
before emission. A callback has no ordinary A_VAR producer; even a
valid-looking integer actual to a declared callback formal fails.
This is a typed incoming callable ABI, not callback creation in C.

An unseen source type can change one tail rank but not its carrier
width, as UL vs ULL. The canonical 36 signatures require at least
six payload bits if they are retained without re-reading syntax or
receiving external facts. Two 3-bit fields attain that count in the
existing U32 type tag; it is not a numeric code-pointer value. The
tag remains disjoint from integer and byte operation domains. The
existing Fn type equality compares complete nominal rank identity
and the shared argument view transfers each input exactly once.
There is no signature table or new frame row. This does not prove
a bound for arbitrary lexers, lookup or elapsed compiler work.

The 64-bit function pointer occupies an incoming INTEGER argument
and the existing private aligned formal home. For outgoing actuals
m, r=min(m,6), k=m-r and prior temporary words s, keeping k+pad
words after popping r gives even s+k+pad with pad=(s+k)&1. No new
stack convention, and existing argument evaluation/order is used.
The first argument is a matching byte view, not an integer cast;
the two others use the ordinary target-type conversions. In this
three-argument function type the callback receives its actuals in
registers; the 7th and 16th incoming slots refer to its pointer in
the caller being compiled, not a broader callback arity.

Each formal adds at most an aligned eight-byte piece: after i the
frame prefix is at most 8*i. With at most 16 formals, the callback
home fits signed disp8 (including -128). Incoming slot i (zero based,
i>=6) is RBP+16+8*(i-6), giving +16 and +88 for the pressure cases.
The private binding cannot be reassigned or escape, so nested
argument evaluation cannot change this invocation's target home.
Passing the byte array separately does not expose that home.

Two valid executions can agree on all arguments yet differ only in
their unknown compatible target pointers and observable effects.
A path which never acquires this private target cannot implement
both; the non-inlined invocation also needs one dynamic transfer.
In the fixed home/register/continuation model one FF 55 disp8 is a
64-bit memory near CALL and does both, no separate load, symbol,
Rela, new runtime helper or callback-name relocation. The ordinary
save of the incoming word and loads needed for stack ingress are
separate costs. A different register allocator, devirtualization,
tail calls, CPU timing and arbitrary callback types/ABIs are not
part of the bound. Do not invoke null, incorrectly typed code,
malformed ABI inputs or views outside valid arrays.

Replay borrowed-callbacks.py and BORROWED_CALLBACK_ORACLE_ARTIFACTS
(README). The complete header is pristine; the small test dispatcher
uses real line_in plus the exact original Otter line_described peer
without touching slen on an unpadded literal. Mixed PIE/non-PIE
native and actual Worker-produced ELF reaches alternate genuine
callbacks and rechecks observable prefix/byte/order effects, typed
rank, ordinal and high-width pressure, cap and first diagnostics,
owned bytes and old artifact equality. No claim of whole Otter,
words_of, all C4 or elapsed gains.

## Ordinary zero-fill objects

For the supported zero-initialized ordinary writable definitions, a
relocatable object needs the aligned virtual extent, object sizes and
offsets, and references to those symbols. When every initial data bit is
zero and no surviving initializer relocation can change it, ELF
`SHT_NOBITS` denotes those bytes without storing any of them. The layout
advances by `end = align_up(end, alignment) + size`, checked before
narrowing to 32 bits. Read-only data and TLS have independent layouts.

The lower bound on file payload for this known-zero section is zero;
`.bss` attains it. The optional section still adds its header and name,
and each defined object still has a symbol. This is not a lower bound on
full ELF size, runtime storage, linker's code model, or compile time.
`test/abi/zero-fill.py` checks loader/linker-observable contents separately
from stored bytes and does not link the 4-GiB-minus-one edge object.

## File-scope private dword data

The real LP64 truth calibration has `static unsigned int trace;`
and six unchanged effect producers; the Otter witness retains the
actual `ja`, `screen` and `width` declarations and range-clamp
statement in an authored bounded state adapter. Neither fixture
establishes arbitrary C storage declarations or a complete Otter build.

**Declaration state.** Work in the current one-row-per-spelling,
whole-translation-unit parse/body-lowering model. A public declaration
or definition, and a private tentative or explicit definition, are
observably distinct: they determine the section, binding and whether
another definition is still permitted. A row with and one without an
explicit zero agree on value bytes yet differ on a following explicit
initializer. These four states require two information bits in this
model. Reuse the existing Data definition field. Its first ordinal
survives repeated tentatives and explicit initialization. A later private
name, including one matching a compiler intrinsic, is not visible to
an earlier body occurrence. Keep the incumbent public veto and
ordinary lookup paths. Reusing the compiler writes the full new Data
row before use, without a separate visibility cache.

**Owned bytes and binding.** The original `.data` PROGBITS witness
writes the four little-endian value bytes once. A fresh tentative
contributes four logical zero bytes; a repeated one does not reset a
previous value or reserve another row. A defined `STB_LOCAL|STT_OBJECT`
of size four identifies its section offset. Local functions and
objects precede the optional local literal section symbol and all
globals, with `sh_info` at the first global. A separate translation
unit with a same-named exported object cannot interpose. This is not
a global ELF-size or materialization bound: NOBITS, elimination and
other compiler layouts are outside the choice.

**Target operations.** A private dword can change between uses.
Two valid states with distinct bits must be distinguishable by a
value read, regardless of initialization. In the incumbent EAX
result scalar target model, one `mov eax,[rip+disp32]` performs the
data observation without a GOT load or temporary. For an lvalue
consumer, one `lea rdx,[rip+disp32]` obtains the storage address.
The existing consumer uses it for the read, assignment or effect;
LEA does not observe the object bytes. For a named local object the
ELF `R_X86_64_PC32` addend is −4: `S−4−P` plus machine RIP `P+4`
gives its address `S`. The literal section addend remains `d−4`.
Private function same-.text backpatch and public GOT are distinct.
These are scoped emitted operations, not general instruction/byte,
compiler-side work or elapsed minima.

At the original PROGBITS revision, replay `test/language/static-data.py`
with the pinned release
GCC/Make and Clang tokenizer, and its manifest in the ordinary
Chrome Worker gate. It checks symbol/section/relocation roles,
private and exported same-name translation-unit identities, a
defined initializer mutation, mixed typed links incl. PIE/no-PIE,
exact old consumer and former refusal, physical errors, held
outputs and selective Make edit/revert. No broad ABI, hosted C17
closure, or browser execution of generated x86-64 ELF is claimed.

The unchanged Otter function witness moves from the static declaration
refusal to its independent pointer result refusal; it publishes no
object. Early failures preserve the old raw output span. An independent
serializer-overflow model checks the exact partial prefix for valid
private-dword source, but this late failure has no published object.

## Mutable byte pointer results

The genuine Otter use starts at the declaration of a page provider.
A separate small adapter returns the actual destination of the unchanged
`word.h` `lower` routine, and can relay a source-visible, correctly typed
provider immediately to a destination. The pristine header and genuine
Otter definitions identify the workload, not the accepted names.

**Type and source order.** The sole new result is an externally linked
unsigned-char pointer function written with the existing exact byte
type (or a visible scalar alias), one star, a direct name and ordinary
formal list. The guarded local lookahead separates this head from an
object or truncated declarator without reading past the `Tok` sentinel.
`Fn` already stores the nominal result and first declaration ordinal.
Same-width unsigned long is not an interchangeable result type. A call
to a later declaration cannot obtain a pointer result by whole-unit
name discovery alone. The existing exact matching positional argument
path admits the result unchanged, as does the exact declared return.
No other pointer result, object, conversion, address construction,
untagged integer null constant, truth, pointer operation or discarded
statement path follows from this gate. A valid typed null value may
be passed or returned without accessing its pointee.

**Target observations in the existing carrier model.** On the chosen
x86-64 SysV LP64 target the saved pointer home and RAX result are
full width. With an independently varying pointer home and no other
copy of the value, an implementation ignoring that home cannot
distinguish two possible addresses. A dword projection alone cannot
preserve all values. The incumbent selected qword MOV reads exactly
one home, with no pointee read. A called function returning the exact
nominal type already provides its complete RAX value. Its consumer
needs zero extra conversion or memory observation solely for that
type; the old stack and epilogue instructions leave RAX intact.
The ordinary seventh/sixteenth parameter, outgoing stack, local
same-section call fixup, and public PLT32 paths are unchanged.
This is not an all-ISA encoding, register allocation, total compile
work or elapsed lower bound. No new token, type ID, AST, frame or
serialized metadata is needed; the scoped guards do add decisions.

Replay `test/language/mutable-results.py` and `MUTABLE_RESULT_ORACLE_ARTIFACTS`
(README). The pinned subject and known mixed GCC peers test exact
same-content distinct identities, actual high-half pointers, defined
overlap and SLACK bounds, no access for null and one-past on zero length,
and once-only provider calls. Actual Worker-issued ELF is linked
separately. Two crossed history cases remain auditable: the previous
store pointer-result prototype bytes now compile, and unchanged
`words_of` advances to its independent `u64 *` formal at 3:42 without
object or depfile publication. The tested early failures, including a
truncated head and a mismatched return, do not write the previous
raw output extent or replace published bytes.

## Borrowed unsigned-long out parameters

The unchanged Otter caller supplies the concrete `u64 *` page formal and
`&n` call shape. The acceptance program uses the pristine whole
`word.h`, its real `lower`, and authored typed memory peers; it does not
run Otter's file provider or pretend to accept all of `words_of`.

**Nominal and lexical bounds.** Only the ordinary external function
prototype/definition parameter slot can add this nominal type. Its
exact existing unsigned-long scalar alias or spelling and one guarded
pointer tail are required. Private formals, main, callback inner formals,
declaration/result/local objects and other ranks do not change. The
existing source-visible positional context is the only direct `&ID`
producer: the next token after the ID must close the argument, then the
shared place lookup must find a live mutable nonparameter unsigned-long
scalar. Grouped, computed, readonly, parameter and unbound objects are
not reinterpretations of that place. The same exact opaque formal may
also be forwarded to a visible matching slot. No qualification,
arithmetic, generic address, cast, pointer result, value-to-null or
dereference changes. A caller still owes a live compatible C object;
the compiler does not certify foreign borrow duration or initialization.

**Selected fixed-frame lower bound.** In the current SysV LP64 frame
model the slot displacement is known but the active frame base is not
a constant: same source/different active recursion frames need distinct
addresses. If it is not already represented in the carrier, one
frame-dependent acquisition is necessary. The shared disp32 LEA emits
directly to RAX for the argument and reads zero bytes of the object.
Loading its word instead would compute the wrong value. The old RDX
and array address sequences stay byte-identical. A borrowed parameter
relay uses the existing full-width pointer home; neither route reads
pointee bytes. The usual stack stores and valid callee writes are
separate. There is no whole-ISA byte, compiler-runtime, or elapsed
lower bound. Added type-tail and closure checks reuse the token rows,
existing lookup, one leaf and existing slot metadata.

Replay `test/language/word-out.py` and `WORD_OUT_ORACLE_ARTIFACTS`
(README): whole header, pair alias and live shadow, typed reentry,
observed defined high-half and seventh/sixteenth identities, exact
LEA versus relay transport, mutable lengths and legal null result only
on absence/zero length. The scoped historical :3:42 out-formal refusal
is preserved against the prior executable; the same actual source
advances to its independent :11:3 byte-local refusal, never publishes
an object or depfile. Early failures preserve the old raw output
extent and actual Worker-owned bytes; they are not successful outputs.

## Initialized mutable byte locals

This cut gives one automatic binding to the result of an already typed
producer. The genuine Otter caller first needs `u8 *p`; an authored
compatible page peer and the whole pristine `word.h` demonstrate the
useful route without assuming Otter's file provider or a new pointer
conditional. Existing unsigned-char scalar spellings and visible
typedefs use a complete guarded `* ID =` in the automatic block route.
Other declarators, static storage, loop-initializer type paths and
general pointer operations are unchanged.

**Scope before production.** The single name occupies the existing
aligned Var slot before the RHS and hides an outer binding. The shared
pending mode, already used by aligned const cursors, prevents reading
that slot (including inside a call) before initialization. Parse the
ordinary RHS once: exact mutable-byte pointer type only, no propagation
into another operator, and close with the semicolon before emission.
Successful storage makes the slot live. The existing scope unwind and
complete slot initialization are the only lifetime metadata. The same
visible argument and return fences consume the value. A typed pointer
value can be NULL when the legitimate caller/peer provides it; no null
constant, dereference, index, address of the local, assignment or
pointer truth/choice follows from admitting this binding.

**Fixed-frame observations.** With an intervening call and a newly
captured pointer not otherwise retained, two live addresses can point
to identical bytes. Keeping only a low dword in the chosen frame home,
or reading pointee data, cannot preserve both values. One full m64
store from the exact producer and the incumbent full-width leaf load
materialize and recover the pointer needed by the existing typed sink.
Neither is a pointee access or a conversion. A general optimizer may
keep other copies or eliminate homes; the result is scoped to the
incumbent frame/ABI state, not a byte-, program-, or wall-time minimum.
No extra persistent compiler row or buffer. Existing qword call/return
and array/fixed-copy operand proof remain separate.

Replay `test/language/mutable-local.py` and `MUTABLE_LOCAL_ORACLE_ARTIFACTS`
(README). Native and actual Worker-issued objects use exact typed GCC
peers for two live same-byte high-half addresses, reentry, nested
shadowing, large 7th/16th slot homes, valid overlap/padding, typed zero
length and dependent Make rebuild. The original local refusal at
11:3 is archived against the exact predecessor. The identical original
then stopped at 11:40 at the pointer conditional, not a successful
output. Early rejection and reuse preserve already held
object/dependency and raw/Worker-owned bytes.

## Closed mutable pointer choices

Otter's original `u8 *p = ja ? page(name, "ja", &n) : 0;` needs one
exact pointer-or-null join inside an already supported mutable byte
local. The declared pointer name is pending across both parsed arms;
only a single root choice at its real semicolon can enter the new
type. The condition is an existing integer value; exactly one arm
has the existing mutable byte-pointer identity and the other is
an integer, character or resolved enumerator `A_CONST` of value
zero, including ordinary parentheses and unary plus preserving that
node. This proves a C17 integer constant expression of value zero,
not every computed ICE, runtime zero, wide-payload low limb, or a
general implicit pointer conversion. Either orientation is supported.
Whole grouped/nested choices, other pointer types and other consumer
or declaration contexts still use the original diagnostics.

**Compiler work.** After existing operand parsing, changing the
nominal pointer kind, constant origin or actual zero value can
change eligibility with other facts unchanged. So can moving the
same operands into a return or argument, or replacing the closing
semicolon with a comma. The decision needs those facts or a prior
equivalent summary. Obtain them from the already supplied root
mode, existing AST metadata and one closing token check; no source
rescan, second parse, extra name lookup, retained AST row, buffer or
rewrite is needed relative to the existing choice construction.
The semantic checks are actual work; this is not a per-load, host
instruction-count or elapsed-time minimum. Existing syntax, demand,
wide/narrow arithmetic choice and sticky error order are retained.
The pending-slot matcher and semicolon consumer still precede
emission, and only successful initialization makes the slot live.

**Emitted choice.** The selected pointer arm produces exact RAX
or the selected zero leaf writes EAX, setting full RAX to zero,
the null-pointer representation of this pinned x86-64 GNU SysV
target. The existing choice's integer-width test selects one arm
after its condition. No new lowering, tag, pointer integer operation,
intermediate store or synthetic conversion. The old m64 home store
receives either value. Test a high-only nonzero condition and two
distinct live same-byte high-half addresses to distinguish a dword
test or truncating pointer home; an effectful provider returning NULL
still runs if selected. These are architectural facts about this
fixed emitter/carrier, not optimum byte counts or speed.

Replay `test/language/pointer-choice.py` and
`POINTER_CHOICE_ORACLE_ARTIFACTS` (README) for the untouched
`word.h` route with the two original Otter initializer lines and
typed in-memory test peer. Pinned GCC/Make, mixed defined native
and actual unchanged Worker links, ELF branch target and full home
checks, edit/revert and held-output negatives distinguish both
orientations and old scalar outputs. The full unchanged `words_of`
fixture then advanced from its archived 11:40 refusal to the independent
pointer truth at 12:9 and still published no object or dependency.

In the pinned compiler build, the linked native context guard
appears in `expression_in.part.0` and the Wasm guard in
`expression_in`. Native .text is 147631→147823 bytes and Wasm
CODE and file size grow by 291 bytes. Native file size, .rodata,
.data, .bss, token/AST arena bytes and the Worker contract
(61 pages, 22 exports, 0 imports) are unchanged. These are
compiler representation costs, not measurements of compilation
or target execution time.

## Closed mutable local null tests

The first `if (!p)` in Otter's unmodified `words_of` needs a false
edge for an existing initialized automatic mutable byte pointer,
not a pointer Boolean value. On the pinned x86-64 GNU SysV target,
the false edge is exactly nonnull. The named local must be resolved
and live, not a formal or another nominal pointer, and its single
operand token must be followed by the real closing parenthesis in
the if-root context. No bare pointer condition, grouped operand
or root, broader logical operator, comparison, assignment, loop,
argument, return, or pointer-value coercion is implied.

**Compiler work.** Existing parsing has already determined the
scope, leaf, and resolved type. Changing the context, the same
identifier's binding or the close changes eligibility while other
facts can remain equal: e.g. a formal of the same type, a shadow,
or an adjoining logical-and instead of the close. Reuse the token
cursor, existing A_VAR leaf, private if context, and one spare
leaf marker; no second lookup or parse, source rescan, new arena
row, or intermediate integer AST needed by this branch. The old
delimiter consumer completes before new emission. The reused
two-word branch descriptor is disjoint: an old type/Jcc or the
resolved home for this one branch. Checks still cost work; this
is not a host load, code-size or wall-time lower bound.

**Fixed target emitter.** A genuine live address 0x100000000 and
NULL agree in the low dword and take different edges. Hence a low
32-bit observation alone cannot implement this unknown home test.
One m64 CMP against imm8 zero supplies the needed distinguishing
information; no pointee read or value materialization. A negative
RBP-relative home fits the compact encoding at −128, but not
at −136: `48 83 7d disp8 00` vs `48 83 bd disp32 00`, 5/8 bytes
in this chosen family. Its flags are used by the adjacent existing
near JNE/patch for the false edge. Existing scalar short circuit
inside a chosen substatement retains effect order and demand.
This description assumes the present private home and emitter,
not a global instruction, architecture, or elapsed optimum.

Replay `test/language/pointer-if.py` and
`POINTER_IF_ORACLE_ARTIFACTS` (README). The genuine initializer/if
prefix with the whole untouched `word.h` and a typed in-memory
peer exercises real padded `lower` on nonnull, and the existing
integer short circuit inside the nil branch. Exact
ELF branch targets, ordinary ABI, native and actual Worker return
objects, fixed high addresses, Make selective edits and early
held-output refusals are checked. The high witness is an ordinary
48-byte RW section in verified non-PIE ET_EXEC with independent
GCC large PIC driver and no textrel bypass. On the pinned GCC,
bare `-no-pie` still injects static PIE; this gate independently
checks e_type and uses `-static -no-pie` for true ET_EXEC.
The full unchanged `words_of` now first rejects the independent
pointer assignment at 12:35 and still publishes no object or
dependency. Its exact previous 12:9 diagnostic is archived.

In the pinned compiler build native .text is 147823→148751 bytes
(+928); Wasm CODE grows 1072 bytes and the file 1093 bytes.
Native file grows 72 bytes; the .rodata, .data, .bss and token/AST
array sizes are unchanged, as is the 61-page Worker import/export
contract. The linked
compiler has real added root guards; these sizes are not timings.

## Discarded mutable byte local rebinding

Otter's unchanged `if (!p) p = page(name, "en", &n);` uses
an earlier initialized automatic mutable byte pointer and an already
declared exact pointer result. This is one ordinary discarded statement,
not general pointer assignment expression support. Its bare named
destination has no runtime address-computation or old-value-read
requirement, even if the ordinary RHS itself does read its old value.
C17's exact-compatible assignment conversion is identity; the store
is sequenced after operand value computations. The real semicolon
is consumed before any new emission. An already typed null returned
by a legitimate peer is a value, not a new null-literal conversion.

**Scope and compiler work.** In the incumbent post-parse model the
same exact nominal carrier can denote a formal or an automatic slot.
One has no admission here. A grouped left root can have the same
leaf, and a legacy postincrement comma item can use the same
statement mode. The two preceding in-bounds token kind tests
distinguish those cases without a new grammar traversal: the leaf
ends in an identifier and no consumed comma precedes that target.
The new statement also needs exact type on both operands, no earlier
error, a live unmarked local leaf, and a real semicolon. Under the
current callers, recursive operands/call arguments do not inherit
the statement mode. The maintained root is an unattached variable
row, retagged with the existing slot and RHS child. It cannot create
an assignment value or reach generic writable/address lowering.
Reusing the original occurrence lookup, tokens, leaf and transfer
attains zero added name resolutions, raw source passes or auxiliary
AST rows for this effect; none can be negative. The guard observations,
temporary operator ordinal and retagging are real work. This is a
representation/resource bound, not a compiler instruction or
elapsed-time lower bound.

**Fixed target frame.** The RHS runs once, with its old ABI and
effect ordering, yielding full RAX. The left home has not escaped
and is fixed relative to the current RBP. Legitimate reentry gives
a different frame; it cannot modify the original binding. Choosing
different legitimate same-content pointer objects, including one
with low dword zero and nonzero upper bits, distinguishes the full
address from truncation or the unchanged old slot. In the current
canonical register/home model, with no retained alternative copy and
the obligation to observe the exact new home later, at least one
full-width update is needed. Existing `48 89 85 disp32` satisfies it
with one seven-byte instruction and no additional target address
calculation, spill, pointee observation, or relocation. Smaller
displacements can have four-byte encodings in another policy;
changing the common store is not this slice. Caller setup and
current or later reads of any value are counted separately. There
is no global code-size/ISA or wall-time claim.

Replay `test/language/pointer-assign.py` and
`POINTER_ASSIGN_ORACLE_ARTIFACTS` (README) for the pristine whole
`word.h` with the authentic four-line Otter fallback prefix and an
authored typed in-memory peer. Observe selected/skipped provider
effects, old versus new identity, reentry and nearest home, padded
lowering, and preserved bytes on early failed requests. The independent
strict C17 GCC oracle links both true ET_DYN and true ET_EXEC (checked
in ELF; bare `-no-pie` is insufficient for this pinned GCC).
A real 48-byte RW segment at 0x100000000 makes width observable.
Make edit/revert, actual Chrome Worker/UBSan and independent
wrong-store/double-RHS controls exercise the distinct requirements.
The original complete excerpt's archived `12:35` refusal advances
to the unsupported byte-subscript at `17:22` with no .o/.d. Its
old diagnostics and old owned bytes still replay. This tests the
real fallback, not all of Otter, C4 or C17.

In the linked pinned compiler, native .text is 148751 to 149487 bytes
(+736), .rodata +8 and the executable size is unchanged. Wasm CODE
and file size both grow by 671 bytes. Compiler AST/token storage and
the Wasm 61 pages, 22 exports, zero imports are unchanged. Native
`expression_in` reserves 0x28 rather than 0x18 prologue bytes with
the same six saved registers; `expr_stmt` stays at 0x18. The shipped
Wasm has one extra declared i32 local in each of those two functions;
the two lookbehinds and retag are present in linked code, not inferred
from source alone. These are actual static costs and layout facts,
not measurements of elapsed time or RSS.

## Indexed reads from mutable byte locals

Otter's unchanged `e < n && p[e] != '\n'` first needs a read
through the already initialized mutable byte-pointer local. Its
`u64` index and the subsequent `i + 1` have the existing nominal
`unsigned long` type. This slice admits that exact type on a bare
live mutable byte local, not the same-width signed or long-long
types, lower ranks, another pointer type, a mutable formal, or
a computed base. The previous const-unsigned-char formal still
requires exactly unsigned int; scalar/array lookup and parsing
are unchanged.

**Scope and transfer.** After ordinary lookup, the existing array
lane retains priority and the pending initializer check remains
first. The shared bracket parser checks the exact type and closing
bracket, parses the index expression once and gives the existing
`A_BYTE_INDEX` node that child and the already resolved slot. Its
byte value promotes to signed int in the admitted evaluated numeric
contexts: 0x80/0xff become 128/255, and at zero `p[e] - 1` is
negative. This is not a statement that the C lvalue itself has type
int. There is no writable or addressable node, no index assignment,
compound, increment, dereference, arbitrary pointer expression,
qualifier conversion, narrow-object transport or type introspection.
When the previously ignored bracket is now inspected for this one
exact local, the first error can intentionally advance to its
index name/type, the close or the later value-only restriction.
Other earlier PP/lex/scope errors and established diagnostics hold.

**Fixed-frame work.** Define the observation for a demanded byte
with live array storage at the actually evaluated index. Two inputs
that differ only in that byte cannot be distinguished without its
observation; two distinct base homes can select different bytes at
the same index. If no prior summary or register holds either, the
canonical scalar frame model needs the current full base and the
selected byte. An index homed as an arbitrary qword needs its existing
full index read too, independently of either. Existing `emit_as`
reuses the qword RAX result with no truncation; `MOV RDX,[RBP+disp32]`
then observes the private current home and
`MOVZX EAX,byte [RDX+RAX]` fuses scale-one addressing and the
one architectural byte observation. A nominal unsigned-long
index call can mutate that byte and clobber RDX before this load.
It cannot change the private binding during the index expression:
the binding's address does not escape, its rebind is a different
complete statement, and legitimate reentry has a different frame.
Under these conditions the chosen order keeps source effects.
A short-circuited edge acquires neither index nor pointee. No
intermediate address/spill or additional widening is needed for a
direct promoted result: writing EAX gives RAX the same 0–255 value.

With the existing disp32 policy this is 7 bytes for the base load
and 4 for MOVZX, plus a 7-byte qword load for a homed index.
The compiler reaches zero extra base resolutions, auxiliary
AST rows, new arena bytes or repeated source passes. Binding/type,
delimiter and evaluation are still checked; neither this model nor
observed code size is an elapsed, hardware traffic, universal
instruction or whole-program lower bound. Known values, live
registers or another frame policy can reduce work.

Replay `test/language/local-byte-index.py` and the matching
README Worker gate. The real four-line Otter fallback and genuine
read conditions are used in a typed in-memory adapter with the
untouched whole `word.h` and an independently bounded padded lower
operation. The complete unchanged function now stops at its
separate unsigned-long postfix increment at `17:38`, not a
successful object. GCC C17 typed O0/O2, Make selective edit/revert,
native/actual Chrome/transferred-byte ownership, fixed-frame ELF
opcodes, complete earlier output and normal/UBSan parity are
separate checks. A genuine high base is a small live mapped RW
section; the high-index immediate is compile-only, not executed
against small or split arrays. The admitted run cases always use
real initialized allocated bytes and supported nominal types.

In the actual pinned compiler native .text is 149487→149583 bytes
(+96), .rodata +64, file size and .data/.bss unchanged. The linked
native `unary_in.part.0` holds the new nominal branch on a path
shared with other local bindings and keeps its six saved registers
and 0x38 frame reservation. The linked Wasm core grows by 64 CODE
and 48 DATA bytes, +112 total. Its `primary` needs no added
declared locals. Token/AST storage, Wasm 61 pages, 22 exports
and zero imports are unchanged. The checks do add compiler work
on reachable paths; these are linked representation observations,
not a speed characterization.

## Discarded unsigned-long increment

The exact Otter line scan initializes an unsigned-long e and executes
the standalone statement e++ in the while body. Its observed state
change is x' = (x + 1) mod 2^64 under the current LP64 profile; the
postfix old value is discarded. ULONG_MAX becomes zero, without
signed overflow or carrying a result to an enclosing expression.
This enables bare complete ID++ statements for the nearest writable
nonformal automatic binding of that nominal type (including typedef
aliases). It does not enable postfix as an integer value, prefix or
decrement, another rank, grouped targets, data, indexed/member
lvalues, comma items or any for-header expression.

The existing primary has already resolved a bare ID and has its
type, slot, live mode and readonly marker. Reuse the old successful
writable decision and validate the semicolon rather than accept a
prefix of a value-consuming expression. The ordinary statement
context is also reused by the old homogeneous char-step list; its
literal preceding comma distinguishes the later list item under this
exact bare-ID layout. The failed new guard leaves the old width
diagnostic and its origin in place. No new name resolution, raw input
pass, copied spelling, AST row or auxiliary arena is necessary or
added. Re-tag the resolved void home-step row: 128 cannot overlap the
old implicit char INC 0 or cursor ADD immediate 1 through 127. Only
the first complete ordinary statement consumes the new tag and
validates its semicolon before emitting. Added type/context and
dispatch work are real compiler operations, not a speed claim.

In the fixed uncached RBP frame, a later observation of the updated
home distinguishes both the old 64-bit input and the required state
change. A dword increment cannot carry x=0xffffffff to 0x100000000.
One ordinary m64 INC performs that logical read-modify-write, with
no spill of the discarded old value and no loaded intermediate
address. The exact direct encodings are 48 ff 45 disp8 (four bytes)
and 48 ff 85 disp32 (seven). The home displacement is 0u minus the
bounded frame size, so -128 fits and -136 needs disp32. The existing
tag 0 uses the same proved compact formal home; old pointer ADD
preserves its opcode, displacement and immediate. This is a lower
bound for the stipulated fixed home and live observation, not for
dead/cached/registered values, frame policies, all x86 encodings,
physical memory transfers, atomicity or elapsed time.

All live return/branch conditions compute their own flags. A statement
begins after the adjacent TEST/Jcc, or CMP/Jcc on the pointer test;
its loop backedge jumps to condition evaluation, not a previous
flag consumer. INC changes arithmetic flags except CF, and none
become a C value or survive into a required flags use. The existing
compatible out-pointer call can lend an unsigned-long home; later
observers see the new value in that same location, without calls
inside the increment.

The paired header gate uses the genuine scan/JA-to-EN fragment with
pristine word.h and defined, padded typed peers. It independently
checks newline positions, no-newline and high start indices whose
bounds skip access, scalar carries/wrap, surrounding frame data,
inner/outer scope, old versus new home observations, and exact
decoded condition/INC/backedge and both displacement sizes. Valid
narrowing and doubled-increment mutations fail the typed native
oracle. The unchanged complete words_of and historical exact old
failure are retained: the current first refusal is the independent
const-char cast, not an object. No claim of whole Otter or general C4.
Replay test/language/qword-postfix.py and the matching README Worker
entrypoint with pinned GCC and Make. Normal/native UBSan and actual
Worker/trapping Wasm evidence are separate from static instruction
and compiler memory facts.

In the linked compiler, the native file and section sizes are unchanged
(.text 149583, .rodata 23336, .data 16, .bss 3878632 bytes). Individual
functions differ: the compiled shared step helper is 786→598 bytes,
the statement routine 2661→2685, and the actual inlined unary path
9036→9186. Wasm CODE increases 256 bytes (160852→161108) with the
same DATA size; token/AST storage is unchanged. These are differences
in the compiler, not code speed or the runtime cost of a lowered INC.

## Closed const-char argument views

An exact visible const-char pointer formal can take the complete
bare argument (const char *)ID followed immediately by comma or
close. ID must resolve to the nearest initialized automatic
nonformal mutable unsigned-byte pointer, not simply a similarly
sized binding. The cast does not become a C value-producing
operator in any wider context: no computed/grouped operand, output
pointer storage/return, const removal, alternate target type or
spelling, dereference, cast chains, or positional offset.

Read at most six token kind fields after the already known '('
and formal context. Each match licenses the next lookahead; the
first sentinel or mismatch stops the predicate. Only a completely
matched delimiter licenses the same nearest varno lookup. A
wrong-type/pending/shadowed slot, or a bare matching prefix with
+ j instead of a delimiter, restores no speculative state: the
old primary sees the same position and preserves its earlier
diagnostic. This check uses the existing formal visibility and
argument nominal comparison. Grouped/recursive operands do not
receive the special exact formal context. An otherwise accepted
argument in a malformed call still reaches the original arity
and delimiter checks; it does not publish a result.

The old local carries a full unsigned-char pointer. The pinned
Linux LP64 SysV carrier for const char * has the same width and
bits, both pointees have alignment one, and ordinary C permits
read-only character views of the existing object representation.
The cast does not read the pointee, promise its extent, change
ownership, or add a sign extension; the eventual char consumer
still interprets a byte using pinned plain-char semantics.
A valid typed null can be passed to a receiver not dereferencing
it. Existing call staging and type/role checks handle registers
and stack uniformly with this new exact nominal argument leaf.

Under the existing uncached RBP frame policy, two distinct
live same-content objects require observing the full current
home to choose an arbitrary demanded pointer. The existing
A_VAR/load performs one m64 observation, a 7-byte disp32
MOV in the chosen carrier. Re-type one normal leaf; no cast
instruction, second lookup, fresh source/output pass, raw spelling
copy, new AST row beyond this leaf, or cast-specific relocation,
spill or retained state is needed. Bounded extra token/type
checks in the compiler are real work. This is not a global
instruction, memory traffic, validity or elapsed claim.

The primary verification is the two untouched Otter grab/slurp
statements with their exact typed in-memory adapters, including
length out and same-byte unequal pointer identity. An independent
small, padded adapter uses the whole untouched word.h and
unchanged Otter starts, never reads past the five-byte comparison
or the literal's NUL. The predecessor's alternative unsigned-byte
prototype is a strict unlinked ELF comparison, not a compatible
replacement for the real typed slurp provider. Tests cover seventh
argument staging, actual mapped-high and typed-null identities,
shadowing, edited/reverted Make-dependent prefix and exact
normal/native UBSan/trap real Worker observations. See
test/language/const-char-view.py and the matching README Worker gate.

Unchanged full words_of still refuses at its original const at
20:52, because the following + j is not a complete argument in
this slice. No new .o/.d there. Neither the independent cast
milestone nor matching target bytes proves general C4 or C17.

Actual linked compiler native .text rises 149583→150287 bytes and
file size 206336→206360, with identical .rodata, .data, .bss and
token/AST reserve sizes. The toolchain rearranges the generated
unary/primary bodies; this is not a read or timing attribution.
Wasm CODE rises 161108→161637 bytes with the same DATA, and the
actual compiler includes the bounded char_view_place function.
These are compiler bytecode/ELF facts, not additional target
cast instructions or wall-time evidence.

## Named char-view offsets

At an ordinary, source-visible function's exact `const char *`
argument allow `(const char *)base + index` immediately before its real
comma or closing parenthesis. The nearest base must be an initialized,
nonformal automatic `unsigned char *`; the nearest index must be an
existing scalar `unsigned long` home (formals, typedefs and read-only
scalar bindings included). No source spelling, function name, ABI
position or Otter-specific shortcut. Integer literals and other ranks,
grouped or computed indexes, nonlocal bases, dereference, returning or
assigning a view, general pointer arithmetic and the later loop update
are separate. The preceding **Closed const-char argument views**
section records its own historical first refusal, not today's.

**Compiler work.** The destination's type and visibility are already
established. Keep the original opening token and first error on a
nonmatch. Observe the five cast/name token kinds, then the tail; only
a plus licenses the next identifier and then its delimiter. In a
fixed, unindexed token stream, changing any required kind, the
delimiter or the nearest binding to an excluded alternative changes
the decision. A lexical prefix alone cannot decide it. Guard each
lookahead with a preceding non-END match; do no symbol lookup until
the complete tail matches. The plus path introduces exactly two more
token-kind observations than the unoffset path. Use the existing
nearest-name lookup once per necessary binding; the plain accepted
case has one, no offset lookup. The existing name table can require
scanning to a matching slot: *two traversals are not a universal lower
bound*, and source-level counts are not CPU loads or elapsed time.
There is no second lex/parse pass, new persistent table, conversion
node, name copy or fallback emitter. From validated homes create one
index leaf and one address node; current AST consumes both. Failures
with no/one available node preserve the first capacity error and must
not fall back to a different meaning or allocate a call around it.

In the linked Clang 19 wasm32 compiler, `char_view_argument` has the
eight guarded `i32.load16_u` token observations on a successful offset
and two existing `varno` calls before checked AST allocation. GCC 14.2
inlines the recognition into the native unary path. Compared with the
preceding tree, native .text is 150287 → 150447 bytes, native executable
size remains 206360 bytes; .rodata, .data and .bss are unchanged.
Wasm CODE grows by 136 bytes; DATA is unchanged. Opcodes are not a
count of V8 machine instructions or a wall-time bound.

**Compiled operation, distinct from compiler work.** The cast preserves
a supported LP64 pointer's address; a character step has stride one.
This is not a proof of runtime bounds. For well-defined applications
operate within a live byte array or use one-past only without
dereference. Both operands are bare already-bound reads without
intervening effects. Fix a valid offset and vary its base; then fix a
base and vary a valid offset. A pointer identity observer distinguishes
each pair, even with identical pointee bytes. In the existing uncached
independent RBP-home model both observations are necessary.
`mov rax,[rbp+index_disp32]; add rax,[rbp+base_disp32]` attains them:
no pointee access, cast instruction, scale, temporary or relocation.
The two disp32 instructions are 14 bytes *in this encoder*; disp8 homes
or values already resident in registers can do better. This does not
claim a shortest encoding, best possible register allocator or speedup.

`test/language/char-view-offset.py` pins GCC 16.2 musl and Make 4.4.1.
Native/actual Chrome 142 (normal and Wasm trapping mode) match the
exact objects, including high-address pointer identity, seventh-argument
placement, read-only scalar offsets, both delimiters, shadowing, an
edited source and exact refusal/owned-output behavior. The independent
reference checks 17,810 defined prefix-at-offset cases; an off-by-one
mutant fails. The unchanged Otter `words_of` now passes its cast at
20:52 but stops at 20:38 (the `j++` for-update is parsed after the
inline body); it still publishes no object. The synthetic adapter is
not an implementation of all Otter, general C4 or general C17.


## Discarded unsigned-long for updates

**Exact scope.** Extend the existing third-clause list to a complete
bare `ID++` item, with its actual top-level comma or closing parenthesis.
The nearest binding must be a writable nonformal automatic of the
nominal LP64 type `unsigned long`, whether spelled directly or through
a typedef. A for initializer's binding lives through its test, body
and update; a same-named binding inside the body does not live in the
update. This slice does not infer initialization: for defined C
execution the object must already have a value whenever the item runs.
It does not admit prefix, decrement, grouped/consumed postfix, other
ranks, globals/formals, or postfix in the initializer/test. Older
ordinary qword statements and the two byte-pointer effects retain
their old boundaries.

**Semantics.** If the incoming value is x, postfix computes and
discards its old result and stores (x+1) mod 2^64. In particular
0xffffffff carries into bit 32, and ULONG_MAX wraps to 0. A following
item may read the updated value or observe it through a valid borrowed
pointer to the same home. A preceding such call can write the home.
Use the current memory value at the item's exact position, not a
value cached before the body or earlier item. Body fallthrough and
continue enter the first update, each item finishes before the next,
and the backedge jumps to the test after the last item. A false test,
break or return does not enter the update. No comma operation or
old-value result appears in the emitted loop. Condition branches
produce and consume their own flags; INC need not preserve arithmetic
flags across any required flags use.

**Compiler work.** A bare closed item is not determined by the
identifier alone: replacing the postfix kind, its delimiter, or the
nearest declaration can change that decision. The existing lexer
already classifies the operator. Reuse the parsed token and one
nearest-binding resolution (including the existing qualification
marker); no additional scan, lookup, AST row, name copy or side table.
In an unindexed scope with the matching declaration at depth L, a
later overlooked row can shadow it, so worst-case L row observations
remain in the existing lookup, not an unconditional bound for other
scope tables. Only the current, noninherited for-update root grants
the new tail; its existing framing still governs separators, body-first
diagnostics and name scopes. Re-tag the existing unshared variable
leaf with the same closed STEP_ULONG_INC effect. The compiler has real
additional guard work; a source query count is not CPU loads, a bound
on all architectures, or a wall-time improvement. In the pinned
compiler builds, native .text is 150447 → 150415 bytes with the same
data and BSS; Wasm CODE is 161773 → 161814 bytes with all other
section sizes unchanged. These are linked byte sizes, not a timing
or machine-instruction ratio.

**Emitted operation.** With the RBP home as the authoritative uncached
location and a later value observer, a zero-memory-access sequence
cannot change that home. Any fixed narrower operation fails at some
carry (in particular a low-dword increment at 0xffffffff). One direct
64-bit INC at that location attains one memory-operand instruction:
`48 ff 45 disp8` for homes through -128, `48 ff 85 disp32` below that.
The home fits the existing signed displacement bound. Within these
fixed-RBP direct encodings, no register materialization, other address,
temporary, old-value save, immediate or relocation is needed. This
counts one architectural read-modify-write instruction, not physical
traffic, micro-operations, throughput or elapsed time. A cached,
register-allocated or dead value is a different cost model.

**Replay.** `test/language/qword-for-update.py` uses the pristine
`word.h` and exact Otter marker-search line but tests independent names,
scopes, placements and observer traces. It checks zero iterations,
end/begin/sibling comma positions, unsigned carry/wrap, frame
displacements -128/-136, typed calls that read and write the home,
source-origin diagnostics, retained objects/dependencies, and a Make
header-only edit/rebuild. GCC 16.2 O0/O2 peers link and run both
ET_DYN and ET_EXEC; the oracle rejects truncation, reordering and
continue-to-break mutations. The link-source and host UBSan builds
and actual Chrome Worker checks are separate from the instruction
argument. The unchanged complete `words_of` advances from 20:38 to
21:29, at the second plus in `each(p + i + 2, ...)`; no object is
published for that body. This is one C4 cut, not general C17, C4
completion, or a speed claim.

## Line splicing at file intake

C17 §5.1.1.2 orders line splicing before preprocessing-token and comment
recognition. For the ASCII LF/CRLF input profile, `pp_feed` validates the
physical bytes and compacts each file in its input slot before any consumer
borrows a spelling. The write cursor follows the read cursor and stores once
per surviving byte after the first splice. Files without splices use the
received bytes directly. The read cursor advances in the original byte stream
so deletion cannot manufacture another removable pair or a phase-1
trigraph. Includes, directive names, conditional operands, and macro
definitions and invocations use the same logical source. The earlier
per-context continuation checks in this document describe their historical
implementations.

The input arena charges every file by its physical length. Each splice
frees at least two bytes. Store a two-byte record for it in the resulting
tail of the file. Each record encodes the CRLF flag and the starting
offset within its 32 KiB physical block. Four per-file counters delimit
the blocks. The intake scratch holds at most 128 KiB of records and its
lifetime ends before preprocessing the file.

A file's logical length bounds token access. For a diagnostic or
`pp_locate`, the location scan advances across surviving bytes until the
requested position. Each intervening record advances one physical line
without consuming a logical byte. Expanded tokens use their invocation
origins. The README lists the input profile and the comment and macro
limits.

`test/preprocess/phase2.py` compares 322 physical LF/CRLF insertions against
unspliced output, exercises the original combined input limit and verifies
GCC 16.2 mixed links and artifact retention. The existing Chrome Worker
consumes native ELF, dependency and location records from the same test.
A Clang 23.1.3 wasm32 build has 171,151 module bytes, down from
178,496 at `9bc369cc`, with 61 initial Wasm pages in both builds.

## C17 trigraphs and preprocessing lines

The phase-1 reader converts all nine trigraphs before checking for a
phase-2 backslash/newline pair. Both operations advance through the
physical input, independently of which bytes the write cursor has
produced. The origin record keeps its two-byte width. An 8 KiB block
locates each record and the remaining three bits distinguish the
translated character and the four splice widths. Translation alone
frees two bytes. A splice frees two to five bytes. A surviving
translated character maps to the first byte of its trigraph.

The phase-3 framing pass advances to a newline outside comments and
quoted tokens. The tokenizer consumes a block comment as whitespace
across physical lines. Ordinary output can retain borrowed comment
spelling. Conditions, include operands and macro templates consume
the same gap semantics. The shared preprocessing-token scanner covers
maximal identifiers and numbers with universal-character-name
spellings, prefixed literals, and multibyte punctuators.

`test/preprocess/source-phases.py` checks the nine translations,
338 trigraph-derived LF/CRLF insertions, comment framing in directive
and macro positions, token boundaries, and exact physical locations.
The tests compare whole GCC token streams for the defined witnesses
and link both GCC and Cozaic ELF against the same peer. The existing
Worker replays the native records, including old object retention.
`test/preprocess/word-preprocess.py` and `test/preprocess/macro-splices.py`
replay pristine `word.h` and the pinned libevent header.

## Object replacements with a call prefix

An object definition beginning with an identifier and an opening
parenthesis stores a bounded template with zero formal parameters.
Each plan entry borrows spelling from the source slot. The ordinary
expander uses the existing token cursor, paste storage and output
origin, and resolves the leading identifier when the list is used.
The current slot of the object is part of its rescan state. Aliases
on the path to a list are disabled for that rescan and restored on
return, including after a failure. An encountered disabled token
retains the spelling at which expansion stopped.

An equivalent redefinition compares the pp-token spellings and
separator presence under C17 §6.10.3. The table retains one template
for equivalent replacements. A comment or a longer whitespace run
can supply the same separator.

`test/preprocess/object-replacements.py` uses pristine pinned
`linux/pmu.h` and its three ioctl dependencies. Native and Worker
compare the preprocessing of all seven request macros. The GCC
oracle independently evaluates the request values, and the scalar
sleep request also exercises Cozaic ELF generation and a mixed link.
The same suite exercises late lookup, raw and forwarded arguments,
paste, recursive names, redefinition, origin mapping, output
retention, and a selective Make rebuild.

## Shared replacement stream and include identity

An ordinary source cursor, a replacement plan and a fenced argument
can all feed the C17 replacement scanner. The scanner tests whether
the name is disabled before looking for a function-like macro's opening
parenthesis. It removes exhausted contexts when it advances to the
next cursor. A token seen under its own disabled binding stays
ineligible after argument substitution. A real paste produces a new
token for lookup. These lifetimes implement C17 §6.10.3.1–4 and follow
the ordering described by the [GCC preprocessing internals](https://gcc.gnu.org/onlinedocs/cppinternals/Macro-Expansion.html).
Definition, undefinition and include directives run between scans,
so active cursors never observe a moved plan or slot.

The condition evaluator and computed include parser consume the same
expanded tokens. `defined` reads its operand directly from that
stream and queries the binding before ordinary name substitution.
Include search keys are canonical provider paths. A miss advances
through the remaining roots, while a cache hit reuses the path's
identity and source coordinates. Guarded reentry and `#pragma once`
keep dependencies unique. The native driver uses the selected path
and system-chain status when writing Make dependencies.

`test/preprocess/expansion-and-includes.py` compares complete preprocessing token streams
and checks SHA-256 for pristine musl `stdint.h`, `limits.h` and their
four dependencies. GCC 16.2 independently compiles and links the
header client. GNU Make 4.4.1 checks the three separate local, user
and system header edits and the no-op builds on each compiler. The
native cases also cover origin mapping, the source arena and token
plan reuse, and an existing object and sidecar held through errors.
`CPP_ORACLE_ARTIFACTS` replays the native manifest in the
`test/browser/chrome-compile-pipeline.cjs` Worker suite.

The pre-C2 regression replay matched 576 accepted CPP byte streams
and 131 object/dependency pairs. The final Worker build uses 61
Wasm pages and has no imports. Native C2 and logical-source tests
also pass with nonrecovering UBSan. These are functional and resource
results.

## LP64 literal, scalar and constant-expression semantics

The literal scanner checks each digit against the remaining target
range, then selects the first eligible base/suffix type. Large
magnitudes use a tagged 12-byte token with the source offset in its
low 18 bits and the full value stored across the remaining fields.
Names and strings keep their previous layout. This carries the
value into parsing without a second scan of the literal.

Promotions, comparison signedness, result types and scalar object
widths are chosen from the same types. Narrow memory accesses touch
one or two bytes. Consuming a narrow call result extends its low
bits at the declared signedness. A fixed argument or return of the
same type can forward those bits directly. The signed and unsigned
long ranks retain distinct type identities with the same 64-bit
representation. See [C17 §§6.3.1 and 6.4.4.1](https://teaching.csse.uwa.edu.au/units/CITS2002/resources/n2176.pdf)
and the [x86-64 psABI INTEGER carrier clarification](https://gitlab.com/x86-psABIs/x86-64-ABI/-/tree/e1ce0983).

The required constant-expression contexts use the ordinary typed
expression nodes. Evaluation observes the same promoted width and
signedness and uses unsigned host operations for signed-range checks.
It validates the type and syntax of all arms and evaluates only the
chosen arithmetic. Size and alignment use type and array bounds;
evaluating them emits no operand code. The enum binders keep the
constant's `int` type and the object's compatible target type separate.
See [C17 §§6.5.3.4, 6.6 and 6.7.2.2](https://teaching.csse.uwa.edu.au/units/CITS2002/resources/n2176.pdf).

`test/language/integer-model.py` checks pinned musl headers and the
pristine Ricebox `word.h`. GCC 16.2 links each direction of the
scalar and enum interfaces. Six register arguments and stack
arguments exercise native widths. A hand-written ELF peer supplies
nonzero excess bits on narrow returns, and `readelf` checks scalar
size, alignment and linkage. The same manifest drives the Chrome
Worker proof. Native replay across the C2 boundary matches 576
accepted preprocessed byte streams and 131 object/dependency pairs.
