import Affine

/-!
# When a difference terminates, and when to power it instead

The nilpotence theorem assumes actual reduction modulo two: reducing a transfer
application is the same as applying the low-bit transfer to the reduced input.
It does not assume nilpotence is preserved by arbitrary low-bit dependence.
-/
namespace Sods.Affine
variable {w : Nat} {I : Type}

def low (x : Vector w I) : Vector 1 I := fun i => BitVec.ofNat 1 (x i).toNat
private def fromLow (x : Vector 1 I) : Vector w I := fun i => BitVec.ofNat w (x i).toNat

private theorem low_zero : low (zero : Vector w I) = zero := by
  funext i
  simp [low, zero]

private theorem from_low_surjective (positive : 0 < w) (x : Vector 1 I) :
    low (fromLow (w := w) x) = x := by
  funext i
  have small : (x i).toNat < 2 := (x i).isLt
  have upper : 1 < 2^w := Nat.one_lt_two_pow (by omega)
  have fits : (x i).toNat < 2^w := by omega
  change BitVec.ofNat 1 ((x i).toNat % 2^w) = x i
  rw [Nat.mod_eq_of_lt fits, BitVec.ofNat_toNat, BitVec.setWidth_eq]

private theorem low_zero_factors (x : Vector w I) (even : low x = zero) :
    ∃ y : Vector w I, x = scale 2 y := by
  refine ⟨fun i => BitVec.ofNat w ((x i).toNat / 2), ?_⟩
  funext i
  have rem := congrArg (fun f : Vector 1 I => (f i).toNat) even
  change (x i).toNat % 2 = 0 at rem
  have parts := Nat.mod_add_div (x i).toNat 2
  have parts' : 2 * ((x i).toNat / 2) = (x i).toNat := by omega
  change x i = BitVec.ofNat w 2 * BitVec.ofNat w ((x i).toNat / 2)
  rw [← BitVec.ofNat_mul, parts', BitVec.ofNat_toNat, BitVec.setWidth_eq]

private theorem modulus_scales_to_zero (x : Vector w I) :
    scale (2^w) x = zero := by
  funext i
  have modulus : BitVec.ofNat w (2^w) = 0 := by
    apply BitVec.eq_of_toNat_eq
    simp
  simp [scale, zero, modulus]

/-- The hypothesis must hold for every input, not only for an observed trace. -/
def ReducesTo (full : Transfer w I) (bit : Transfer 1 I) : Prop :=
  ∀ x, low (full.apply x) = bit.apply (low x)

theorem reduction_commutes_with_iteration (full : Transfer w I) (bit : Transfer 1 I)
    (agrees : ReducesTo full bit) (n : Nat) (x : Vector w I) :
    low (iterate full.apply n x) = iterate bit.apply n (low x) := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [iterate]
    rw [agrees _, ih]

private theorem even_power (t : Transfer w I)
    (even : ∀ x, ∃ y, t.apply x = scale 2 y) (n : Nat) (x : Vector w I) :
    ∃ y, iterate t.apply n x = scale (2^n) y := by
  induction n with
  | zero =>
    refine ⟨x, ?_⟩
    change x = scale 1 x
    funext i
    change x i = 1#w * x i
    simp
  | succ n ih =>
    obtain ⟨y, hy⟩ := ih
    obtain ⟨z, hz⟩ := even y
    exact ⟨z, by rw [iterate, hy, t.preservesScale, hz, scale_product, Nat.pow_succ]⟩

/-- If the low-bit transfer vanishes after `k` laps, the full transfer
vanishes after at most `width * k`. Each such block contributes one exact
factor of two; no inversion modulo an even modulus is involved. -/
theorem low_nilpotence_lifts (full : Transfer w I) (bit : Transfer 1 I)
    (agrees : ReducesTo full bit) (k : Nat)
    (vanishes : ∀ x, iterate bit.apply k x = zero) (x : Vector w I) :
    iterate full.apply (w * k) x = zero := by
  have block : ∀ v, ∃ y, (full.power k).apply v = scale 2 y := by
    intro v
    rw [full.power_correct]
    apply low_zero_factors
    rw [reduction_commutes_with_iteration full bit agrees, vanishes]
  obtain ⟨y, factors⟩ := even_power (full.power k) block w x
  have powerIsBlock : (full.power k).apply = iterate full.apply k :=
    funext (fun v => full.power_correct k v)
  rw [powerIsBlock, iterate_blocks, modulus_scales_to_zero] at factors
  exact factors

def Nilpotent (t : Transfer w I) : Prop :=
  ∃ n, 0 < n ∧ ∀ x, iterate t.apply n x = zero

/-- Actual modulo-two reduction preserves and reflects nilpotence. The
existential exponent is not a proof of a cost bound or of the classifier's
separate finite-dimensional cutoff for negative decisions. -/
theorem nilpotent_iff_low (positive : 0 < w) (full : Transfer w I) (bit : Transfer 1 I)
    (agrees : ReducesTo full bit) : Nilpotent full ↔ Nilpotent bit := by
  constructor
  · rintro ⟨n, nonzero, vanishes⟩
    refine ⟨n, nonzero, ?_⟩
    intro x
    have transit := reduction_commutes_with_iteration full bit agrees n (fromLow x)
    rw [vanishes, low_zero, from_low_surjective positive] at transit
    exact transit.symm
  · rintro ⟨k, nonzero, vanishes⟩
    exact ⟨w * k, Nat.mul_pos positive nonzero, low_nilpotence_lifts full bit agrees k vanishes⟩

/-- A nonzero fixed state is a genuine witness against nilpotence, not a
failure to recognize a polynomial. A recurrence such as doubling has the
identity as its difference, so any nonzero input supplies this witness. -/
theorem nonzero_fixed_point_excludes_nilpotence (t : Transfer w I) (x : Vector w I)
    (fixed : t.apply x = x) (nonzero : x ≠ zero) : ¬ Nilpotent t := by
  have remains (n : Nat) : iterate t.apply n x = x := by
    induction n with
    | zero => rfl
    | succ n ih => rw [iterate, ih, fixed]
  rintro ⟨n, _, vanishes⟩
  exact nonzero ((remains n).symm.trans (vanishes x))

/-- General doubling is valid without a nilpotence certificate. This is a
logarithmic composition schedule when the transfer has an efficient concrete
representation; this abstract function does not assert such a cost on its own. -/
def powerByBits {S : Type} (step : S → S) (n : Nat) (x : S) : S :=
  if n = 0 then x else
    let paired := powerByBits (fun s => step (step s)) (n / 2) x
    if n % 2 = 0 then paired else step paired
termination_by n
decreasing_by omega

theorem power_by_bits_exact {S : Type} (step : S → S) (n : Nat) (x : S) :
    powerByBits step n x = iterate step n x := by
  induction n using Nat.strongRecOn generalizing step x with
  | ind n ih =>
    rw [powerByBits]
    by_cases h : n = 0
    · simp [h, iterate]
    · rw [if_neg h]
      have smaller : n / 2 < n := by omega
      have pair : (fun s => step (step s)) = iterate step 2 := rfl
      rw [pair, ih _ smaller, iterate_blocks]
      by_cases even : n % 2 = 0
      · have exactLaps : n / 2 * 2 = n := by omega
        simp [even, exactLaps]
      · have exactLaps : n / 2 * 2 + 1 = n := by omega
        rw [if_neg even]
        calc
          step (iterate step (n / 2 * 2) x) = iterate step (n / 2 * 2 + 1) x := rfl
          _ = iterate step n x := by rw [exactLaps]

end Sods.Affine

#print axioms Sods.Affine.reduction_commutes_with_iteration
#print axioms Sods.Affine.low_nilpotence_lifts
#print axioms Sods.Affine.nilpotent_iff_low
#print axioms Sods.Affine.power_by_bits_exact
#print axioms Sods.Affine.nonzero_fixed_point_excludes_nilpotence
