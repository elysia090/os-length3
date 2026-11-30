# Yawn: exact fixed-snapshot kernel

**What would removing this wait buy for this endpoint?** This prototype answers
that question for one immutable, read-once series/parallel model. It can
also select and interpret a registered binary decision case. It does not
infer dependencies from timestamps, profile commands, change a program,
schedule experiments, or rely on Otter. Otter measures; Yawn reasons about
specified interventions and evidence.

## Obligation before the kernel applies

Name one endpoint (start, successful finish, and one clock), one workload
snapshot, a specific intervention, and the comparable result. A caller must
establish that the intervention only reduces one nonnegative duration, while
preserving precedence, other durations, result equivalence, and relevant side
effects. A recorded timeline does not establish this. Queueing, an altered
race, a different retry/cancellation path, resource contention, changed
overlap, and unobserved work are not silently represented by this model.
When scope cannot be established, the answer is **unknown**, not zero.

The mathematical completion is the earliest permitted time in the declared
model. It is not a guarantee about empirical wall time. A successful observed
run with the modified workload is a separate kind of evidence.

## Exact single-reduction theorem

In a finite edge-weighted precedence DAG with a reachable endpoint, let
`T` be the longest source-to-endpoint path length. Fix edge `e` with weight
`w`. Let `B` be the longest path through `e`, and `A` the longest path
avoiding it; the maximum of an empty class is minus infinity. For
`0 <= d <= w`, partition paths by membership in `e`:

```text
T       = max(A, B)
T_after = max(A, B - d)
```

An unchanged longest path avoiding `e` contradicts any claimed gain. If no
such path exists and `d > 0`, every length-`T` path shrinks by `d`, and
the largest unchanged length is already strictly below `T`. These cases
give the exact gain: zero if `A = T`; otherwise `min(d, T - A)`, with no
competitor cap when `A` is minus infinity. This is a consequence of the
declared DAG, not statistical evidence.

## Linear index, constant query

The implemented subfamily is a binary, read-once expression. Leaves contain
nonnegative integral ticks; a series node adds child durations, and an
all-required parallel node takes their maximum. One leaf reduction has one
parent chain. If the affected child was `x`, the sibling was `s`, and the
child reduces by `r <= x`, then:

```text
series:        (x + s)      - (x - r + s)      = r
all-required:  max(x, s)   - max(x - r, s)    = min(r, max(0, x - s))
```

Substitute these identities along the ancestor chain. The nested minima
flatten. Each leaf's cap is its own duration clipped by every parallel
ancestor's margin, with a tie or a losing branch clipping to zero. Therefore
`gain = min(requested, cap)`, including requests past full removal. Compute
unmodified subtree values bottom-up, then pass caps from root to leaves.
The second pass reuses the value array: a child still contains its unmodified
duration when its unique parent is visited. Forward references, shared
children, detached components, bad operators, and overflowing series sums are
rejected, not analyzed as a different model.

For `n` node records in the word-RAM model with fixed-width fitting weights,
indexing is Θ(n) time and Θ(n) space. The prototype allocates nothing, and
needs `8n` bytes of reusable caps plus `n` bytes of validation scratch
outside the input. The root duration and valid leaf caps are its only
outputs. A resident query, given a validated cell address in the exact
immutable index and one word of requested reduction, takes Θ(1). Reading or
hashing the original bytes, resolving arbitrary names, checking the receipt's
snapshot/leaf identity, serializing, and expanding a full path are not part of
that query.

**The raw-input lower bound.** Give one branch length 2 with a designated
one-tick wait, and `m` alternative branches whose hidden duration is 0 or 2.
Use zero-cost binary split/join trees so maximum directed in-degree and
out-degree are two even though `m = Θ(n)`. Tell the algorithm `T = 2`;
request deletion of one tick. With all alternatives zero, the answer is 1.
If an unexamined alternative is 2, the same known endpoint stays 2 but the
answer is 0. The algorithm's identical read transcript cannot justify both
answers. Exact deterministic evaluation must read all `m` words on the
all-zero input. Even at error ≤1/3 per input, comparing the all-zero input
with each single change under the same random coins forces at least 1/3
probability of reading each word, hence Ω(n) expected reads on that input.
The index moves work before the queries rather than doing arbitrary raw
queries sublinearly.

A constant-sized numeric receipt can pair the snapshot ID and leaf with
`T`, request, and gain. It is only a handle into already validated evidence.
An independent verifier with no trusted index can validate and recompute
the model in Θ(n); a full path includes Θ(n) leaf IDs in the worst case.
A no-gain path witness can be expanded by re-evaluating the changed
expression and tracing one longest residual path. For a positive effective
reduction and no gain, such a path necessarily avoids the affected leaf.

