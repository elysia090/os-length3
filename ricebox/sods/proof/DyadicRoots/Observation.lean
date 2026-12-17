import DyadicRoots.AffineLifts
import DyadicRoots.Characteristic
import DyadicRoots.DyadicAlgebra

/- An exact sequential interpreter of an observation stream. No skipping
   and no finite-difference premise. Only a verified monic recurrence. -/
namespace SodsObservationWindow
universe u

structure Window (V : Type u) (r : Nat) where
  data : Vector V (r+1)
  head : Fin (r+1)

namespace Window

def cell (b : Window V r) (i : Nat) : Nat :=
  (b.head.val + i) % (r+1)

theorem cell_lt (b : Window V r) (i : Nat) : b.cell i < r+1 :=
  Nat.mod_lt _ (by omega)

def read (b : Window V r) (i : Nat) : V := b.data[b.cell i]'(b.cell_lt i)

def seed (r : Nat) (obs : Nat → V) : Window V r :=
  ⟨Vector.ofFn (fun i => obs i.val), ⟨0, by omega⟩⟩

def enqueue (b : Window V r) (v : V) : Window V r :=
  ⟨b.data.set b.head.val v b.head.isLt, ⟨b.cell 1, b.cell_lt 1⟩⟩

theorem read_seed (r : Nat) (obs : Nat → V) {i : Nat} (hi : i < r+1) :
    (seed r obs).read i = obs i := by
  have ind : (seed r obs).cell i = i := by
    simp [cell, seed, Nat.mod_eq_of_lt hi]
  unfold read
  simp only [seed, Vector.getElem_ofFn]
  exact congrArg obs ind

private theorem enqueue_index (b : Window V r) (v : V) (i : Nat) :
    (enqueue b v).cell i = b.cell (i+1) := by
  unfold enqueue cell
  simp only [Nat.mod_add_mod]
  congr 1
  omega

private theorem cell_last (b : Window V r) : b.cell (r+1) = b.head.val := by
  unfold cell
  rw [Nat.add_mod, Nat.mod_self, Nat.add_zero, Nat.mod_mod, Nat.mod_eq_of_lt b.head.isLt]

private theorem cell_ne_head (b : Window V r) {i : Nat} (h0 : 0 < i) (hi : i < r+1) :
    b.cell i ≠ b.head.val := by
  have hhead := b.head.isLt
  unfold cell
  by_cases small : b.head.val + i < r+1
  · rw [Nat.mod_eq_of_lt small]
    omega
  · rw [Nat.mod_eq_sub_mod (by omega : r+1 ≤ b.head.val + i)]
    rw [Nat.mod_eq_of_lt (by omega : b.head.val + i - (r+1) < r+1)]
    omega

theorem read_enqueue (b : Window V r) (v : V) (i : Nat) (hi : i < r+1) :
    (enqueue b v).read i = if i = r then v else b.read (i+1) := by
  let j := (enqueue b v).cell i
  have jj : j < r+1 := (enqueue b v).cell_lt i
  have ien : j = b.cell (i+1) := enqueue_index b v i
  change (b.data.set b.head.val v b.head.isLt)[j]'jj = _
  by_cases islast : i = r
  · have idx : j = b.head.val := by rw [ien, islast, cell_last]
    rw [Vector.getElem_set, if_pos idx.symm, if_pos islast]
  · have idx : j ≠ b.head.val :=
      ien ▸ cell_ne_head b (by omega : 0 < i+1) (by omega : i+1 < r+1)
    rw [Vector.getElem_set_ne b.head.isLt jj (Ne.symm idx), if_neg islast]
    change b.data.get ⟨j, jj⟩ = b.data.get ⟨b.cell (i+1), b.cell_lt (i+1)⟩
    exact congrArg b.data.get (Fin.ext ien)

def Matches (b : Window V r) (obs : Nat → V) (k : Nat) : Prop :=
  ∀ i, i < r+1 → b.read i = obs (k+i)

end Window
open Window

def sum [Zero V] [Add V] (f : Nat → V) : Nat → V
  | 0 => 0
  | n+1 => sum f n + f n

theorem sum_congr [Zero V] [Add V] {f g : Nat → V} (n : Nat)
    (same : ∀ i, i < n → f i = g i) : sum f n = sum g n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [sum]
    rw [ih (fun i hi => same i (by omega)), same n (by omega)]

def advance [Zero V] [Add V] [HMul C V V] (c : Nat → C) (b : Window V r) : Window V r :=
  b.enqueue (sum (fun i => c i * b.read i) (r+1))

