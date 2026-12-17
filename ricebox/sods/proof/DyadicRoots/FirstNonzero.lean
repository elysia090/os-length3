import Init

open Lean.Grind

/-! # First nonzero, using only rows that enlarge the prior span.
The converse is expressly conditional on a certified separating state;
the scalar diagonal witness is checked, but the construction of a diagonal
form for an arbitrary module is not part of this proof. The cardinality
chain bound uses the supplied size bound for the final module. Membership
search (for example Howell reduction), x86 trace extraction, runtime effect
semantics, and measured implementation costs are outside this proof.
-/
namespace NonzeroPrefixLadder
universe u v z

structure RowEval (Row : Type u) (State : Type v) (Val : Type z)
    [IntModule Row] [IntModule Val] where
  eval : Row → State → Val
  zero : ∀ s, eval 0 s = 0
  add : ∀ x y s, eval (x+y) s = eval x s + eval y s
  scale : ∀ (a : Int) x s, eval (a • x) s = a • eval x s

def linearCombination [IntModule Row] : List (Int × Row) → Row
  | [] => 0
  | (a,x)::rest => a • x + linearCombination rest

def InSpan [IntModule Row] (gs : List Row) (x : Row) : Prop :=
  ∃ terms : List (Int × Row), x = linearCombination terms ∧
    ∀ term ∈ terms, term.2 ∈ gs

private theorem combination_zero [IntModule Row] [IntModule Val]
    (e : RowEval Row S Val) (s : S) (gs : List Row)
    (quiet : ∀ g ∈ gs, e.eval g s = 0) (terms : List (Int × Row))
    (each : ∀ term ∈ terms, term.2 ∈ gs) :
    e.eval (linearCombination terms) s = 0 := by
  induction terms with
  | nil => exact e.zero s
  | cons term rest ih =>
    obtain ⟨a,x⟩ := term
    rw [linearCombination,e.add,e.scale,quiet x (each (a,x) (List.mem_cons_self ..)),
      IntModule.zsmul_zero,ih (fun k hk => each k (List.mem_cons_of_mem _ hk)),
      AddCommMonoid.add_zero]

theorem span_can_skip [IntModule Row] [IntModule Val]
    (e : RowEval Row S Val) {gs : List Row} {x : Row} (linear : InSpan gs x) (s : S)
    (quiet : ∀ g ∈ gs, e.eval g s = 0) : e.eval x s = 0 := by
  obtain ⟨terms,eq,usingRows⟩ := linear
  rw [eq]
  exact combination_zero e s gs quiet terms usingRows

/-- A finite dual-pairing/separation contract. It is not supplied
    for an arbitrary restriction on legal initial states. -/
def Separates [IntModule Row] [IntModule Val]
    (e : RowEval Row S Val) (gs : List Row) (x : Row) : Prop :=
  ¬ InSpan gs x → ∃ s : S, (∀ g ∈ gs, e.eval g s = 0) ∧ e.eval x s ≠ 0

theorem iff_skip_with_certified_separation [IntModule Row] [IntModule Val]
    (e : RowEval Row S Val) {gs : List Row} {x : Row} (separation : Separates e gs x) :
    InSpan gs x ↔ ∀ s : S, (∀ g ∈ gs, e.eval g s = 0) → e.eval x s = 0 := by
  classical
  refine ⟨fun yes => span_can_skip e yes,?_⟩
  intro safe
  by_cases mem : InSpan gs x
  · exact mem
  · obtain ⟨s,quiet,bad⟩ := separation mem
    exact (bad (safe s quiet)).elim

structure Event (Row : Type u) where
  key : Nat
  row : Row

def firstHit (hits : Row → Bool) : List (Event Row) → Option Nat
  | [] => none
  | g::gs => if hits g.row then some g.key else firstHit hits gs

def keepLadder (alreadySpanned : List Row → Row → Bool) (prior : List Row) :
    List (Event Row) → List (Event Row)
  | [] => []
  | g::gs =>
    if alreadySpanned prior g.row then keepLadder alreadySpanned prior gs
    else g :: keepLadder alreadySpanned (g.row::prior) gs

