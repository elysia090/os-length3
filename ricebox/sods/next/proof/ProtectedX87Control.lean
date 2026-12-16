import Init.Data.BitVec.Lemmas
import Init.Omega

namespace Sods.ProtectedX87Control

abbrev W16 := BitVec 16
abbrev W32 := BitVec 32

def disabled (cr0 : W32) : Bool := cr0 &&& 0xc != 0

theorem noWaitGateDependsOnlyOnEmTs (cr0 other : W32)
    (same : cr0 &&& 0xc = other &&& 0xc) :
    disabled cr0 = disabled other := by
  exact congrArg (fun x : W32 => x != 0) same

theorem noWaitGateExamples :
    disabled 0x11 = false ∧ disabled 0x33 = false ∧
    disabled 0x15 = true ∧ disabled 0x19 = true ∧ disabled 0x1d = true := by decide

inductive Admission | commit | deviceFault | refusal
  deriving DecidableEq

def admit (cr0 : W32) (valueKnown owned : Bool) : Admission :=
  if disabled cr0 then .deviceFault
  else if valueKnown && owned then .commit else .refusal

theorem deviceFaultPrecedesAnyOperand (cr0 : W32) (known owned : Bool)
    (off : disabled cr0 = true) :
    admit cr0 known owned = .deviceFault := by simp [admit,off]

theorem ordinaryNeedsBothProjections (cr0 : W32) (known owned : Bool)
    (on : disabled cr0 = false) :
    admit cr0 known owned = .commit ↔ known = true ∧ owned = true := by
  cases known <;> cases owned <;> simp [admit,on]

def tagsAfterInit : W16 := 0xffff

theorem everyPhysicalTagMarkedEmpty :
    ∀ i : Fin 8, tagsAfterInit.extractLsb' (2*i.val) 2 = 3 := by decide

def cc : W16 := 0x4700

theorem conditionWordNamesOnlyTheFourCcBits :
    cc = (1 <<< 8) ||| (1 <<< 9) ||| (1 <<< 10) ||| (1 <<< 14) := rfl

def publishedStatus (prior : W16) : W16 := prior &&& ~~~cc
def unknownAfterObservation (prior : W16) : W16 := prior ||| cc

theorem canonicalStatusPreservesAllOtherBits (prior : W16) :
    publishedStatus prior &&& cc = 0 ∧
    publishedStatus prior &&& ~~~cc = prior &&& ~~~cc := by
  simp [publishedStatus,BitVec.and_assoc]

theorem observingCannotMakeCcKnown (before : W16) :
    unknownAfterObservation before &&& cc = cc := by
  apply BitVec.eq_of_getLsbD_eq_iff.mpr
  intro i _
  simp only [unknownAfterObservation,BitVec.getLsbD_and,BitVec.getLsbD_or]
  cases cc.getLsbD i <;> simp

def knownView (status unknown : W16) : W16 := status &&& ~~~unknown

-- A complete FNSTSW output observes every bit, unlike FNSTCW.
-- The two completions 0 and 'unknown' give a witness when a bit is missing.
theorem fullStatusCanBeDisclosedIff (unknown : W16) :
    (∀ a b, knownView a unknown = knownView b unknown → a = b) ↔ unknown = 0 := by
  constructor
  · intro known
    have h : knownView 0 unknown = knownView unknown unknown := by simp [knownView]
    exact (known 0 unknown h).symm
  · rintro rfl a b eq
    unfold knownView at eq
    have all : ~~~(0 : W16) = BitVec.allOnes 16 := rfl
    rw [all,BitVec.and_allOnes,BitVec.and_allOnes] at eq
    exact eq

def axMerge (eax : W32) (status : W16) : W32 :=
  (eax &&& 0xffff0000) ||| status.zeroExtend 32

theorem axMergeKeepsHighHalf (eax : W32) (status : W16) :
    (axMerge eax status).extractLsb' 16 16 = eax.extractLsb' 16 16 := by
  apply BitVec.eq_of_getLsbD_eq_iff.mpr
  intro i hi
  have upper : 16+i < 32 := by omega
  have bit : (0xffff0000 : W32).getLsbD (16+i) = true := by
    have halves : (0xffff0000 : W32) = (BitVec.allOnes 16 ++ (0 : W16)) := rfl
    have high : ¬ 16+i < 16 := by omega
    have index : 16+i-16=i := by omega
    rw [halves,BitVec.getLsbD_append,if_neg high,index,BitVec.getLsbD_allOnes]
    exact decide_eq_true hi
  have mask : (0xffff0000 : W32)[16+i] = true :=
    (BitVec.getLsbD_eq_getElem upper).symm.trans bit
  simp [axMerge,hi,upper]
  intro _
  exact mask

end Sods.ProtectedX87Control
