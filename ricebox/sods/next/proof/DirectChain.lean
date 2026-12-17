import Std

namespace Sods.DirectChain

/-- Windows stand for independently checked quiet intervals. `direct` has
already established a static successor and successful owned publication;
`memory` is a funded denied attempt, not a retired transition. -/
inductive Edge where
  | direct (pc : Nat)
  | memory | request | refused

structure Window where
  quiet : Nat
  edge : Edge

inductive Stop where
  | budget | repeated | memory | request | refused
  deriving DecidableEq

structure Cut where
  used : Nat
  retired : Nat
  seen : List Nat
  pending : List Window
  stop : Stop

def prepend (paid : Nat) (c : Cut) : Cut :=
  { c with used := paid + c.used, retired := paid + c.retired }

/-- Consume a quiet interval by its paid length, not by scanning its
individual instructions. A successful internal edge can continue; a true
observation and the first unproved repetition cannot be crossed here. -/
def run (seen : List Nat) (fuel : Nat) : List Window → Cut
  | [] => ⟨0,0,seen,[],if fuel = 0 then .budget else .refused⟩
  | ⟨q,e⟩ :: rest =>
    if fuel ≤ q then ⟨fuel,fuel,seen,⟨q-fuel,e⟩ :: rest,.budget⟩
    else match e with
    | .direct pc =>
        if pc ∈ seen then ⟨q,q,seen,⟨0,e⟩ :: rest,.repeated⟩
        else prepend (q+1) (run (pc :: seen) (fuel-q-1) rest)
    | .memory => ⟨q+1,q,seen,⟨0,e⟩ :: rest,.memory⟩
    | .request => ⟨q+1,q,seen,⟨0,e⟩ :: rest,.request⟩
    | .refused => ⟨q,q,seen,⟨0,e⟩ :: rest,.refused⟩

def resume (fuel : Nat) (c : Cut) : Cut :=
  if c.stop = .budget then prepend c.used (run c.seen fuel c.pending) else c

theorem prepend_add (x y : Nat) (c : Cut) :
    prepend x (prepend y c) = prepend (x+y) c := by
  cases c; simp [prepend, Nat.add_assoc]

theorem resume_prepend (n fuel : Nat) (c : Cut) :
    resume fuel (prepend n c) = prepend n (resume fuel c) := by
  by_cases h : c.stop = .budget
  · simp [resume, prepend, h, Nat.add_assoc]
  · simp [resume, prepend, h]

theorem unfunded (seen : List Nat) (work : List Window) :
    run seen 0 work = ⟨0,0,seen,work,.budget⟩ := by
  cases work with
  | nil => rfl
  | cons w rest => cases w; simp [run]

/-- Splitting at any funding boundary changes neither the debit, the real
observation, the still-unpaid source, nor the first repeated direct PC. -/
theorem split (seen : List Nat) (a b : Nat) (work : List Window) :
    run seen (a+b) work = resume b (run seen a work) := by
  induction work generalizing seen a b with
  | nil => by_cases az : a=0 <;> simp [run, resume, prepend, az, Nat.add_eq_zero_iff]
  | cons w rest ih =>
    rcases w with ⟨q,e⟩
    by_cases inside : a ≤ q
    · by_cases whole : a+b ≤ q
      · have tail : b ≤ q-a := by omega
        have len : q-(a+b)=q-a-b := by omega
        simp [run, resume, prepend, inside, whole, tail, len]
      · have tail : ¬ b ≤ q-a := by omega
        have left : a+(q-a)=q := by omega
        have leftOne : a+(q-a+1)=q+1 := by omega
        have fuel : a+b-q-1=b-(q-a)-1 := by omega
        cases e with
        | direct pc =>
          by_cases hit : pc ∈ seen
          · simp [run, resume, prepend, inside, whole, tail, left, hit]
          · simp only [run, inside, whole, tail, hit, if_true, if_false, resume, prepend_add]
            rw [leftOne, fuel]
        | memory => simp [run, resume, prepend, inside, whole, tail, left, leftOne]
        | request => simp [run, resume, prepend, inside, whole, tail, left, leftOne]
        | refused => simp [run, resume, prepend, inside, whole, tail, left]
    · have whole : ¬ a+b ≤ q := by omega
      cases e with
      | direct pc =>
        by_cases hit : pc ∈ seen
        · simp [run, resume, inside, whole, hit]
        · have fuel : a+b-q-1=(a-q-1)+b := by omega
          simp only [run, inside, whole, hit, if_false]
          rw [fuel, ih, resume_prepend]
      | memory => simp [run, resume, inside, whole]
      | request => simp [run, resume, inside, whole]
      | refused => simp [run, resume, inside, whole]

theorem exactFundingKeepsTargetUnfetched (seen : List Nat) (q pc : Nat)
    (fresh : pc ∉ seen) (tail : List Window) :
    run seen (q+1) (⟨q,.direct pc⟩ :: tail) = ⟨q+1,q+1,pc :: seen,tail,.budget⟩ := by
  have no : ¬ q+1 ≤ q := by omega
  simp [run, no, fresh, unfunded, prepend]

theorem repetitionRetiresNothingMore (seen : List Nat) (q pc fuel : Nat)
    (hit : pc ∈ seen) (paid : q < fuel) (tail : List Window) :
    run seen fuel (⟨q,.direct pc⟩ :: tail) = ⟨q,q,seen,⟨0,.direct pc⟩ :: tail,.repeated⟩ := by
  simp [run, Nat.not_le_of_lt paid, hit]

theorem deniedStoreKeepsEarlierRetirements (seen : List Nat) (q fuel : Nat)
    (paid : q < fuel) (tail : List Window) :
    run seen fuel (⟨q,.memory⟩ :: tail) = ⟨q+1,q,seen,⟨0,.memory⟩ :: tail,.memory⟩ := by
  simp [run, Nat.not_le_of_lt paid]

#print axioms unfunded
#print axioms split
#print axioms exactFundingKeepsTargetUnfetched
#print axioms repetitionRetiresNothingMore
#print axioms deniedStoreKeepsEarlierRetirements

end Sods.DirectChain
