import Init.Data.BitVec.Lemmas

namespace Sods.ProtectedFar

-- Two dword stack slots. The selector may be read as only its low half,
-- so the high half may not be the first use of another authority.
def touches (base lastOffset page : Nat) : Prop :=
  base / 4096 ≤ page ∧ page ≤ (base+lastOffset) / 4096

theorem paddingPageCriterion (sp : Nat) :
    (∀ page, touches sp 5 page ↔ touches sp 7 page) ↔
      (sp+5)/4096 = (sp+7)/4096 := by
  constructor
  · intro same
    have h : touches sp 7 ((sp+7)/4096) := by
      unfold touches
      omega
    have left := (same _).mpr h
    unfold touches at left
    omega
  · intro final page
    unfold touches
    rw [final]

abbrev Dword := BitVec 32
abbrev Qword := BitVec 64

theorem sameAdvanceForWideAndNarrowSelector (esp : Dword) :
    (esp + 4) + 4 = esp + 8 := by
  rw [BitVec.add_assoc]
  rfl

def selector (full : Dword) : BitVec 16 := full.extractLsb' 0 16

theorem ignoredSelectorHalfDoesNotEnter (high low : BitVec 16) :
    selector (high ++ low) = low :=
  BitVec.extractLsb'_append_eq_right (a := high) (b := low)

-- The old 32-bit EIP slot becomes an unsigned low-canonical RIP value,
-- not a signed offset or a 64-bit value read from the next slot.
theorem lowCanonicalTarget (offset : Dword) : offset.toNat < 2^47 := by
  have h : offset.toNat < 2^32 := offset.isLt
  omega

def writable (wp : Bool) (rights : List Bool) : Bool :=
  !wp || rights.all id

theorem allRights (rights : List Bool) :
    rights.all id = true ↔ ∀ bit ∈ rights, bit = true := by
  induction rights with
  | nil => simp
  | cons r rest ih => simp [ih]

theorem supervisorWriteExactly (wp : Bool) (rights : List Bool) :
    writable wp rights = true ↔ wp = false ∨ ∀ bit ∈ rights, bit = true := by
  cases wp with
  | false => simp [writable]
  | true => simp [writable]

-- A completed descriptor read does not grant its optional write.
def descriptorWrite (savedA wp : Bool) (rights : List Bool) : Option Bool :=
  if savedA then some false else if writable wp rights then some true else none

theorem noWriteIfAlreadyAccessed (wp : Bool) (rights : List Bool) :
    descriptorWrite true wp rights = some false := rfl

theorem descriptorWriteIff (savedA wp : Bool) (rights : List Bool) :
    descriptorWrite savedA wp rights = some true ↔
      savedA = false ∧ (wp = false ∨ ∀ bit ∈ rights, bit = true) := by
  cases savedA
  · simp only [descriptorWrite,Bool.false_eq_true,↓reduceIte,true_and]
    rw [←supervisorWriteExactly]
    cases writable wp rights <;> simp
  · simp [descriptorWrite]

def setDescriptorA (old : Qword) : Qword := old ||| 0x0000010000000000

theorem descriptorKeepsOtherBits (old : Qword) :
    setDescriptorA old &&& 0xfffffeffffffffff = old &&& 0xfffffeffffffffff := by
  unfold setDescriptorA
  rw [BitVec.and_or_distrib_right,
    show (0x0000010000000000 : Qword) &&& 0xfffffeffffffffff = 0 from rfl]
  exact BitVec.or_zero

-- Marks on an unrelated physical table entry cannot change a sampled
-- byte. Duplicate updates at the same byte compose by OR, not last-write.
abbrev Byte := BitVec 8
abbrev Mark := Nat × Byte

def sampled (marks : List Mark) (prior : Byte) (address : Nat) : Byte :=
  marks.foldl (fun value mark => if mark.1 = address then value ||| mark.2 else value) prior

theorem disjointMarksPreserveSample (marks : List Mark) (prior : Byte) (address : Nat)
    (disjoint : ∀ mark ∈ marks, mark.1 ≠ address) :
    sampled marks prior address = prior := by
  induction marks with
  | nil => rfl
  | cons mark tail ih =>
    have first := disjoint mark (by simp)
    have rest : ∀ m ∈ tail, m.1 ≠ address := by
      intro m found
      exact disjoint m (by simp [found])
    unfold sampled at *
    simp only [List.foldl_cons, if_neg first]
    exact ih rest

theorem mergeSameByteMarks (before a b : Byte) :
    (before ||| a) ||| b = before ||| (a ||| b) :=
  BitVec.or_assoc _ _ _

end Sods.ProtectedFar
