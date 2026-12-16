import Std.Tactic.BVDecide

namespace Sods.CapabilityContract

universe u
variable {Rule : Type u}

def missing (has : Rule → Bool) (required : List Rule) : List Rule :=
  required.filter (fun obligation => !has obligation)

theorem missingWitness (has : Rule → Bool) (required : List Rule) (r : Rule) :
    r ∈ missing has required ↔ r ∈ required ∧ has r = false := by
  simp [missing, List.mem_filter]

theorem allRequired (has : Rule → Bool) (required : List Rule) :
    missing has required = [] ↔ ∀ obligation ∈ required, has obligation = true := by
  constructor
  · intro noGaps obligation requiredHere
    cases status : has obligation with
    | true => rfl
    | false =>
      have found := (missingWitness has required obligation).mpr ⟨requiredHere,status⟩
      rw [noGaps] at found
      simp at found
  · intro accepted
    apply List.eq_nil_iff_forall_not_mem.mpr
    intro obligation found
    have h := (missingWitness has required obligation).mp found
    have already := accepted obligation h.1
    rw [h.2] at already
    cases already

end Sods.CapabilityContract

namespace Sods.ConditionalPublication

abbrev Word := BitVec 32

def takeWord (previous sampled : Word) : Word :=
  (previous &&& 0xffff0000) ||| (sampled &&& 0x0000ffff)

def effect (test : Bool) (previous : Word) (read : Option Word) : Option Word :=
  read.map (fun sampled => if test then takeWord previous sampled else previous)

theorem wordPreservesUpper (prior source : Word) :
    (takeWord prior source).extractLsb' 16 16 = prior.extractLsb' 16 16 := by
  unfold takeWord
  bv_decide

theorem wordPublishesLow (prior source : Word) :
    (takeWord prior source).extractLsb' 0 16 = source.extractLsb' 0 16 := by
  unfold takeWord
  bv_decide

theorem falseDependsOnRead (prior : Word) :
    effect false prior none = none ∧ ∀ read, effect false prior (some read) = some prior := by
  exact ⟨rfl,fun _ => rfl⟩

end Sods.ConditionalPublication
