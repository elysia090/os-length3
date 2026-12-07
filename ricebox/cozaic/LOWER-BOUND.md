# Scoped work bounds

These are necessary observations and local constructions for the
[implementation](docs/design.md), not a proof that Cozaic globally
minimizes host instructions, output size or compile time. Every bound
fixes its observation, representation and model.

## Input dependence

Fix a cold invocation, a legal source `S`, and a set of input positions.
If, for every position `i` in the set, changing only `i` yields another
legal source with different linked behavior, compilation of `S` must
observe each of those positions. If it does not observe `i`, the two
runs with all other inputs fixed are indistinguishable.

For example, a caller can read each element of an externally linked
character array initialized from an ordinary string. Changing any one
of its ordinary unescaped characters changes a possible observation.
This does not imply that unused comments must be materialized, that
a trusted cached representation must be rebuilt, or that one CPU
instruction is required per byte.

## Source-location checkpoints

The [line walker](src/preprocess/preprocess.c) moves in physical source
order. Its record position is the number of consumed transformations,
and its remaining count describes the block of the next transformation.
For a checkpoint in that block, the consumed count within the block
is the block's total minus the cursor's remaining count. If the cursor
has advanced to a later block, all records in the checkpoint's block
are already consumed. Unmapped files have none.

Thus checkpoint construction does not need to sum the earlier blocks
again at every checkpoint. With one checkpoint per physical block,
the added table reads are linear in the number of checkpoints instead
of the sum of their prefix lengths. The checkpoint representation and
later seek are unchanged; this does not bound all diagnostic work. The
[line-checkpoint regression](test/preprocess/line-checkpoints.py) crosses
a physical block boundary inside a splice and then seeks backwards.

## ELF publication and fixups

For a requested write of `n` bytes with `r` bytes remaining, the raw
bounded writer's visible prefix is exactly `min(n,r)` bytes. Choose
prior destination bytes that disagree at every position in that prefix:
any omitted byte then changes the observation. The writer copies or
serializes the prefix once and reports overflow if it cannot finish;
no object is returned on failure. This is a lower bound on destination
bytes for this interface, not on instructions, memory-bus traffic or
bytes required by another ELF representation. In particular, ordinary
zero-fill objects use virtual `SHT_NOBITS` storage, not file payload.

The [ELF64 record writer](src/compiler/elf64/records.inc) specializes
the same argument to 64-byte section records. Complete records go directly to the output; only the last
partial record needs a temporary. The
[section-header oracle](test/abi/elf-section-headers.c) checks capacity,
prefixes and canaries. See the separate
[writer experiment](test/perf/elf.md) for the fixed base-table case and
its measured native and Chrome controls.

For an x86-64 four-byte PC-relative operand starting at `P`, the CPU
uses `P+4+d`. A later linker-selected target `T` requires
`d=T-P-4`. A corresponding named call or GOT reference therefore
records addend `-4`; a reference to an offset within a section adds
that offset as well. Without link-time information, different legal
placements of the same definition cannot both be reached by the same
displacement. This argument fixes the instruction encoding; it gives
no lower bound on unrelated relocation forms or on whole-file passes.
The [mixed-object check](test/abi/README.md) inspects the relocation sites
and independently links and executes them.

## Local instruction-selection arguments

The following notes correspond to the named guards and shapes in
[`c-to-elf.c`](src/compiler/c-to-elf.c). Their test links identify witnesses;
their exact opcodes are not requirements for another correct lowering.

### Distinct LP64 long-long ranks

After integer promotion, the ranks `int < long < long long` each have
adjacent signed and unsigned codes. For two promoted operands, choose
the higher code. If the lower operand is unsigned and has the same
width as a higher signed rank, the latter cannot represent the former's
top half, so choose the higher rank's unsigned code. If the higher
signed rank is wider, all values of the lower unsigned type fit.
Equal width alone cannot represent type identity: `long` and
`long long` occupy 64 bits but are separately distinguishable by
`_Generic`. [Rank and conversion tests](test/language/lp64-long-long.py).

### Fixed-width byte copies