theorem advance_matches [Zero V] [Add V] [HMul C V V]
    {c : Nat → C} {b : Window V r} {obs : Nat → V} {k : Nat}
    (recurrence : ∀ j, obs (j+(r+1)) = sum (fun i => c i * obs (j+i)) (r+1))
    (ok : b.Matches obs k) : (advance c b).Matches obs (k+1) := by
  intro i hi
  have v : sum (fun i => c i * b.read i) (r+1) = obs (k+(r+1)) := by
    rw [recurrence k]
    apply sum_congr
    intro i hi'
    rw [ok i hi']
  rw [advance, read_enqueue _ _ i hi, v]
  by_cases last : i = r
  · rw [if_pos last]
    congr 1
    omega
  · rw [if_neg last, ok (i+1) (by omega)]
    congr 1
    omega

def iterate [Zero V] [Add V] [HMul C V V] (c : Nat → C) (b : Window V r) : Nat → Window V r
  | 0 => b
  | k+1 => advance c (iterate c b k)

theorem all_paid_cut_states [Zero V] [Add V] [HMul C V V]
    {c : Nat → C} {obs : Nat → V} (r : Nat)
    (recurrence : ∀ j, obs (j+(r+1)) = sum (fun i => c i * obs (j+i)) (r+1))
    (k : Nat) : (iterate c (seed r obs) k).Matches obs k := by
  induction k with
  | zero => intro i hi; simpa only [iterate, Nat.zero_add] using read_seed r obs hi
  | succ k ih => exact advance_matches recurrence ih

def firstWindow [Zero V] [Add V] [HMul C V V] (c : Nat → C) (hit : V → Bool) :
    Nat → Window V r → Option Nat
  | 0, _ => none
  | paid+1, b =>
    if hit (b.read 0) then some 0
    else (firstWindow c hit paid (advance c b)).map Nat.succ

def firstSpec (obs : Nat → V) (hit : V → Bool) : Nat → Nat → Option Nat
  | 0, _ => none
  | paid+1, k =>
    if hit (obs k) then some 0
    else (firstSpec obs hit paid (k+1)).map Nat.succ

/-- Earliest event agrees at every budget and any valid restart window.
    No projections of a nonobserved whole machine state are claimed. -/
theorem exact_first_event [Zero V] [Add V] [HMul C V V]
    {c : Nat → C} {obs : Nat → V} (b : Window V r) (k : Nat)
    (recurrence : ∀ j, obs (j+(r+1)) = sum (fun i => c i * obs (j+i)) (r+1))
    (matchAt : b.Matches obs k) (hit : V → Bool) (paid : Nat) :
    firstWindow c hit paid b = firstSpec obs hit paid k := by
  induction paid generalizing b k with
  | zero => rfl
  | succ paid ih =>
    have head := matchAt 0 (by omega)
    rw [Nat.add_zero] at head
    simp only [firstWindow, firstSpec, head]
    rw [ih _ _ (advance_matches recurrence matchAt)]

/-- If two observation sequences satisfy the same recurrence, the
    initial window is exactly their trace-equivalence key. -/
theorem windows_separate [Zero V] [Add V] [HMul C V V]
    {c : Nat → C} {obs other : Nat → V} (r : Nat)
    (recurrence : ∀ j, obs (j+(r+1)) = sum (fun i => c i * obs (j+i)) (r+1))
    (recurrence' : ∀ j, other (j+(r+1)) = sum (fun i => c i * other (j+i)) (r+1)) :
    (∀ i, i < r+1 → obs i = other i) ↔ (∀ k, obs k = other k) := by
  refine ⟨?_, fun all i _ => all i⟩
  intro initial
  have eq : seed r obs = seed r other := by
    unfold seed
    congr 1
    apply Vector.ext
    intro i hi
    simp only [Vector.getElem_ofFn]
    exact initial i hi
  intro k
  have e := all_paid_cut_states r recurrence k 0 (by omega)
  have e' := all_paid_cut_states r recurrence' k 0 (by omega)
  rw [eq] at e
  rw [Nat.add_zero] at e e'
  exact e.symm.trans e'

#print axioms SodsObservationWindow.all_paid_cut_states
#print axioms SodsObservationWindow.exact_first_event
#print axioms SodsObservationWindow.windows_separate

end SodsObservationWindow


namespace SodsComplement
open Lean.Grind
open DyadicReview
universe u v z

/-- A representation for testing a row on a set of generated states.
    No freeness or pointwise parity test is assumed. -/
structure RowEvaluation (M : Type u) (S : Type v) (V : Type z)
    [IntModule M] [IntModule S] [IntModule V] where
  eval : M → S → V
  zeroRow : ∀ s, eval 0 s = 0
  zeroInput : ∀ row, eval row 0 = 0
  addInput : ∀ row s t, eval row (s+t) = eval row s + eval row t
  scaleInput : ∀ row (c : Int) s, eval row (c • s) = c • eval row s
  faithful : ∀ row, (∀ s, eval row s = 0) → row = 0

def Covers [IntModule S] (g : Nat → S) (r : Nat) : Prop :=
  ∀ s, ∃ c : Nat → Int, s = sumM (fun i => c i • g i) r

theorem zero_on_generators_iff [IntModule M] [IntModule S] [IntModule V]
    (e : RowEvaluation M S V) {g : Nat → S} {r : Nat} (cover : Covers g r) (row : M) :
    (∀ j, j < r → e.eval row (g j) = 0) ↔ row = 0 := by
  constructor
  · intro zeros
    apply e.faithful
    intro s
    obtain ⟨c, hc⟩ := cover s
    rw [hc]
    suffices step : ∀ k, k ≤ r → e.eval row (sumM (fun i => c i • g i) k) = 0 from step r (Nat.le_refl _)
    intro k hk
    induction k with
    | zero => exact e.zeroInput row
    | succ k ih =>
      rw [sumM, e.addInput, e.scaleInput, ih (by omega), zeros k (by omega),
        IntModule.zsmul_zero, AddCommMonoid.add_zero]
  · intro zero j _
    rw [zero]
    exact e.zeroRow (g j)

def earliestNonzero [Zero V] [DecidableEq V] (v : Nat → V) : Nat → Option Nat
  | 0 => none
  | n+1 =>
    match earliestNonzero v n with
    | some j => some j
    | none => if v n = 0 then none else some n

theorem none_iff_all_zero [Zero V] [DecidableEq V] (v : Nat → V) (r : Nat) :
    earliestNonzero v r = none ↔ ∀ j, j < r → v j = 0 := by
  induction r with
  | zero => simp [earliestNonzero]
  | succ r ih =>
    cases found : earliestNonzero v r with
    | none =>
      have earlier := ih.mp found
      simp only [earliestNonzero, found]
      split
      · next eq =>
        refine ⟨fun _ j inside => ?_, fun _ => rfl⟩
        by_cases atEnd : j = r
        · rwa [atEnd]
        · exact earlier j (by omega)
      · next nonzero =>
        constructor
        · intro bad; contradiction
        · intro all; exact (nonzero (all r (by omega))).elim
    | some i =>
      simp only [earliestNonzero, found]
      constructor
      · intro bad; contradiction
      · intro all
        have bad := ih.mpr (fun j hj => all j (by omega))
        rw [found] at bad
        contradiction

theorem returned_is_counterexample [Zero V] [DecidableEq V] (v : Nat → V) (r j : Nat)
    (returned : earliestNonzero v r = some j) :
    j < r ∧ v j ≠ 0 ∧ ∀ i, i < j → v i = 0 := by
  induction r with
  | zero => simp [earliestNonzero] at returned
  | succ r ih =>
    cases found : earliestNonzero v r with
    | some i =>
      have same : i = j := Option.some.inj (by simpa only [earliestNonzero, found] using returned)
      subst i
      obtain ⟨inside, bad, prior⟩ := ih found
      exact ⟨by omega, bad, prior⟩
    | none =>
      have quiet := (none_iff_all_zero v r).mp found
      simp only [earliestNonzero, found] at returned
      split at returned
      · contradiction
      · next bad =>
        have same := Option.some.inj returned
        subst j
        exact ⟨by omega, bad, quiet⟩

def rejectAt [IntModule M] [IntModule S] [IntModule V] [DecidableEq V]
    (e : RowEvaluation M S V) (g : Nat → S) (r : Nat) (D : Linear M) (h : M)
    (n w : Nat) : Option Nat :=
  let row := power D (n*w) h
  earliestNonzero (fun j => e.eval row (g j)) r

/-- There is no third algebraic result on a certified affine input.
    Failure to extract such a model is not represented by this test. -/
theorem rejects_exactly_complement [IntModule M] [IntModule S] [IntModule V] [DecidableEq V]
    (e : RowEvaluation M S V) {g : Nat → S} {r : Nat} (cover : Covers g r)
    {D : Linear M} {h : M} {n w : Nat} (word : WordTorsion M w) (gen : Generated D h n) :
    (rejectAt e g r D h n w = none) ↔ ∃ d, power D d h = 0 := by
  unfold rejectAt
  exact (none_iff_all_zero _ _).trans ((zero_on_generators_iff e cover _).trans
    (membership_test word gen).symm)

theorem rejection_produces_witness [IntModule M] [IntModule S] [IntModule V] [DecidableEq V]
    (e : RowEvaluation M S V) {g : Nat → S} {r : Nat} (cover : Covers g r)
    {D : Linear M} {h : M} {n w : Nat} (word : WordTorsion M w) (gen : Generated D h n)
    {j : Nat} (found : rejectAt e g r D h n w = some j) :
    j < r ∧ e.eval (power D (n*w) h) (g j) ≠ 0 ∧ ¬ (∃ d, power D d h = 0) := by
  obtain ⟨inside, nonzero, _⟩ := returned_is_counterexample _ _ _ found
  exact ⟨inside, nonzero, fun closed => by
    have dead := (rejects_exactly_complement e cover word gen).mpr closed
    rw [found] at dead
    contradiction⟩

#print axioms SodsComplement.rejects_exactly_complement
#print axioms SodsComplement.rejection_produces_witness

end SodsComplement



namespace CayleyHamilton
open Lean.Grind
universe v
variable {R : Type v} [CommRing R]

def windowCoefficients (n : Nat) (A : Matrix R) (j : Nat) : R :=
  -(characteristic n A).coeff j

def windowObservation (n : Nat) (A : Matrix R) (h v : Vector R) (k : Nat) : R :=
  sum (fun j => h j * orbit n A v k j) n

private theorem sum_to_window (f : Nat → R) (n : Nat) :
    SodsObservationWindow.sum f n = sum f n := by
  induction n with
  | zero => rfl
  | succ n ih => simp only [SodsObservationWindow.sum, sum, ih]

theorem characteristic_window_recurrence (n : Nat) (A : Matrix R) (h v : Vector R) (k : Nat) :
    windowObservation n A h v (k+n) =
      SodsObservationWindow.sum (fun j => windowCoefficients n A j *
        windowObservation n A h v (k+j)) n := by
  rw [sum_to_window]
  unfold windowObservation
  let c := windowCoefficients n A
  calc
    _ = sum (fun j => sum (fun l => c l * (h j * orbit n A v (k+l) j)) n) n := by
      apply sum_ext
      intro j hj
      rw [characteristic_recurrence n A v k j hj, ← sum_mul_left]
      apply sum_ext
      intro l _
      change h j * (c l * orbit n A v (k+l) j) = c l * (h j * orbit n A v (k+l) j)
      grind
    _ = sum (fun l => sum (fun j => c l * (h j * orbit n A v (k+l) j)) n) n :=
      sum_swap_order _ n n
    _ = _ := by
      apply sum_ext
      intro l _
      exact sum_mul_left _ _ _

theorem characteristic_window_keeps_every_observation (r : Nat) (A : Matrix R) (h v : Vector R)
    (hit : R → Bool) (paid : Nat) :
    let n := r+1
    let obs := windowObservation n A h v
    SodsObservationWindow.firstWindow (windowCoefficients n A) hit paid
        (SodsObservationWindow.Window.seed r obs) =
      SodsObservationWindow.firstSpec obs hit paid 0 :=
  SodsObservationWindow.exact_first_event _ 0
    (characteristic_window_recurrence (r+1) A h v)
    (SodsObservationWindow.all_paid_cut_states r (characteristic_window_recurrence (r+1) A h v) 0)
    hit paid

#print axioms CayleyHamilton.characteristic_window_keeps_every_observation
end CayleyHamilton

namespace SodsComplementExample

def advance (s : BitVec 1 × BitVec 1) : BitVec 1 × BitVec 1 :=
  (s.2, s.1+s.2)
def difference (s : BitVec 1 × BitVec 1) : BitVec 1 × BitVec 1 :=
  let t := advance s
  (t.1-s.1, t.2-s.2)
def fib : Nat → BitVec 1 × BitVec 1
  | 0 => (1,1)
  | n+1 => advance (fib n)

-- Affine state dimension 2 and width 1. The witness fails the n*w
-- membership test, but the same exact interpretation works at every cut.
example :
    ((difference (difference (0,1))).1 ≠ 0) ∧
    SodsObservationWindow.firstWindow (fun _ => (1 : BitVec 1))
      (fun v => v == 0) 3 (SodsObservationWindow.Window.seed 1 (fun j => (fib j).1)) = some 2 := by
  decide

end SodsComplementExample

namespace SodsMinimalCyclic
open Lean.Grind
open DyadicReview
universe u
variable {M : Type u} [IntModule M]

/-- Exact generating prefix. No basis over the word ring is required. -/
structure Minimal (D : Linear M) (h : M) (r : Nat) : Prop where
  spans : Generated D h r
  shortest : ∀ j, j < r → ¬ Generated D h j

abbrev seq (D : Linear M) (h : M) : Nat → M := fun j => power D j h
abbrev comb (g : Nat → M) (r : Nat) (c : Nat → Int) : M := IntegerLift.combination r g c

private theorem comb_zero (g : Nat → M) (r : Nat) : comb g r (fun _ => 0) = 0 := by
  change sumM (fun i => (0:Int) • g i) r = 0
  rw [DyadicReview.sumM_congr r (fun i _ => IntModule.zero_zsmul (g i))]
  exact IntegerLift.module_sum_zero r

private theorem comb_sub (g : Nat → M) (r : Nat) (a b : Nat → Int) :
    comb g r (fun i => a i - b i) = comb g r a - comb g r b := by
  change sumM (fun i => (a i-b i) • g i) r = _
  rw [show comb g r a = sumM (fun i => a i • g i) r from rfl,
    show comb g r b = sumM (fun i => b i • g i) r from rfl, DyadicReview.mSum_sub]
  exact DyadicReview.sumM_congr r (fun i _ => IntModule.sub_zsmul _ _ _)

private def ResidueSpan (g : Nat → M) (r : Nat) (x : M) : Prop :=
  ∃ c : Nat → Int, ∃ y : M, x = comb g r c + (2:Int) • y

private theorem in_of_even (g : Nat → M) (r : Nat) {x : M} (even : Layer 2 x) :
    ResidueSpan g r x := by
  obtain ⟨y,hy⟩ := even
  refine ⟨fun _ => 0, y, ?_⟩
  rw [comb_zero, AddCommMonoid.zero_add]
  exact hy

private theorem in_zero (g : Nat → M) (r : Nat) : ResidueSpan g r 0 :=
  in_of_even g r (DyadicReview.layer_zero 2)

private theorem in_add {g : Nat → M} {r : Nat} {x y : M}
    (xIn : ResidueSpan g r x) (yIn : ResidueSpan g r y) : ResidueSpan g r (x+y) := by
  obtain ⟨a,z,ha⟩ := xIn
  obtain ⟨b,t,hb⟩ := yIn
  refine ⟨fun i => a i+b i, z+t, ?_⟩
  change x+y = IntegerLift.combination r g (fun i => a i+b i) + (2:Int) • (z+t)
  rw [IntegerLift.combination_add,IntModule.zsmul_add,ha,hb]
  grind

private theorem in_sub {g : Nat → M} {r : Nat} {x y : M}
    (xIn : ResidueSpan g r x) (yIn : ResidueSpan g r y) : ResidueSpan g r (x-y) := by
  obtain ⟨a,z,ha⟩ := xIn
  obtain ⟨b,t,hb⟩ := yIn
  refine ⟨fun i => a i-b i, z-t, ?_⟩
  rw [comb_sub,IntModule.zsmul_sub,ha,hb]
  grind

private theorem in_scale {g : Nat → M} {r : Nat} {x : M}
    (a : Int) (xIn : ResidueSpan g r x) : ResidueSpan g r (a • x) := by
  obtain ⟨b,t,hb⟩ := xIn
  refine ⟨IntegerLift.scale a b, a • t, ?_⟩
  change a • x = IntegerLift.combination r g (IntegerLift.scale a b) + (2:Int) • (a • t)
  rw [IntegerLift.combination_scale,hb,IntModule.zsmul_add,← IntModule.mul_zsmul,
    ← IntModule.mul_zsmul,Int.mul_comm 2 a]

private theorem in_marker (g : Nat → M) (r j : Nat) (inside : j < r) : ResidueSpan g r (g j) := by
  refine ⟨fun i => if i=j then 1 else 0, 0, ?_⟩
  change g j = IntegerLift.combination r g (fun i => if i=j then 1 else 0) + (2:Int) • 0
  rw [IntModule.zsmul_zero, AddCommMonoid.add_zero, IntegerLift.combination_marker r j g inside]

private theorem sum_except {g f : Nat → M} {j r : Nat} (n : Nat) (inside : j<n)
    (rest : ∀ i, i<n → i≠j → ResidueSpan g r (f i)) :
    ResidueSpan g r (sumM f n-f j) := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases last : n=j
    · subst n
      rw [sumM,show sumM f j + f j - f j = sumM f j by grind]
      exact DyadicReview.sumM_closed (in_zero g r) in_add f j
        (fun i hi => rest i (by omega) (by omega))
    · rw [sumM,show sumM f n + f n-f j=(sumM f n-f j)+f n by grind]
      exact in_add (ih (by omega) (fun i hi ne => rest i (by omega) ne)) (rest n (by omega) last)

private theorem shrink_mod_two {D : Linear M} {h : M} {r j : Nat} (gen : Generated D h r)
    (last : ResidueSpan (seq D h) j (seq D h j)) : ∀ x, ResidueSpan (seq D h) j x := by
  let g := seq D h
  have begin : ∀ i, i ≤ j → ResidueSpan g j (g i) := by
    intro i ineq
    by_cases e : i = j
    · rwa [e]
    · exact in_marker g j i (by omega)
  have invariant : ∀ x, ResidueSpan g j x → ResidueSpan g j (D x) := by
    intro x xIn
    obtain ⟨a,y,ha⟩ := xIn
    rw [ha,D.onAdd,D.onScale]
    apply in_add _ (in_of_even g j ⟨D y,rfl⟩)
    change ResidueSpan g j (D (sumM (fun i => a i • g i) j))
    rw [DyadicReview.power_sum_map]
    apply DyadicReview.sumM_closed (in_zero g j) in_add _ _
    intro i hi
    rw [D.onScale]
    exact in_scale _ (begin (i+1) (by omega))
  have powers : ∀ i, ResidueSpan g j (g i) := by
    intro i
    induction i with
    | zero => exact begin 0 (Nat.zero_le _)
    | succ i ih => exact invariant _ ih
  intro x
  obtain ⟨a,he⟩ := gen x
  rw [he]
  apply DyadicReview.sumM_closed (in_zero g j) in_add _ _
  intro i _
  exact in_scale _ (powers i)

/-- Nakayama for this special nilpotent ideal, proved by finite iteration.
    It works for a possibly nonfree module over the word ring. -/
private theorem lift_residue_span (g : Nat → M) (j w : Nat) (torsion : WordTorsion M w)
    (cover : ∀ x, ResidueSpan g j x) : ∀ x, ∃ a, x=comb g j a := by
  have lift : ∀ k x, ∃ a y, x=comb g j a + ((2:Int)^k) • y := by
    intro k
    induction k with
    | zero =>
      intro x
      refine ⟨fun _ => 0, x, ?_⟩
      rw [comb_zero,Int.pow_zero,IntModule.one_zsmul,AddCommMonoid.zero_add]
    | succ k ih =>
      intro x
      obtain ⟨a,y,hy⟩ := ih x
      obtain ⟨b,z,hz⟩ := cover y
      refine ⟨fun i => a i + ((2:Int)^k)*b i,z,?_⟩
      change x = IntegerLift.combination j g (fun i => a i + IntegerLift.scale ((2:Int)^k) b i) +
        ((2:Int)^(k+1)) • z
      rw [IntegerLift.combination_add, IntegerLift.combination_scale, hy, hz, IntModule.zsmul_add,
        ← IntModule.mul_zsmul, Int.pow_succ]
      grind
  intro x
  obtain ⟨a,y,hy⟩ := lift w x
  rw [torsion y,AddCommMonoid.add_zero] at hy
  exact ⟨a,hy⟩

private theorem last_odd (a : Nat → Int) (r : Nat)
    (hit : ∃ j, j<r ∧ ¬ (2:Int) ∣ a j) :
    ∃ j, j<r ∧ (¬ (2:Int) ∣ a j) ∧ ∀ i, j<i → i<r → (2:Int) ∣ a i := by
  induction r with
  | zero => obtain ⟨j,bad,_⟩ := hit; omega
  | succ r ih =>
    by_cases late : (2:Int) ∣ a r
    · obtain ⟨j,inside,odd⟩ := hit
      have lt : j<r := by
        by_cases same : j=r
        · subst j; exact (odd late).elim
        · omega
      obtain ⟨k,kr,ko,kafter⟩ := ih ⟨j,lt,odd⟩
      refine ⟨k,by omega,ko,fun i ki ir => ?_⟩
      by_cases same : i=r
      · rwa [same]
      · exact kafter i ki (by omega)
    · exact ⟨r,by omega,late,fun _ ki ir => False.elim (by omega)⟩

/-- Any exact leading relation gives a real generating prefix, provided
    the given ambient cyclic module is covered; it is not a one-input fit. -/
theorem generating_prefix_iff_monic_relation {D : Linear M} {h : M} {n w : Nat}
    (ambient : Generated D h n) (torsion : WordTorsion M w) (r : Nat) :
    Generated D h r ↔ ∃ c, power D r h = comb (seq D h) r c := by
  constructor
  · intro gen
    exact gen (power D r h)
  · intro rel
    obtain ⟨c,eq⟩ := rel
    have last : ResidueSpan (seq D h) r (seq D h r) := by
      refine ⟨c,0,?_⟩
      rw [IntModule.zsmul_zero, AddCommMonoid.add_zero]
      exact eq
    exact lift_residue_span (seq D h) r w torsion (shrink_mod_two ambient last)

theorem shortest_generating_prefix_iff {D : Linear M} {h : M} {n w : Nat}
    (ambient : Generated D h n) (torsion : WordTorsion M w) (r : Nat) :
    Minimal D h r ↔
      (∃ c, power D r h = comb (seq D h) r c) ∧
        ∀ j, j < r → ¬ (∃ c, power D j h = comb (seq D h) j c) := by
  refine ⟨?_,?_⟩
  · intro short
    exact ⟨(generating_prefix_iff_monic_relation ambient torsion r).mp short.spans,
      fun j small relation => short.shortest j small
        ((generating_prefix_iff_monic_relation ambient torsion j).mpr relation)⟩
  · intro smallest
    exact ⟨(generating_prefix_iff_monic_relation ambient torsion r).mpr smallest.1,
      fun j small covers => smallest.2 j small
        ((generating_prefix_iff_monic_relation ambient torsion j).mp covers)⟩

/-- A genuinely minimal cyclic generating prefix gives independent
coordinates modulo the INTERNAL image 2W, not modulo ambient words. -/
theorem minimal_coordinates_independent_mod_two {D : Linear M} {h : M} {r w : Nat}
    (minimal : Minimal D h r) (torsion : WordTorsion M w) (a : Nat → Int)
    (sumEven : Layer 2 (comb (seq D h) r a)) : ∀ i, i<r → (2:Int) ∣ a i := by
  classical
  by_cases any : ∃ j, j<r ∧ ¬ (2:Int) ∣ a j
  · obtain ⟨j,jr,bad,after⟩ := last_odd a r any
    let g := seq D h
    let f := fun i => a i • g i
    have other : ResidueSpan g j (sumM f r-f j) := sum_except r jr (by
      intro i ir ne
      by_cases before : i<j
      · exact in_scale _ (in_marker g j i before)
      · obtain ⟨half,hh⟩ := after i (by omega) ir
        exact in_of_even g j ⟨half • g i, by
          change a i • g i = _
          rw [hh,IntModule.mul_zsmul]⟩)
    have all : ResidueSpan g j (sumM f r) := in_of_even g j sumEven
    have single := in_sub all other
    rw [show sumM f r - (sumM f r - f j) = f j by grind] at single
    have remainder := Int.emod_nonneg (a j) (by decide : (2:Int) ≠ 0)
    have str := Int.emod_lt_of_pos (a j) (by decide : (0:Int) < 2)
    have mod0 : a j % 2 ≠ 0 := fun eq => bad (Int.dvd_iff_emod_eq_zero.mpr eq)
    have eq : a j=1+2*(a j/2) := by
      have div := Int.emod_add_mul_ediv (a j) 2
      omega
    change ResidueSpan g j (a j • g j) at single
    rw [eq,IntModule.add_zsmul,IntModule.one_zsmul] at single
    have even : ResidueSpan g j ((2*(a j/2)) • g j) :=
      in_of_even g j ⟨(a j/2) • g j, IntModule.mul_zsmul _ _ _⟩
    have head := in_sub single even
    rw [show g j + (2*(a j/2)) • g j - (2*(a j/2)) • g j = g j by grind] at head
    have generates : Generated D h j :=
      lift_residue_span g j w torsion (shrink_mod_two minimal.spans head)
    exact (minimal.shortest j jr generates).elim
  · intro i inside
    by_cases even : (2:Int) ∣ a i
    · exact even
    · exact (any ⟨i,inside,even⟩).elim

private theorem nilpotence_iff_top_even {D : Linear M} {h : M} {r w : Nat}
    (gen : Generated D h r) (torsion : WordTorsion M w) :
    (∃ d, power D d h = 0) ↔ Layer 2 (power D r h) := by
  constructor
  · intro yes
    exact finite_to_internal_halving gen yes h
  · intro topEven
    apply (membership_via_internal_layer torsion gen).mpr
    intro x
    obtain ⟨a,ha⟩ := gen x
    rw [ha,DyadicReview.power_sum_map]
    apply DyadicReview.sumM_closed (DyadicReview.layer_zero 2) DyadicReview.layer_add _ _
    intro i _
    rw [(power D r).onScale,← power_add D r i,Nat.add_comm r i,power_add D i r]
    apply DyadicReview.layer_scale
    obtain ⟨y,hy⟩ := topEven
    rw [hy,(power D i).onScale]
    exact ⟨_,rfl⟩

/-- The same smallest exact monic relation powers the sequential
coordinate interpreter AND supplies the present family admission test. -/
theorem parity_decides_existing_family {D : Linear M} {h : M} {r w : Nat}
    (minimal : Minimal D h r) (torsion : WordTorsion M w) (a : Nat → Int)
    (relation : power D r h = comb (seq D h) r a) :
    (∃ d, power D d h = 0) ↔ ∀ i, i<r → (2:Int) ∣ a i := by
  rw [nilpotence_iff_top_even minimal.spans torsion, relation]
  constructor
  · exact minimal_coordinates_independent_mod_two minimal torsion a
  · intro evens
    apply DyadicReview.sumM_closed (DyadicReview.layer_zero 2) DyadicReview.layer_add _ _
    intro i inside
    obtain ⟨b,eq⟩ := evens i inside
    refine ⟨b • power D i h,?_⟩
    rw [eq,IntModule.mul_zsmul]

/-- Zero-dimensional observation is simply the identically zero case. -/
theorem dimension_zero {D : Linear M} {h : M} (gen : Generated D h 0) : h=0 := by
  obtain ⟨_,eq⟩ := gen h
  exact eq

#print axioms SodsMinimalCyclic.shortest_generating_prefix_iff
#print axioms SodsMinimalCyclic.minimal_coordinates_independent_mod_two
#print axioms SodsMinimalCyclic.parity_decides_existing_family
end SodsMinimalCyclic



namespace SodsMinimalCyclic
open Lean.Grind
open DyadicReview
universe u v z
variable {M : Type u} [IntModule M]

/-- Observations are evaluated against the actual state, with extraction
    proving the one-lap action on rows. The act of acquiring an external
    effect is not modeled as an affine update. -/
structure RowAction (D : Linear M) (S : Type v) (V : Type z) [IntModule V] where
  eval : M → S → V
  advance : S → S
  zeroRow : ∀ s, eval 0 s = 0
  addRow : ∀ a b s, eval (a+b) s = eval a s + eval b s
  scaleRow : ∀ (c : Int) a s, eval (c • a) s = c • eval a s
  after : ∀ a s, eval a (advance s) = eval a s + eval (D a) s

private theorem eval_sum [IntModule V] {D : Linear M} (action : RowAction D S V)
    (f : Nat → M) (n : Nat) (s : S) :
    action.eval (sumM f n) s = sumM (fun i => action.eval (f i) s) n := by
  induction n with
  | zero => exact action.zeroRow s
  | succ n ih => rw [sumM,sumM,action.addRow,ih]

def coordinates [IntModule V] {D : Linear M} (action : RowAction D S V)
    (h : M) (r : Nat) (s : S) : Vector V r :=
  Vector.ofFn (fun i => action.eval (power D i.val h) s)

def indexed [Zero V] (arr : Vector V r) (i : Nat) : V :=
  if h : i<r then arr[i] else 0

private theorem indexed_coordinates [IntModule V] {D : Linear M} (action : RowAction D S V)
    (h : M) (s : S) (hi : i<r) :
    indexed (coordinates action h r s) i = action.eval (power D i h) s := by
  unfold indexed coordinates
  rw [dif_pos hi,Vector.getElem_ofFn]

def observationStep [IntModule V] (c : Nat → Int) (arr : Vector V r) : Vector V r :=
  let terminalDelta := sumM (fun i => c i • indexed arr i) r
  Vector.ofFn (fun i => arr.get i +
    if i.val+1<r then indexed arr (i.val+1) else terminalDelta)

theorem only_one_relation_needed_for_sequential_interpretation
    [IntModule V] {D : Linear M} (action : RowAction D S V) {h : M}
    {r : Nat} {c : Nat → Int} (relation : power D r h=comb (seq D h) r c) (s : S) :
    observationStep c (coordinates action h r s) = coordinates action h r (action.advance s) := by
  have terminal :
      sumM (fun i => c i • indexed (coordinates action h r s) i) r
        = action.eval (power D r h) s := by
    rw [relation]
    change sumM (fun i => c i • indexed (coordinates action h r s) i) r =
      action.eval (sumM (fun i => c i • power D i h) r) s
    rw [eval_sum]
    apply DyadicReview.sumM_congr
    intro i hi
    rw [indexed_coordinates action h s hi,action.scaleRow]
  apply Vector.ext
  intro i hi
  simp only [observationStep,Vector.getElem_ofFn,terminal]
  have current : (coordinates action h r s).get ⟨i,hi⟩ = action.eval (power D i h) s := by
    change (coordinates action h r s)[i] = _
    unfold coordinates
    rw [Vector.getElem_ofFn]
  rw [current]
  unfold coordinates
  rw [Vector.getElem_ofFn,action.after]
  change action.eval (power D i h) s +
      (if i+1<r then indexed (Vector.ofFn (fun j => action.eval (power D j.val h) s)) (i+1)
        else action.eval (power D r h) s) =
    action.eval (power D i h) s + action.eval (power D (i+1) h) s
  by_cases inner : i+1<r
  · rw [if_pos inner]
    exact congrArg (fun v => action.eval (power D i h) s + v)
      (indexed_coordinates action h s inner)
  · rw [if_neg inner,show r=i+1 by omega]

theorem exact_coordinates_at_every_paid_cut
    [IntModule V] {D : Linear M} (action : RowAction D S V) {h : M}
    {r : Nat} {c : Nat → Int} (relation : power D r h=comb (seq D h) r c) (s : S) (k : Nat) :
    IntegerLift.iterate (observationStep c) (coordinates action h r s) k =
      coordinates action h r (IntegerLift.iterate action.advance s k) := by
  induction k with
  | zero => rfl
  | succ k ih =>
    simp only [IntegerLift.iterate]
    rw [ih,only_one_relation_needed_for_sequential_interpretation action relation]

def oddWitness (r : Nat) (c : Nat → Int) : Option Nat :=
  SodsComplement.earliestNonzero (fun i => c i % 2) r

theorem reject_from_the_same_relation {D : Linear M} {h : M} {r w : Nat}
    (minimal : Minimal D h r) (torsion : WordTorsion M w) (c : Nat → Int)
    (relation : power D r h = comb (seq D h) r c) :
    (oddWitness r c = none) ↔ ∃ d, power D d h = 0 := by
  rw [parity_decides_existing_family minimal torsion c relation]
  unfold oddWitness
  rw [SodsComplement.none_iff_all_zero]
  exact ⟨fun mod i inside => Int.dvd_iff_emod_eq_zero.mpr (mod i inside),
    fun even i inside => Int.dvd_iff_emod_eq_zero.mp (even i inside)⟩

theorem rejected_family_still_interprets_at_every_paid_cut
    [IntModule V] {D : Linear M} (action : RowAction D S V) {h : M}
    {r w : Nat} {c : Nat → Int} (minimal : Minimal D h r) (torsion : WordTorsion M w)
    (relation : power D r h = comb (seq D h) r c) {j : Nat}
    (rejected : oddWitness r c = some j) (s : S) :
    (¬ ∃ d, power D d h = 0) ∧
      ∀ k, IntegerLift.iterate (observationStep c) (coordinates action h r s) k =
        coordinates action h r (IntegerLift.iterate action.advance s k) := by
  refine ⟨?_, exact_coordinates_at_every_paid_cut action relation s⟩
  intro admitted
  have none := (reject_from_the_same_relation minimal torsion c relation).mpr admitted
  rw [rejected] at none
  contradiction

#print axioms SodsMinimalCyclic.rejected_family_still_interprets_at_every_paid_cut
#print axioms SodsMinimalCyclic.only_one_relation_needed_for_sequential_interpretation
#print axioms SodsMinimalCyclic.exact_coordinates_at_every_paid_cut
#print axioms SodsMinimalCyclic.reject_from_the_same_relation
end SodsMinimalCyclic
