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

The [object writer](src/compiler/elf/object.c) specializes
the same argument to 64-byte section records. Complete records go directly to the output; only the last
partial record needs a temporary. The
[section-header oracle](test/abi/elf-section-headers.c) checks capacity,
prefixes and canaries.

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

## Generated code

The generator removes work whose result nothing can observe. Each argument
names what may observe a value, and that condition is what the code checks.

### A private scalar needs no memory

If the address of an automatic scalar is never taken and it is neither
volatile nor atomic, only the function's own instructions read it. A store
to its frame slot and the load that follows then change no observation, and
a register can carry the value wherever it is alive: on every path from a
definition to a read of it, and nowhere else. Following each read backwards
through the blocks finds these places for any nesting of loops and `goto`, at
the cost of one visit per block and variable alive there. Two uses with no
value in common need not share a register. This is `related_run` with
`housed_write` of the [sods proof](../sods/proof/Execution.lean). A register
that calls may destroy is safe exactly when no call lies where the value is
alive.

With `k` registers and more than `k` variables live at one point, some
variable stays in memory there. Choosing by weighted uses is a heuristic, not
a minimum.

### An operand is read once, where it is used

An instruction can read one operand from memory or from its own encoding. An
operand that stays pending until its consumer is known costs no instruction
of its own there. It may stay pending only while nothing between can change
it, so a value that a later operand's evaluation could alter is loaded first,
and a call moves pending values that it could destroy to the frame.

### What a register holds is not read again

After a load or a store, a register and a place are equal until one of them is
written. A load from that place then changes nothing, and neither does an
extension already made or a test whose answer the flags still give. The claims
are followed through straight code, and a claim survives a join exactly when all
paths into it make it. A write through a pointer ends every claim about memory
that it could reach; a private scalar is out of its reach. This is
`justified_run`: a step may be replaced by one that agrees with it wherever the
claims before it hold.

### A condition needs no value

A branch observes one bit, which the comparison leaves in the flags. The
conditional operators `&&`, `||`, `!`, `?:` and the comma only select which
comparison decides, so a branch on them is a chain of branches. The unselected
operands are not evaluated, as C requires.

### Jumps

A jump to an unconditional jump reaches the same place as a jump to its
target. After leading every branch to the end of its chain, a jump that
follows another one and is no branch's target cannot be reached. Every jump
starts in its long form and shortening one never moves another's target
further away, so shortening until nothing changes is correct and ends after
at most as many passes as there are jumps.

### Laps

Let every lap before the first failing test add `d` to `x`. After `n` such
laps `x` has gained `nd`, and a sum that gains `ax + b` has gained
`n(ax + b) + ad n(n-1)/2`, in the ring of the variable's width. In general, if
each value gains the one above it in a tower, then after `n` laps the lowest has
gained `C(n,1)`, `C(n,2)`, `C(n,3)`, ... times the values above. This is
`tower_run` of the [sods proof](../sods/proof/Execution.lean), and it does not
mention a machine. An inner loop that runs `x` laps in outer lap `x` adds
`x(x-1)/2`, which stands on the second floor, so the sum over the outer loop
stands on the third, and every further loop adds a floor. A count `ax + b`
stays in this form, because `C(m+n,k)` is a sum of products of coefficients of
`m` and of `n` (`choose_add`).

Division needs care. An odd divisor has an inverse modulo `2^64`, an even one
has none. `(2m-1)!! C(n,2m)` is `C(n/2,m)`, rounded down, times the odd ones of
the `2m` factors `n, n-1, ...` (`choose_halves`), so no even divisor is left.
But a coefficient modulo `2^64` depends on more bits of `n` than the 64 at hand.
Such a formula is used only while tests before the loop show that its numbers
are the true ones.

An exclusive or is no sum, but four consecutive numbers from a multiple of four
on cancel in it. The numbers below `n` therefore reduce to `0`, `n-1`, `1` or
`n` by the last two bits of `n` (`toggled_below`), and a run of numbers to two
such prefixes (`toggled_run`). A distance `2^k` keeps the low `k` bits fixed and
leaves consecutive numbers above them. Other distances carry between the two
parts and keep their laps.

Only the count needs care. For the test `x < b` and `d > 0`, all of the laps
`0 .. (b-1-x)/d` pass, by the distance alone and without wrapping around. With
several tests the smallest count is safe for all. The loop then starts from the
state it would have reached, and its own tests decide the rest. A wrong guess
is impossible and a pessimistic one costs ordinary laps.

A narrow variable read in a wider type is one more bound: up to the lap where
it would wrap, its wide value moves evenly too. For signed variables C already
excludes that lap.

This removes the dependence on `n` only where nothing else depends on it. A
loop that reads `n` different words must read them, by the argument under
[Input dependence](#input-dependence). A store or copy of `n` words has to
write them, so only the cost per word falls.

### Conversions

Converting an integer keeps either the source value or its low bits, as the
target type prescribes. An extension is redundant when the value is already
known to be extended: after a zero-extending load, a mask below `2^31` or a
logical right shift. The generator records that fact with the operand and
drops it at the next operation.

Local calls need no relocation: both ends are in the compiler's own text and
the signed displacement fits at every admitted code capacity.

[Random programs](test/random/) compare these rules with a reference
compiler. [Measured programs](test/perf/generated-code.md) show what they are
worth; a bound on observations predicts no time.