For the discarded 2-, 4- and 8-byte builtin forms, the checked operands
are fixed scalar and pointer homes. Given ordinary live storage,
little-endian `mov` moves the representation without a typed access
through the byte pointer or a write to adjacent bytes. With unknown
fixed homes and scalar instructions with at most one memory operand,
each direction needs two reads (pointer and source) and one destination
write. The chosen lowering performs these accesses without a helper.
It is not a statement about ABI-register inputs or general `memcpy`.
[Load/store witnesses](test/language/ld64-copy.py).

### Named char-view offsets

For the fast path's already-bound byte pointer and `unsigned long`
offset, the cast changes the pointer type, not its address bits.
Given a defined byte-span addition, the value passed to the call is
base plus offset, evaluated once. Only the rooted argument, checked
bindings and closing delimiter qualify; general casts use the
ordinary expression path.
[Offset and high-address witnesses](test/language/char-view-offset.py).

### Backward byte search and scalar operations

The conditional's common type comes from its arms, not from its control.
A high-only nonzero 64-bit control distinguishes a correct truth test
from a low-dword test, and the unselected arm must remain unexecuted.
Similarly, high bits of address deltas and operands matter for byte
offsets and `clzll`. These observations constrain lowering under the
existing carrier types; they do not require a particular register or
branch shape. [Byte-search and scalar checks](test/language/last-slash.py).

### Aligned byte cursors

For two pointers into one live byte array with a representable difference,
the byte stride is one: subtract the addresses at full width. A discarded
literal increment of a qualifying private pointer home can update that
home in place. No expression value escapes and no pointee is touched.
Alignment and live extent are caller premises, not inferred from the
instruction. [Cursor checks](test/language/slen.py).

### Discarded mutable byte local rebinding

At a complete statement root, assigning a same-type byte pointer to the
resolved writable automatic home evaluates the right-hand side once
and stores its 64-bit result. No assignment value is consumed.
Changing the binding, qualifier or delimiter can invalidate that
rewrite, so the fast path checks those facts before reusing the leaf.
[Assignment checks](test/language/pointer-assign.py).

### Borrowed byte offsets at calls

The guarded argument has a typed byte-pointer formal and an already
resolved pointer home. At byte stride one, the result is its address
plus the properly extended index. The emitter evaluates the index
once, then reads the home before adding it; this leaves no intermediate
address slot or pointee read. It applies only when the resulting pointer
is a complete argument. [Call-offset checks](test/language/byte-offset.py).

### File-scope static inline definitions

A retained local call has its target inside the compiler's own text.
Its signed PC-relative displacement fits at the admitted code
capacities. Records from opposite ends of one bounded array separate
unresolved internal call patches from published relocations.
The cursors cannot pass each other; after all bodies are laid out,
walking the local tail patches exactly those sites and emits no
linker records for them. [Local symbol and call audit](test/language/static-inline.py).

### Explicit integer width casts

Converting an integer must preserve the source rank's value or the
target-width projection prescribed by the target model. Values that
agree in the low word can differ when their source width is observed.
For narrow values, extension must start at the declared signedness.
A chain may discard bits at an intermediate cast; widening later
cannot restore those bits. The emitter implements each necessary
projection on the child's result, without evaluating the child again.
[Width-cast checks](test/language/width-casts.py).

### Borrowed unsigned byte reads

When an unsigned index selects one byte in a live array, arrays that
differ only at the selected byte must produce different results. With
an already-resolved pointer home, the fast path evaluates the index
once, loads the home after that evaluation and reads one unsigned
byte at base plus index. No intermediate address slot is needed.
This does not promise bounds checks or a global allocation optimum.
[Byte-index checks](test/language/byte-index.py).

### Discarded unsigned-long increment

An initialized private 64-bit home can be incremented modulo `2^64`
with one memory read-modify-write instruction. The discarded old
value has no consumer, but every bit of the new value can be observed.
A frame location within signed disp8 permits a short encoding; other
homes take disp32. This is a fixed-home construction, not a claim
that the value must reside in memory. [Increment checks](test/language/qword-postfix.py).