theorem ladder_keeps_first_nonzero [IntModule Row] [IntModule Val] [DecidableEq Val]
    (e : RowEval Row S Val) (covered : List Row → Row → Bool)
    (sound : ∀ p x, covered p x = true → InSpan p x)
    (s : S) (events : List (Event Row)) (prior : List Row)
    (quiet : ∀ g ∈ prior, e.eval g s = 0) :
    firstHit (fun a => !decide (e.eval a s = 0)) (keepLadder covered prior events) =
      firstHit (fun a => !decide (e.eval a s = 0)) events := by
  induction events generalizing prior with
  | nil => rfl
  | cons g gs ih =>
    by_cases dependent : covered prior g.row = true
    · have gone : e.eval g.row s = 0 := span_can_skip e (sound prior g.row dependent) s quiet
      simp [keepLadder,dependent,firstHit,gone]
      exact ih prior quiet
    · by_cases live : e.eval g.row s = 0
      · have still : ∀ x ∈ g.row :: prior, e.eval x s = 0 := by
          intro x inList
          rcases List.mem_cons.mp inList with here | later
          · subst x; exact live
          · exact quiet x later
        simp [keepLadder,dependent,firstHit,live]
        exact ih (g.row::prior) still
      · simp [keepLadder,dependent,firstHit,live]

def firstUnder (hits : Row → Bool) (B : Nat) : List (Event Row) → Option Nat
  | [] => none
  | g::gs => if g.key < B then
      if hits g.row then some g.key else firstUnder hits B gs
    else none

def clip (B : Nat) : Option Nat → Option Nat
  | none => none
  | some k => if k < B then some k else none

private theorem hit_has_origin (hits : Row → Bool) (events : List (Event Row)) (k : Nat)
    (found : firstHit hits events = some k) : ∃ g ∈ events, g.key = k := by
  induction events with
  | nil => simp [firstHit] at found
  | cons g gs ih =>
    simp only [firstHit] at found
    split at found
    · exact ⟨g,List.mem_cons_self ..,Option.some.inj found⟩
    · obtain ⟨a,inTail,e⟩ := ih found
      exact ⟨a,List.mem_cons_of_mem _ inTail,e⟩

theorem clip_first_hit (hits : Row → Bool) (B : Nat) (events : List (Event Row))
    (ordered : events.Pairwise (fun x y => x.key ≤ y.key)) :
    firstUnder hits B events = clip B (firstHit hits events) := by
  induction events with
  | nil => rfl
  | cons g gs ih =>
    have consequent := List.pairwise_cons.mp ordered
    by_cases openCut : g.key < B
    · simp only [firstUnder,if_pos openCut,firstHit]
      split
      · simp [clip,openCut]
      · exact ih consequent.2
    · simp only [firstUnder,if_neg openCut,firstHit]
      split
      · simp [clip,openCut]
      · cases later : firstHit hits gs with
        | none => rfl
        | some k =>
          obtain ⟨a,inTail,eq⟩ := hit_has_origin hits gs k later
          have no : ¬ k < B := by have rel := consequent.1 a inTail; omega
          simp [clip,no]

theorem ladder_is_an_ordered_sublist (covered : List Row → Row → Bool)
    (prior : List Row) (events : List (Event Row)) :
    (keepLadder covered prior events).Sublist events := by
  induction events generalizing prior with
  | nil => exact List.Sublist.refl _
  | cons g gs ih =>
    unfold keepLadder
    split
    · exact List.Sublist.cons g (ih prior)
    · exact List.Sublist.cons₂ g (ih (g.row::prior))

theorem budgeted_ladder_is_exact [IntModule Row] [IntModule Val] [DecidableEq Val]
    (e : RowEval Row S Val) (covered : List Row → Row → Bool)
    (sound : ∀ p x, covered p x = true → InSpan p x) (s : S)
    (events : List (Event Row)) (prior : List Row) (B : Nat)
    (ordered : events.Pairwise (fun x y => x.key ≤ y.key))
    (quiet : ∀ g ∈ prior, e.eval g s = 0) :
    let hits := fun a => !decide (e.eval a s = 0)
    firstUnder hits B (keepLadder covered prior events) = firstUnder hits B events := by
  dsimp only
  have orderKept := List.Pairwise.sublist (ladder_is_an_ordered_sublist covered prior events) ordered
  rw [clip_first_hit _ B _ orderKept,clip_first_hit _ B events ordered,
    ladder_keeps_first_nonzero e covered sound s events prior quiet]

