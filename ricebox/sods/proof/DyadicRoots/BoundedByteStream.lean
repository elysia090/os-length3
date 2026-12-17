import DyadicRoots.ProjectedReplay

/-!
# Bounded byte slices and their exact paid cut

A certified returning slice reads one authorized buffered byte. A
small control state determines the next control, additive live-out
change, and the actual (positive) paid length. The transition table
is shared by all byte values and boundary entries. No buffer refill,
fault, externally visible action or unknown write is a quiet slice.

A tree caches the composition of a contiguous word of these slices.
Build it bottom-up and materialize its finite control entries before querying.
Its selection visits just one path and returns the last affordable
byte boundary; a separately witnessed concrete restore plus the
existing paid interpreter handles the remaining partial slice.
The proof does not provide memory authority or an x86 recognizer.
-/

namespace SodsBoundedByteStream

open Lean.Grind

universe u v
variable {Q : Type u} {A : Type v} [AddCommMonoid A]

structure Outcome (Q : Type u) (A : Type v) where
  next : Q
  delta : A
  paid : Nat
  consumed : Nat

def Outcome.id (q : Q) : Outcome Q A := ⟨q,0,0,0⟩

def Outcome.follow (first last : Outcome Q A) : Outcome Q A :=
  ⟨last.next,first.delta+last.delta,first.paid+last.paid,first.consumed+last.consumed⟩

theorem Outcome.id_left (q : Q) (x : Outcome Q A) :
    (Outcome.id q).follow x = x := by
  cases x
  simp [Outcome.id,Outcome.follow,AddCommMonoid.zero_add]

theorem Outcome.id_right (x : Outcome Q A) :
    x.follow (Outcome.id x.next) = x := by
  cases x
  simp [Outcome.id,Outcome.follow,AddCommMonoid.add_zero]

theorem Outcome.follow_assoc (a b c : Outcome Q A) :
    (a.follow b).follow c = a.follow (b.follow c) := by
  simp [Outcome.follow,AddCommMonoid.add_assoc]

abbrev Table (Q : Type u) (A : Type v) := Q → Outcome Q A

def Table.then (first last : Table Q A) : Table Q A :=
  fun q => (first q).follow (last (first q).next)

theorem Table.then_assoc (a b c : Table Q A) :
    (a.then b).then c = a.then (b.then c) :=
  funext (fun q => Outcome.follow_assoc (a q) (b (a q).next) (c (b (a q).next).next))

/-- A leaf consumes one byte, has no output by the external slice
contract, and never returns a zero-progress debit. -/
def ByteRow (row : Table Q A) : Prop :=
  ∀ q, (row q).consumed = 1 ∧ 0 < (row q).paid

def fold (rows : List (Table Q A)) (q : Q) : Outcome Q A :=
  match rows with
  | [] => Outcome.id q
  | first::rest => (first q).follow (fold rest (first q).next)

theorem fold_append (left right : List (Table Q A)) (q : Q) :
    fold (left++right) q = (fold left q).follow (fold right (fold left q).next) := by
  induction left generalizing q with
  | nil => exact (Outcome.id_left q (fold right q)).symm
  | cons a rest ih =>
    simp only [List.cons_append,fold,ih]
    exact (Outcome.follow_assoc (a q) (fold rest (a q).next) _).symm

theorem fold_paid_step (row : Table Q A) (rest : List (Table Q A)) (q : Q) :
    (fold (row::rest) q).paid = (row q).paid+(fold rest (row q).next).paid := rfl

/-- The literal ordered selector, used only to specify the result.
It stops before the first unaffordable byte slice. -/
def linear (rows : List (Table Q A)) (q : Q) (fuel : Nat) : Outcome Q A :=
  match rows with
  | [] => Outcome.id q
  | row::rest =>
    if (row q).paid ≤ fuel then
      (row q).follow (linear rest (row q).next (fuel-(row q).paid))
    else Outcome.id q

theorem linear_full {rows : List (Table Q A)} {q : Q} {fuel : Nat}
    (funded : (fold rows q).paid ≤ fuel) : linear rows q fuel = fold rows q := by
  induction rows generalizing q fuel with
  | nil => rfl
  | cons a rest ih =>
    rw [fold_paid_step] at funded
    have head : (a q).paid ≤ fuel := by omega
    have tail : (fold rest (a q).next).paid ≤ fuel-(a q).paid := by omega
    simp only [linear,if_pos head,fold,ih tail]

theorem linear_append_funded_left {left right : List (Table Q A)} {q : Q} {fuel : Nat}
    (funded : (fold left q).paid ≤ fuel) :
    linear (left++right) q fuel =
      (fold left q).follow (linear right (fold left q).next (fuel-(fold left q).paid)) := by
  induction left generalizing q fuel with
  | nil =>
    change linear right q fuel = (Outcome.id q).follow (linear right q (fuel-0))
    rw [Nat.sub_zero,Outcome.id_left]
  | cons a rest ih =>
    rw [fold_paid_step] at funded
    have head : (a q).paid ≤ fuel := by omega
    have tail : (fold rest (a q).next).paid ≤ fuel-(a q).paid := by omega
    simp only [List.cons_append,linear,if_pos head,ih tail,fold,Outcome.follow_assoc]
    have eq : fuel-(a q).paid-(fold rest (a q).next).paid =
        fuel-((a q).paid+(fold rest (a q).next).paid) := by omega
    rw [eq]
    rfl

