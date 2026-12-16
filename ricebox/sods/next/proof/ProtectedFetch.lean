import Init.Data.BitVec.Lemmas

namespace Sods.ProtectedFetch

-- The lookup for a 2-MiB leaf has no PT read. In either route, the
-- final authority applies to a single 4-KiB page of instruction bytes.
def slot (linear shift : Nat) : Nat := 8 * (linear / 2^shift % 512)
def byteWithin (linear : Nat) : Nat := linear % 4096
def largeSubpage (linear : Nat) : Nat := (linear % 2097152 / 4096) * 4096

theorem indexedEntryWithinTable (linear shift : Nat) : slot linear shift + 8 ≤ 4096 := by
  have bound : linear / 2^shift % 512 < 512 := Nat.mod_lt _ (by decide)
  unfold slot
  omega

theorem alignedLargeSubpage (linear : Nat) : largeSubpage linear % 4096 = 0 := by
  unfold largeSubpage
  rw [Nat.mul_comm]
  exact Nat.mul_mod_right _ _

theorem largeWindowWithinLeaf (linear : Nat) : largeSubpage linear + 4096 ≤ 2097152 := by
  have bound : linear % 2097152 < 2097152 := Nat.mod_lt _ (by decide)
  unfold largeSubpage
  omega

theorem byteWithinPage (linear : Nat) : byteWithin linear < 4096 :=
  Nat.mod_lt _ (by decide)

theorem exactByteInLargeLeaf (base linear : Nat) :
    base + largeSubpage linear + byteWithin linear = base + linear % 2097152 := by
  have h : 4096 ∣ 2097152 := ⟨512,rfl⟩
  have modulo := Nat.mod_mod_of_dvd linear h
  have combined := Nat.mod_add_div (linear % 2097152) 4096
  unfold largeSubpage byteWithin
  omega

theorem differingFramesCannotFetchTheSamePhysicalAddress (linear a b : Nat) (h : a ≠ b) :
    a + byteWithin linear ≠ b + byteWithin linear := by
  omega

-- Ordinary instruction fetch sets A alone. The owner uses these marks
-- only after all table and target reads are authorized and disjoint
-- from the physical instruction window.
abbrev Entry := BitVec 64
def accessed (entry : Entry) : Entry := entry ||| 0x20

theorem accessedMarkerWritesOnlyOneBit (entry : Entry) :
    accessed entry &&& 0xffffffffffffffdf = entry &&& 0xffffffffffffffdf := by
  unfold accessed
  rw [BitVec.and_or_distrib_right,show (0x20 : Entry) &&& 0xffffffffffffffdf = 0 from rfl]
  exact BitVec.or_zero

theorem accessedMarkerPreservesDirty (entry : Entry) :
    accessed entry &&& 0x40 = entry &&& 0x40 := by
  unfold accessed
  rw [BitVec.and_or_distrib_right,show (0x20 : Entry) &&& 0x40 = 0 from rfl]
  exact BitVec.or_zero

theorem accessedMarkerSetsA (entry : Entry) : accessed entry &&& 0x20 = 0x20 := by
  unfold accessed
  rw [BitVec.and_or_distrib_right,show (0x20 : Entry) &&& 0x20 = 0x20 from rfl]
  apply BitVec.eq_of_getElem_eq
  intro i hi
  simp

theorem repeatedFetchMarksOnce (entry : Entry) :
    accessed (accessed entry) = accessed entry := by
  unfold accessed
  rw [BitVec.or_assoc,BitVec.or_self]

-- Address translation and instruction width are independent. The real
-- four-level transition preserves the cached CS; LMA is not CS.L.
inductive Code where | legacy32 | compatibility32 | long64
deriving DecidableEq

def select (pg lma csLong csDefault32 : Bool) : Option Code :=
  match pg,lma,csLong,csDefault32 with
  | false,false,false,true => some .legacy32
  | true,true,false,true => some .compatibility32
  | true,true,true,false => some .long64
  | _,_,_,_ => none

theorem initialPagedCodeIsNotLong :
    select true true false true = some .compatibility32 ∧
    select true true false true ≠ some .long64 := by decide

theorem compatibilityExactly (pg lma csLong csDefault32 : Bool) :
    select pg lma csLong csDefault32 = some .compatibility32 ↔
      pg = true ∧ lma = true ∧ csLong = false ∧ csDefault32 = true := by
  cases pg <;> cases lma <;> cases csLong <;> cases csDefault32 <;> decide

end Sods.ProtectedFetch
