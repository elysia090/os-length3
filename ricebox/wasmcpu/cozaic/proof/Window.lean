import Std

/-!
# memory32 byte windows on 64-bit 1R1W RAM

An aligned beat is eight numbered byte lanes. The proof relates the physical
beat sequence to the mathematical byte window. It does not assign clock
latencies or prove emitted RTL.
-/

namespace W3Window

abbrev Byte := BitVec 8
abbrev Lane := Fin 8
abbrev Beat := Lane → Byte
abbrev RAM := Nat → Beat
abbrev ByteMemory := Nat → Byte
abbrev Word := BitVec 64
abbrev Word32 := BitVec 32

inductive Width where
  | w1 | w2 | w4 | w8
  deriving DecidableEq, Repr

def Width.bytes : Width → Nat
  | .w1 => 1 | .w2 => 2 | .w4 => 4 | .w8 => 8

theorem Width.positive (w : Width) : 0 < w.bytes := by cases w <;> decide
theorem Width.le8 (w : Width) : w.bytes ≤ 8 := by cases w <;> decide

abbrev Payload (w : Width) := Fin w.bytes → Byte

/-- Lane zero occupies the low 8 bits. The head contributes to the least
    significant position, regardless of which beat contained the address. -/
def packLE : (n : Nat) → (Fin n → Byte) → Nat
  | 0, _ => 0
  | n+1, b => (b 0).toNat + 256 * packLE n (fun i => b i.succ)

private theorem packLE_bound (n : Nat) (b : Fin n → Byte) : packLE n b < 256^n := by
  induction n with
  | zero => simp [packLE]
  | succ n ih =>
    have head : (b 0).toNat < 256 := (b 0).isLt
    have tail := ih (fun i => b i.succ)
    rw [packLE, Nat.pow_succ, Nat.mul_comm (256^n)]
    omega

/-- Zero-filled raw register word. Narrow signed loads may sign-extend
    from the selected width after this alignment stage. -/
def packWord (w : Width) (b : Payload w) : Word := BitVec.ofNat 64 (packLE w.bytes b)

def beatIndex (a : Nat) : Nat := a / 8
def laneIndex (a : Nat) : Lane := ⟨a % 8, Nat.mod_lt _ (by decide)⟩

def byteAt (m : RAM) (a : Nat) : Byte := m (beatIndex a) (laneIndex a)

theorem byte_position (a : Nat) : 8 * beatIndex a + (laneIndex a).val = a := by
  simp only [beatIndex, laneIndex]
  omega

theorem beat_of_lane (p : Nat) (l : Lane) : beatIndex (8*p + l.val) = p := by
  have := l.isLt
  unfold beatIndex
  omega

def Crosses (a : Nat) (w : Width) : Prop := 8 < a % 8 + w.bytes
instance (a : Nat) (w : Width) : Decidable (Crosses a w) :=
  inferInstanceAs (Decidable (8 < a % 8 + w.bytes))

/-- Address list on the single read or write port, not parallel ports.
    Beat indices denote aligned byte addresses 8*p. -/
def beats (a : Nat) (w : Width) : List Nat :=
  if Crosses a w then [beatIndex a, beatIndex a+1] else [beatIndex a]

theorem beats_count (a : Nat) (w : Width) :
    (beats a w).length = if Crosses a w then 2 else 1 := by
  by_cases h : Crosses a w <;> simp [beats, h]

private theorem byte_beat (a : Nat) (w : Width) (i : Fin w.bytes) :
    (beatIndex (a+i.val) = beatIndex a) ∨
      (Crosses a w ∧ beatIndex (a+i.val) = beatIndex a+1) := by
  have limit := w.le8
  have hi := i.isLt
  unfold beatIndex Crosses
  omega

private theorem byte_in_beats (a : Nat) (w : Width) (i : Fin w.bytes) :
    beatIndex (a+i.val) ∈ beats a w := by
  rcases byte_beat a w i with low | ⟨cross, high⟩
  · by_cases h : Crosses a w <;> simp [beats, h, low]
  · simp [beats, cross, high]

