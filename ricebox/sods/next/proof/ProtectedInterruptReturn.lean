import Init.Data.BitVec.Lemmas
import Init.Omega

namespace Sods.ProtectedInterruptReturn

abbrev Word := BitVec 32
def writable : Word := 0x003d7fd5
def forbidden : Word := 0x00024300
def id : Word := 0x00200000
def rf : Word := 0x00010000
def varied : Word := 0x001d3cd5

def restore (live image : Word) : Word :=
  (live &&& ~~~writable) ||| (image &&& writable)

theorem actualFlagsFromImage (live image : Word) :
    restore live image &&& writable = image &&& writable := by
  simp [restore,BitVec.and_or_distrib_right,BitVec.and_assoc]

theorem outsideFlagsPreserved (live image : Word) :
    restore live image &&& ~~~writable = live &&& ~~~writable := by
  simp [restore,BitVec.and_or_distrib_right,BitVec.and_assoc]

def legal (live image : Word) : Prop :=
    image &&& forbidden = 0 ∧ image &&& id = live &&& id

-- On already admitted inputs, the restored bits that can vary are
-- precisely 'varied'. Validating the excluded/stable control bits is
-- still necessary at the boundary; this is not a shortcut for admission.
theorem legalImagesProjectExactly (live a b : Word) (ha : legal live a) (hb : legal live b) :
    restore live a = restore live b ↔ a &&& varied = b &&& varied := by
  have hproj (image : Word) (h : legal live image) :
      image &&& writable = (image &&& varied) ||| (live &&& id) := by
    have decomp : writable = (varied ||| (writable &&& forbidden)) ||| id := rfl
    rw [decomp,BitVec.and_or_distrib_left,BitVec.and_or_distrib_left]
    have empty : image &&& (writable &&& forbidden) = 0 := by
      rw [BitVec.and_comm writable forbidden,← BitVec.and_assoc,h.1]
      exact BitVec.zero_and
    have pad : (image &&& varied) ||| 0 = image &&& varied := BitVec.or_zero
    rw [empty,h.2,pad]
  constructor
  · intro equal
    have keep : restore live a &&& writable = restore live b &&& writable :=
      congrArg (fun w : Word => w &&& writable) equal
    rw [actualFlagsFromImage,actualFlagsFromImage,hproj a ha,hproj b hb] at keep
    have mask := congrArg (fun w : Word => w &&& varied) keep
    have hidden : live &&& id &&& varied = 0#32 := by
      have diff : id &&& varied = 0#32 := rfl
      rw [BitVec.and_assoc,diff,BitVec.and_zero]
    simpa [BitVec.and_or_distrib_right,hidden,BitVec.and_assoc] using mask
  · intro projected
    unfold restore
    rw [hproj a ha,hproj b hb,projected]

theorem rfComesFromImage (live image : Word) :
    restore live image &&& rf = image &&& rf := by
  have parts : writable &&& rf = rf := rfl
  have read := congrArg (fun w : Word => w &&& rf) (actualFlagsFromImage live image)
  simpa [BitVec.and_assoc,parts] using read

theorem savedFaultRfReachesReturnedCut (live interrupted : Word) :
    restore live (interrupted ||| rf) &&& rf = rf := by
  rw [rfComesFromImage]
  apply BitVec.eq_of_getLsbD_eq_iff.mpr
  intro i _
  simp only [BitVec.getLsbD_and,BitVec.getLsbD_or]
  cases rf.getLsbD i <;> simp

def clearRf (flags : Word) : Word := flags &&& ~~~rf

theorem ordinaryRetirementOnlyConsumesRf (flags mask : Word) (disjoint : rf &&& mask = 0) :
    clearRf flags &&& rf = 0 ∧ clearRf flags &&& mask = flags &&& mask := by
  constructor
  · simp [clearRf,BitVec.and_assoc]
  · have keep : ~~~rf &&& mask = mask := by
      have partition : mask = (rf &&& mask) ||| (~~~rf &&& mask) := by
        rw [← BitVec.and_or_distrib_right,BitVec.or_not_self,BitVec.allOnes_and]
      rw [disjoint] at partition
      exact (BitVec.zero_or.symm.trans partition.symm)
    simp [clearRf,BitVec.and_assoc,keep]

def selector (slot : Word) : BitVec 16 := slot.extractLsb' 0 16

theorem highSelectorHalfDoesNotChooseDescriptor (low high : BitVec 16) :
    selector ((low.zeroExtend 32) ||| (high.zeroExtend 32 <<< 16)) = low := by
  apply BitVec.eq_of_getLsbD_eq_iff.mpr
  intro i within
  have size : i < 32 := by omega
  simp [selector,within,size]

theorem wholeFrameIff (sp ramStart ramEnd : Nat) :
    (ramStart ≤ sp ∧ sp+12 ≤ ramEnd) ↔
      ∀ i < 12, ramStart ≤ sp+i ∧ sp+i < ramEnd := by
  constructor
  · intro bounds i hi
    omega
  · intro all
    have low := (all 0 (by decide)).1
    have endByte := (all 11 (by decide)).2
    omega

theorem nonwrappingAdvance (esp : Word) (bound : esp.toNat+12 < 2^32) :
    (esp + 12).toNat = esp.toNat+12 := by
  have numeral : (12 : Word).toNat = 12 := rfl
  rw [BitVec.toNat_add,numeral,Nat.mod_eq_of_lt bound]

theorem deliveryAndReturnRestoreTop (top : Nat) (space : 12 ≤ top) :
    (top-12)+12=top := by omega

structure PublicCut where
  pc : Word
  sp : Word
  flags : Word
  retired : Nat
  deriving DecidableEq

-- The paid condition accounts for the first effect after the checked
-- prefix, not the existence of another instruction at the returned PC.
def receipt (before : PublicCut) (paid admitted : Bool) (target frame : Word) : PublicCut :=
  if paid && admitted then
    ⟨target,before.sp+12,restore before.flags frame,before.retired+1⟩
  else before

theorem noPartialReturn (before : PublicCut) (paid admit : Bool) (target frame : Word)
    (h : (paid && admit) = false) :
    receipt before paid admit target frame = before := by simp [receipt,h]

theorem exactBudgetReturnsWithoutAnotherRetirement (before : PublicCut) (target image : Word)
    (quiet budget : Nat) (exact : budget = quiet+1) :
    receipt before (decide (quiet < budget)) true target image =
      ⟨target,before.sp+12,restore before.flags image,before.retired+1⟩ := by
  simp [receipt,exact]

theorem sameStackAndOldPcDoNotDetermineNewPc :
    ¬ ∃ kernel : PublicCut → Word, ∀ (before : PublicCut) target image,
      kernel before = (receipt before true true target image).pc := by
  rintro ⟨kernel,works⟩
  let initial : PublicCut := ⟨0,0,2,0⟩
  have one : kernel initial = 1 := works initial 1 0
  have two : kernel initial = 2 := works initial 2 0
  exact (by decide : (1 : Word) ≠ 2) (one.symm.trans two)

end Sods.ProtectedInterruptReturn