/-- For one diagonal coordinate 2^a R inside R=Z/(2^w), multiplication
    by 2^(w-a) kills exactly that coordinate ideal. This is the witness
    direction once a certified diagonalization/basis has been supplied. -/
theorem diagonal_test_exact (w a x : Nat) (inside : a ≤ w) :
    2^w ∣ x * 2^(w-a) ↔ 2^a ∣ x := by
  rw [show w=a+(w-a) by omega]
  -- Keep the right factor w-a fixed before cancellation.
  have restore : a + (w-a) - a = w-a := by omega
  rw [restore,Nat.pow_add]
  exact Nat.mul_dvd_mul_iff_right (Nat.two_pow_pos _)

private theorem subset_len [DecidableEq Row] (as bs : List Row) (nod : as.Nodup)
    (subset : ∀ x ∈ as, x ∈ bs) : as.length ≤ bs.length := by
  induction as generalizing bs with
  | nil => simp
  | cons a as ih =>
    have here := subset a (List.mem_cons_self ..)
    have tail := List.nodup_cons.mp nod
    have subErase : ∀ x ∈ as, x ∈ bs.erase a := by
      intro x inTail
      have ne : x ≠ a := by
        intro same; subst x; exact tail.1 inTail
      exact (List.mem_erase_of_ne ne).mpr (subset x (List.mem_cons_of_mem _ inTail))
    have shorter := ih (bs.erase a) tail.2 subErase
    rw [List.length_erase_of_mem here] at shorter
    have nonempty := List.length_pos_of_mem here
    simp only [List.length_cons]
    omega

/-- A row outside an additive subgroup contributes a disjoint coset.
    This compares actual finite lists of rows, not an assumed multiset
    cardinality. Enumeration is only for the proof, never a search plan. -/
theorem fresh_row_at_least_doubles [AddCommGroup Row] (old enlarged : List Row) (fresh : Row)
    (nod : old.Nodup) (notOld : fresh ∉ old)
    (subgroup : ∀ a ∈ old, ∀ b ∈ old, a-b ∈ old)
    (embed : ∀ x ∈ old, x ∈ enlarged)
    (added : ∀ x ∈ old, fresh+x ∈ enlarged) :
    2 * old.length ≤ enlarged.length := by
  classical
  let shift := old.map (fun x => fresh+x)
  have uniqueShift : shift.Nodup := by
    apply List.pairwise_map.mpr
    apply List.Pairwise.imp _ nod
    intro a b ne eq
    apply ne
    have simple := congrArg (fun y => y-fresh) eq
    change fresh+a-fresh=fresh+b-fresh at simple
    rw [AddCommMonoid.add_comm fresh a,AddCommMonoid.add_comm fresh b,
      AddCommGroup.add_sub_cancel,AddCommGroup.add_sub_cancel] at simple
    exact simple
  have disjoint : ∀ a ∈ old, ∀ b ∈ shift, a ≠ b := by
    intro a aOld b bShift eq
    obtain ⟨c,cOld,beq⟩ := List.mem_map.mp bShift
    have sub := subgroup a aOld c cOld
    have equals : a-c = fresh := by rw [eq,←beq,AddCommGroup.add_sub_cancel]
    exact notOld (equals ▸ sub)
  have unionUnique : (old ++ shift).Nodup :=
    List.nodup_append.mpr ⟨nod,uniqueShift,disjoint⟩
  have size := subset_len (old ++ shift) enlarged unionUnique (by
    intro x inUnion
    rcases List.mem_append.mp inUnion with inOld | inNew
    · exact embed x inOld
    · obtain ⟨c,cOld,rfl⟩ := List.mem_map.mp inNew
      exact added c cOld)
  simp only [List.length_append,shift,List.length_map] at size
  omega