One update can invalidate Θ(n) stored caps: two equal all-required siblings,
with one branch the sum of many positive leaves, give those leaves cap zero;
make the other branch one tick faster and every cap of the first branch
changes. There is no constant-time eager update claim. A different,
unimplemented representation can keep original subtree values and evaluate a
query or point change along its ancestor chain in O(h); this is O(log n)
only when the supplied expression has logarithmic height. Dynamic expression
evaluation has independent literature, for example [Reif and Tate](https://users.cs.duke.edu/~reif/paper/tate/dyntree/dyntree.pdf).

## Fixed work

The trusted query must load at least one credit word in the worst case:
for the same request 1, changing an unread credit from 0 to 1 changes the
answer. Under the scalar load/compare/select model with a single load into
the return register, GCC 14.2 x86-64 emits exactly those three operations
followed by return: `mov`, `cmp`, `cmovbe`, `ret`.

Clang 19.1.5 Wasm emits one `i64.load`, one `i64.lt_u`, and one `select`
(opcode 0x1b), with the local operations that put both candidate values and
the comparison inputs on the stack. Passing a resolved cell pointer avoids
repeating address scale/add inside the Wasm query. For this one-load
compare/select stack lowering, the loaded word must be retained for its
second use, and the other operand must be placed on the stack twice.
This is an instruction-level result for the declared ABIs/lowering, not a
minimal-ISA, hardware-cycle, JIT, or wall-time theorem.

## Reproduce the prototype

Set `WASM_CC` to a Clang with the Wasm target and linker. From this directory:

```sh
b=$(mktemp -d)
cc -O3 -Wall -Wextra -Werror -c index.c -o "$b/index.o"
cc -O3 -Wall -Wextra -Werror -fPIC -shared index.c -o "$b/libyawn.so"
"$WASM_CC" --target=wasm32-unknown-unknown -O3 -ffreestanding -nostdlib \
  -Wl,--no-entry,--export=yawn_index,--export=yawn_gain,--export=__heap_base,--export-memory \
  index.c -o "$b/yawn.wasm"
python3 test/fixtures.py "$b/libyawn.so" "$b" /path/to/unpacked/release/root
cc -O3 -Wall -Wextra -Werror test/bench.c "$b/index.o" -o "$b/bench"
"$b/bench" "$b/inventory.bin"
```

Use the same `test/wasm.mjs` helper with the Wasm bytes and generated JSON
under Node or a browser; it checks both endpoints and gains against an
independent re-evaluation oracle. The release fixture uses real file sizes
for abstract weights, **not** observed timings. The native benchmark compares
equal in-memory query batches with complete re-evaluation, both with a known
starting endpoint. Its statistical assumptions are not a port of the
algebraic proof. For reference, [Coz](https://arxiv.org/abs/1608.03676)
measures a different intervention, a virtual speedup via concurrent pauses;
[Kalibera and Jones](https://kar.kent.ac.uk/33611/) separate uncertainty
across benchmarking levels rather than inferring physical effect from
a displayed elapsed time alone.

## A finite registered decision case

`decision.h` separates validating a model from choosing an operation.
Supply a scope whose successful, comparable outcomes are exact joint
`(status, tick)` values for two competing labels. The narrow adapter
must establish the actual supports and verify treatment application,
scope and output equivalence before passing a historical observation.
The library does not admit a live authority or run any command.

Registration owns a checked snapshot of up to 64 outcomes and 64 probes.
Outcomes are unique in status/tick order; each probe supplies exact
nonempty masks for both labels. Probes are ordered by increasing
declared cost, with registration order breaking ties. A probe separates
precisely when the masks do not overlap. This registers a decoder on valid
evidence, not a promise against treatment/observation failure.

Scanning and copying the input once builds the separating mask in linear
time. Choice is the first set bit of that mask intersected with **current**
grants. Changing grants cannot erase earlier observations or make one
legal to repeat. Decoding searches the unchanged joint tuple and returns
a label only when exactly one support permits it. Unlike separate marginal
checks, this distinguishes `(OK,1),(ERR,3)` from `(OK,3),(ERR,1)`; their
first listed successful costs are 1 and 3.

The native and Wasm check uses an independent finite oracle. The read-only
replay actually transfers the same file through two controlled routes:
it runs the +5 probe before revocation, only +6 after, and decodes the
historical +5 records without running that probe again. The printed logical
ticks and the measured child wall interval are distinct fields, not a
real-time bound or a speed comparison.

```sh
b=$(mktemp -d)
cc -O3 -Wall -Wextra -Werror decision.c test/decision.c -o "$b/check"
"$b/check"
cc -O3 -Wall -Wextra -Werror -fPIC -shared decision.c -o "$b/libdecision.so"
python3 test/replay.py "$b/libdecision.so" /path/to/a/nonempty/local/file
# Optional independent model oracle (no solver runtime dependency):
z3 -smt2 test/decision.smt2
```
