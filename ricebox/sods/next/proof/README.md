# Proof replay

Lean 4.27, standard library only. From the crate root:

```sh
build="$(mktemp -d)"
export LEAN_PATH="$build"
for name in Model Verifieder ComposeBuffer CheckedCut BitImage FlagsEffect Affine Growth MatrixTransfer WasmTransfer MatrixPayload BitMatrix CutAdmission AdmitCut ReplayBodies ReadSeries OwnedReadSeries WriteSeries OwnedWriteSeries WritePayload ScatterSeries PermissionRun ReadWindow ReadCohort CountedRead OrderedRecords RepeatedStore PaidTail ExprCut MaskProjection LoadedTargetCut OwnerRequest OwnerProcess OwnedCurrentCut OwnedRankedExit RankedRedirect OwnedFrontier DirectChain StaticPieEntry TypedBank OwnerVectorStore OwnerStorageCut TrailingStore QualifiedAddress CapabilityContract ProtectedControl ProtectedCpuId ProtectedException ProtectedFar ProtectedFetch ProtectedFlags ProtectedLong ProtectedLongRead ProtectedLongSegments ProtectedInterruptReturn ProtectedCondition ProtectedX87Control; do
  lean -DwarningAsError=true -o "$build/$name.olean" "proof/$name.lean" || exit
done
cargo run --locked --offline --release --example replay_bodies -- "$build/bodies"
lean -DwarningAsError=true --run proof/ReplayBodies.lean "$build/bodies"
```

- **Model → Verifieder → CheckedCut:** separately checked mathematical
  foundation for authorized, measured cuts and explicit requests. This
  one-word model is not an implementation proof for the Rust crate.
- **Affine → Growth → MatrixTransfer** and **BitMatrix:** ordered transfer
  and indexed binary composition over words and bit planes.
  **BitImage** covers OR relation lifetimes. **FlagsEffect** covers the
  six CMP flags reconstructed from the saved operands.
- **WasmTransfer → MatrixPayload / BitMatrix:** typed stack and byte
  semantics for the precise affine, OR/AND, and AND/XOR bodies with
  explicit workspace separation and homogeneous coordinates.
- **CutAdmission / AdmitCut:** the same proved admission checker can
  authorize a normalized affine or bit-linear quiet prefix with the exact
  submitted Wasm and matrix. The Rust demonstration invokes this check
  before execution. The checker does not prove the totality of the
  real compiler or that its raw x86 decode, live memory, or architectural
  flag/projection adapter matches hardware for all inputs.
- **ReplayBodies:** finite byte equality for every implemented
  dimension/algebra pair (affine d=1..89, bit-linear d=1..89,
  OR d=2..89). It checks actual emitted bodies rather than digests.
  It is not a proof of the Rust decoder or of V8.
- **ReadSeries:** latest-response sufficiency and its converse in the
  declared free-response lap model, exact fixed-stride address criterion,
  whole-lap funding, and the unindexed observation probe bound. The
  source-to-matrix extraction, memory backend and interior-retirement
  integration are tested separately, not machine-proved here.
- **OwnedReadSeries:** funded loads and branches have different ranks,
  an interior resume first subtracts its paid suffix, and a clipped
  index supplies only its certified prefix. Slot refresh preserves
  exact zero assertions when the owner supplies the new word. This
  does not prove the Rust byte decoder or the concrete index hierarchy.
- **WriteSeries:** in the declared permission snapshot/stripe model,
  one funded coalesced update equals the source-order all-or-nothing
  whole stores up to the first denied access or earlier branch. It also
  proves the periodic byte-to-store rank and explicitly separates the
  no-wrap/permissions premise from current compiler/runtime tests.
- **OwnedWriteSeries:** a selected touched-page set covered by the
  live owner's dirty set requires no new pages. A two-page case
  witnesses failure of unconditional capacity split equivalence.
  A byte-aware instance of the existing write-series theorem shows
  why a denied wide store does not publish even its allowed bytes. The
  metadata cutoff maps an unbacked byte strictly before the permission
  store to a strictly earlier store rank.
- **WritePayload:** a word-ring row comparison modulo the store width is
  necessary and sufficient over unconstrained affine inputs for the same
  written bits in every lap. The finite basis determines each projected
  coefficient, and composed-row correctness is an explicit hypothesis.
- **ScatterSeries:** positive weighted cost selects the exact full-record
  prefix and local tail up to a first observation; ordered write summaries
  preserve the latest paid value at each key. Its abstract script and
  permissions are not the raw x86 or owner implementation proof.
- **PermissionRun:** exact arithmetic for whole scheduled qwords within
  one readable permission run and the first rank outside that run.
  Rust differential tests additionally cover extents, skipped gaps and
  the actual dynamic-table authority boundary.
- **ReadCohort:** projecting a reply coefficient uses the same affine row
  as the effect. Zero certifies independence, including restarts before
  the reply producer. A counterexample requires two legal histories; alias
  relations can invalidate the free-domain witness. Rust only batches
  contiguous, represented scalar read windows; the full verified plan is
  still independently checked before acquisition.
