import Std.Tactic.BVDecide

namespace Sods.ProtectedFlags

abbrev Eflags := BitVec 32

def cldMask : Eflags := 0xfffffbff
def cliMask : Eflags := 0xfffffdff

def clear (flags mask : Eflags) : Eflags := flags &&& mask

theorem carrierExact (flags mask : Eflags) :
    (clear flags mask).zeroExtend 64 =
      flags.zeroExtend 64 &&& mask.zeroExtend 64 := by
  unfold clear
  bv_decide

theorem adjacentMasks (flags : Eflags) :
    clear (clear flags cldMask) cliMask =
      clear flags (cldMask &&& cliMask) := by
  unfold clear cldMask cliMask
  bv_decide

theorem preservesOtherBits (flags : Eflags) :
    (clear (clear flags cldMask) cliMask) &&& (0xfffff9ff : Eflags) =
      flags &&& (0xfffff9ff : Eflags) := by
  unfold clear cldMask cliMask
  bv_decide

end Sods.ProtectedFlags

namespace Sods.ProtectedAddresses

open Sods.ProtectedFlags

def lane (flags mask : Eflags) : BitVec 1 :=
  if (flags &&& mask) = 0 then 0 else 1

def publish (flags : Eflags) (df intr : BitVec 1) : Eflags :=
  (flags &&& 0xfffff9ff) ||| (df.zeroExtend 32 <<< 10) ||| (intr.zeroExtend 32 <<< 9)

theorem preserve (flags : Eflags) :
    publish flags (lane flags 0x400) (lane flags 0x200) = flags := by
  unfold publish lane
  bv_decide

theorem direction (flags : Eflags) :
    publish flags 0 (lane flags 0x200) = clear flags cldMask := by
  unfold publish lane clear cldMask
  bv_decide

theorem interrupt (flags : Eflags) :
    publish flags (lane flags 0x400) 0 = clear flags cliMask := by
  unfold publish lane clear cliMask
  bv_decide

def addressLow (base index disp : BitVec 32) (scale : Nat) : BitVec 32 :=
  (base.zeroExtend 64 + (index.zeroExtend 64 <<< scale) + disp.signExtend 64).extractLsb' 0 32

def address32 (base index disp : BitVec 32) (scale : Nat) : BitVec 32 :=
  base + (index <<< scale) + disp

theorem addressCarrier (base index disp : BitVec 32) :
    addressLow base index disp 0 = address32 base index disp 0 ∧
    addressLow base index disp 1 = address32 base index disp 1 ∧
    addressLow base index disp 2 = address32 base index disp 2 ∧
    addressLow base index disp 3 = address32 base index disp 3 := by
  unfold addressLow address32
  bv_decide

end Sods.ProtectedAddresses

namespace Sods.ProtectedStack

abbrev W32 := BitVec 32

def storeColumns (beforeStore : Fin 15 → BitVec 64) (address value : BitVec 64) :
    Fin 15 → BitVec 64 :=
  fun i => if i.val = 10 then address else if i.val = 11 then value else beforeStore i

theorem prefixSurvives (beforeStore : Fin 15 → BitVec 64) (address value : BitVec 64)
    (i : Fin 15) (other : i.val < 10 ∨ i.val ≥ 12) :
    storeColumns beforeStore address value i = beforeStore i := by
  have notAddress : i.val ≠ 10 := by omega
  have notValue : i.val ≠ 11 := by omega
  simp [storeColumns, notAddress, notValue]

theorem fourByteStackAddress (esp : W32) :
    (esp.zeroExtend 64 + (0xfffffffffffffffc : BitVec 64)).extractLsb' 0 32 = esp - 4 := by
  bv_decide

theorem rel32Target (fallthrough displacement : W32) :
    (fallthrough.zeroExtend 64 + displacement.signExtend 64).extractLsb' 0 32 =
      fallthrough + displacement := by
  bv_decide

theorem popIncrement (esp : W32) :
    (esp.zeroExtend 64 + (4 : BitVec 64)).extractLsb' 0 32 = esp + 4 := by
  bv_decide

def popStackView (alias : Bool) (esp transferred : W32) : W32 :=
  if alias then transferred else esp + 4

theorem popAlias : ∀ (esp transferred : W32),
    popStackView true esp transferred = transferred ∧
    popStackView false esp transferred = esp + 4 := by
  intro _ _
  exact ⟨rfl, rfl⟩

end Sods.ProtectedStack

namespace Sods.ProtectedTables

def pointer32 (base : BitVec 32) (limit : BitVec 16) : BitVec 48 :=
  (base.zeroExtend 48 <<< 16) ||| limit.zeroExtend 48

theorem sixByteFields (base : BitVec 32) (limit : BitVec 16) :
    (pointer32 base limit).extractLsb' 0 16 = limit ∧
    (pointer32 base limit).extractLsb' 16 32 = base := by
  unfold pointer32
  bv_decide

end Sods.ProtectedTables

namespace Sods.ProtectedSegments

abbrev U64 := BitVec 64

def accessed (descriptor : U64) : U64 := descriptor ||| (1 <<< 40)

theorem accessedPreservesOtherBits (d : U64) :
    accessed d &&& 0xfffffeffffffffff = d &&& 0xfffffeffffffffff := by
  unfold accessed
  bv_decide

theorem accessedByte (d : U64) :
    (accessed d).extractLsb' 40 8 = d.extractLsb' 40 8 ||| 1 := by
  unfold accessed
  bv_decide

theorem accessedIdempotent (d : U64) : accessed (accessed d) = accessed d := by
  unfold accessed
  bv_decide

theorem inclusiveSlot (selector limit : Nat) :
    selector + 7 ≤ limit ↔ ∀ i < 8, selector + i ≤ limit := by
  constructor
  · intro last i small
    omega
  · intro every
    exact every 7 (by decide)