/-- This theorem is also the explicit physical coverage/range check. -/
theorem all_beats_in_bounds (a : Nat) (w : Width) (depth : Nat)
    (inside : a + w.bytes ≤ 8*depth) :
    ∀ p ∈ beats a w, p < depth := by
  intro p member
  have size := w.positive
  by_cases cross : Crosses a w
  · simp [beats, cross] at member
    unfold Crosses at cross
    rcases member with p | p <;> simp only [p, beatIndex] <;> omega
  · simp [beats, cross] at member
    simp only [member, beatIndex]
    omega

def specLoad (m : ByteMemory) (a : Nat) (w : Width) : Payload w :=
  fun i => m (a+i.val)

def loadLanes (m : RAM) (a : Nat) (w : Width) : Payload w :=
  let low := m (beatIndex a)
  let high := if Crosses a w then m (beatIndex a+1) else fun _ => 0
  fun i =>
    let l := laneIndex (a+i.val)
    if a % 8 + i.val < 8 then low l else high l

/-- All selected lanes are the exact reference bytes in ascending address
    order, including the split. packWord gives little-endian register data. -/
theorem loadLanes_exact (m : RAM) (a : Nat) (w : Width) :
    loadLanes m a w = specLoad (byteAt m) a w := by
  funext i
  have limit := w.le8
  have hi := i.isLt
  simp only [loadLanes, specLoad, byteAt]
  by_cases low : a % 8 + i.val < 8
  · have q : beatIndex (a+i.val) = beatIndex a := by unfold beatIndex; omega
    simp [low, q]
  · have q : beatIndex (a+i.val) = beatIndex a+1 := by unfold beatIndex; omega
    have cross : Crosses a w := by unfold Crosses; omega
    simp [low, cross, q]

/-- Narrow stores use the lowest width octets of the input register. -/
def splitWord (w : Width) (v : Word) : Payload w :=
  fun i => BitVec.ofNat 8 (v.toNat / (256^i.val))

theorem splitWord_eq_bits (w : Width) (v : Word) (i : Fin w.bytes) :
    splitWord w v i = v.extractLsb' (8*i.val) 8 := by
  simp [splitWord, BitVec.extractLsb', Nat.shiftRight_eq_div_pow, Nat.pow_mul,
    show 2^8 = 256 by decide]

private theorem unpackLE (n : Nat) (b : Fin n → Byte) (i : Fin n) :
    BitVec.ofNat 8 (packLE n b / 256^i.val) = b i := by
  induction n with
  | zero => exact Fin.elim0 i
  | succ n ih =>
    refine Fin.cases ?_ (fun j => ?_) i
    · have hb : (b 0).toNat < 256 := (b 0).isLt
      apply BitVec.eq_of_toNat_eq
      simp only [packLE, Fin.val_zero, Nat.pow_zero, Nat.div_one, BitVec.toNat_ofNat]
      change ((b 0).toNat + 256 * _) % 256 = (b 0).toNat
      omega
    · have hb : (b 0).toNat < 256 := (b 0).isLt
      have tail : packLE (n+1) b / 256 = packLE n (fun k => b k.succ) := by
        simp only [packLE]
        omega
      rw [Fin.val_succ, Nat.pow_succ, Nat.mul_comm (256^j.val), ← Nat.div_div_eq_div_mul, tail]
      exact ih (fun k => b k.succ) j

/-- A packed response lane is literally bits [8*i+7:8*i], not just
    observationally equal at the byte-memory interface. -/
theorem packed_lane (w : Width) (b : Payload w) (i : Fin w.bytes) :
    (packWord w b).extractLsb' (8*i.val) 8 = b i := by
  rw [← splitWord_eq_bits w]
  have fits : packLE w.bytes b < 2^64 :=
    Nat.lt_of_lt_of_le (packLE_bound w.bytes b) (by cases w <;> decide)
  simp only [splitWord, packWord, BitVec.toNat_ofNat, Nat.mod_eq_of_lt fits]
  exact unpackLE _ _ _

