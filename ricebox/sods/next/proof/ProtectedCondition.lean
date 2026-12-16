import Init.Data.BitVec.Lemmas
import Init.Omega

namespace Sods.ProtectedCondition

abbrev Word := BitVec 32

def compatible (reported unknown actual : Word) : Prop :=
  reported &&& ~~~unknown = actual &&& ~~~unknown

def assign (reported vary selected : Word) : Word :=
  (reported &&& ~~~vary) ||| (selected &&& vary)

def factors (test : Word → Bool) (used : Word) : Prop :=
  ∀ x y, x &&& used = y &&& used → test x = test y

-- Only unknown flags that the condition can read need assignments.
theorem chosenAssignmentIsLegal (reported unknown used selected : Word) :
    compatible reported unknown (assign reported (unknown &&& used) selected) := by
  apply BitVec.eq_of_getLsbD_eq_iff.mpr
  intro i hi
  simp only [assign,BitVec.getLsbD_and,BitVec.getLsbD_or,BitVec.getLsbD_not,
    hi,decide_true,Bool.true_and]
  cases unknown.getLsbD i <;> simp

-- Conversely, each legal extension is represented exactly on the
-- observed projection, even if it changes any other unknown bit.
theorem allLegalAssignmentsRepresented (reported unknown used actual : Word)
    (h : compatible reported unknown actual) :
    assign reported (unknown &&& used) actual &&& used = actual &&& used := by
  apply BitVec.eq_of_getLsbD_eq_iff.mpr
  intro i hi
  have eq := congrArg (fun x : Word => x.getLsbD i) h
  change (reported &&& ~~~unknown).getLsbD i = (actual &&& ~~~unknown).getLsbD i at eq
  simp only [assign,BitVec.getLsbD_and,BitVec.getLsbD_or,BitVec.getLsbD_not,hi,decide_true,
    Bool.true_and] at eq ⊢
  cases hu : unknown[i] <;> cases hd : used[i] <;> simp_all

theorem exactlyPossibleOutcomes (test : Word → Bool)
    (reported unknown used : Word) (depends : factors test used) (value : Bool) :
    (∃ actual, compatible reported unknown actual ∧ test actual = value) ↔
    (∃ selected, test (assign reported (unknown &&& used) selected) = value) := by
  constructor
  · rintro ⟨actual,good,result⟩
    exact ⟨actual,(depends _ _ (allLegalAssignmentsRepresented reported unknown used actual good)).trans result⟩
  · rintro ⟨selected,result⟩
    exact ⟨assign reported (unknown &&& used) selected,
      chosenAssignmentIsLegal reported unknown used selected,result⟩

def successor (fallthrough target : Word) (taken : Bool) : Word :=
  if taken then target else fallthrough

theorem equalSuccessorsNeedNoCondition (pc : Word) (taken : Bool) :
    successor pc pc taken = pc := by cases taken <;> rfl

theorem unequalSuccessorsDistinguishCondition (fallthrough target : Word)
    (distinct : target ≠ fallthrough) (a b : Bool) :
    successor fallthrough target a = successor fallthrough target b ↔ a = b := by
  cases a <;> cases b <;> simp [successor,distinct,Ne.symm distinct]

-- Necessary and sufficient: distinct PCs can be published uniformly on
-- all legal completions iff the projected search has no opposite pair.
theorem branchIffNoProjectedCounterexample (test : Word → Bool)
    (reported unknown used fallthrough target : Word)
    (depends : factors test used) (distinct : target ≠ fallthrough) :
    (∃ pc, ∀ x, compatible reported unknown x → successor fallthrough target (test x) = pc) ↔
    ¬ (∃ a b,
      test (assign reported (unknown &&& used) a) = false ∧
      test (assign reported (unknown &&& used) b) = true) := by
  constructor
  · rintro ⟨pc,all⟩ ⟨a,b,ha,hb⟩
    let x := assign reported (unknown &&& used) a
    let y := assign reported (unknown &&& used) b
    have sx := all x (chosenAssignmentIsLegal reported unknown used a)
    have sy := all y (chosenAssignmentIsLegal reported unknown used b)
    have eq := (unequalSuccessorsDistinguishCondition fallthrough target distinct (test x) (test y)).mp
      (sx.trans sy.symm)
    change test x = false at ha
    change test y = true at hb
    simp [ha,hb] at eq
  · intro no
    refine ⟨successor fallthrough target (test reported),?_⟩
    intro x legal
    congr 1
    by_cases equal : test x = test reported
    · exact equal
    · have trep : compatible reported unknown reported := rfl
      have tx := (exactlyPossibleOutcomes test reported unknown used depends (test x)).mp ⟨x,legal,rfl⟩
      have tr := (exactlyPossibleOutcomes test reported unknown used depends (test reported)).mp ⟨reported,trep,rfl⟩
      obtain ⟨u,hu⟩ := tx
      obtain ⟨v,hv⟩ := tr
      cases ax : test x <;> cases ar : test reported
      · exact (equal (ax.trans ar.symm)).elim
      · exact (no ⟨u,v,hu.trans ax,hv.trans ar⟩).elim
      · exact (no ⟨v,u,hv.trans ar,hu.trans ax⟩).elim
      · exact (equal (ax.trans ar.symm)).elim

def belowOrEqual (x : Word) : Bool := x.getLsbD 0 || x.getLsbD 6
def signedLessOrEqual (x : Word) : Bool :=
  x.getLsbD 6 || (x.getLsbD 7 != x.getLsbD 11)

theorem knownCarryHidesUnknownZero (x : Word) (carry : x.getLsbD 0 = true) :
    belowOrEqual x = true := by simp [belowOrEqual,carry]

theorem knownZeroHidesBothUnknownSignedBits (x : Word) (zero : x.getLsbD 6 = true) :
    signedLessOrEqual x = true := by simp [signedLessOrEqual,zero]

theorem unknownCarryChangesBelowTarget (fallthrough target : Word) (h : target ≠ fallthrough) :
    compatible 0 1 0 ∧ compatible 0 1 1 ∧
      successor fallthrough target ((0 : Word).getLsbD 0) ≠
      successor fallthrough target ((1 : Word).getLsbD 0) := by
  refine ⟨rfl,rfl,?_⟩
  exact h.symm

def funding (quiet budget : Nat) (unique : Bool) : Nat × Nat :=
  if quiet < budget then (quiet+1,quiet+if unique then 1 else 0) else (quiet,quiet)

theorem exactCutCountsChosenBranch (quiet budget : Nat) (h : budget=quiet+1) :
    funding quiet budget true = (budget,budget) ∧ funding quiet budget false = (budget,quiet) := by
  simp [funding,h]

end Sods.ProtectedCondition