-- One input per *retired* instruction: true exactly for admitted MOV SS.
-- A rejected attempt is absent, so it cannot consume the incoming shadow.
def shadow (incoming : Bool) (retired : List Bool) : Bool :=
  retired.foldl (fun _ ss => ss) incoming

theorem splitShadow (initial : Bool) (left right : List Bool) :
    shadow initial (left ++ right) = shadow (shadow initial left) right := by
  simp [shadow, List.foldl_append]

theorem shadowFromRetirement (initial : Bool) :
    shadow initial [] = initial ∧ shadow initial [true] = true
      ∧ shadow initial [true,false] = false := by
  exact ⟨rfl,rfl,rfl⟩

end Sods.ProtectedSegments

namespace Sods.ProtectedReturns

abbrev W32 := BitVec 32

def frame (target selectorWord : W32) : BitVec 64 :=
  target.zeroExtend 64 ||| (selectorWord.zeroExtend 64 <<< 32)

theorem returnFields (target : W32) (selector unused : BitVec 16) :
    let high := selector.zeroExtend 32 ||| (unused.zeroExtend 32 <<< 16)
    let bytes := frame target high
    bytes.extractLsb' 0 32 = target ∧ bytes.extractLsb' 32 16 = selector := by
  unfold frame
  bv_decide

theorem eightBytePop (esp : W32) :
    (esp.zeroExtend 64 + (8 : BitVec 64)).extractLsb' 0 32 = esp + 8 := by
  bv_decide

theorem farStackRoundTrip (esp target : W32) (selector unused : BitVec 16) :
    let top := esp - 4 - 4
    let selectorWord := selector.zeroExtend 32 ||| (unused.zeroExtend 32 <<< 16)
    let bytes := frame target selectorWord
    top + 8 = esp ∧ bytes.extractLsb' 0 32 = target ∧ bytes.extractLsb' 32 16 = selector := by
  unfold frame
  bv_decide

theorem signedPushImmediate (imm : BitVec 8) :
    (imm.signExtend 64).extractLsb' 0 32 = imm.signExtend 32 := by
  bv_decide

end Sods.ProtectedReturns

namespace Sods.ProtectedProjection

abbrev Word := BitVec 32

theorem maskAndOr (x m k : Word) :
    (x &&& m) ||| k = (x &&& (m &&& ~~~k)) ^^^ k := by
  bv_decide

def canonical (flags mask : Word) : Word := flags &&& ~~~mask

theorem noHiddenAf (flags incoming : Word) :
    canonical ((flags &&& 0xffffffef) ||| (incoming &&& 0x10)) 0x10
      = canonical flags 0x10 := by
  unfold canonical
  bv_decide

theorem canonicalIdempotent (flags mask : Word) :
    canonical (canonical flags mask) mask = canonical flags mask := by
  unfold canonical
  bv_decide

-- Affine-by-bit projection cannot route a carry between bit lanes.
theorem addressPlusFourNeedsACarry :
    ¬∃ mask bias : Word, ∀ x : Word, x + 4 = (x &&& mask) ^^^ bias := by
  intro ⟨mask,bias,h⟩
  have zero := h 0
  have four := h 4
  bv_decide

universe u
variable {α : Type u}

def Supports (basis : α) (terms : List (α → Prop)) : Prop :=
  ∀ expr ∈ terms, expr basis

theorem intervalBasis (basis : α) (left right : List (α → Prop)) :
    Supports basis (left ++ right) ↔ Supports basis left ∧ Supports basis right := by
  unfold Supports
  constructor
  · intro shared
    exact ⟨fun t ht => shared t (List.mem_append.mpr (Or.inl ht)),
           fun t ht => shared t (List.mem_append.mpr (Or.inr ht))⟩
  · intro h t ht
    rcases List.mem_append.mp ht with ht | ht
    · exact h.1 t ht
    · exact h.2 t ht

theorem excludesOneMore (left : List (α → Prop)) (next : α → Prop)
    (conflict : ∀ a, Supports a left → ¬next a) :
    ¬∃ basis, Supports basis (left ++ [next]) := by
  intro ⟨basis, enlarged⟩
  have h := (intervalBasis basis left [next]).mp enlarged
  exact conflict basis h.1 (h.2 next (by simp))

end Sods.ProtectedProjection

namespace Sods.ProtectedStackFlags

abbrev W32 := BitVec 32

def writable : W32 := 0x00247fd5
def rf : W32 := 0x00010000
def image (flags : W32) : W32 := flags &&& 0x00fcffff

def load (flags frame : W32) : W32 :=
  (flags &&& ~~~(writable ||| rf)) ||| (frame &&& writable)

theorem pushClearsRfVmAndHighByte (eflags : W32) :
    image eflags &&& 0xff030000 = 0 := by
  unfold image
  bv_decide

theorem onlyWritableFromFrame (initial frame : W32) :
    load initial frame &&& writable = frame &&& writable := by
  unfold load writable rf
  bv_decide

theorem popPreservesReservedAndVirtual (initial frame : W32) :
    let keep := ~~~(writable ||| rf)
    load initial frame &&& keep = initial &&& keep := by
  unfold load writable rf
  bv_decide

theorem popClearsRf (initial frame : W32) :
    load initial frame &&& rf = 0 := by
  unfold load writable rf
  bv_decide

theorem idChangeIsExactlyTheStackBit (initial frame : W32) :
    (load initial frame &&& 0x00200000 = initial &&& 0x00200000) ↔
      (frame &&& 0x00200000 = initial &&& 0x00200000) := by
  unfold load writable rf
  bv_decide

end Sods.ProtectedStackFlags
