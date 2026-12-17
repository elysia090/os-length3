import Std

namespace Sods.OwnedRankedExit

/-- The scale lifts a low-width zero predicate into the Word64 ring.
It is the same for an arithmetic result and a logical-result snapshot;
no signed ordering, comparisons of high bits, or no-wrap promise enter. -/
theorem projected_zero (x w : Nat) (hw : w ≤ 64) :
    ((x % 2^64) * 2^(64-w)) % 2^64 = 0 ↔ x % 2^w = 0 := by
  have split : 2^64 = 2^w * 2^(64-w) := by
    rw [← Nat.pow_add, Nat.add_sub_of_le hw]
  have divisor : 2^w ∣ 2^64 := ⟨2^(64-w),split⟩
  have coeff := Nat.mul_mod_mul_right (2^(64-w)) (x % 2^64) (2^w)
  rw [← split, Nat.mod_mod_of_dvd _ divisor] at coeff
  rw [coeff, Nat.mul_eq_zero]
  simp

/-- The last producer supplies the arithmetic status bank, other flags
stay as at entry. For a logical producer AF is masked as unknown, not
assigned an architectural value. -/
def statusBits : BitVec 64 := 0x8d5

def replaceStatus (old generated : BitVec 64) : BitVec 64 :=
  (old &&& ~~~statusBits) ||| (generated &&& statusBits)

theorem masked_status_replaces_only (old generated : BitVec 64) :
    (replaceStatus old generated &&& ~~~statusBits = old &&& ~~~statusBits) ∧
    (replaceStatus old generated &&& statusBits = generated &&& statusBits) := by
  unfold replaceStatus
  simp only [BitVec.and_or_distrib_right,BitVec.and_assoc,BitVec.and_self,
    BitVec.and_not_self,BitVec.not_and_self]
  change (old &&& ~~~statusBits ||| generated &&& 0#64 = old &&& ~~~statusBits) ∧
    (old &&& 0#64 ||| generated &&& statusBits = generated &&& statusBits)
  simp

theorem last_status_wins (old early last : BitVec 64) :
    replaceStatus (replaceStatus old early) last = replaceStatus old last := by
  change (replaceStatus old early &&& ~~~statusBits) ||| (last &&& statusBits) =
    (old &&& ~~~statusBits) ||| (last &&& statusBits)
  rw [(masked_status_replaces_only old early).1]

/-- ZF means departure only when the decoded pure branch takes the
backedge on the complement. Both addresses come from the verified bytes;
the scope exit does not authorize a new instruction fetch. -/
def nextRip (back exit : Nat) (zero : Bool) : Nat := if zero then exit else back

theorem chooses_exit_iff (back exit : Nat) (distinct : back ≠ exit) (zero : Bool) :
    nextRip back exit zero = exit ↔ zero = true := by
  cases zero <;> simp [nextRip, distinct]

/-- An arbitrary entry after the last flag producer can have the same GPRs
and either live ZF. Zeroing the private prior producer snapshot does not
justify a successor. A sealed interior cut retains the real snapshot. -/
theorem destroyed_snapshot_counterexample (back exit : Nat) (distinct : back ≠ exit) :
    ¬ ∃ guessed : Nat, ∀ zf : Bool, guessed = nextRip back exit zf := by
  rintro ⟨r,h⟩
  exact distinct ((h false).symm.trans (h true))

structure Cut where
  paid : Nat
  retired : Nat
  exitRip : Option Nat
  mayFetchExit : Bool
  deriving DecidableEq

/-- `before` is the first rank with zero result in the already verified
counterfactual. The branch itself retires exactly once. The successor
is neither a fetched instruction, a synthetic request, nor process exit. -/
def cut (before fuel exit : Nat) : Cut :=
  if before < fuel then ⟨before+1,before+1,some exit,decide (before+1<fuel)⟩
  else ⟨fuel,fuel,none,false⟩

theorem writeback_iff (before fuel exit : Nat) :
    (cut before fuel exit).exitRip = some exit ↔ before < fuel := by
  by_cases h : before < fuel <;> simp [cut,h]

theorem next_fetch_iff (before fuel exit : Nat) :
    (cut before fuel exit).mayFetchExit = true ↔ before+1 < fuel := by
  by_cases h : before < fuel <;> simp [cut,h] <;> omega

theorem exact_fuel (before exit : Nat) :
    cut before (before+1) exit = ⟨before+1,before+1,some exit,false⟩ := by
  simp [cut]

theorem split_before_departure (before fuel exit paid : Nat)
    (withinPrefix : paid ≤ before) (withinFuel : paid ≤ fuel) :
    let tail := cut (before-paid) (fuel-paid) exit
    cut before fuel exit = ⟨paid+tail.paid,paid+tail.retired,tail.exitRip,tail.mayFetchExit⟩ := by
  have fair : before < fuel ↔ before-paid < fuel-paid := by omega
  by_cases h : before < fuel
  · have h' := fair.mp h
    have count : paid + (before-paid+1) = before+1 := by omega
    have sameFetch : before-paid+1 < fuel-paid ↔ before+1 < fuel := by omega
    simp [cut,h,h',count,sameFetch]
  · have h' : ¬ before-paid < fuel-paid := fun x => h (fair.mpr x)
    have count : paid + (fuel-paid) = fuel := by omega
    simp [cut,h,h',count]

#print axioms projected_zero
#print axioms masked_status_replaces_only
#print axioms last_status_wins
#print axioms chooses_exit_iff
#print axioms destroyed_snapshot_counterexample
#print axioms writeback_iff
#print axioms next_fetch_iff
#print axioms exact_fuel
#print axioms split_before_departure

end Sods.OwnedRankedExit