theorem linear_append_unfunded_left {left right : List (Table Q A)} {q : Q} {fuel : Nat}
    (unfunded : fuel < (fold left q).paid) :
    linear (left++right) q fuel = linear left q fuel := by
  induction left generalizing q fuel with
  | nil =>
    change fuel < 0 at unfunded
    omega
  | cons a rest ih =>
    rw [fold_paid_step] at unfunded
    by_cases head : (a q).paid ≤ fuel
    · have tail : fuel-(a q).paid < (fold rest (a q).next).paid := by omega
      simp only [List.cons_append,linear,if_pos head,ih tail]
    · simp only [List.cons_append,linear,if_neg head]

theorem linear_paid_le (rows : List (Table Q A)) (q : Q) (fuel : Nat) :
    (linear rows q fuel).paid ≤ fuel := by
  induction rows generalizing q fuel with
  | nil => exact Nat.zero_le _
  | cons a rest ih =>
    by_cases head : (a q).paid ≤ fuel
    · have restPaid := ih (a q).next (fuel-(a q).paid)
      simp only [linear,if_pos head,Outcome.follow]
      omega
    · simpa only [linear,if_neg head,Outcome.id] using Nat.zero_le fuel

theorem linear_rank_and_value {rows : List (Table Q A)} {q : Q} {fuel : Nat}
    (each : ∀ row ∈ rows, ByteRow row) :
    let out := linear rows q fuel
    out.consumed ≤ rows.length ∧ out = fold (rows.take out.consumed) q := by
  induction rows generalizing q fuel with
  | nil => exact ⟨Nat.le_refl _,rfl⟩
  | cons a rest ih =>
    by_cases head : (a q).paid ≤ fuel
    · have first := (each a List.mem_cons_self q).1
      have next := ih (q := (a q).next) (fuel := fuel-(a q).paid)
        (fun f m => each f (List.mem_cons_of_mem _ m))
      dsimp only at next ⊢
      simp only [linear,if_pos head,Outcome.follow,first,Nat.one_add,List.length_cons,
        List.take_succ_cons,fold]
      refine ⟨Nat.succ_le_succ next.1,?_⟩
      rw [← next.2]
    · simp [linear,head,Outcome.id,fold]

theorem funded_iff_at_most_linear {rows : List (Table Q A)} {q : Q} {fuel k : Nat}
    (each : ∀ row ∈ rows, ByteRow row) (range : k ≤ rows.length) :
    (fold (rows.take k) q).paid ≤ fuel ↔ k ≤ (linear rows q fuel).consumed := by
  induction rows generalizing q fuel k with
  | nil =>
    have zero : k = 0 := by simpa using range
    subst k
    simp [linear,fold,Outcome.id]
  | cons a rest ih =>
    cases k with
    | zero => simp [fold,Outcome.id]
    | succ k =>
      have below : k ≤ rest.length := Nat.le_of_succ_le_succ range
      have first := (each a List.mem_cons_self q).1
      by_cases head : (a q).paid ≤ fuel
      · have later := ih (q := (a q).next) (fuel := fuel-(a q).paid)
          (fun row mem => each row (List.mem_cons_of_mem _ mem)) below
        simp only [List.take_succ_cons,fold_paid_step,linear,if_pos head,Outcome.follow,first]
        have eq : (a q).paid+(fold (rest.take k) (a q).next).paid ≤ fuel ↔
            (fold (rest.take k) (a q).next).paid ≤ fuel-(a q).paid := by omega
        rw [eq,later,Nat.one_add,Nat.succ_le_succ_iff]
      · simp only [List.take_succ_cons,fold_paid_step,linear,if_neg head,Outcome.id]
        omega

/-! ## Indexed query with one descending path -/

inductive Tree (Q : Type u) (A : Type v) where
  | empty
  | leaf (row : Table Q A)
  | fork (cached : Table Q A) (left right : Tree Q A)

def Tree.rows : Tree Q A → List (Table Q A)
  | .empty => []
  | .leaf row => [row]
  | .fork _ left right => left.rows++right.rows

def Tree.cached : Tree Q A → Table Q A
  | .empty => Outcome.id
  | .leaf row => row
  | .fork cached _ _ => cached

def Tree.join (left right : Tree Q A) : Tree Q A :=
  .fork (left.cached.then right.cached) left right

inductive Tree.Valid : Tree Q A → Prop where
  | empty : Valid .empty
  | leaf {row : Table Q A} : ByteRow row → Valid (.leaf row)
  | fork {left right : Tree Q A} : Valid left → Valid right → Valid (left.join right)

