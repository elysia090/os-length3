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

-- In the admitted scalar word interval, every defined flag operand is
-- known and no instruction reads incoming flags.
def nextUnknown (previous preserved undefinedNow : BitVec 64) : BitVec 64 :=
  (previous &&& preserved) ||| undefinedNow

theorem unknown_composition (u p q a b : BitVec 64) :
    nextUnknown (nextUnknown u p a) q b =
      nextUnknown u (p &&& q) (nextUnknown a q b) := by
  simp only [nextUnknown,BitVec.and_or_distrib_right,BitVec.and_assoc,BitVec.or_assoc]

/-- The canonical observed word only contains known bits. Two legal
completions of a missing AF have the identical projection, so a raw save
cannot be supplied uniformly. No physical AF value is selected. -/
theorem unknownAfCannotGiveRawWord (observed : BitVec 64)
    (canonical : observed &&& 0x10 = 0) :
    ¬ ∃ value, ∀ actual : BitVec 64, actual &&& ~~~0x10 = observed → actual = value := by
  let af : BitVec 64 := 0x10
  have base : observed &&& ~~~af = observed := calc
    _ = (observed &&& ~~~af) ||| 0 := BitVec.or_zero.symm
    _ = (observed &&& ~~~af) ||| (observed &&& af) := by rw [show observed &&& af = 0 from canonical]
    _ = observed &&& (~~~af ||| af) := BitVec.and_or_distrib_left.symm
    _ = observed := by rw [BitVec.not_or_self,BitVec.and_allOnes]
  have other : (observed ||| af) &&& ~~~af = observed := by
    rw [BitVec.and_or_distrib_right,base,BitVec.and_not_self]
    exact BitVec.or_zero
  rintro ⟨value,chosen⟩
  have same := (chosen _ other).trans (chosen _ base).symm
  have bit := congrArg (fun flags : BitVec 64 => flags &&& af) same
  have clean : observed &&& af = 0 := canonical
  simp only [BitVec.and_or_distrib_right,clean,BitVec.and_self] at bit
  exact (by decide : af ≠ 0) (BitVec.zero_or.symm.trans bit)

#print axioms unknown_composition
#print axioms unknownAfCannotGiveRawWord

end Sods.OwnedCurrentCut