- **ReadWindow:** for an ordered fixed footprint, sparse acquisition
  followed by a certified closed prefix equals the reference for every
  initial state and fuel, including the ordered log, first denial, debit
  and retirement. The fixed footprint criterion is two-way and the
  affine obstruction is witnessed by a nonzero reply coefficient. The
  exact Rust source adapter, permission map and checked Wasm body are
  separately tested; the Lean model takes the restore proof as input.
- **CountedRead:** the observed word address and comparison sequence
  follow the derived invariant rows. The unit count is exact up to
  the first zero. Euclidean division of the grant selects exactly the
  funded read ranks and, separately, the funded matching branch and
  first-denial debit. Among ordered sites it selects exactly the first
  funded match. The latest-reply condition for the full-state power
  uses the abstract law in ReadSeries. These proofs do not cover x86
  source extraction or the actual permission map.
- **OrderedRecords:** allowed stores outside a fixed no-write footprint
  preserve every exact read result and denial within it. Under the
  checked common carry and optional overwrite equations, the latest
  ranked record from each arm suffices to reconstruct the sticky lanes.
  Read this alongside ScatterSeries for the weighted partial cut and
  last-write memory composition. These are not Rust/source-refinement
  theorems.
- **RepeatedStore:** exact reverse whole-slot selection from a denied
  address, including the different byte ordering inside that slot,
  with the modulus-word progress after any authorized number of
  repeated elements. The architecture uses one funded attempt, not a
  separate retire for each store; Rust/native tests handle the owner.
- **ExprCut / MaskProjection:** simultaneous word-expression substitution,
  interval and split-funding equivalence, backward closed live support,
  and the exact mask-as-residue criterion and unique unsigned padding.
  The Rust source-derived DAG and its checked Wasm function bodies are
  tested separately, not yet proved by these semantic lemmas.
- **LoadedTargetCut:** one budgeted exact owned reply, commit only after
  target acceptance, no successor fetch in the same cut, and witnesses
  against aliasing and early publication. Rust, actual fetch authorities,
  and ISA architectural-fault delivery are separately scoped.
- **TrailingStore / QualifiedAddress:** the exact funded copy prefix,
  preservation at store denial, read-before-write alias witness, and
  the two-way criterion for equality of the owner-qualified address.
  These models do not establish whole-implementation x86 or OS behavior.
- **OwnerVectorStore:** the exact first denied byte is independent of
  payload. On a writable range, publication is fixed iff the demanded
  bytes are fixed; only those bytes change. The formal proof is for
  the ordinary atomic owner model, not all x86 exceptions.
- **TypedBank:** simultaneous typed copy composition, equality under
  all concretizations of entry origins, exact knownness and the first
  funded unavailable-bank boundary. The Rust and actual Wasm checks
  remain independent evidence.
- **OwnerRequest:** authentic ticket entitlement, frozen input and
  continuation, exact debit versus retirement, and atomic guest/thread
  publication once. Unresolved and wrong/foreign/stale completions
  are inert. The mathematical model assumes authentic owner tokens;
  Rust and the raw syscall adapter are tested separately.
- **OwnerProcess:** complete readable snapshots and capacity are necessary
  and sufficient for a captured write on the matching paid ticket. A missing
  byte emits no prefix. A clean terminal status retires once without a guest
  successor, and is absorbing. No general Linux I/O or Rust verification is
  inferred from the abstract proof.
- **DirectChain:** a paid quiet window can continue through a fresh,
  successful internal direct transfer in the same grant. The first real
  observation or repeated edge stops the chain. Arbitrary funding splits
  preserve accounting, remaining windows and history; exactly funded
  transfers do not evaluate the successor. The Rust engine independently
  verifies every window and effect, and separately checks memory authority.
- **OwnedFrontier:** an observed flag projection is uniform exactly when
  every demanded bit is known in the declared independent-completion model.
  A legal pair witnesses the converse: AF can be omitted from the profile
  gate but not from a raw flags save. Unretired and preserving effects leave
  unknown bits unchanged. The scalar source and atomic owner are Rust tests,
  not a proof of the decoder or memory backend.
- **OwnedCurrentCut:** the first checked service or out-of-scope edge is
  eligible exactly when fuel remains after its quiet prefix. Splitting that
  prefix preserves the retirement, debit and terminal observation, without
  inventing a second request. For scalar flag-independent cuts, it also
  checks unknown-mask composition and the opposite-AF witness against a
  raw word. Code acquisition and ownership are Rust checks.
- **OwnedRankedExit / RankedRedirect:** low-width zero is an exact
  modular row, the last producer owns the status projection, and the
  first paid branch publishes its selected RIP before any later fetch.
  Split grants retain the prefix; a raw new interior entry with no
  snapshot has differing legal ZF witnesses. Redirect grade bounds and
  the synthetic square's first rank are proved separately. The owned
  x86 bytes, candidate Wasm comparison, and Rust binding are tested.