/-- A module generated by r words of width w has at most 2^(w*r)
    values; the supplied final bound makes the growth conclusion explicit. -/
theorem at_most_word_width_times_rank (size : Nat → Nat) (k w r : Nat)
    (nonempty : 1 ≤ size 0) (grows : ∀ i, i<k → 2*size i ≤ size (i+1))
    (finiteBound : size k ≤ 2^(w*r)) : k ≤ w*r := by
  have expGrowth : ∀ i, i≤k → 2^i ≤ size i := by
    intro i
    induction i with
    | zero => exact fun _ => nonempty
    | succ i ih =>
      intro upto
      rw [Nat.pow_succ,Nat.mul_comm]
      exact Nat.le_trans (Nat.mul_le_mul_left 2 (ih (by omega))) (grows i (by omega))
  exact (Nat.pow_le_pow_iff_right (by decide : 1 < 2)).mp
    (Nat.le_trans (expGrowth k (Nat.le_refl _)) finiteBound)

#print axioms NonzeroPrefixLadder.span_can_skip
#print axioms NonzeroPrefixLadder.iff_skip_with_certified_separation
#print axioms NonzeroPrefixLadder.ladder_keeps_first_nonzero
#print axioms NonzeroPrefixLadder.clip_first_hit
#print axioms NonzeroPrefixLadder.diagonal_test_exact
#print axioms NonzeroPrefixLadder.fresh_row_at_least_doubles
#print axioms NonzeroPrefixLadder.at_most_word_width_times_rank
#print axioms NonzeroPrefixLadder.budgeted_ladder_is_exact
end NonzeroPrefixLadder


/-! ## Blocked exact first-nonzero observation search

Queries use only one child per level. Summaries are supplied with exact
span certificates on both sides, not guessed from a value at one entry.
A node's span test is pure arithmetic, never an actual guest effect.
-/
namespace BlockedNonzero
open Lean.Grind
open NonzeroPrefixLadder
universe u v z

inductive Tree (Row : Type u) where
  | leaf (rows : List (Event Row))
  | node (basisLeft : List Row) (left right : Tree Row)

def Tree.events : Tree Row → List (Event Row)
  | .leaf rows => rows
  | .node _ l r => l.events ++ r.events

def Tree.height : Tree Row → Nat
  | .leaf _ => 0
  | .node _ l r => 1 + max l.height r.height

def Tree.leafCount : Tree Row → Nat
  | .leaf _ => 1
  | .node _ l r => l.leafCount + r.leafCount

def Tree.innerCount : Tree Row → Nat
  | .leaf _ => 0
  | .node _ l r => 1 + l.innerCount + r.innerCount

def Tree.summaryRows : Tree Row → Nat
  | .leaf _ => 0
  | .node b l r => b.length + l.summaryRows + r.summaryRows

def countScan (hits : Row → Bool) : List (Event Row) → Option Nat × Nat
  | [] => (none,0)
  | row :: rest =>
    if hits row.row then (some row.key,1)
    else let tail := countScan hits rest; (tail.1,1+tail.2)

def countQuiet (hits : Row → Bool) : List Row → Bool × Nat
  | [] => (true,0)
  | row :: rest =>
    if hits row then (false,1)
    else let tail := countQuiet hits rest; (tail.1,1+tail.2)

theorem scan_answer (hits : Row → Bool) (events : List (Event Row)) :
    (countScan hits events).1 = firstHit hits events := by
  induction events with
  | nil => rfl
  | cons row rest ih =>
    simp only [countScan,firstHit]
    split
    · rfl
    · exact ih

theorem scan_tests (hits : Row → Bool) (events : List (Event Row)) :
    (countScan hits events).2 ≤ events.length := by
  induction events with
  | nil => exact Nat.le_refl _
  | cons row rest ih =>
    simp only [countScan,List.length_cons]
    split
    · change 1 ≤ rest.length+1; omega
    · change 1+(countScan hits rest).2 ≤ rest.length+1; omega

