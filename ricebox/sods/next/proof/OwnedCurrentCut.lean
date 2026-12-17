import Std

namespace Sods.OwnedCurrentCut

/-- Verification has already established the immutable quiet prefix and
the first boundary. An unsupported boundary is not a guest fault. -/
inductive Edge where
  | service | outside
  deriving DecidableEq

inductive Stop where
  | budget | offer | outside
  deriving DecidableEq

structure Cut where
  used : Nat
  retired : Nat
  stop : Stop

def cut (quiet fuel : Nat) (edge : Edge) : Cut :=
  if fuel ≤ quiet then ⟨fuel,fuel,.budget⟩
  else match edge with
    | .service => ⟨quiet+1,quiet,.offer⟩
    | .outside => ⟨quiet,quiet,.outside⟩

theorem unfunded (quiet : Nat) (edge : Edge) : cut quiet 0 edge = ⟨0,0,.budget⟩ := by
  simp [cut]

theorem offer_iff (quiet fuel : Nat) (edge : Edge) :
    (cut quiet fuel edge).stop = .offer ↔ quiet < fuel ∧ edge = .service := by
  cases edge <;> by_cases funded : fuel ≤ quiet
  all_goals simp [cut,funded,Nat.lt_of_not_ge,Nat.not_lt_of_ge]

theorem outside_iff (quiet fuel : Nat) (edge : Edge) :
    (cut quiet fuel edge).stop = .outside ↔ quiet < fuel ∧ edge = .outside := by
  cases edge <;> by_cases funded : fuel ≤ quiet
  all_goals simp [cut,funded,Nat.lt_of_not_ge,Nat.not_lt_of_ge]

theorem retirement (quiet fuel : Nat) (edge : Edge) :
    (cut quiet fuel edge).retired = min quiet fuel := by
  by_cases h : fuel ≤ quiet
  · simp [cut,h,Nat.min_eq_right h]
  · cases edge <;> simp [cut,h,Nat.min_eq_left (Nat.le_of_lt (Nat.lt_of_not_ge h))]

/-- The already-funded quiet prefix needs no replay or new authority.
The same checked edge has the same stop after a split within that prefix. -/
theorem split (quiet fuel paid : Nat) (edge : Edge)
    (withinQuiet : paid ≤ quiet) (withinFuel : paid ≤ fuel) :
    let remaining := cut (quiet-paid) (fuel-paid) edge
    cut quiet fuel edge =
      ⟨paid + remaining.used, paid + remaining.retired, remaining.stop⟩ := by
  have h : fuel ≤ quiet ↔ fuel-paid ≤ quiet-paid := by omega
  by_cases within : fuel ≤ quiet
  · have tail := h.mp within
    simp [cut,within,tail]
    omega
  · have beyond : ¬ fuel-paid ≤ quiet-paid := fun x => within (h.mpr x)
    cases edge <;> simp [cut,within,beyond] <;> omega

#print axioms unfunded
#print axioms offer_iff
#print axioms outside_iff
#print axioms retirement
#print axioms split

end Sods.OwnedCurrentCut
