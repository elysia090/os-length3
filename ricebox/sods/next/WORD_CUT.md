# Checked quiet word expressions

The source is an immutable long-mode x86 byte interval. Its meanings may
read and simultaneously write register views and the ordinary arithmetic
flags, but cannot load, store, branch, or request a system effect. The
compiler substitutes those meanings into expressions for the architectural
cut outputs. It starts with the actual sixteen input GPRs and an empty
flag receipt. It shares identical operations, eliminates identities, folds
exact word constants, and retains only dependencies reachable from the
requested GPRs and latest flag receipt. The address expression of LEA is
ordinary word arithmetic, not a memory authorization.

The shape can combine arithmetic and bit operations. For example, modular
negation and variable masking followed by addition are not in general one
affine row. For a fixed natural mask `m`, the simpler residue interpretation
`u & m = u % (m+1)` for every `u` holds exactly when `m+1` is a power of
two; otherwise `u=m+1` witnesses failure. With such a power of two,
masking the modular negative selects the unique unsigned padding below the
alignment. The word cover retains the original expression when the mask
is live or is not of that shape. It does not specialize this scope to
constant values observed on the pinned Bash run.

The compiler prepares one import-free Wasm function for each nonempty
contiguous interval, ordered by start and end. Each function loads its
live inputs, computes a topologically ordered word graph, and writes the
exact output lanes. The verifieder reconstructs the source graph from
its own ELF image and checks it against the graph decoded independently
from the complete candidate module. A malformed, authority-mismatched, or
shape-valid but semantically changed candidate is not executable. The
runtime's constrained Rust Wasm backend lowers the checked body, not the
x86 source. The V8 tests execute the same actual function bodies with
separate input/output workspace and a test-only harness.

The same checked cover binds any instruction start and supports any
budget. It uses one function for the still-unpaid interval, rather than
replaying earlier paid instructions or running a guest-instruction loop.
A zero budget calls no function. Retirement, RIP, defined and preserved
RFLAGS, and undefined AF at a logic cut are reported separately. The cut
finishes at its own scope boundary, not at a process boundary. A scope
spanning an observable effect must be represented by its authorized
effect, not admitted as quiet.

For `n` source instructions there are `n(n+1)/2` intervals. Preparation
can take cubic work and storage in `n`, separately bounded by the caller's
span and live-term limits; this is a short-window representation, not an
algorithm for dense all-interval materialization of long programs. Given
the admitted table, selection is O(1), and a funded cut costs O(live word
nodes plus output words). There is no claim of loop-power closure or of
whole-process speed.

This model is exercised by the pinned Bash example in three scopes: six
instructions from `0x513dd4`, two from `0x513e1e`, and three from
`0x513ca9`. Each uses one checked Wasm body, with 25, 20 and 23 live
terms respectively. Together with the already checked memory and control
effects, the example reports exactly 50,287 used and retired, stopping
before the real long-mode RET at `0x513d01`; no Bash I/O or exit. The
16-byte mixed subspan has 69,120 native funded-cut comparisons, 69,120
split-grant comparisons, and zero-grant checks. Actual Wasm has 640 V8
calls over all ten positive intervals and 12,160 output-lane comparisons.
A structurally valid arithmetic mutation fails source verification and
fails the independent V8 observation.

`ExprCut.lean` proves simultaneous substitution, selected intervals,
the exact unpaid split, and liveness pruning for the explicit semantic
graph. `MaskProjection.lean` proves the alignment criterion in both
directions and its fixed-word padding law. They do not prove the Rust
implementation, raw x86 semantics, or the new Wasm decoder end to end.