theorem quiet_tests (hits : Row → Bool) (rows : List Row) :
    (countQuiet hits rows).2 ≤ rows.length := by
  induction rows with
  | nil => exact Nat.le_refl _
  | cons row rest ih =>
    simp only [countQuiet,List.length_cons]
    split
    · change 1 ≤ rest.length+1; omega
    · change 1+(countQuiet hits rest).2 ≤ rest.length+1; omega

theorem quiet_answer (hits : Row → Bool) (rows : List Row) :
    (countQuiet hits rows).1 = true ↔ ∀ row ∈ rows, hits row = false := by
  induction rows with
  | nil => simp [countQuiet]
  | cons row rest ih =>
    cases hot : hits row with
    | false => simpa [countQuiet,hot,List.forall_mem_cons] using ih
    | true => simp [countQuiet,hot]

private theorem none_iff_quiet (hits : Row → Bool) (rows : List (Event Row)) :
    firstHit hits rows = none ↔ ∀ e ∈ rows, hits e.row = false := by
  induction rows with
  | nil => simp [firstHit]
  | cons row rest ih =>
    cases hot : hits row.row with
    | false => simpa [firstHit,hot,List.forall_mem_cons] using ih
    | true => simp [firstHit,hot]

private theorem first_append (hits : Row → Bool) (a b : List (Event Row)) :
    firstHit hits (a++b) = (firstHit hits a).or (firstHit hits b) := by
  induction a with
  | nil => rfl
  | cons e es ih =>
    cases hot : hits e.row with
    | false => simpa [firstHit,hot] using ih
    | true => simp [firstHit,hot,Option.or]

structure BasisCert [IntModule Row] (events : List (Event Row)) (basis : List Row) : Prop where
  everyEvent : ∀ g ∈ events, InSpan basis g.row
  eachBasisRow : ∀ row ∈ basis, InSpan (events.map Event.row) row

inductive WellFormed [IntModule Row] (cap : Nat) : Tree Row → Prop where
  | leaf (rows : List (Event Row)) (length : rows.length ≤ cap) : WellFormed cap (.leaf rows)
  | node (basis : List Row) (l r : Tree Row)
      (length : basis.length ≤ cap) (validBasis : BasisCert l.events basis)
      (leftChild : WellFormed cap l) (rightChild : WellFormed cap r) :
      WellFormed cap (.node basis l r)

private def nonzero [IntModule Row] [IntModule Val] [DecidableEq Val]
    (obs : RowEval Row S Val) (s : S) (x : Row) : Bool :=
  !decide (obs.eval x s = 0)

private theorem nonzero_false [IntModule Row] [IntModule Val] [DecidableEq Val]
    (obs : RowEval Row S Val) (s : S) (x : Row) :
    nonzero obs s x = false ↔ obs.eval x s = 0 := by
  simp [nonzero]

theorem summary_quiet_iff_left_has_no_hit [IntModule Row] [IntModule Val] [DecidableEq Val]
    (obs : RowEval Row S Val) (s : S) {events : List (Event Row)} {basis : List Row}
    (cert : BasisCert events basis) :
    (countQuiet (nonzero obs s) basis).1 = true ↔ firstHit (nonzero obs s) events = none := by
  rw [quiet_answer,none_iff_quiet]
  constructor
  · intro quiet g gIn
    apply (nonzero_false obs s g.row).mpr
    exact span_can_skip obs (cert.everyEvent g gIn) s
      (fun x xIn => (nonzero_false obs s x).mp (quiet x xIn))
  · intro quiet x xIn
    apply (nonzero_false obs s x).mpr
    apply span_can_skip obs (cert.eachBasisRow x xIn) s
    intro row rowIn
    obtain ⟨g,gIn,represented⟩ := List.mem_map.mp rowIn
    rw [← represented]
    exact (nonzero_false obs s g.row).mp (quiet g gIn)

def query (hits : Row → Bool) : Tree Row → Option Nat × Nat
  | .leaf rows => countScan hits rows
  | .node basis l r =>
    let tested := countQuiet hits basis
    let found := if tested.1 then query hits r else query hits l
    (found.1, tested.2 + found.2)

