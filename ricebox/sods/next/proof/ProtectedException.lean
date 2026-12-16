import Init.Data.BitVec.Lemmas
import Init.Omega

namespace Sods.ProtectedException

abbrev Word := BitVec 32
def rf : Word := 0x00010000
def saved (flags : Word) : Word := flags ||| rf

-- The saved fault image forces RF, not the otherwise unobserved flags.
theorem savedFlagsExactly (known : Word) :
    (∀ x y, x &&& known = y &&& known → saved x = saved y) ↔
      ~~~known &&& ~~~rf = 0 := by
  constructor
  · intro same
    let diff := ~~~known &&& ~~~rf
    have hide : (0 : Word) &&& known = diff &&& known := by
      apply BitVec.eq_of_getLsbD_eq_iff.mpr
      intro i hi
      simp only [diff,BitVec.getLsbD_and,BitVec.getLsbD_not,hi,decide_true,
        Bool.true_and]
      cases known.getLsbD i <;> simp
    have seen := same 0 diff hide
    have tail : diff &&& ~~~rf = diff := by
      unfold diff
      rw [BitVec.and_assoc,BitVec.and_self]
    have masked := congrArg (fun w : Word => w &&& ~~~rf) seen
    simpa [saved,BitVec.and_or_distrib_right,tail,diff] using masked.symm
  · intro invisible x y equal
    apply BitVec.eq_of_getLsbD_eq_iff.mpr
    intro i hi
    have hidden : ((!known.getLsbD i) && (!rf.getLsbD i)) = false := by
      have h := congrArg (fun w : Word => w.getLsbD i) invisible
      simp only [BitVec.getLsbD_and,BitVec.getLsbD_not,hi,decide_true,Bool.true_and] at h
      exact h.trans (show (0 : Word).getLsbD i = false from BitVec.getLsbD_zero)
    have same := congrArg (fun w : Word => w.getLsbD i) equal
    cases a : rf.getLsbD i with
    | false =>
      have b : known.getLsbD i = true := by
        cases k : known.getLsbD i
        · simp [k,a] at hidden
        · rfl
      simp only [BitVec.getLsbD_and,b,Bool.and_true] at same
      simpa only [saved,BitVec.getLsbD_or,a,Bool.or_false] using same
    | true =>
      simp only [saved,BitVec.getLsbD_or,a,Bool.or_true]

theorem opaqueAfChangesSavedWord :
    ((0x00000446 : Word) &&& 0xffffffef) = ((0x00000456 : Word) &&& 0xffffffef) ∧
      saved 0x00000446 = 0x00010446 ∧ saved 0x00000456 = 0x00010456 ∧
      saved 0x00000446 ≠ saved 0x00000456 := by decide

def live (interrupt : Bool) (flags : Word) : Word :=
    flags &&& ~~~(0x00034100 ||| if interrupt then 0x200 else 0)

theorem liveResumeAlwaysCleared (interrupt : Bool) (flags : Word) :
    live interrupt flags &&& rf = 0 := by
  cases interrupt <;> simp only [live,Bool.false_eq_true,if_false,if_true,rf] <;>
  rw [BitVec.and_assoc] <;>
  rw [show (~~~(0x00034100 ||| _) : Word) &&& 0x00010000 = 0 from rfl] <;>
  exact BitVec.and_zero

theorem gateCoversWholeSlotIff (vector limit : Nat) :
    8*vector+7 ≤ limit ↔ ∀ byte < 8, 8*vector+byte ≤ limit := by
  constructor
  · intro h byte within
    omega
  · intro h
    exact h 7 (by decide)

def frame (pc : Word) (cs : BitVec 16) (flags : Word) : List Word :=
  [pc,cs.zeroExtend 32,saved flags]

theorem noErrorFrameContainsExactly (pc : Word) (cs : BitVec 16) (flags : Word) :
    (frame pc cs flags).length*4 = 12 ∧
      (frame pc cs flags)[0]? = some pc ∧
      (frame pc cs flags)[1]? = some (cs.zeroExtend 32) ∧
      (frame pc cs flags)[2]? = some (saved flags) := by
  simp [frame]

theorem completeStackExtent (top : Nat) (fit : 12 ≤ top) :
    (top-12)+12=top ∧ ∀ offset < 12, top-12 ≤ top-12+offset ∧ top-12+offset < top := by
  constructor
  · omega
  · intro offset within
    omega

-- Observable branch is stored in the live gate, not provided by the UD2
-- bytes. The same saved frame can lead to either handler.
theorem targetCannotBeInferredFromFaultingPcAlone :
    ¬ ∃ next : Word → Word, ∀ source gate, next source = gate := by
  rintro ⟨next,h⟩
  have a := h 0 0
  have b := h 0 1
  rw [a] at b
  exact (by decide : (0 : Word) ≠ 1) b

inductive Stop
  | budget | denied | delivered
  deriving DecidableEq

def debit (quiet : Nat) (paid authorized : Bool) : Nat × Nat × Stop :=
  if !paid then (quiet,quiet,.budget)
  else (quiet+1,quiet,if authorized then .delivered else .denied)

theorem deniedFaultDoesNotRetire (quiet : Nat) :
    debit quiet true false = (quiet+1,quiet,.denied) := rfl

theorem exactlyFundedFaultKeepsReceipt (quiet budget : Nat)
    (exact : budget=quiet+1) :
    debit quiet (decide (quiet < budget)) true = (budget,quiet,.delivered) := by
  simp [debit,exact]

end Sods.ProtectedException
