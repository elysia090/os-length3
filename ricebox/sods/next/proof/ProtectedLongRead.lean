import Init.Data.BitVec.Lemmas
import Init.Omega

namespace Sods.ProtectedLongRead

abbrev Word := BitVec 64

def low (k : Nat) (x : Word) : Nat := x.toNat % 2^k

def address (base displacement : Word) : Word := base + displacement

-- With the other terms fixed, an address of the form base+displacement is
-- injective in the base. A 32-bit load result does not shrink this demand.
theorem addAddressHasNoKernel (a b d : Word) : address a d = address b d ↔ a = b := by
  constructor
  · intro h
    simpa [address,BitVec.add_sub_cancel] using congrArg (fun x : Word => x-d) h
  · intro h
    simp [h]

-- Missing one bit below bit 64 gives a concrete one-bit counterexample.
theorem exactAddressProjection (k : Nat) (d : Word) :
    (∀ a b, low k a = low k b → address a d = address b d) ↔ 64 ≤ k := by
  constructor
  · intro enough
    by_cases hk : 64 ≤ k
    · exact hk
    have small : k < 64 := by omega
    have bound : 2^k < 2^64 := Nat.pow_lt_pow_right (by decide) small
    have pos : 0 < 2^k := Nat.pow_pos (by decide)
    let other : Word := BitVec.ofNat 64 (2^k)
    have value : other.toNat = 2^k := by
      simp [other,Nat.mod_eq_of_lt bound]
    have eq := enough 0 other (by simp [low,value])
    have bits := congrArg BitVec.toNat ((addAddressHasNoKernel 0 other d).mp eq)
    change 0 = other.toNat at bits
    rw [value] at bits
    omega
  · intro hk a b eq
    have lt (x : Word) : x.toNat < 2^k := x.toNat_lt_twoPow_of_le hk
    have same : a.toNat = b.toNat := by simpa [low,Nat.mod_eq_of_lt (lt a),Nat.mod_eq_of_lt (lt b)] using eq
    exact (addAddressHasNoKernel a b d).mpr (BitVec.eq_of_toNat_eq same)

def canonical (x : Word) : Prop := x.toNat / 2^47 = 0 ∨ x.toNat / 2^47 = 0x1ffff
instance (x : Word) : Decidable (canonical x) := inferInstanceAs (Decidable (_ ∨ _))

-- Exact pair in the tested boot-shaped memory. Both addresses are canonical;
-- neither need fail the walk for the unknown half to change the observed load.
theorem stockEsiHasTwoAddressCompletions :
    low 32 0x9000 = low 32 0x100009000 ∧
      address 0x9000 0x230 = 0x9230 ∧ address 0x100009000 0x230 = 0x100009230 ∧
      canonical 0x9230 ∧ canonical 0x100009230 ∧
      address 0x9000 0x230 ≠ address 0x100009000 0x230 := by decide

theorem distinctPagedRepliesDoNotFactorThroughEsi (reply : Word → BitVec 32)
    (differs : reply 0x9230 ≠ reply 0x100009230) :
    ¬ ∃ summarize : Nat → BitVec 32,
      ∀ base : Word, summarize (low 32 base) = reply (address base 0x230) := by
  rintro ⟨summarize,h⟩
  have ⟨same,x,y,_,_,_⟩ := stockEsiHasTwoAddressCompletions
  apply differs
  rw [← x,← y,← h,← h,same]

def firstCount (off bytes : Nat) : Nat := min (4096-off) bytes

theorem coveredPiecesExactly (off bytes : Nat) (offFits : off < 4096)
    (nonempty : 0 < bytes) (width : bytes ≤ 8) :
    0 < firstCount off bytes ∧ firstCount off bytes ≤ bytes ∧
      off + firstCount off bytes ≤ 4096 ∧
      firstCount off bytes + (bytes-firstCount off bytes) = bytes ∧
      bytes-firstCount off bytes < 4096 := by
  unfold firstCount
  omega

theorem secondPageExactlyWhenOperandCrosses (off bytes : Nat) (offFits : off < 4096) :
    firstCount off bytes < bytes ↔ 4096 < off + bytes := by
  unfold firstCount
  omega

theorem splitStartsAtNextPage (off bytes : Nat) (offFits : off < 4096)
    (crosses : firstCount off bytes < bytes) :
    off + firstCount off bytes = 4096 := by
  unfold firstCount at *
  omega

-- While the first-page bytes are identical, changing the first byte
-- on the second page from 0 to 1 changes the correctly assembled word.
theorem unseenSecondByteCanChangeResult (left bytes : Nat) (crosses : left < bytes) :
    (2^(8*left) : Nat) % 2^(8*bytes) ≠ 0 := by
  have exponent : 8*left < 8*bytes := by omega
  have bound : 2^(8*left) < 2^(8*bytes) := Nat.pow_lt_pow_right (by decide) exponent
  rw [Nat.mod_eq_of_lt bound]
  exact Nat.ne_of_gt (Nat.pow_pos (by decide))

end Sods.ProtectedLongRead