theorem Tree.cached_exact {tree : Tree Q A} (valid : tree.Valid) (q : Q) :
    tree.cached q = fold tree.rows q := by
  induction valid generalizing q with
  | empty => rfl
  | leaf =>
    change _ = (_ : Outcome Q A).follow (Outcome.id _)
    rw [Outcome.id_right]
    rfl
  | @fork left right vl vr ihl ihr =>
    change (left.cached q).follow (right.cached (left.cached q).next) = fold (left.rows++right.rows) q
    rw [ihl,ihr,fold_append]

theorem Tree.rows_valid {tree : Tree Q A} (valid : tree.Valid) :
    ∀ row ∈ tree.rows, ByteRow row := by
  induction valid with
  | empty => simp [Tree.rows]
  | @leaf leaf one =>
    intro row mem
    have eq : row = leaf := by simpa [Tree.rows] using mem
    exact eq.symm ▸ one
  | fork _ _ ihl ihr =>
    intro row m
    rcases List.mem_append.mp m with left|right
    · exact ihl row left
    · exact ihr row right

/-- The second component counts visited nodes, not elapsed time.
A visited node tests its summary and, if needed, its left child's.
The complexity claim applies to the materialized tree below, not an
arbitrary use of compositional functions as node summaries. -/
def Tree.query : Tree Q A → Q → Nat → Outcome Q A × Nat
  | .empty, q, _ => (Outcome.id q,1)
  | .leaf row, q, fuel => (if (row q).paid ≤ fuel then row q else Outcome.id q,1)
  | .fork cached left right, q, fuel =>
    let all := cached q
    if all.paid ≤ fuel then (all,1)
    else
      let before := left.cached q
      if before.paid ≤ fuel then
        let result := right.query before.next (fuel-before.paid)
        (before.follow result.1,result.2+1)
      else
        let result := left.query q fuel
        (result.1,result.2+1)

theorem Tree.query_exact {tree : Tree Q A} (valid : tree.Valid) (q : Q) (fuel : Nat) :
    (tree.query q fuel).1 = linear tree.rows q fuel := by
  induction valid generalizing q fuel with
  | empty => rfl
  | @leaf row one =>
    by_cases funded : (row q).paid ≤ fuel
    · simp only [Tree.query,if_pos funded,Tree.rows,linear,Outcome.id_right]
    · simp only [Tree.query,if_neg funded,Tree.rows,linear]
  | @fork left right vl vr ihl ihr =>
    have full : (left.cached.then right.cached) q = fold (left.rows++right.rows) q :=
      Tree.cached_exact (.fork vl vr) q
    change ((Tree.fork (left.cached.then right.cached) left right).query q fuel).1 =
      linear (left.rows++right.rows) q fuel
    by_cases all : ((left.cached.then right.cached) q).paid ≤ fuel
    · have paid : (fold (left.rows++right.rows) q).paid ≤ fuel := by rw [← full]; exact all
      rw [Tree.query,if_pos all,full,linear_full paid]
    · by_cases prior : (left.cached q).paid ≤ fuel
      · have leftLaw := Tree.cached_exact vl q
        have paid : (fold left.rows q).paid ≤ fuel := leftLaw ▸ prior
        rw [Tree.query,if_neg all,if_pos prior,linear_append_funded_left paid]
        simp only [ihr,leftLaw]
      · have fail : fuel < (fold left.rows q).paid := by
          rw [Tree.cached_exact vl] at prior
          omega
        simp only [Tree.query,if_neg all,if_neg prior,linear_append_unfunded_left fail,ihl]

def Tree.height : Tree Q A → Nat
  | .empty | .leaf _ => 0
  | .fork _ left right => 1+max left.height right.height

theorem Tree.query_visits (tree : Tree Q A) (q : Q) (fuel : Nat) :
    (tree.query q fuel).2 ≤ tree.height+1 := by
  induction tree generalizing q fuel with
  | empty => exact Nat.le_refl _
  | leaf => exact Nat.le_refl _
  | fork c l r il ir =>
    by_cases all : (c q).paid ≤ fuel
    · simp [Tree.query,Tree.height,all]
    · by_cases prior : (l.cached q).paid ≤ fuel
      · simp only [Tree.query,if_neg all,if_pos prior,Tree.height]
        have side := ir (l.cached q).next (fuel-(l.cached q).paid)
        have maxBoth := Nat.le_max_right l.height r.height
        omega
      · simp only [Tree.query,if_neg all,if_neg prior,Tree.height]
        have side := il q fuel
        have maxBoth := Nat.le_max_left l.height r.height
        omega

end SodsBoundedByteStream
namespace SodsByteSliceCut

open SodsPaidPrefix
open SodsOrderedCut (affordable affordable_brackets finishBlocks finishBlocks_exact
  finishBlocks_bounded_remainder)

universe u v w p l c b
variable {S : Type u} {E : Type v} {W : Type w}

/-- The first i slices have this total length (or retired count). -/
def total (f : Nat → Nat) : Nat → Nat
  | 0 => 0
  | i+1 => total f i + f i