theorem exact_first_nonzero_and_all_zero [IntModule Row] [IntModule Val] [DecidableEq Val]
    (obs : RowEval Row S Val) (s : S) {cap : Nat} {t : Tree Row}
    (checked : WellFormed cap t) :
    (query (nonzero obs s) t).1 = firstHit (nonzero obs s) t.events := by
  induction checked with
  | leaf rows within => exact scan_answer _ rows
  | node basis l r within cert left right ihL ihR =>
    simp only [query,Tree.events,first_append]
    by_cases quiet : (countQuiet (nonzero obs s) basis).1 = true
    · rw [if_pos quiet,ihR,(summary_quiet_iff_left_has_no_hit obs s cert).mp quiet]
      rfl
    · rw [if_neg quiet,ihL]
      cases known : firstHit (nonzero obs s) l.events with
      | some k => rfl
      | none => exact (quiet ((summary_quiet_iff_left_has_no_hit obs s cert).mpr known)).elim

private theorem cost_parent_le (r summary reps h H : Nat)
    (bound : summary ≤ r) (recur : reps ≤ r*(h+1)) (lower : h ≤ H) :
    summary + reps ≤ r * (1+H+1) := by
  calc
    summary+reps ≤ r+r*(h+1) := Nat.add_le_add bound recur
    _ = r*(1+h+1) := by
      simp only [Nat.mul_add,Nat.mul_one]
      omega
    _ ≤ r*(1+H+1) := Nat.mul_le_mul_left r (by omega)

theorem query_dot_tests [IntModule Row] (hits : Row → Bool) {cap : Nat} {t : Tree Row}
    (checked : WellFormed cap t) : (query hits t).2 ≤ cap*(1+t.height) := by
  induction checked with
  | leaf rows within => simpa [query,Tree.height] using Nat.le_trans (scan_tests hits rows) within
  | node basis l r within cert left right ihL ihR =>
    simp only [query,Tree.height]
    have basisCost := Nat.le_trans (quiet_tests hits basis) within
    split
    · have cost := cost_parent_le cap _ _ r.height (max l.height r.height) basisCost
        (by simpa [Nat.add_comm] using ihR) (Nat.le_max_right _ _)
      simpa [Nat.add_assoc,Nat.add_comm,Nat.add_left_comm] using cost
    · have cost := cost_parent_le cap _ _ l.height (max l.height r.height) basisCost
        (by simpa [Nat.add_comm] using ihL) (Nat.le_max_left _ _)
      simpa [Nat.add_assoc,Nat.add_comm,Nat.add_left_comm] using cost

theorem inner_plus_one_eq_leaves (t : Tree Row) : t.innerCount+1 = t.leafCount := by
  induction t with
  | leaf rows => rfl
  | node basis l r ihL ihR =>
    simp only [Tree.innerCount,Tree.leafCount]
    omega

theorem stored_summary_rows [IntModule Row] {cap : Nat} {t : Tree Row}
    (checked : WellFormed cap t) : t.summaryRows ≤ cap*t.innerCount := by
  induction checked with
  | leaf rows within => simp [Tree.innerCount,Tree.summaryRows]
  | node basis l r within cert left right ihL ihR =>
    simp only [Tree.innerCount,Tree.summaryRows,Nat.mul_add,Nat.mul_one]
    omega

/-- Full blocks except possibly a boundary block give the supplied
    packing inequality. No assumption about an unimplemented builder. -/
theorem stored_word_bound [IntModule Row] {r : Nat} {tree : Tree Row}
    (checked : WellFormed r tree) (packed : r*(tree.leafCount-1) ≤ tree.events.length) :
    (tree.events.length + tree.summaryRows)*r ≤ 2*(tree.events.length*r) := by
  have inner := inner_plus_one_eq_leaves tree
  have storage := stored_summary_rows checked
  have packedInner : r*tree.innerCount ≤ tree.events.length := by
    have exactInner : tree.leafCount-1=tree.innerCount := by omega
    simpa only [exactInner] using packed
  have words := Nat.mul_le_mul_right r (Nat.add_le_add_left (Nat.le_trans storage packedInner) tree.events.length)
  rw [← Nat.two_mul tree.events.length,Nat.mul_assoc] at words
  exact words

