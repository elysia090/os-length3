import OwnedCurrentCut

namespace Sods.OwnedFrontier

abbrev Word := BitVec 64

/-- The caller provides the already checked owner and immutable operands.
Here only the incoming flags can vary; each missing bit is independent. -/
def Completes (reported unknown actual : Word) : Prop :=
  actual &&& ~~~unknown = reported &&& ~~~unknown

def Uniform (reported unknown demand : Word) : Prop :=
  ∀ a b, Completes reported unknown a → Completes reported unknown b →
    a &&& demand = b &&& demand

/-- A missing demanded bit has two legal, distinguishable completions.
The zeroing here constructs a counterexample, not an execution value. -/
theorem missingWitness (reported unknown demand : Word) (missing : unknown &&& demand ≠ 0) :
    ∃ lo hi, Completes reported unknown lo ∧ Completes reported unknown hi ∧
      lo &&& demand ≠ hi &&& demand := by
  let lo := reported &&& ~~~unknown
  let hi := lo ||| unknown
  have clean : lo &&& ~~~unknown = lo := by simp [lo, BitVec.and_assoc]
  refine ⟨lo, hi, clean, ?_, ?_⟩
  · simp [Completes, hi, BitVec.and_or_distrib_right, clean, lo]
  · intro same
    have low : lo &&& unknown = 0 := by simp [lo, BitVec.and_assoc]
    have high : hi &&& unknown = unknown := by
      simp [hi, BitVec.and_or_distrib_right, low]
    have h := congrArg (fun x : Word => x &&& unknown) same
    change (lo &&& demand) &&& unknown = (hi &&& demand) &&& unknown at h
    rw [BitVec.and_assoc lo, BitVec.and_assoc hi, BitVec.and_comm demand unknown,
      ← BitVec.and_assoc lo, ← BitVec.and_assoc hi, low, high] at h
    exact missing (h.symm.trans BitVec.zero_and)

/-- The read gate is exact for a bit projection over this completion box.
A formula such as a disjunction can need fewer bits than its raw projection. -/
theorem read_iff (reported unknown demand : Word) :
    Uniform reported unknown demand ↔ unknown &&& demand = 0 := by
  constructor
  · intro uniform
    by_cases good : unknown &&& demand = 0
    · exact good
    · obtain ⟨a, b, ha, hb, ne⟩ := missingWitness reported unknown demand good
      exact False.elim (ne (uniform a b ha hb))
  · intro known a b ha hb
    have keep : demand &&& ~~~unknown = demand := calc
      _ = (demand &&& ~~~unknown) ||| (demand &&& unknown) := by
        rw [BitVec.and_comm demand unknown, known]
        exact BitVec.or_zero.symm
      _ = demand &&& (~~~unknown ||| unknown) := BitVec.and_or_distrib_left.symm
      _ = demand := by rw [BitVec.not_or_self]; exact BitVec.and_allOnes
    have narrow (x : Word) : x &&& demand = (x &&& ~~~unknown) &&& demand := by
      rw [BitVec.and_assoc, BitVec.and_comm (~~~unknown) demand, keep]
    exact (narrow a).trans (congrArg (fun x : Word => x &&& demand)
      (ha.trans hb.symm)) |>.trans (narrow b).symm

/-- Any existing effect with no other flag input has the same complete
receipt in each completion once its actual profile observation is known. -/
theorem effectUniform {Receipt : Type} (publish : Word → Receipt)
    (reported unknown demand a b : Word) (known : unknown &&& demand = 0)
    (ha : Completes reported unknown a) (hb : Completes reported unknown b) :
    publish (a &&& demand) = publish (b &&& demand) :=
  congrArg publish ((read_iff reported unknown demand).mpr known a b ha hb)

theorem afAllowsProfileNotRaw (reported : Word) :
    Uniform reported 0x10 0x50100 ∧ ¬ Uniform reported 0x10 (BitVec.allOnes 64) := by
  exact ⟨(read_iff _ _ _).mpr (by decide), fun full =>
    (by decide : ((0x10 : Word) &&& BitVec.allOnes 64) ≠ 0) ((read_iff _ _ _).mp full)⟩

/-- The old unknown set changes only on a retired effect, using the same
transfer as a paid quiet interval with known defining operands. -/
def after (retired : Bool) (unknown preserved undefinedNow : Word) : Word :=
  if retired then OwnedCurrentCut.nextUnknown unknown preserved undefinedNow else unknown

theorem notRetired (unknown preserved undefinedNow : Word) :
    after false unknown preserved undefinedNow = unknown := rfl

theorem preserved (retired : Bool) (unknown : Word) :
    after retired unknown (BitVec.allOnes 64) 0 = unknown := by
  cases retired
  · rfl
  · change (unknown &&& BitVec.allOnes 64) ||| 0 = unknown
    rw [BitVec.and_allOnes]
    exact BitVec.or_zero

#print axioms missingWitness
#print axioms read_iff
#print axioms effectUniform
#print axioms afAllowsProfileNotRaw
#print axioms notRetired
#print axioms preserved

end Sods.OwnedFrontier
