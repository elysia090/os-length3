import Std

namespace Sods.CountedRead

abbrev Word := BitVec 64

/-- Derive rank views from one ordered quiet lap in a finite word model. -/
def orbit {S : Type} (next : S → S) : Nat → S → S
  | 0, x => x
  | n+1, x => next (orbit next n x)

theorem invariant_at {S P : Type} (next : S → S) (p : S → P)
    (invariant : ∀ x, p (next x) = p x) (rank : Nat) (x : S) :
    p (orbit next rank x) = p x := by
  induction rank with
  | zero => rfl
  | succ rank ih => rw [orbit, invariant, ih]

theorem address_at {S : Type} (next : S → S) (address stride : S → Word)
    (advance : ∀ x, address (next x) = address x + stride x)
    (fixed : ∀ x, stride (next x) = stride x) (rank : Nat) (x : S) :
    address (orbit next rank x) = address x + BitVec.ofNat 64 rank * stride x := by
  induction rank with
  | zero => simp [orbit, BitVec.zero_mul]
  | succ rank ih =>
    rw [orbit, advance, ih, invariant_at next stride fixed, BitVec.ofNat_add,
      BitVec.add_mul, BitVec.one_mul, BitVec.add_assoc]

theorem counter_at {S : Type} (next : S → S) (count : S → Word)
    (decrease : ∀ x, count (next x) = count x - 1)
    (rank : Nat) (x : S) :
    count (orbit next rank x) = count x - BitVec.ofNat 64 rank := by
  induction rank with
  | zero => simp [orbit, BitVec.sub_zero]
  | succ rank ih =>
    rw [orbit, decrease, ih, BitVec.ofNat_add, BitVec.sub_sub]
    rfl

theorem unsigned_count_at {S : Type} (next : S → S) (count : S → Word)
    (decrease : ∀ x, count (next x) = count x - 1)
    (rank : Nat) (x : S) (funding : rank ≤ (count x).toNat) :
    (count (orbit next rank x)).toNat = (count x).toNat - rank := by
  have bound : rank < 2^64 := Nat.lt_of_le_of_lt funding (count x).isLt
  have h : (BitVec.ofNat 64 rank).toNat = rank := by
    rw [BitVec.toNat_ofNat, Nat.mod_eq_of_lt bound]
  rw [counter_at next count decrease, BitVec.toNat_sub_of_le, h]
  rw [BitVec.le_def, h]
  exact funding

/-- Fixed stride and a data-test view invariant give exactly the same
ordered observations, including denial, as pulling through every lap.
The response evaluator can test either branch sense and any selected bit
width; it consumes the same width-checked owner result on both sides. -/
theorem read_at {S P R Q : Type} (next : S → S) (address stride : S → Word)
    (advance : ∀ x, address (next x) = address x + stride x)
    (fixed : ∀ x, stride (next x) = stride x)
    (base : S → P) (constant : ∀ x, base (next x) = base x)
    (read : Word → R) (classify : P → R → Q) (rank : Nat) (x : S) :
    classify (base (orbit next rank x)) (read (address (orbit next rank x))) =
      classify (base x) (read (address x + BitVec.ofNat 64 rank * stride x)) := by
  rw [address_at next address stride advance fixed, invariant_at next base constant]

/-- The first potentially unavailable observation is not touched if its
instruction does not belong to the grant. Arithmetic here is exact Nat;
an implementation may first compare via quotient/remainder before doing
any word-sized product. -/
def probeBound (remaining fuel lap read : Nat) : Nat :=
  min remaining (fuel / lap + if read < fuel % lap then 1 else 0)

theorem funded_probe_iff (remaining fuel lap read rank : Nat)
    (positive : 0 < lap) (within : read < lap) :
    rank < probeBound remaining fuel lap read ↔
      rank < remaining ∧ rank*lap + read < fuel := by
  have split : fuel / lap * lap + fuel % lap = fuel := Nat.div_add_mod' fuel lap
  have rem : fuel % lap < lap := Nat.mod_lt _ positive
  unfold probeBound
  rw [Nat.lt_min]
  constructor
  · rintro ⟨active, clipped⟩
    refine ⟨active,?_⟩
    by_cases hrem : read < fuel % lap
    · simp only [if_pos hrem] at clipped
      have le : rank * lap ≤ fuel / lap * lap :=
        Nat.mul_le_mul_right lap (by omega)
      omega
    · simp only [if_neg hrem, Nat.add_zero] at clipped
      have le : (rank+1)*lap ≤ fuel/lap*lap :=
        Nat.mul_le_mul_right lap (by omega)
      rw [Nat.add_mul, Nat.one_mul] at le
      omega
  · rintro ⟨active, paid⟩
    refine ⟨active,?_⟩
    by_cases hrem : read < fuel % lap
    · simp only [if_pos hrem]
      by_cases h : rank < fuel / lap + 1
      · exact h
      have le : (fuel/lap+1)*lap ≤ rank*lap :=
        Nat.mul_le_mul_right lap (by omega)
      rw [Nat.add_mul, Nat.one_mul] at le
      omega
    · simp only [if_neg hrem, Nat.add_zero]
      by_cases h : rank < fuel / lap
      · exact h
      have le : fuel/lap*lap ≤ rank*lap :=
        Nat.mul_le_mul_right lap (by omega)
      omega

