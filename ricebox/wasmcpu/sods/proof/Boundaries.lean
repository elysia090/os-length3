import Std

namespace SodsBoundaries

def pageBytes : Nat := 65536
abbrev Byte := BitVec 8
abbrev Image := Nat → Byte

/-- Invisible reserved backing is zero up to the capacity. -/
def HiddenZero (physical : Image) (pages capacity : Nat) : Prop :=
  ∀ a, pages * pageBytes ≤ a → a < capacity * pageBytes → physical a = 0

def inMemory (m : Image) (pages : Nat) (a : Nat) : Option Byte :=
  if a < pages * pageBytes then some (m a) else none

def growUsed (pages capacity delta : Nat) : Nat :=
  if delta ≤ capacity - pages then pages + delta else pages

def growStatus (pages capacity delta : Nat) : BitVec 32 :=
  if delta ≤ capacity - pages then BitVec.ofNat 32 pages else 0xffffffff

def growSpec (initial : Image) (pages capacity delta : Nat) (a : Nat) : Option Byte :=
  if pages + delta ≤ capacity then
    if a < pages * pageBytes then some (initial a)
    else if a < (pages + delta) * pageBytes then some 0 else none
  else inMemory initial pages a

theorem grow_refines (m : Image) (pages capacity delta : Nat)
    (active : pages ≤ capacity) (zeroed : HiddenZero m pages capacity) (a : Nat) :
    inMemory m (growUsed pages capacity delta) a = growSpec m pages capacity delta a := by
  have h : delta ≤ capacity - pages ↔ pages + delta ≤ capacity := by omega
  by_cases ok : delta ≤ capacity - pages
  · unfold growUsed growSpec inMemory
    rw [if_pos ok, if_pos (h.mp ok)]
    by_cases old : a < pages * pageBytes
    · have ext : a < (pages + delta) * pageBytes := by unfold pageBytes at *; omega
      rw [if_pos old, if_pos ext]
    · rw [if_neg old]
      by_cases ext : a < (pages + delta) * pageBytes
      · have cap : a < capacity * pageBytes := by
          have := h.mp ok
          unfold pageBytes at *; omega
        rw [if_pos ext, if_pos ext, zeroed a (by omega) cap]
      · rw [if_neg ext, if_neg ext]
  · simp [growUsed, growSpec, if_neg ok, show ¬ pages + delta ≤ capacity from mt h.mpr ok]

theorem grow_no_change_on_failure (pages capacity delta : Nat) (fit : pages ≤ capacity)
    (noRoom : capacity < pages + delta) :
    growUsed pages capacity delta = pages ∧ growStatus pages capacity delta = 0xffffffff := by
  have xx : ¬ delta ≤ capacity - pages := by omega
  simp [growUsed, growStatus, xx]

theorem grow_preserves_hidden (m : Image) (pages capacity delta : Nat)
    (h : HiddenZero m pages capacity) : HiddenZero m (growUsed pages capacity delta) capacity := by
  apply fun a start finish => h a ?_ finish
  unfold growUsed at start
  split at start <;> unfold pageBytes at * <;> omega

theorem write_preserves_hidden (m : Image) (pages capacity address : Nat)
    (byte : Byte) (ok : address < pages * pageBytes) (h : HiddenZero m pages capacity) :
    HiddenZero (fun a => if a = address then byte else m a) pages capacity := by
  intro a start finish
  have different : a ≠ address := by omega
  simp [different, h a start finish]

/-- The circuit's small counter and delta truncation are safe only after the
    full-width unsigned room check. -/
theorem successful_eight_bits (pages delta : Nat)
    (current : pages ≤ 32) (room : delta ≤ 32 - pages) :
    ((BitVec.ofNat 8 pages) + BitVec.ofNat 8 delta).toNat = pages + delta := by
  have fits : pages + delta < 256 := by omega
  simp [BitVec.toNat_add, Nat.mod_eq_of_lt (show pages < 256 by omega),
    Nat.mod_eq_of_lt (show delta < 256 by omega), Nat.mod_eq_of_lt fits]

/-- Low ten bits may address the physical ROM, but the *original unsigned*
    index still gates dispatch. Present/type equality are independent guards. -/
def selectRef {α : Type} (table : Nat → Option (Nat × α)) (address signature : Nat) : Option α :=
  if address < 583 then
    match table address with
    | some (tag, fn) => if tag = signature then some fn else none
    | none => none
  else none

def physicalRef {α : Type} (table : Nat → Option (Nat × α))
    (address : BitVec 32) (signature : Nat) : Option α :=
  if address.toNat < 583 then
    match table (address.toNat % (2^10)) with
    | some (tag, fn) => if tag = signature then some fn else none
    | none => none
  else none

theorem indirect_exact {α : Type} (table : Nat → Option (Nat × α))
    (address : BitVec 32) (signature : Nat) :
    physicalRef table address signature = selectRef table address.toNat signature := by
  by_cases ok : address.toNat < 583
  · simp [physicalRef, selectRef, ok, Nat.mod_eq_of_lt (show address.toNat < 2^10 by omega)]
  · simp [physicalRef, selectRef, ok]

end SodsBoundaries
