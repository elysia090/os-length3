import Init.Omega

namespace Sods.ProtectedLongSegments

inductive Register
  | cs | ss | data
  deriving DecidableEq

inductive Route
  | refused | null | gdt
  deriving DecidableEq

-- Data represents DS, ES, FS and GS; the common observable is the selector.
-- Hidden FS/GS bases are not observations authorized by this effect.
def route (long : Bool) (r : Register) (cpl sel : Nat) : Route :=
  if r = .cs then .refused
  else if sel < 4 then
    if r = .ss ∧ (long = false ∨ 3 ≤ cpl ∨ sel ≠ cpl) then .refused
    else .null
  else if long ∧ cpl = 0 ∧ sel % 8 = 0 then .gdt
  else .refused

theorem nullIsIndexZeroAndNotLdt (sel : Nat) :
    sel < 4 ↔ sel / 8 = 0 ∧ sel % 8 < 4 := by omega

theorem nullRouteExactly (long : Bool) (r : Register) (cpl sel : Nat) :
    route long r cpl sel = .null ↔
      sel < 4 ∧ r ≠ .cs ∧ (r = .ss → long = true ∧ cpl < 3 ∧ sel = cpl) := by
  cases r <;> cases long <;> by_cases h : sel < 4 <;> simp [route,h]
  all_goals split <;> simp_all <;> omega

theorem nullSelectorNeverRequiresDescriptor (long : Bool) (r : Register) (cpl sel : Nat)
    (h : sel < 4) : route long r cpl sel ≠ .gdt := by
  cases r <;> cases long <;> simp [route,h]
  all_goals split <;> simp_all

-- A sampled low-16 selector is universally determined exactly when at
-- least 16 input bits are known; 0 vs 2^known is the converse witness.
theorem selectorProjectionExactly (known : Nat) :
    (∀ x y, x % 2^known = y % 2^known → x % 2^16 = y % 2^16) ↔ 16 ≤ known := by
  constructor
  · intro same
    by_cases enough : 16 ≤ known
    · exact enough
    have small : known < 16 := by omega
    have bound : 2^known < 2^16 := Nat.pow_lt_pow_right (by decide) small
    have positive : 0 < 2^known := Nat.pow_pos (by decide)
    have contra := same 0 (2^known) (by simp)
    simp only [Nat.zero_mod,Nat.mod_eq_of_lt bound] at contra
    omega
  · intro enough x y hx
    have d : 2^16 ∣ 2^known := Nat.pow_dvd_pow _ enough
    rw [← Nat.mod_mod_of_dvd x d, ← Nat.mod_mod_of_dvd y d, hx]

-- A single guest base cannot in general be read back from the post-null
-- selector on a vendor-neutral profile: the other completion disagrees.
def postNull (selector prior : Nat) (clears : Bool) : Nat × Nat :=
  (selector, if clears then 0 else prior)

theorem bothCompletionsDiscloseSameSelector (s b : Nat) :
    (postNull s b true).1 = (postNull s b false).1 := rfl

theorem hiddenBaseDoesNotFactorThroughVisibleNull (s b : Nat) (nonzero : b ≠ 0) :
    ¬ ∃ get : Nat → Nat, ∀ clears, get (postNull s b clears).1 = (postNull s b clears).2 := by
  rintro ⟨get,h⟩
  have zero := h true
  have old := h false
  change get s = 0 at zero
  change get s = b at old
  exact nonzero (old.symm.trans zero)

structure Cut where
  pc : Nat
  retired : Nat
  ssShadow : Bool
  deriving DecidableEq

-- This is the separately checked publication decision for the effect;
-- a preceding already checked quiet prefix is not rolled back.
def publish (budget length : Nat) (admitted : Bool) (r : Register) (before : Cut) : Cut :=
  if budget > 0 ∧ admitted = true then
    ⟨before.pc + length,before.retired + 1,decide (r = .ss)⟩
  else before

theorem unretiredEffectKeepsCut (fuel n : Nat) (admitted : Bool) (r : Register) (before : Cut)
    (h : fuel = 0 ∨ admitted = false) : publish fuel n admitted r before = before := by
  rcases h with h | h <;> simp [publish,h]

theorem fundedEffectPublishesExactlyOne (fuel n : Nat) (r : Register) (before : Cut)
    (funded : 0 < fuel) :
    publish fuel n true r before = ⟨before.pc+n,before.retired+1,decide (r = .ss)⟩ := by
  simp [publish,funded]

theorem followingRetirementConsumesShadow (p q m n : Nat) (before : Cut) (r : Register)
    (hp : 0 < p) (hq : 0 < q) (notStack : r ≠ .ss) :
    (publish q n true r (publish p m true .ss before)).ssShadow = false := by
  simp [publish,hp,hq,notStack]

end Sods.ProtectedLongSegments