private theorem total_le (f : Nat → Nat) {i j : Nat} (order : i ≤ j) :
    total f i ≤ total f j := by
  induction j with
  | zero =>
    rw [show i = 0 by omega]
    exact Nat.le_refl _
  | succ j ih =>
    by_cases atEnd : i = j+1
    · simp [atEnd]
    · have prior := ih (by omega)
      simp only [total]
      omega

/-- The boundary state is concrete, not a projection. Byte authority,
actual variable instruction lengths, context, and accumulator/memory
agreement are obligations of the producer of the literal slice law. -/
structure Admission (step : S → Tick S E W) (horizon : Nat) where
  boundary : Nat → S
  length : Nat → Nat
  retirement : Nat → Nat
  positive : ∀ i, i < horizon → 0 < length i
  literal : ∀ i, i < horizon →
    run step (length i) (boundary i) =
      ⟨boundary (i+1), none, length i, retirement i, []⟩

namespace Admission
variable {step : S → Tick S E W} {horizon : Nat}

theorem strict (cert : Admission step horizon) {i j : Nat} (order : i < j)
    (inside : j ≤ horizon) : total cert.length i < total cert.length j := by
  cases j with
  | zero => omega
  | succ j =>
    have prev := total_le cert.length (show i ≤ j by omega)
    have positive := cert.positive j (by omega)
    simp only [total]
    omega

theorem completed (cert : Admission step horizon) {i : Nat} (within : i ≤ horizon) :
    run step (total cert.length i) (cert.boundary 0) =
      ⟨cert.boundary i, none, total cert.length i, total cert.retirement i, []⟩ := by
  induction i with
  | zero => exact empty_budget _ _
  | succ i ih =>
    rw [total, restart_at_paid_cut, ih (by omega)]
    simp only [continuation]
    rw [cert.literal i (by omega)]
    rfl

/-- The selected maximal funded boundary followed by literal resumption
is the original run, including its next real stop or external effect.
If another certified slice exists, the residual is strictly inside it. -/
theorem funded_resume (cert : Admission step horizon) (fuel : Nat) :
    let paid := total cert.length
    let k := affordable paid horizon fuel
    k ≤ horizon ∧ paid k ≤ fuel ∧
    (∀ q, q ≤ horizon → paid q ≤ fuel → q ≤ k) ∧
    (k < horizon → fuel-paid k < cert.length k) ∧
    run step fuel (cert.boundary 0) =
      (run step (fuel-paid k) (cert.boundary k)).before [] (paid k) (total cert.retirement k) := by
  let paid := total cert.length
  let k := affordable paid horizon fuel
  let recovered := fun i => (⟨cert.boundary i, none, paid i, total cert.retirement i, []⟩ : Cut S E W)
  have entry : paid 0 = 0 := rfl
  have brackets := affordable_brackets entry horizon fuel
  change k ≤ horizon ∧ paid k ≤ fuel ∧ (k=horizon ∨ fuel < paid (k+1)) at brackets
  refine ⟨brackets.1, brackets.2.1, ?_, ?_, ?_⟩
  · intro q within funded
    change q ≤ k
    change paid q ≤ fuel at funded
    by_cases later : k < q
    · have nEnd : k ≠ horizon := by omega
      have beyond := brackets.2.2.resolve_left nEnd
      have monotone : paid (k+1) ≤ paid q := total_le cert.length (by omega)
      omega
    · omega
  · intro next
    have rem := finishBlocks_bounded_remainder entry horizon fuel next
    change fuel-paid k < paid (k+1)-paid k at rem
    have size : paid (k+1)-paid k = cert.length k := by simp [paid,total]
    exact size ▸ rem
  · have h := finishBlocks_exact entry recovered horizon fuel (cert.boundary 0)
        (fun i within _ => (cert.completed within).symm)
    exact h.symm

/-! ### Two consecutive read stages

A pair is selected as a unit only after separately certifying, in order,
the slice before the second read and the slice starting at that read.
Their split is the actual interpreter state, not a prediction from the
two byte values. A first uncertain pair is outside the certified horizon.
-/

/-- Reuse the same byte-cut machinery with a pair as one logical row.
Both stages must already be quiet; no assumption about the whole pair
or priority of an unattempted read is needed. -/
def paired {pairs : Nat} (flat : Admission step (2*pairs)) : Admission step pairs where
  boundary i := flat.boundary (2*i)
  length i := flat.length (2*i)+flat.length (2*i+1)
  retirement i := flat.retirement (2*i)+flat.retirement (2*i+1)
  positive := by
    intro i inside
    have first := flat.positive (i := 2*i) (by omega)
    omega
  literal := by
    intro i inside
    have first := flat.literal (2*i) (by omega)
    have second := flat.literal (2*i+1) (by omega)
    rw [show 2*(i+1) = 2*i+1+1 by omega, restart_at_paid_cut, first]
    simp only [continuation]
    rw [second]
    rfl

