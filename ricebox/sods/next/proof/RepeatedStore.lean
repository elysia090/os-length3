import Std

namespace Sods.RepeatedStore

/-- The last byte of the first descending whole element is hi. The
reflected address determines the first failed element, not which byte is
reported from that element. A normal per-element permission check can
then choose the first denied byte in its own low-to-high address order. -/
theorem reverse_rank_iff (width hi address rank : Nat)
    (positive : 0 < width) :
    (hi - address) / width = rank ↔
      rank * width ≤ hi - address ∧ hi - address < (rank+1)*width := by
  have decomp := Nat.div_add_mod' (hi-address) width
  have modLt := Nat.mod_lt (hi-address) positive
  rw [Nat.add_mul,Nat.one_mul]
  constructor
  · intro equal
    rw [equal] at decomp
    omega
  · intro within
    by_cases lt : (hi-address)/width < rank
    · have le : ((hi-address)/width+1)*width ≤ rank*width :=
        Nat.mul_le_mul_right width (by omega)
      rw [Nat.add_mul,Nat.one_mul] at le
      omega
    · by_cases gt : rank < (hi-address)/width
      · have le : (rank+1)*width ≤ (hi-address)/width*width :=
          Nat.mul_le_mul_right width (by omega)
        rw [Nat.add_mul,Nat.one_mul] at le
        omega
      · omega

theorem reverse_slot_contains (width hi address rank : Nat)
    (positive : 0 < width) (inside : address ≤ hi) (noWrap : (rank+1)*width ≤ hi+1) :
    (hi-address)/width=rank ↔
      hi+1-(rank+1)*width ≤ address ∧ address < hi+1-rank*width := by
  rw [reverse_rank_iff width hi address rank positive]
  rw [Nat.add_mul,Nat.one_mul] at *
  omega

abbrev Word := BitVec 64
abbrev Registers := Word × Word

def advance (stride : Word) (s : Registers) : Registers :=
  (s.1 + stride, s.2 - 1)

def iterate (stride : Word) : Nat → Registers → Registers
  | 0, s => s
  | k+1, s => advance stride (iterate stride k s)

/-- The same row update works for either direction and all machine-word
prestates. The measured number of fully authorized elements is an input,
not the instruction's architectural retire counter. -/
theorem restore_progress (stride : Word) (k : Nat) (s : Registers) :
    iterate stride k s =
      (s.1 + BitVec.ofNat 64 k * stride, s.2 - BitVec.ofNat 64 k) := by
  induction k with
  | zero => simp [iterate,BitVec.zero_mul,BitVec.sub_zero]
  | succ n ih =>
    rw [iterate,ih]
    simp only [advance]
    rw [BitVec.ofNat_add,BitVec.add_mul,BitVec.one_mul,BitVec.add_assoc,BitVec.sub_sub]
    rfl

/-- In the funded call an incomplete repeat does not retire, and its
continuation remains at the same architectural instruction. -/
def control (funded finished : Bool) (entry successor : Nat) : Nat × Nat × Nat :=
  if !funded then (0,0,entry) else if finished then (1,1,successor) else (1,0,entry)

theorem fault_restarts (entry successor : Nat) :
    control true false entry successor = (1,0,entry) := rfl

#print axioms reverse_rank_iff
#print axioms reverse_slot_contains
#print axioms restore_progress
#print axioms fault_restarts

end Sods.RepeatedStore
