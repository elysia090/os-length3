import Affine

/-!
# Read series: what the response may change

An already-admitted quiet lap reads one value and applies an affine state
effect. There are no ISA cases here. The affine equations do not authorize
reads, skip faults, or prove first-hit discovery cheap. Those are separate
effects on an owner-local memory snapshot.
-/
namespace Sods.ReadSeries

open Sods.Affine (Vector Transfer add zero iterate)

structure Update (w : Nat) (I R : Type) where
  linear : Transfer w I
  bias : Vector w I
  inject : R → Vector w I

variable {w : Nat} {I R : Type}

def Update.base (u : Update w I R) (x : Vector w I) : Vector w I :=
  add (u.linear.apply x) u.bias

def Update.step (u : Update w I R) (x : Vector w I) (r : R) : Vector w I :=
  add (u.base x) (u.inject r)

def Update.run (u : Update w I R) (x : Vector w I) (rs : List R) : Vector w I :=
  rs.foldl u.step x

def KillsPrior (u : Update w I R) : Prop :=
  ∀ r, u.linear.apply (u.inject r) = zero

theorem base_is_reference (u : Update w I R) (r0 : R) (norm : u.inject r0 = zero)
    (x : Vector w I) : u.step x r0 = u.base x := by
  funext i
  simp [Update.step,add,norm,zero]

private theorem step_from_injected (u : Update w I R) (kills : KillsPrior u)
    (x : Vector w I) (previous r : R) :
    u.step (add x (u.inject previous)) r = add (u.base x) (u.inject r) := by
  unfold Update.step Update.base
  rw [u.linear.preservesAdd,kills previous]
  funext i
  simp [add,zero]

private theorem snocInduction {A : Type} {p : List A → Prop}
    (empty : p []) (append : ∀ xs a, p xs → p (xs++[a])) : ∀ xs, p xs := by
  have reverseInvariant (xs : List A) : p xs.reverse := by
    induction xs with
    | nil => exact empty
    | cons a xs ih =>
      rw [List.reverse_cons]
      exact append xs.reverse a ih
  intro xs
  simpa only [List.reverse_reverse] using reverseInvariant xs.reverse

/-- The state after every nonempty list of replies. Only its length and its
last value survive, not a guessed formula for some selected registers. -/
theorem last_reply_exact (u : Update w I R) (kills : KillsPrior u)
    (x : Vector w I) (rs : List R) (last : R) :
    u.run x (rs++[last]) = add (iterate u.base (rs.length+1) x) (u.inject last) := by
  refine snocInduction (p:=fun ys => ∀ last,
    u.run x (ys++[last]) = add (iterate u.base (ys.length+1) x) (u.inject last))
    (fun _ => rfl) ?_ rs last
  intro ys previous ih last
  have before := ih previous
  rw [Update.run,List.foldl_append,List.foldl_cons,List.foldl_nil,
      ←Update.run,before,step_from_injected u kills]
  simp only [List.length_append,List.length_singleton]
  rfl

private theorem add_offset_iff (x extra : Vector w I) :
    add x extra = x ↔ extra = zero := by
  constructor
  · intro same
    funext i
    have eq := congrArg (fun v => v-x i) (congrFun same i)
    change (x i + extra i)-x i = x i-x i at eq
    rw [BitVec.add_comm,BitVec.add_sub_cancel,BitVec.sub_self] at eq
    exact eq
  · intro gone
    funext i
    simp [add,gone,zero]

/-- Compare the same final response in two worlds. There are no unknown
terms from the common prefix or the common baseline left in the difference. -/
theorem first_reply_delta (u : Update w I R) (r0 : R) (norm : u.inject r0 = zero)
    (x : Vector w I) (first last : R) :
    u.run x [first,last] =
      add (u.run x [r0,last]) (u.linear.apply (u.inject first)) := by
  funext i
  simp only [Update.run,List.foldl_cons,List.foldl_nil,Update.step,Update.base,
    norm,u.linear.preservesAdd,u.linear.preservesZero,add,zero]
  ac_rfl

/-- The condition is exact on the scope of arbitrary supplied reply
histories, provided one allowed reference reply has zero injection. -/
theorem two_reply_criterion (u : Update w I R) (r0 : R) (norm : u.inject r0 = zero) :
    KillsPrior u ↔ ∀ x : Vector w I, ∀ first last,
      u.run x [first,last] = u.run x [r0,last] := by
  constructor
  · intro kills x first last
    rw [first_reply_delta u r0 norm]
    exact (add_offset_iff _ _).mpr (kills first)
  · intro same first
    have eq := same zero first r0
    rw [first_reply_delta u r0 norm] at eq
    exact (add_offset_iff _ _).mp eq