/-- After a funded prefix and an independently witnessed first stage,
continue from its concrete landed state. The second stage need not be
admitted: with no fuel it is not attempted, and a later funded fault or
effect retains the ordinary interpreter's exact receipt. -/
theorem resume_after_left (cert : Admission step horizon)
    {i leftPaid leftRetired : Nat} {middle : S} (inside : i ≤ horizon)
    (left : run step leftPaid (cert.boundary i) =
      ⟨middle, none, leftPaid, leftRetired, []⟩) (remaining : Nat) :
    let paid := total cert.length i + leftPaid
    let retired := total cert.retirement i + leftRetired
    run step (paid+remaining) (cert.boundary 0) =
      (run step remaining middle).before [] paid retired := by
  dsimp only
  rw [restart_at_paid_cut, restart_at_paid_cut, cert.completed inside]
  simp only [continuation]
  rw [left]
  rfl

/-- A budget that funds a pair's first stage but not the rest selects
exactly the preceding whole pairs. Execute the residual grant from the
actual between-read state, not by debiting or replaying the whole pair. -/
theorem paired_funded_between {pairs : Nat} (flat : Admission step (2*pairs))
    {i remaining : Nat} (inside : i < pairs)
    (restShort : remaining < flat.length (2*i+1)) :
    let cert := flat.paired
    let paid := total cert.length i + flat.length (2*i)
    let retired := total cert.retirement i + flat.retirement (2*i)
    affordable (total cert.length) pairs (paid+remaining) = i ∧
    run step (paid+remaining) (cert.boundary 0) =
      (run step remaining (flat.boundary (2*i+1))).before [] paid retired := by
  let cert := flat.paired
  let paid := total cert.length i + flat.length (2*i)
  let fuel := paid + remaining
  let k := affordable (total cert.length) pairs fuel
  change k = i ∧ _
  have result := cert.funded_resume fuel
  change k ≤ pairs ∧ total cert.length k ≤ fuel ∧
    (∀ j, j ≤ pairs → total cert.length j ≤ fuel → j ≤ k) ∧ _ at result
  have enough : total cert.length i ≤ fuel := by
    dsimp only [fuel,paid]
    omega
  have short : fuel < total cert.length (i+1) := by
    change (total cert.length i + flat.length (2*i))+remaining <
      total cert.length i + (flat.length (2*i)+flat.length (2*i+1))
    omega
  have before : i ≤ k := result.2.2.1 i (Nat.le_of_lt inside) enough
  have after : k ≤ i := by
    by_cases past : i < k
    · have next := total_le cert.length (show i+1 ≤ k by omega)
      have funded := result.2.1
      omega
    · omega
  exact ⟨Nat.le_antisymm after before,
    cert.resume_after_left (Nat.le_of_lt inside) (flat.literal (2*i) (by omega)) remaining⟩

end Admission

/-- A fully replayed selected slice may come from a certified shadow only
when the projection covers the actual byte cursor, accumulator/memory
context, and every flag read before its first establishing write.
The published boundary and debit are still those of literal execution. -/
theorem literal_of_replay
    {P : Type p} {Location : Type l} {Context : Type c} {Bit : Type b}
    {view : SodsProjectedReplay.View S P Location Context Bit}
    {step : S → Tick S E W} {entry shadow finish : S} {length : Nat}
    (cert : SodsProjectedReplay.Replay view step entry length)
    (same : view.sameCore entry shadow) (endpoint : cert.path length = finish) :
    run step length shadow = ⟨finish, none, length, length, []⟩ := by
  rw [cert.sealed same, cert.reference, endpoint]
  rfl

end SodsByteSliceCut

namespace SodsBoundedByteStream

open Lean.Grind
universe u v s e w
variable {Q : Type u} {A : Type v} [AddCommMonoid A]

/-- Static sample index is not the execution rank of a byte's internal
instructions. The variable debit comes from the row at that boundary. -/
def runPrefix (rows : List (Table Q A)) (q : Q) (n : Nat) : Outcome Q A :=
  fold (rows.take n) q

def byteAt (rows : List (Table Q A)) (i : Nat) : Table Q A :=
  rows.getD i Outcome.id

omit [AddCommMonoid A] in
private theorem take_next (rows : List (Table Q A)) (i : Nat) :
    rows.take (i+1) = rows.take i ++ rows[i]?.toList := by
  induction rows generalizing i with
  | nil => simp
  | cons row rest ih =>
    cases i with
    | zero => rfl
    | succ i =>
      simp only [List.take_succ_cons,List.getElem?_cons_succ,List.cons_append,ih]

theorem prefix_next (rows : List (Table Q A)) (q : Q) (i : Nat) :
    runPrefix rows q (i+1) =
      (runPrefix rows q i).follow (byteAt rows i (runPrefix rows q i).next) := by
  unfold runPrefix
  rw [take_next,fold_append]
  cases lookup : rows[i]? with
  | none => simp [lookup,List.getD,byteAt,fold,Outcome.id]
  | some row => simp [lookup,List.getD,byteAt,fold,Outcome.id_right]

