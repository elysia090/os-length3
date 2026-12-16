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
