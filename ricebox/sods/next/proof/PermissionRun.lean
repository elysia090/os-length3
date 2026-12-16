import Std.Tactic

/-! Arithmetic used by one fixed-width permission run. This considers
exact naturals; the Rust query separately checks no wrap and obtains
fault reasons from the owner. -/
namespace Sods.PermissionRun

theorem whole_word_iff (start stop stride rank : Nat) (positive : 0 < stride) :
    start + rank * stride + 8 ≤ stop ↔
      start + 8 ≤ stop ∧ rank ≤ (stop - (start + 8)) / stride := by
  rw [Nat.le_div_iff_mul_le positive]
  omega

theorem covered_iff (start stop stride rank : Nat)
    (firstFits : start + 8 ≤ stop) (positive : 0 < stride) :
    start + rank * stride + 8 ≤ stop ↔
      rank < 1 + (stop - (start + 8)) / stride := by
  rw [whole_word_iff start stop stride rank positive]
  omega

theorem next_not_in_run (start stop stride : Nat)
    (firstFits : start + 8 ≤ stop) (positive : 0 < stride) :
    stop < start + (1 + (stop - (start + 8)) / stride) * stride + 8 := by
  have not_covered : ¬ start + (1 + (stop - (start + 8)) / stride) * stride + 8 ≤ stop := by
    rw [covered_iff start stop stride _ firstFits positive]
    omega
  omega

end Sods.PermissionRun

#print axioms Sods.PermissionRun.whole_word_iff
#print axioms Sods.PermissionRun.covered_iff
#print axioms Sods.PermissionRun.next_not_in_run