theorem prefix_paid_matches {rows : List (Table Q A)} {q : Q} {length : Nat → Nat} {n : Nat}
    (lane : ∀ i, i < rows.length → length i = (byteAt rows i (runPrefix rows q i).next).paid)
    (inside : n ≤ rows.length) :
    (runPrefix rows q n).paid = SodsByteSliceCut.total length n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    rw [prefix_next,SodsByteSliceCut.total]
    change (runPrefix rows q n).paid+(byteAt rows n (runPrefix rows q n).next).paid = _
    rw [ih (by omega),← lane n (by omega)]

/-- A checked byte tree chooses the same concrete boundary as the
literal paid interpreter. `lane` supplies per-byte debit from actual
slice certification; `restoreBoundary` is the concrete recovery
obligation, not inferred from equating register accumulators alone. -/
theorem Tree.query_restarts {S : Type s} {E : Type e} {W : Type w}
    {step : S → SodsPaidPrefix.Tick S E W} {tree : Tree Q A} (valid : tree.Valid)
    (cert : SodsByteSliceCut.Admission step tree.rows.length) (q : Q) (fuel : Nat)
    (lane : ∀ i, i < tree.rows.length →
      cert.length i = (byteAt tree.rows i (runPrefix tree.rows q i).next).paid)
    (restore : Outcome Q A → S)
    (restoreBoundary : ∀ i, i ≤ tree.rows.length → restore (runPrefix tree.rows q i) = cert.boundary i) :
    let out := (tree.query q fuel).1
    out.paid ≤ fuel ∧
    (out.consumed < tree.rows.length → fuel-out.paid < cert.length out.consumed) ∧
    SodsPaidPrefix.run step fuel (cert.boundary 0) =
      (SodsPaidPrefix.run step (fuel-out.paid) (restore out)).before []
        out.paid (SodsByteSliceCut.total cert.retirement out.consumed) := by
  let out := (tree.query q fuel).1
  let paid := SodsByteSliceCut.total cert.length
  let rank := SodsOrderedCut.affordable paid tree.rows.length fuel
  have law := Tree.query_exact valid q fuel
  have outExact : out = linear tree.rows q fuel := law
  have rowsOK := Tree.rows_valid valid
  have ⟨inside,repr⟩ : out.consumed ≤ tree.rows.length ∧ out=runPrefix tree.rows q out.consumed := by
    rw [outExact]
    exact linear_rank_and_value rowsOK
  have lower : out.paid ≤ fuel := by
    rw [outExact]
    exact linear_paid_le _ _ _
  have sameDebit : out.paid = paid out.consumed := by
    conv => lhs; rw [repr]
    exact prefix_paid_matches lane inside
  have finished := cert.funded_resume fuel
  change rank ≤ tree.rows.length ∧ paid rank ≤ fuel ∧
    (∀ j, j ≤ tree.rows.length → paid j ≤ fuel → j ≤ rank) ∧
    (rank < tree.rows.length → fuel-paid rank < cert.length rank) ∧
    SodsPaidPrefix.run step fuel (cert.boundary 0) =
      (SodsPaidPrefix.run step (fuel-paid rank) (cert.boundary rank)).before []
        (paid rank) (SodsByteSliceCut.total cert.retirement rank) at finished
  have outLe : out.consumed ≤ rank := finished.2.2.1 _ inside (sameDebit ▸ lower)
  have rankLe : rank ≤ out.consumed := by
    rw [outExact]
    apply (funded_iff_at_most_linear rowsOK finished.1).mp
    change (runPrefix tree.rows q rank).paid ≤ fuel
    rw [prefix_paid_matches lane finished.1]
    exact finished.2.1
  have outRank : out.consumed = rank := Nat.le_antisymm outLe rankLe
  have outPaid : out.paid = paid rank := outRank ▸ sameDebit
  have outRestore : restore out = cert.boundary rank := by
    calc
      restore out = restore (runPrefix tree.rows q out.consumed) := congrArg restore repr
      _ = cert.boundary out.consumed := restoreBoundary _ inside
      _ = cert.boundary rank := congrArg cert.boundary outRank
  change out.paid ≤ fuel ∧
    (out.consumed < tree.rows.length → fuel-out.paid < cert.length out.consumed) ∧ _
  rw [outPaid,outRank,outRestore]
  exact ⟨finished.2.1,finished.2.2.2.1,finished.2.2.2.2⟩


/-! ## Executable balanced construction and materialized entries -/

/-- All positions before an exclusive bound supply a row. A missing
byte in that prefix is not a list hole: end the authorized prefix there.
Padding after the bound is absent data, not a fake byte or a tick. -/
def Tree.build (row : Nat → Table Q A) (bound : Nat) : Nat → Nat → Tree Q A
  | 0, start => if start < bound then .leaf (row start) else .empty
  | depth+1, start =>
    (Tree.build row bound depth start).join (Tree.build row bound depth (start+2^depth))

