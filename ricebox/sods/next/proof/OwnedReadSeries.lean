import Std

namespace Sods.OwnedReadSeries

/-- For a positive lap, the load is the first paid cell and the branch
is the last. An incomplete funded lap may observe a zero without exiting. -/
theorem load_funded_iff (i k r lap : Nat) (remainder : r < lap) :
    i * lap < k * lap + r ↔ i < k + (if r = 0 then 0 else 1) := by
  have positive : 0 < lap := by omega
  rcases Nat.lt_trichotomy i k with before | equal | after
  · have h := Nat.mul_lt_mul_of_pos_right before positive
    constructor <;> intro _ <;> omega
  · subst i
    by_cases h : r = 0 <;> simp [h] <;> omega
  · have h := Nat.mul_le_mul_right lap (Nat.succ_le_of_lt after)
    rw [Nat.succ_mul] at h
    by_cases hr : r=0 <;> simp [hr] <;> omega

theorem branch_funded_iff (i k r lap : Nat) (remainder : r < lap) :
    (i+1) * lap ≤ k * lap + r ↔ i < k := by
  constructor
  · intro eligible
    by_cases h : i < k
    · exact h
    · have k_le : k ≤ i := by omega
      have later := Nat.mul_le_mul_right lap (Nat.succ_le_succ k_le)
      rw [Nat.succ_mul, Nat.succ_eq_add_one] at later
      omega
  · intro earlier
    have h := Nat.mul_le_mul_right lap (Nat.succ_le_of_lt earlier)
    rw [Nat.succ_eq_add_one] at h
    omega

/-- An interior resume spends the already-owned suffix, not another
load at the top of the same lap. New demands use only the remaining fuel. -/
theorem funded_interior (q suffix k r lap i : Nat)
    (afterSuffix : suffix ≤ q) (quotient : q-suffix = k*lap+r) (remainder : r < lap) :
    suffix + i*lap < q ↔ i < k + (if r=0 then 0 else 1) := by
  have shift : suffix + i*lap < q ↔ i*lap < q-suffix := by omega
  rw [shift,quotient,load_funded_iff i k r lap remainder]

/-- The first denial may charge its attempt but not retire the load. A
zero can select an exit only once the branch is paid; otherwise the
same owner retains the observed word for the paid interior cut. -/
theorem denial_and_zero_debits (i k r lap : Nat) (remainder : r < lap) :
    let q := k*lap+r
    (i*lap+1 ≤ q ↔ i < k + (if r=0 then 0 else 1)) ∧
    ((i+1)*lap ≤ q ↔ i<k) := by
  dsimp
  rw [Nat.succ_le_iff,load_funded_iff i k r lap remainder,branch_funded_iff i k r lap remainder]
  simp

/-- Indexed summaries promise zero/nonzero answers only on their
covered readable prefix. Instantiating V with Bool describes an exact
zero predicate, not an unknown nonzero word. The live suffix keeps the
exact owner reply. -/
def replies {V E : Type} (covered : Nat) (hint : Nat → V)
    (owner : Nat → Except E V) (i : Nat) : Except E V :=
  if i < covered then .ok (hint i) else owner i

theorem splice_only_with_authority {V E : Type} (covered : Nat) (hint : Nat → V)
    (owner : Nat → Except E V) (exact : ∀ i < covered, owner i = .ok (hint i)) :
    replies covered hint owner = owner := by
  funext i
  by_cases h : i<covered
  · simp [replies,h,exact i h]
  · simp [replies,h]

/-- Refresh precisely the changed qword's zero fact, preserving all
others. For byte writes the owner first recomputes the affected words. -/
def refresh {V : Type} (before : Nat → V) (slot : Nat) (value : V) (i : Nat) : V :=
  if i=slot then value else before i

theorem refresh_exact {V : Type} (before : Nat → V) (hint : Nat → Bool) (zero : V → Bool)
    (exact : ∀ i, hint i = zero (before i)) (slot : Nat) (value : V) :
    ∀ i, refresh hint slot (zero value) i = zero (refresh before slot value i) := by
  intro i
  by_cases h : i=slot <;> simp [refresh,h,exact]

#print axioms load_funded_iff
#print axioms branch_funded_iff
#print axioms funded_interior
#print axioms denial_and_zero_debits
#print axioms splice_only_with_authority
#print axioms refresh_exact

end Sods.OwnedReadSeries
