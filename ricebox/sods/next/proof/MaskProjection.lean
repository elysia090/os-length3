import Std

namespace Sods.MaskProjection

/-- The positive word has no shared bit with its predecessor precisely
when it has a single set bit. -/
theorem power_of_predecessor_and_zero (n : Nat) (pos : 0 < n)
    (clear : n &&& (n - 1) = 0) : ∃ s : Nat, n = 2^s := by
  induction n using Nat.strongRecOn with
  | ind n ih =>
    have halves : n/2 &&& ((n-1)/2) = 0 := by
      rw [← Nat.and_div_two, clear]
    by_cases even : n % 2 = 0
    · have halfpos : 0 < n/2 := by omega
      have halfsmall : n/2 < n := by omega
      have halfpred : (n-1)/2 = n/2-1 := by omega
      rw [halfpred] at halves
      obtain ⟨s, h⟩ := ih (n/2) halfsmall halfpos halves
      refine ⟨s+1, ?_⟩
      rw [Nat.pow_succ, ← h]
      omega
    · have halfpred : (n-1)/2 = n/2 := by omega
      rw [halfpred, Nat.and_self] at halves
      exact ⟨0, by change n = 1; omega⟩

theorem mask_iff_single_witness (m : Nat) :
    (∀ u : Nat, u &&& m = u % (m+1)) ↔ (m+1) &&& m = 0 := by
  constructor
  · intro h
    simpa using h (m+1)
  · intro h u
    have clear : (m+1) &&& (m+1-1) = 0 := by simpa using h
    obtain ⟨s, hs⟩ := power_of_predecessor_and_zero (m+1) (by omega) clear
    have hm : m = 2^s - 1 := by omega
    rw [hs, hm]
    rw [Nat.and_two_pow_sub_one_eq_mod]

theorem mask_iff_power (m : Nat) :
    (∀ u : Nat, u &&& m = u % (m+1)) ↔ ∃ s : Nat, m+1 = 2^s := by
  constructor
  · intro h
    have clear : (m+1) &&& (m+1-1) = 0 := by simpa using (mask_iff_single_witness m).mp h
    exact power_of_predecessor_and_zero (m+1) (by omega) clear
  · rintro ⟨s, hs⟩ u
    have hm : m = 2^s - 1 := by omega
    rw [hs, hm]
    rw [Nat.and_two_pow_sub_one_eq_mod]

theorem nonpower_witness (m : Nat) (outside : ¬ ∃ s : Nat, m+1 = 2^s) :
    (m+1) &&& m ≠ (m+1) % (m+1) := by
  intro h
  have clear : (m+1) &&& (m+1-1) = 0 := by simpa using h
  exact outside (power_of_predecessor_and_zero (m+1) (by omega) clear)

def padding (x : BitVec w) (s : Nat) : Nat :=
  ((-x) &&& BitVec.ofNat w (2^s - 1)).toNat

/-- Interpreting a modular word as unsigned does not change its low
residue, including when the projection occupies the entire word. -/
theorem padding_transport (x : BitVec w) (s : Nat) (fits : s ≤ w) :
    padding x s = (2^w - x.toNat) % 2^s := by
  have lt : 2^s - 1 < 2^w := by
    have bound := Nat.pow_le_pow_right (by decide : 0 < (2:Nat)) fits
    have pos : 0 < 2^s := Nat.two_pow_pos s
    omega
  unfold padding
  rw [BitVec.toNat_and, BitVec.toNat_ofNat, Nat.mod_eq_of_lt lt,
    Nat.and_two_pow_sub_one_eq_mod, BitVec.toNat_neg, Nat.mod_mod_of_dvd _ (Nat.pow_dvd_pow 2 fits)]

theorem padding_spec (x : BitVec w) (s : Nat) (fits : s ≤ w) :
    padding x s < 2^s ∧ (x.toNat + padding x s) % 2^s = 0 := by
  rw [padding_transport x s fits]
  constructor
  · exact Nat.mod_lt _ (Nat.two_pow_pos s)
  · rw [Nat.add_mod_mod]
    have lt := x.isLt
    have eq : x.toNat + (2^w - x.toNat) = 2^w := by omega
    rw [eq]
    exact Nat.mod_eq_zero_of_dvd (Nat.pow_dvd_pow 2 fits)

private theorem pad_unique_of_mod (x d p q : Nat)
    (ph : p < d) (qh : q < d)
    (pe : (x+p)%d=0) (qe : (x+q)%d=0) : p=q := by
  rw [Nat.add_mod_eq_ite, Nat.mod_eq_of_lt ph] at pe
  rw [Nat.add_mod_eq_ite, Nat.mod_eq_of_lt qh] at qe
  split at pe <;> split at qe <;> omega

theorem padding_iff (x : BitVec w) (s : Nat) (fits : s ≤ w) (p : Nat) :
    p = padding x s ↔ p < 2^s ∧ (x.toNat + p) % 2^s = 0 := by
  constructor
  · rintro rfl
    exact padding_spec x s fits
  · rintro ⟨h, e⟩
    obtain ⟨h', e'⟩ := padding_spec x s fits
    exact pad_unique_of_mod x.toNat (2^s) p (padding x s) h h' e e'

example : padding (BitVec.ofNat 64 (2^64-1)) 64 = 1 := by decide
example : ((6 : Nat) &&& 5) ≠ 6 % 6 := by decide

#print axioms Sods.MaskProjection.mask_iff_power
#print axioms Sods.MaskProjection.nonpower_witness
#print axioms Sods.MaskProjection.padding_iff

end Sods.MaskProjection
