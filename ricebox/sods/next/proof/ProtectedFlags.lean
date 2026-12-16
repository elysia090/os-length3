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