theorem earlier_reply_counterexample (u : Update w I R) (r0 r last : R) (x : Vector w I)
    (norm : u.inject r0 = zero) (changed : u.linear.apply (u.inject r) ≠ zero) :
    u.run x [r,last] ≠ u.run x [r0,last] := by
  rw [first_reply_delta u r0 norm]
  exact fun agree => changed ((add_offset_iff _ _).mp agree)

/-- Addresses are exact on all successful histories, independently of
whether response elimination is possible for other live state. -/
theorem address_exact (u : Update w I R) (h : Vector w I → BitVec w) (stride : BitVec w)
    (one : ∀ x r, h (u.step x r) = h x + stride) (x : Vector w I) (rs : List R) :
    h (u.run x rs) = h x + BitVec.ofNat w rs.length * stride := by
  refine snocInduction (p:=fun ys => h (u.run x ys) = h x + BitVec.ofNat w ys.length * stride)
    (by simp [Update.run]) ?_ rs
  intro ys last ih
  have ordered : u.run x (ys++[last]) = u.step (u.run x ys) last := by simp [Update.run]
  rw [ordered,one,ih,List.length_append,List.length_singleton,BitVec.ofNat_add,
    BitVec.add_mul,BitVec.one_mul,BitVec.add_assoc]

theorem address_criterion (u : Update w I R) (h : Vector w I → BitVec w) (stride : BitVec w) :
    (∀ x rs, h (u.run x rs) = h x + BitVec.ofNat w rs.length * stride) ↔
      (∀ x r, h (u.step x r) = h x + stride) := by
  constructor
  · intro law x r
    simpa [Update.run] using law x [r]
  · intro law x rs
    exact address_exact u h stride law x rs

end Sods.ReadSeries

#print axioms Sods.ReadSeries.last_reply_exact
#print axioms Sods.ReadSeries.two_reply_criterion
#print axioms Sods.ReadSeries.earlier_reply_counterexample
#print axioms Sods.ReadSeries.address_criterion

/-!
## First event is independent of state reconstruction

This section uses **funded whole-lap slots**, not x86 instruction debit.
An internal instruction cut still needs its own source projection.
A denied load attempts its slot but completes no lap; a zero reply
completes the slot and takes the branch even on the last funded slot.
-/
namespace Sods.ReadSeries.Slots

inductive Reply (V E : Type) where
  | value (data : V)
  | denied (why : E)

inductive Boundary (E : Type) where
  | budget
  | taken
  | fault (why : E)

structure Cut (E : Type) where
  attempted : Nat
  completed : Nat
  boundary : Boundary E

def Cut.charge {E : Type} (n : Nat) (c : Cut E) : Cut E :=
  ⟨n+c.attempted,n+c.completed,c.boundary⟩

def scan {V E : Type} (hit : V → Bool) (read : Nat → Reply V E) : Nat → Nat → Cut E
  | 0,_ => ⟨0,0,.budget⟩
  | fuel+1,i =>
    match read i with
    | .denied why => ⟨1,0,.fault why⟩
    | .value data => if hit data then ⟨1,1,.taken⟩
                     else (scan hit read fuel (i+1)).charge 1

def Clear {V E : Type} (hit : V → Bool) (q : Reply V E) : Prop :=
  ∃ v, q = .value v ∧ hit v = false

theorem clear_prefix {V E : Type} (hit : V → Bool) (read : Nat → Reply V E)
    (n fuel start : Nat) (clear : ∀ j<n, Clear hit (read (start+j))) :
    scan hit read (n+fuel) start = (scan hit read fuel (start+n)).charge n := by
  induction n generalizing start with
  | zero =>
    rw [Nat.zero_add,Nat.add_zero]
    cases scan hit read fuel start
    simp [Cut.charge]
  | succ n ih =>
    obtain ⟨v,first,plain⟩ := clear 0 (by omega)
    simp only [Nat.add_zero] at first
    have rest (j : Nat) (hj : j < n) : Clear hit (read (start+1+j)) := by
      have eq : start+1+j = start+(j+1) := by omega
      rw [eq]
      exact clear (j+1) (by omega)
    rw [Nat.succ_add,scan,first]
    simp only [plain,Bool.false_eq_true,if_false]
    rw [ih (start+1) rest]
    have eq : start+1+n = start+(n+1) := by omega
    rw [eq]
    cases scan hit read fuel (start+(n+1))
    simp [Cut.charge]
    omega

/-- The last funded branch is still observable. A fuel boundary does not
win a tie with an event whose entire slot was already funded. -/
theorem last_funded_hit {V E : Type} (hit : V → Bool) (read : Nat → Reply V E)
    (n start : Nat) (clear : ∀ j<n, Clear hit (read (start+j)))
    (v : V) (reply : read (start+n) = .value v) (chosen : hit v = true) :
    scan hit read (n+1) start = ⟨n+1,n+1,.taken⟩ := by
  rw [clear_prefix hit read n 1 start clear,scan,reply]
  simp [chosen,Cut.charge]