theorem packWord_injective (w : Width) (b c : Payload w)
    (eq : packWord w b = packWord w c) : b = c := by
  funext i
  simpa only [packed_lane] using congrArg (fun v : Word => v.extractLsb' (8*i.val) 8) eq

/-- Reference store touches exactly the byte interval [a, a+width). -/
def specStore (m : ByteMemory) (a : Nat) (w : Width) (v : Payload w) : ByteMemory :=
  fun x =>
    if inside : a ≤ x ∧ x < a+w.bytes then
      v ⟨x-a, by omega⟩
    else m x

/-- None denotes a disabled byte lane, not a zero write. -/
abbrev LaneMask := Lane → Option Byte

def patch (a : Nat) (w : Width) (v : Payload w) (p : Nat) : LaneMask :=
  fun l =>
    let x := 8*p + l.val
    if inside : a ≤ x ∧ x < a+w.bytes then
      some (v ⟨x-a, by omega⟩)
    else none

def applyMasked (m : RAM) (p : Nat) (mask : LaneMask) : RAM :=
  fun q l => if q = p then (mask l).getD (m q l) else m q l

def maskedStore (m : RAM) (a : Nat) (w : Width) (v : Payload w) : RAM :=
  (beats a w).foldl (fun acc p => applyMasked acc p (patch a w v p)) m

private theorem apply_patches (m : RAM) (a : Nat) (w : Width) (v : Payload w)
    (ps : List Nat) (p : Nat) (l : Lane) :
    (ps.foldl (fun acc q => applyMasked acc q (patch a w v q)) m) p l =
      if p ∈ ps then (patch a w v p l).getD (m p l) else m p l := by
  induction ps generalizing m with
  | nil => simp
  | cons first rest ih =>
    rw [List.foldl_cons, ih]
    by_cases head : p = first
    · subst first
      cases h : patch a w v p l <;> simp [applyMasked, h]
    · simp [head, applyMasked]

/-- Writes to one/two aligned positions implement the byte store, with
    exact data and preservation of *every* outside byte. -/
theorem maskedStore_exact (m : RAM) (a : Nat) (w : Width) (v : Payload w) :
    byteAt (maskedStore m a w v) = specStore (byteAt m) a w v := by
  funext x
  have pos := byte_position x
  simp only [byteAt, maskedStore, apply_patches, patch, pos, specStore]
  by_cases h : a ≤ x ∧ x < a+w.bytes
  · have xPos : a + (x-a) = x := by omega
    have covers := byte_in_beats a w ⟨x-a, by omega⟩
    simp only [xPos] at covers
    simp [h, covers]
  · simp [h]

theorem store_preserves_outside (m : RAM) (a : Nat) (w : Width) (v : Payload w)
    (x : Nat) (outside : x < a ∨ a+w.bytes ≤ x) :
    byteAt (maskedStore m a w v) x = byteAt m x := by
  rw [maskedStore_exact]
  simp [specStore, show ¬ (a ≤ x ∧ x < a+w.bytes) by omega]

/-- A 33-bit effective address preserves the full sum of unsigned
    memory32 arguments. The end-of-window test below is not a 33-bit add. -/
def sum33 (base offset : Word32) : BitVec 33 := base.setWidth 33 + offset.setWidth 33

theorem sum33_exact (base offset : Word32) :
    (sum33 base offset).toNat = base.toNat + offset.toNat := by
  have hb : base.toNat < 4294967296 := base.isLt
  have ho : offset.toNat < 4294967296 := offset.isLt
  rw [sum33, BitVec.toNat_add, BitVec.toNat_setWidth_of_le (by decide : 32 ≤ 33),
    BitVec.toNat_setWidth_of_le (by decide : 32 ≤ 33)]
  exact Nat.mod_eq_of_lt (show base.toNat + offset.toNat < 8589934592 by omega)

def effective (base offset : Word32) : Nat := base.toNat + offset.toNat

/-- Check width ≤limit, then compare EA with limit−width. This is equivalent
    to the mathematical end-of-window test and avoids an overflow if a
    hardware designer naively adds width to a maximal 33-bit EA. -/
def Admits (depth : Nat) (base offset : Word32) (w : Width) : Prop :=
  w.bytes ≤ 8*depth ∧ effective base offset ≤ 8*depth-w.bytes

instance (depth : Nat) (base offset : Word32) (w : Width) :
    Decidable (Admits depth base offset w) :=
  inferInstanceAs (Decidable (w.bytes ≤ 8*depth ∧ effective base offset ≤ 8*depth-w.bytes))

theorem admits_iff (depth : Nat) (base offset : Word32) (w : Width) :
    Admits depth base offset w ↔ effective base offset + w.bytes ≤ 8*depth := by
  unfold Admits
  omega

structure Result (X : Type) where
  value : Option X -- None means this operation trapped
  memory : RAM
  readBeats : List Nat
  writeBeats : List Nat

def trap {X : Type} (m : RAM) : Result X := ⟨none, m, [], []⟩

def load (m : RAM) (depth : Nat) (base offset : Word32) (w : Width) : Result Word :=
  let a := effective base offset
  if Admits depth base offset w then
    ⟨some (packWord w (loadLanes m a w)), m, beats a w, []⟩
  else trap m

def store (m : RAM) (depth : Nat) (base offset : Word32) (w : Width) (word : Word) : Result Unit :=
  let a := effective base offset
  if Admits depth base offset w then
    ⟨some (), maskedStore m a w (splitWord w word), [], beats a w⟩
  else trap m

theorem load_legal (m : RAM) (depth : Nat) (base offset : Word32) (w : Width)
    (ok : effective base offset + w.bytes ≤ 8*depth) :
    load m depth base offset w =
      ⟨some (packWord w (specLoad (byteAt m) (effective base offset) w)),
        m, beats (effective base offset) w, []⟩ := by
  simp [load, (admits_iff depth base offset w).mpr ok, loadLanes_exact]

theorem store_legal (m : RAM) (depth : Nat) (base offset : Word32) (w : Width) (word : Word)
    (ok : effective base offset + w.bytes ≤ 8*depth) :
    let step := store m depth base offset w word
    step.value = some () ∧ step.readBeats = [] ∧ step.writeBeats = beats (effective base offset) w ∧
      byteAt step.memory = specStore (byteAt m) (effective base offset) w (splitWord w word) := by
  simp [store, (admits_iff depth base offset w).mpr ok, maskedStore_exact]

/-- Test the entire interval before the first access. Even when its first
    beat is inside RAM, a crossing store that ends outside commits nothing. -/
theorem precise_oob (m : RAM) (depth : Nat) (base offset : Word32) (w : Width) (word : Word)
    (bad : 8*depth < effective base offset + w.bytes) :
    load m depth base offset w = trap m ∧ store m depth base offset w word = trap m := by
  have no : ¬ Admits depth base offset w := fun h => by
    have := (admits_iff depth base offset w).mp h
    omega
  simp [load, store, no]

private theorem missed_byte (a : Nat) (w : Width) (cross : Crosses a w) (selected : Nat) :
    ∃ i : Fin w.bytes, beatIndex (a+i.val) ≠ selected := by
  have nonempty := w.positive
  have within := w.le8
  by_cases hits : selected = beatIndex a
  · let last : Fin w.bytes := ⟨w.bytes-1, by omega⟩
    have high : beatIndex (a+last.val) = beatIndex a+1 := by
      unfold Crosses at cross
      unfold beatIndex
      simp only [last]
      omega
    exact ⟨last, by rw [high, hits]; omega⟩
  · exact ⟨⟨0, nonempty⟩, by simpa using Ne.symm hits⟩

/-- With arbitrary initial data and no cache/side input, one read of any
    single aligned beat cannot yield a crossing load. The witness differs
    only in one required byte on the unseen beat. -/
theorem cross_needs_two_reads (a : Nat) (w : Width) (cross : Crosses a w) (selected : Nat)
    (decode : Beat → Word) :
    ¬ ∀ m : RAM, decode (m selected) = packWord w (specLoad (byteAt m) a w) := by
  intro correct
  obtain ⟨i, miss⟩ := missed_byte a w cross selected
  let m0 : RAM := fun _ _ => 0
  let m1 : RAM := fun p l => if 8*p+l.val = a+i.val then 1 else 0
  have observed : m0 selected = m1 selected := by
    funext l
    have neq : 8*selected+l.val ≠ a+i.val := fun eq =>
      miss (eq ▸ beat_of_lane selected l)
    simp [m0, m1, neq]
  have raw : specLoad (byteAt m0) a w = specLoad (byteAt m1) a w :=
    packWord_injective _ _ _
      ((correct m0).symm.trans ((congrArg decode observed).trans (correct m1)))
  have atByte := congrFun raw i
  simp [specLoad, byteAt, m0, m1, byte_position] at atByte

/-- There exists one universal payload (all its bytes are 1) and one
    initial RAM (all zero) on which an update of any one aligned beat
    fails to implement a crossing store, even with arbitrary lane enables. -/
theorem cross_needs_two_writes (a : Nat) (w : Width) (cross : Crosses a w)
    (selected : Nat) (mask : LaneMask) :
    let m : RAM := fun _ _ => 0
    byteAt (applyMasked m selected mask) ≠ specStore (byteAt m) a w (fun _ => 1) := by
  intro m eq
  obtain ⟨i, miss⟩ := missed_byte a w cross selected
  have inWindow := i.isLt
  have h : a ≤ a+i.val ∧ a+i.val < a+w.bytes := by omega
  have atByte := congrFun eq (a+i.val)
  simp [byteAt, applyMasked, miss, specStore, h, m] at atByte

/-- If the RAM lacks lane enables, a read of old data and full-beat
    replacement implements the same patch, provided nothing can modify
    the beat between the read and the replacement. -/
def merge (old : Beat) (mask : LaneMask) : Beat := fun i => (mask i).getD (old i)

def fullWrite (m : RAM) (p : Nat) (data : Beat) : RAM :=
  fun q l => if q = p then data l else m q l

theorem rmw_refines_masked (m : RAM) (p : Nat) (mask : LaneMask) :
    fullWrite m p (merge (m p) mask) = applyMasked m p mask := by
  funext q l
  by_cases h : q = p <;> simp [fullWrite, merge, applyMasked, h]

/-- On a partial store without lane enables and without already-known old
    lanes, no precomputed replacement works for every memory. -/
theorem partial_needs_old_lane (p : Nat) (mask : LaneMask) (i : Lane)
    (disabled : mask i = none) (replacement : Beat) :
    ¬ ∀ m, fullWrite m p replacement = applyMasked m p mask := by
  intro all
  have zero := congrFun (congrFun (all (fun _ _ => 0)) p) i
  have one := congrFun (congrFun (all (fun _ _ => 1)) p) i
  simp [fullWrite, applyMasked, disabled] at zero one
  have incompatible := zero.symm.trans one
  exact (by decide : (0 : Byte) ≠ 1) incompatible

/-- A crossing store partially covers both of its aligned beats. With no
    mask ports, neither half can be sent as an old-data-independent word. -/
theorem cross_has_disabled_lane (a : Nat) (w : Width) (v : Payload w)
    (cross : Crosses a w) (p : Nat) :
    ∃ l : Lane, patch a w v p l = none := by
  have nonaligned : a ≠ 8*p := by
    have limit := w.le8
    unfold Crosses at cross
    omega
  by_cases first : 8*p < a
  · exact ⟨0, by simp [patch, show ¬ (a ≤ 8*p ∧ 8*p < a+w.bytes) by omega]⟩
  · have limit := w.le8
    refine ⟨⟨7, by decide⟩, ?_⟩
    apply dif_neg
    change ¬ (a ≤ 8*p+7 ∧ 8*p+7 < a+w.bytes)
    omega

def unmaskedStore (m : RAM) (a : Nat) (w : Width) (v : Payload w) : RAM :=
  (beats a w).foldl (fun acc p => fullWrite acc p (merge (acc p) (patch a w v p))) m

theorem unmaskedStore_exact (m : RAM) (a : Nat) (w : Width) (v : Payload w) :
    byteAt (unmaskedStore m a w v) = specStore (byteAt m) a w v := by
  have same : unmaskedStore m a w v = maskedStore m a w v := by
    simp only [unmaskedStore, maskedStore, rmw_refines_masked]
  rw [same, maskedStore_exact]

end W3Window
