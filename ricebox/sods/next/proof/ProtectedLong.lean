import Init.Data.BitVec.Lemmas

namespace Sods.ProtectedLong

-- For the affine coefficient c, the unknown part of a word is an
-- arbitrary multiple of 2^known. It is invisible to the requested
-- low bits exactly when that product is already divisible by 2^need.
theorem affineCoefficientExactly (known need c : Nat) :
    (∀ x y, x % 2^known = y % 2^known → c*x % 2^need = c*y % 2^need) ↔
      2^need ∣ c * 2^known := by
  constructor
  · intro agree
    have witness := agree 0 (2^known) (by simp)
    simp at witness
    exact Nat.dvd_of_mod_eq_zero witness.symm
  · intro kills x y agree
    have erase (word : Nat) : c*word % 2^need = c*(word % 2^known) % 2^need := by
      have many : 2^need ∣ (c * 2^known) * (word / 2^known) :=
        Nat.dvd_trans kills (Nat.dvd_mul_right _ _)
      calc
        c*word % 2^need
            = c * (word % 2^known + 2^known * (word / 2^known)) % 2^need := by
              rw [Nat.mod_add_div]
        _ = (c * (word % 2^known) + (c * 2^known) * (word / 2^known)) % 2^need := by
              rw [Nat.mul_add,Nat.mul_assoc]
        _ = c*(word % 2^known) % 2^need := by
              rw [Nat.add_mod,Nat.mod_eq_zero_of_dvd many,Nat.add_zero,Nat.mod_mod]
    rw [erase x,erase y,agree]

theorem wordWrapDoesNotChangeLowObservation (x need : Nat) (h : need ≤ 64) :
    (x % 2^64) % 2^need = x % 2^need :=
  Nat.mod_mod_of_dvd x (Nat.pow_dvd_pow 2 h)

-- A single GF(2) coefficient observes no unknown bit iff its requested
-- mask is a subset of the known mask. A nonempty difference is itself
-- the counterexample completion, with an otherwise equal projection.
abbrev Word := BitVec 64

private theorem maskWithin (mask known : Word) (h : mask &&& ~~~known = 0) :
    mask &&& known = mask := by
  calc
    mask &&& known = (mask &&& known) ||| 0 := BitVec.or_zero.symm
    _ = (mask &&& known) ||| (mask &&& ~~~known) := by rw [h]
    _ = mask &&& (known ||| ~~~known) := BitVec.and_or_distrib_left.symm
    _ = mask := by rw [BitVec.or_not_self,BitVec.and_allOnes]

theorem bitCoefficientExactly (known mask : Word) :
    (∀ x y : Word, x &&& known = y &&& known → mask &&& x = mask &&& y) ↔
      mask &&& ~~~known = 0 := by
  constructor
  · intro agree
    have hidden : (mask &&& ~~~known) &&& known = 0 := by
      rw [BitVec.and_assoc,BitVec.not_and_self]
      exact BitVec.and_zero
    have witness := agree 0 (mask &&& ~~~known) (by
      rw [hidden]
      exact BitVec.zero_and)
    rw [←BitVec.and_assoc,BitVec.and_self] at witness
    exact witness.symm.trans BitVec.and_zero
  · intro kills x y equal
    have project (v : Word) : mask &&& v = mask &&& (v &&& known) := by
      rw [BitVec.and_comm v known,←BitVec.and_assoc,maskWithin mask known kills]
    rw [project x,project y,equal]

def wordWrite (prior value : Word) : Word :=
  (prior &&& 0xffffffffffff0000) ||| (value &&& 0xffff)

theorem wordWriteOnlyObservesLow16 (prior value : Word) :
    wordWrite prior value &&& 0xffff = value &&& 0xffff := by
  unfold wordWrite
  rw [BitVec.and_or_distrib_right,BitVec.and_assoc,BitVec.and_assoc,BitVec.and_self]
  rw [show (0xffffffffffff0000 : Word) &&& 0xffff = 0 from rfl]
  rw [show prior &&& 0 = 0 from BitVec.and_zero]
  exact BitVec.zero_or

theorem wordWriteRetainsUpper48 (prior value : Word) :
    wordWrite prior value &&& 0xffffffffffff0000 = prior &&& 0xffffffffffff0000 := by
  unfold wordWrite
  rw [BitVec.and_or_distrib_right,BitVec.and_assoc,BitVec.and_assoc,BitVec.and_self]
  rw [show (0xffff : Word) &&& 0xffffffffffff0000 = 0 from rfl]
  rw [show value &&& 0 = 0 from BitVec.and_zero]
  exact BitVec.or_zero

theorem dwordWriteDefinesZeroHigh (value : Word) :
    (value &&& 0xffffffff) &&& 0xffffffff00000000 = 0 := by
  rw [BitVec.and_assoc,show (0xffffffff : Word) &&& 0xffffffff00000000 = 0 from rfl]
  exact BitVec.and_zero

end Sods.ProtectedLong