/-- Stop on the first denied load; it never completes its lap. With only
n slots funded, the denied load is not attempted at all. -/
theorem first_denied {V E : Type} (hit : V → Bool) (read : Nat → Reply V E)
    (n fuel start : Nat) (clear : ∀ j<n, Clear hit (read (start+j)))
    (why : E) (reply : read (start+n) = .denied why) :
    scan hit read (n+fuel+1) start = ⟨n+1,n,.fault why⟩ ∧
    scan hit read n start = ⟨n,n,.budget⟩ := by
  constructor
  · rw [Nat.add_assoc,clear_prefix hit read n (fuel+1) start clear,scan,reply]
    simp [Cut.charge]
  · have eq := clear_prefix hit read n 0 start clear
    simpa [scan,Cut.charge] using eq

end Sods.ReadSeries.Slots

#print axioms Sods.ReadSeries.Slots.last_funded_hit
#print axioms Sods.ReadSeries.Slots.first_denied

/-!
## What cannot be dropped without an admitted index

Assume the relevant addresses are distinct and their possible replies can
vary independently. Each cell may or may not cause the first event.
Observe the first index, not just the final value after known-good reads.
On the all-clear history, an unprobed rank is a two-world counterexample.
This is an information *work* bound; the addresses can still be queried in
parallel. An index, an alias, or a proof that an event is impossible changes
the input model.
-/
namespace Sods.ReadSeries.FirstEvent

abbrev Memory (n : Nat) := Fin n → Bool

def first {n : Nat} (f : Memory n) : Option (Fin n) :=
  (List.finRange n).find? f

def clear {n : Nat} : Memory n := fun _ => false

def only {n : Nat} (rank : Fin n) : Memory n := fun i => decide (i = rank)

inductive Reader (n : Nat) where
  | answer (out : Option (Fin n))
  | probe (rank : Fin n) (resume : Bool → Reader n)

def Reader.evaluate {n : Nat} (f : Memory n) : Reader n → Option (Fin n)
  | .answer x => x
  | .probe i rest => (rest (f i)).evaluate f

def Reader.asked {n : Nat} (f : Memory n) : Reader n → List (Fin n)
  | .answer _ => []
  | .probe i rest => i::(rest (f i)).asked f

private theorem replay {n : Nat} (f g : Memory n) (p : Reader n)
    (agree : ∀ i ∈ p.asked f, f i = g i) :
    p.asked f = p.asked g ∧ p.evaluate f = p.evaluate g := by
  induction p with
  | answer x => exact ⟨rfl,rfl⟩
  | probe i rest ih =>
    have same := agree i List.mem_cons_self
    have tail := ih (f i) (fun j member => agree j (List.mem_cons_of_mem _ member))
    change (i::(rest (f i)).asked f = i::(rest (g i)).asked g) ∧
      (rest (f i)).evaluate f = (rest (g i)).evaluate g
    rw [←same,tail.1,tail.2]
    exact ⟨rfl,rfl⟩

theorem first_clear {n : Nat} : first (clear : Memory n) = none := by
  rw [first,List.find?_eq_none]
  simp [clear]

theorem first_only {n : Nat} (i : Fin n) : first (only i) = some i := by
  unfold first
  cases found : (List.finRange n).find? (only i) with
  | none =>
    have notHit := List.find?_eq_none.mp found i (List.mem_finRange i)
    simp [only] at notHit
  | some j =>
    have proof := List.find?_some found
    simp [only] at proof
    subst j
    rfl

theorem omitted_rank_witness {n : Nat} (p : Reader n) (i : Fin n)
    (unseen : i ∉ p.asked clear) :
    p.asked clear = p.asked (only i) ∧
    p.evaluate clear = p.evaluate (only i) ∧
    first (clear : Memory n) ≠ first (only i) := by
  have same : ∀ j ∈ p.asked clear, clear j = only i j := by
    intro j known
    have ne : j ≠ i := fun eq => unseen (eq ▸ known)
    simp [clear,only,ne]
  have replayed := replay clear (only i) p same
  exact ⟨replayed.1,replayed.2,by rw [first_clear,first_only]; intro bad; cases bad⟩

/-- Even an adaptive reader must query every possible event cell on the
all-clear path if it is correct for all allowed memory worlds. -/
theorem exact_must_inspect {n : Nat} (p : Reader n)
    (correct : ∀ f, p.evaluate f = first f) (i : Fin n) : i ∈ p.asked clear := by
  by_cases seen : i ∈ p.asked clear
  · exact seen
  · obtain ⟨_,same,falseResult⟩ := omitted_rank_witness p i seen
    rw [correct,correct] at same
    exact False.elim (falseResult same)

end Sods.ReadSeries.FirstEvent

#print axioms Sods.ReadSeries.FirstEvent.omitted_rank_witness
#print axioms Sods.ReadSeries.FirstEvent.exact_must_inspect