- **PaidTail:** splitting the exact action window at its paid cursor
  preserves attempts, retirements, first fault and the final state.
  Earlier paid slots are disjoint from the new window. The formal
  model assumes a fixed ordered effect law; the live Rust session and
  its held owner are checked separately by the integration tests.

- **ProtectedControl:** exact masked admission/readback of the unpaged
  CR/EFER state, the four two-way PG request classifications, and exact
  funded publication. A differing page-table fetch at the same CR3/EIP
  witnesses that registers alone cannot authorize the next paged cut.
  This is a contract proof, not a hardware-Rust or active-pager refinement.

- **ProtectedFetch:** all table slots are within one table page, a
  2-MiB leaf's funded 4-KiB subpage preserves the exact byte offset,
  fetch marks change only A and preserve D, and active paging with
  CS.L=0/CS.D=1 is compatibility32. The actual translated bytes
  and first denied walk are separately exercised in the owner.

- **ProtectedFar:** both descriptions of the selector pop visit the
  same pages exactly under the padding guard; modular stack advance
  and unsigned target projection are distinct. Descriptor A update
  requires precisely the declared supervisor write rights, changes
  only A, and staged table marks cannot change disjoint operand
  samples. This is not a long-mode, Rust, or fault-delivery refinement.

- **ProtectedLong:** precise affine coefficient divisibility and
  bit-linear dependence on unknown low-width completions, including
  their converse witnesses. It also separates a Word merge from
  a Dword write that defines zero high bits. Rust tests cover the
  actual row recognition, page/funding boundary and source bytes.

- **ProtectedLongSegments:** exact null-selector and privilege condition,
  no GDT dependence for a null selector, the converse witness for
  needing 16 known bits, an indistinguishable visible-selector pair with
  different hidden bases, and funded PC/retirement/shadow publication.
  Rust tests run the actual shared transfer and paged descriptor boundary.
  The proof does not refine a vendor's hidden state, exceptions, or full x86.

- **ProtectedLongRead:** modular effective address is injective in the base
  with other terms fixed, so 64 disclosed bits are necessary and sufficient
  for this row alone. The exact two canonical ESI completions witness
  different observable replies, and the split arithmetic gives the exact
  second-page condition. Rust tests the actual owner, translated reads and
  partial denial; the proof is not page-fault delivery or a Rust refinement.

- **ProtectedCpuId:** exact bound-leaf admission, why guest inputs do
  not determine an identity without the manifest, four-lane funding and
  publication, and the first signed CPU qualification predicate. The
  separately checked diagnostic is intentionally insufficient and is
  neither a platform capability proof nor an accepted Debian boot.

- **ProtectedException:** exact known-bit condition for fault EFLAGS
  with saved RF forced, converse AF witness, full IDT/frame extents,
  distinct gate-target witness, and paid fault accounting. A fully
  verified synthetic owner separately exercises the actual 12-byte
  frame publication. No nested exceptions, return, or full x86
  exception-delivery refinement is claimed.

See [ADMISSION.md](../ADMISSION.md) for the real ELF quiet-prefix replay.
- **ProtectedCondition:** closure after projecting to the guard's read bits,
  an exact opposite-completion criterion for distinct successors, coincident
  successors needing no test, and exact funded retirement accounting.

- **ProtectedX87Control:** disabled-device precedence over missing
  operands, complete status disclosure iff every bit is known, exact
  empty tags and preservation of the high accumulator half.

Native CPU and V8 tests are distinct from the kernel-checked claims.

### Owned storage projection

[OwnerStorageCut.lean](OwnerStorageCut.lean) characterizes when a fixed
byte layout gives the same Write/Keep result over every legal completion.
It preserves shared origins and connects the resulting sparse writes to
the existing publication and denial model. The Rust private
`publish_owned` transaction implements an analogous ordering for mapped
and protected RAM. The theorem models the result at the cut; it is not
an extraction or verification of the Rust code, nor does it admit a new
guest instruction.

### Verifier composition buffer

[ComposeBuffer.lean](ComposeBuffer.lean) proves that directly filling an
output row evaluates the same coefficient stream as building that row
first. It also proves that the checked row slices are disjoint and in
bounds. The proof models the same operations and their order; it neither
changes the accepted dimensions nor replaces artifact or Wasm verification.

### Static PIE entry

[StaticPieEntry.lean](StaticPieEntry.lean) identifies when applying a
relative relocation before entry would be observable in the mapped file
snapshot and checks the funding condition for the first observation.
The model does not prove Linux loader compatibility or guest relocation.

`ReadAlias.lean` proves the exact class-sum criterion for independent legal aliases and the read-window cut at a sealed same-snapshot continuation; a raw interior tuple is not such a seal. It does not certify the Rust checker or all x86 memory effects.