/-! ## From the depth meter to the two cost regimes

A row dot product is charged r coordinate operations. Scalar comparisons
and per-node control add constant factors when r>=1. Basis preparation
and effect/state reconstruction are not included in this query model.
-/
def packedBlockCount (r k : Nat) : Nat := (k-1)/r+1

def ceilBinaryHeight (blocks : Nat) : Nat :=
  if blocks ≤ 1 then 0 else (blocks-1).log2+1

theorem blocks_fit_in_chosen_height (blocks : Nat) : blocks ≤ 2^(ceilBinaryHeight blocks) := by
  unfold ceilBinaryHeight
  split
  · next short => simpa using short
  · next longer =>
    have fits : blocks-1 < 2^((blocks-1).log2+1) := Nat.lt_log2_self
    omega

theorem half_split_fits_next_height (blocks height : Nat)
    (balanced : blocks ≤ 2^(height+1)) :
    blocks/2 ≤ 2^height ∧ blocks-blocks/2 ≤ 2^height := by
  rw [Nat.pow_succ] at balanced
  have divIdentity := Nat.mod_add_div blocks 2
  have small := Nat.mod_lt blocks (by decide : 0<2)
  omega

private theorem log_two_monotone {a b : Nat} (bound : a ≤ b) : a.log2 ≤ b.log2 := by
  by_cases az : a=0
  · subst a; simp
  · have height : a < 2^(b.log2+1) := Nat.lt_of_le_of_lt bound Nat.lt_log2_self
    have small := (Nat.log2_lt az).mpr height
    omega

theorem packed_height_bound (r k : Nat) :
    ceilBinaryHeight (packedBlockCount r k) ≤ 1+(k/r).log2 := by
  unfold ceilBinaryHeight packedBlockCount
  split
  · omega
  · have quot := Nat.div_le_div_right (c := r) (show k-1 ≤ k by omega)
    have cost := log_two_monotone quot
    simp only [Nat.add_sub_cancel]
    omega

theorem canonical_block_count_gives_packing (r k : Nat) :
    r*(packedBlockCount r k-1) ≤ k := by
  simp only [packedBlockCount,Nat.add_sub_cancel]
  exact Nat.le_trans
    (Nat.mul_comm r ((k-1)/r) ▸ Nat.div_mul_le_self (k-1) r)
    (Nat.sub_le _ _)

theorem balanced_query_word_budget [IntModule Row] (hits : Row → Bool) {r : Nat}
    {t : Tree Row} (checked : WellFormed r t)
    (balanced : t.height ≤ ceilBinaryHeight (packedBlockCount r t.events.length)) :
    r*(query hits t).2 ≤ r*r*(2+(t.events.length/r).log2) := by
  have h := Nat.le_trans balanced (packed_height_bound r t.events.length)
  have h' : 1+t.height ≤ 2+(t.events.length/r).log2 := by omega
  calc
    r*(query hits t).2 ≤ r*(r*(1+t.height)) := Nat.mul_le_mul_left r (query_dot_tests hits checked)
    _ = r*r*(1+t.height) := (Nat.mul_assoc _ _ _).symm
    _ ≤ r*r*(2+(t.events.length/r).log2) := Nat.mul_le_mul_left _ h'

theorem fitting_block_linear_word_budget (hits : Row → Bool) (events : List (Event Row)) (r : Nat) :
    r*(countScan hits events).2 ≤ events.length*r := by
  rw [Nat.mul_comm events.length r]
  exact Nat.mul_le_mul_left r (scan_tests hits events)

theorem packed_tree_word_budget [IntModule Row] {r : Nat} {t : Tree Row}
    (checked : WellFormed r t)
    (blocks : t.leafCount = packedBlockCount r t.events.length) :
    (t.events.length + t.summaryRows)*r ≤ 2*(t.events.length*r) := by
  apply stored_word_bound checked
  rw [blocks]
  exact canonical_block_count_gives_packing r t.events.length

structure LexKey where
  lap : Nat
  pos : Nat

def StrictlyEarlier (a b : LexKey) : Prop :=
  a.lap < b.lap ∨ a.lap = b.lap ∧ a.pos < b.pos