theorem Tree.build_height (row : Nat → Table Q A) (bound depth start : Nat) :
    (Tree.build row bound depth start).height = depth := by
  induction depth generalizing start with
  | zero => by_cases h : start < bound <;> simp [Tree.build,Tree.height,h]
  | succ depth ih =>
    simp [Tree.build,Tree.join,Tree.height,ih,Nat.add_comm]

theorem Tree.build_rows (row : Nat → Table Q A) (bound depth start : Nat) :
    (Tree.build row bound depth start).rows =
      (List.range' start (2^depth)).filterMap (fun i => if i < bound then some (row i) else none) := by
  induction depth generalizing start with
  | zero => by_cases h : start < bound <;> simp [Tree.build,Tree.rows,h,List.range']
  | succ depth ih =>
    simp only [Tree.build,Tree.join,Tree.rows,ih]
    rw [← List.filterMap_append,List.range'_append_1,Nat.pow_succ,Nat.mul_two]

omit [AddCommMonoid A] in
private theorem bounded_rows_count (row : Nat → Table Q A) (bound start n : Nat) :
    ((List.range' start n).filterMap (fun i => if i < bound then some (row i) else none)).length =
      min n (bound-start) := by
  induction n generalizing start with
  | zero => simp
  | succ n ih =>
    by_cases h : start < bound
    · simp [List.range',h,ih,Nat.min_def]
      split <;> split <;> omega
    · simp [List.range',h,ih,Nat.min_def]
      split <;> split <;> omega

theorem Tree.build_count (row : Nat → Table Q A) (bound depth start : Nat) :
    (Tree.build row bound depth start).rows.length = min (2^depth) (bound-start) := by
  rw [Tree.build_rows,bounded_rows_count]

theorem Tree.build_valid (row : Nat → Table Q A) (bound : Nat)
    (each : ∀ i, i < bound → ByteRow (row i)) (depth start : Nat) :
    (Tree.build row bound depth start).Valid := by
  induction depth generalizing start with
  | zero =>
    by_cases h : start < bound
    · simpa [Tree.build,h] using (Valid.leaf (each start h))
    · simpa [Tree.build,h] using (Valid.empty : (Tree.empty : Tree Q A).Valid)
  | succ depth ih =>
    exact .fork (ih start) (ih (start+2^depth))

/-- Build a real random-access table, not a delayed tree computation.
The vector is constructed once before returning its lookup closure. -/
def Table.materialize {controls : Nat} (t : Table (Fin controls) A) :
    Table (Fin controls) A :=
  let entries := Vector.ofFn t
  fun q => entries.get q

omit [AddCommMonoid A] in
theorem Table.materialize_eq {controls : Nat} (t : Table (Fin controls) A) :
    t.materialize = t := by
  funext q
  simp [Table.materialize,Vector.get]

/-- Children are materialized before their parent. Each new control
entry combines only two child lookups and a fixed-size outcome. Thus
for a depth whose padding is at most a constant factor of the buffer,
formation uses linear bytes times the control count in table
operations, plus the actual row evaluation. With `b` bits in each
outcome (including action, paid rank and control index), materialized
storage is `O(bytes * controls * b)` bits, excluding input and authority.
One never treats a large control set or arbitrary action as constant. -/
def Tree.materialize {controls : Nat} :
    Tree (Fin controls) A → Tree (Fin controls) A
  | .empty => .empty
  | .leaf row => .leaf row.materialize
  | .fork _ left right =>
    let l := left.materialize
    let r := right.materialize
    .fork (l.cached.then r.cached).materialize l r

theorem Tree.materialize_eq {controls : Nat} {tree : Tree (Fin controls) A}
    (valid : tree.Valid) : tree.materialize = tree := by
  induction valid with
  | empty => rfl
  | leaf one => simp [Tree.materialize,Table.materialize_eq]
  | fork _ _ ihl ihr =>
    simp [Tree.join,Tree.materialize,ihl,ihr,Table.materialize_eq]


/-- Derive concrete recovery from a compositional action, an initial
boundary, and the certified single-byte actions. This replaces a
whole-prefix restoration assumption by a local refinement obligation.
The action includes every component of the recovered state. -/
theorem prefix_restore_from_actions {S : Type s} {E : Type e} {W : Type w}
    {step : S → SodsPaidPrefix.Tick S E W} {rows : List (Table Q A)}
    (cert : SodsByteSliceCut.Admission step rows.length) (q : Q)
    (act : S → Outcome Q A → S)
    (initial : act (cert.boundary 0) (Outcome.id q) = cert.boundary 0)
    (compose : ∀ state first last, act state (first.follow last) = act (act state first) last)
    (perByte : ∀ i, i < rows.length →
      act (cert.boundary i) (byteAt rows i (runPrefix rows q i).next) = cert.boundary (i+1)) :
    ∀ i, i ≤ rows.length → act (cert.boundary 0) (runPrefix rows q i) = cert.boundary i := by
  intro i
  induction i with
  | zero => intro _; exact initial
  | succ i ih =>
    intro inside
    rw [prefix_next,compose,ih (by omega),perByte _ (by omega)]

/-- The executable finite-control index can be used directly by the
paid interpreter when the local debit and action refine actual slices. -/
theorem Tree.materialized_query_restarts {controls : Nat} {S : Type s} {E : Type e} {W : Type w}
    {step : S → SodsPaidPrefix.Tick S E W} {tree : Tree (Fin controls) A} (valid : tree.Valid)
    (cert : SodsByteSliceCut.Admission step tree.rows.length) (q : Fin controls) (fuel : Nat)
    (lane : ∀ i, i < tree.rows.length →
      cert.length i = (byteAt tree.rows i (runPrefix tree.rows q i).next).paid)
    (act : S → Outcome (Fin controls) A → S)
    (initial : act (cert.boundary 0) (Outcome.id q) = cert.boundary 0)
    (compose : ∀ state first last, act state (first.follow last) = act (act state first) last)
    (perByte : ∀ i, i < tree.rows.length →
      act (cert.boundary i) (byteAt tree.rows i (runPrefix tree.rows q i).next) = cert.boundary (i+1)) :
    let out := (tree.materialize.query q fuel).1
    out.paid ≤ fuel ∧
    (out.consumed < tree.rows.length → fuel-out.paid < cert.length out.consumed) ∧
    SodsPaidPrefix.run step fuel (cert.boundary 0) =
      (SodsPaidPrefix.run step (fuel-out.paid) (act (cert.boundary 0) out)).before []
        out.paid (SodsByteSliceCut.total cert.retirement out.consumed) := by
  rw [Tree.materialize_eq valid]
  exact Tree.query_restarts valid cert q fuel lane (act (cert.boundary 0))
    (prefix_restore_from_actions cert q act initial compose perByte)

/-- For a valid finite-control index, exact cut selection takes at most
one root-to-leaf path (at most `depth+1` nodes). It uses at most two
vector lookups and one outcome combination per visited node. This
query bound does not include the explicitly materialized build. -/
theorem Tree.indexed_query {controls : Nat}
    (row : Nat → Table (Fin controls) A) (bound : Nat)
    (each : ∀ i, i < bound → ByteRow (row i))
    (depth start : Nat) (q : Fin controls) (fuel : Nat) :
    let indexed := (Tree.build row bound depth start).materialize
    (indexed.query q fuel).1 =
      linear ((List.range' start (2^depth)).filterMap
        (fun i => if i < bound then some (row i) else none)) q fuel ∧
    (indexed.query q fuel).2 ≤ depth+1 := by
  dsimp only
  have valid := Tree.build_valid row bound each depth start
  rw [Tree.materialize_eq valid]
  have exactQuery := Tree.query_exact valid q fuel
  have visits := Tree.query_visits (Tree.build row bound depth start) q fuel
  rw [Tree.build_rows] at exactQuery
  rw [Tree.build_height] at visits
  exact ⟨exactQuery,visits⟩

/-! ## A hand-checkable index

Read `0,9,space,1` (ASCII 48, 57, 32, 49). Start outside a run;
a byte costs 7 when it opens a run, 6 when it continues a run,
and 4 when it is outside. Count run openings. A budget of 16
therefore funds `[7,6]` for digits, but `[4,4,7]` for separators.
These are model debit values, not a timing or native ISA instruction
measurement. Both classifiers use the same executable tree and cut. -/
section Examples

private def digit (byte : Nat) : Bool :=
  decide (48 ≤ byte ∧ byte ≤ 57)

private def separator (byte : Nat) : Bool :=
  decide (byte = 10 ∨ byte = 32)

private def classifierRow (test : Nat → Bool) (byte : Nat) : Table (Fin 2) Nat :=
  fun before =>
    let active := test byte
    let opened := active && before.val == 0
    ⟨if active then 1 else 0, if opened then 1 else 0,
      if opened then 7 else if active then 6 else 4, 1⟩

private theorem classifier_byte (test : Nat → Bool) (byte : Nat) :
    ByteRow (classifierRow test byte) := by
  intro q
  cases h : test byte <;> simp [classifierRow,h] <;> split <;> decide

private def sample (test : Nat → Bool) (fuel : Nat) : Outcome (Fin 2) Nat :=
  let bytes : Array Nat := #[48,57,32,49]
  let tree := Tree.build (fun i => classifierRow test bytes[i]!) bytes.size 2 0
  (tree.materialize.query 0 fuel).1

example : (sample digit 16).consumed = 2 ∧ (sample digit 16).paid = 13 ∧
    (sample digit 16).delta = 1 := by decide

example : (sample separator 16).consumed = 3 ∧ (sample separator 16).paid = 15 ∧
    (sample separator 16).delta = 1 := by decide

example : (sample digit 0).paid = 0 ∧ (sample digit 0).consumed = 0 := by decide

end Examples

#print axioms Tree.build_count
#print axioms Tree.indexed_query
#print axioms Tree.materialized_query_restarts

#print axioms Tree.query_exact
#print axioms Tree.query_visits
#print axioms Tree.query_restarts
end SodsBoundedByteStream