/-- A matching read reaches the branch endpoint only with an additional
funded branch attempt. Before then the ordinary budget cut wins. -/
theorem match_clips_to_funded_branch (fuel lap rank branch : Nat) :
    branch < min (fuel - rank*lap) lap ↔ branch < lap ∧ rank*lap+branch < fuel := by
  rw [Nat.lt_min]
  omega

/-- A fault publishes only the earlier architectural prefix: it charges
the attempted read but never retires it. Neither the charged attempt nor
the prior prefix can exceed the grant. -/
theorem denial_accounting (remaining fuel lap read rank : Nat)
    (positive : 0 < lap) (within : read < lap)
    (selected : rank < probeBound remaining fuel lap read) :
    rank*lap+read+1 ≤ fuel ∧ rank*lap+read < rank*lap+read+1 := by
  have h := ((funded_probe_iff remaining fuel lap read rank positive within).mp selected).2
  omega

/-- Full-lap replies can be left out of the state evolution exactly
when the chosen quiet summary kills their effects on the next head.
Terminal and partial laps still apply their checked local data effect. -/
def replay {S R : Type} (lap : S → R → S) (x : S) (replies : List R) : S :=
  replies.foldl lap x

theorem replay_eq_power {S R : Type} (step : S → R → S) (next : S → S)
    (erased : ∀ x r, step x r = next x)
    (x : S) (replies : List R) :
    replay step x replies = orbit next replies.length x := by
  induction replies generalizing x with
  | nil => rfl
  | cons r rest ih =>
    have shift : ∀ n y, orbit next n (next y) = next (orbit next n y) := by
      intro n y
      induction n with
      | zero => rfl
      | succ n ih => rw [orbit, ih, orbit]
    simp only [replay, List.foldl_cons, List.length_cons]
    change replay step (step x r) rest = _
    rw [erased, ih, shift]
    rfl

/-- Equal selected addresses really permit a single owner lookup when
the owner is stable and the test observables come from its response. -/
theorem zero_stride_reuses_observation {S P R Q : Type} (next : S → S)
    (address stride : S → Word) (advance : ∀ x, address (next x) = address x + stride x)
    (fixed : ∀ x, stride (next x) = stride x)
    (base : S → P) (constant : ∀ x, base (next x) = base x)
    (read : Word → R) (classify : P → R → Q)
    (rank : Nat) (x : S) (same : stride x = 0) :
    classify (base (orbit next rank x)) (read (address (orbit next rank x))) =
      classify (base x) (read (address x)) := by
  rw [read_at next address stride advance fixed base constant read classify rank x, same]
  simp [BitVec.mul_zero]

example : probeBound 11 31 7 2 = 5 := by decide
example : probeBound 11 30 7 2 = 4 := by decide
example : probeBound 0 65536 7 2 = 0 := by decide

/-- One event in source-ordered rank/branch layout. Same-rank guards
can both hold; the first funded occurrence wins, not any match in an
unordered set. The read authorization is checked separately. -/
structure Site where
  rank : Nat
  slot : Nat
  matched : Bool

def fires (remaining fuel lap : Nat) (e : Site) : Bool :=
  decide (e.rank < remaining ∧ e.rank*lap+e.slot < fuel) && e.matched

theorem first_ordered_exit (sites : List Site) (remaining fuel lap i : Nat) :
    sites.findIdx? (fires remaining fuel lap) = some i ↔
      ∃ h : i < sites.length,
        fires remaining fuel lap sites[i] ∧
        ∀ j (hj : j < i), ¬ fires remaining fuel lap (sites[j]'(Nat.lt_trans hj h)) :=
  List.findIdx?_eq_some_iff_getElem

theorem selected_exit_is_paid (sites : List Site) (remaining fuel lap i : Nat)
    (selected : sites.findIdx? (fires remaining fuel lap) = some i) :
    ∃ h : i < sites.length,
      sites[i].rank < remaining ∧ sites[i].rank*lap+sites[i].slot < fuel := by
  obtain ⟨h, fired, _⟩ := (first_ordered_exit sites remaining fuel lap i).mp selected
  exact ⟨h, (by simpa [fires] using (Bool.and_eq_true_iff.mp fired).1)⟩

#print axioms first_ordered_exit
#print axioms selected_exit_is_paid
#print axioms address_at
#print axioms unsigned_count_at
#print axioms read_at
#print axioms funded_probe_iff
#print axioms match_clips_to_funded_branch
#print axioms denial_accounting
#print axioms replay_eq_power
#print axioms zero_stride_reuses_observation

end Sods.CountedRead