/-- A zero at an equal lap is eligible only at a strictly earlier position.
    b is the original *exclusive* lap bound for this guard. -/
def zeroBound (b : Nat) (nonzeroKey : LexKey) (pos : Nat) : Nat :=
  min b (nonzeroKey.lap + if pos < nonzeroKey.pos then 1 else 0)

theorem zero_bound_is_exact (b : Nat) (nonzeroKey : LexKey) (lap pos : Nat) :
    lap < zeroBound b nonzeroKey pos ↔
      lap < b ∧ StrictlyEarlier ⟨lap,pos⟩ nonzeroKey := by
  simp only [zeroBound,StrictlyEarlier, Nat.lt_min]
  split <;> omega

def zeroBoundOr (b : Nat) (nonzeroKey : Option LexKey) (pos : Nat) : Nat :=
  match nonzeroKey with
  | none => b
  | some key => zeroBound b key pos

theorem zero_bound_or_is_exact (b : Nat) (nonzeroKey : Option LexKey) (lap pos : Nat) :
    lap < zeroBoundOr b nonzeroKey pos ↔
      lap < b ∧ ∀ key, nonzeroKey = some key → StrictlyEarlier ⟨lap,pos⟩ key := by
  cases nonzeroKey with
  | none => simp [zeroBoundOr]
  | some key =>
    rw [zeroBoundOr,zero_bound_is_exact]
    refine ⟨fun both => ⟨both.1,?_⟩,fun both => ⟨both.1,both.2 key rfl⟩⟩
    intro value eq
    have same := Option.some.inj eq
    rw [← same]
    exact both.2

/-- Candidate search can keep the certified first nonzero plus only
    zeros that can beat it. An identical key keeps the nonzero result. -/
theorem discard_later_zeros {Z N : LexKey → Prop} (firstN : LexKey)
    (seen : N firstN) (earliest : ∀ q, StrictlyEarlier q firstN → ¬ N q)
    (event : LexKey) (isEvent : Z event ∨ N event) :
    ∃ kept, (kept = firstN ∨ Z kept ∧ StrictlyEarlier kept firstN) ∧
      (Z kept ∨ N kept) ∧ (kept = event ∨ StrictlyEarlier kept event) := by
  classical
  by_cases before : StrictlyEarlier event firstN
  · refine ⟨event,Or.inr ⟨?_,before⟩,isEvent,Or.inl rfl⟩
    exact isEvent.resolve_right (earliest event before)
  · refine ⟨firstN,Or.inl rfl,Or.inr seen,?_⟩
    by_cases same : firstN = event
    · exact Or.inl same
    · right
      have ne : ¬ (event.lap=firstN.lap ∧ event.pos=firstN.pos) := by
        intro sameFields
        apply same
        cases firstN
        cases event
        simp_all
      unfold StrictlyEarlier at *
      omega

-- A two-row left block is certified quiet; visit only the right leaf.
example : query (fun x : Nat => x == 1)
    (.node [0] (.leaf [⟨0,0⟩,⟨1,0⟩]) (.leaf [⟨2,0⟩,⟨3,1⟩])) =
    (some 3,3) := by decide

-- At the nonzero lap, an equal or later position cannot replace it.
example : zeroBound 10 ⟨4,3⟩ 2 = 5 ∧ zeroBound 10 ⟨4,3⟩ 3 = 4 ∧
    zeroBound 10 ⟨4,3⟩ 7 = 4 := by decide

#print axioms BlockedNonzero.summary_quiet_iff_left_has_no_hit
#print axioms BlockedNonzero.exact_first_nonzero_and_all_zero
#print axioms BlockedNonzero.query_dot_tests
#print axioms BlockedNonzero.stored_word_bound
#print axioms BlockedNonzero.balanced_query_word_budget
#print axioms BlockedNonzero.fitting_block_linear_word_budget
#print axioms BlockedNonzero.packed_tree_word_budget
#print axioms BlockedNonzero.zero_bound_is_exact
#print axioms BlockedNonzero.zero_bound_or_is_exact
#print axioms BlockedNonzero.discard_later_zeros
end BlockedNonzero
