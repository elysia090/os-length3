import WriteSeries

namespace Sods.OwnedWriteSeries

/-- `touched` enumerates page identities, not write chunks. Counting
requires distinct page identities; the coverage lemma needs no order. -/
def newPages (dirty touched : List Nat) : List Nat :=
  touched.filter (fun p => !dirty.contains p)

def reserve (dirty touched : List Nat) (free : Nat) : Option (List Nat) :=
  let fresh := newPages dirty touched
  if fresh.length ≤ free then some (dirty++fresh) else none

theorem covered_adds_none (dirty touched : List Nat)
    (covered : ∀ p ∈ touched, p ∈ dirty) : newPages dirty touched = [] := by
  apply List.filter_eq_nil_iff.mpr
  intro p found
  simpa using covered p found

/-- This proves no new *owner pages* are needed, not that a general
host allocator cannot fail when allocating unrelated interpreter data. -/
theorem covered_reservation (dirty touched : List Nat) (free : Nat)
    (covered : ∀ p ∈ touched, p ∈ dirty) : reserve dirty touched free = some dirty := by
  simp [reserve,covered_adds_none _ _ covered]

/-- A full transaction cannot promise equality with a split transaction
under arbitrary page pressure. This is host capacity, not a guest denial. -/
theorem capacity_split_counterexample :
    reserve [] [10,11] 1 = none ∧ reserve [] [10] 1 = some [10] ∧
    reserve [10] [11] 0 = none := by decide

/-- With four full allowed bytes and two more allowed only as part of a
later denied eight-byte store, the first store publishes and neither
allowed byte of the later store publishes. Both effects were funded. -/
theorem first_denied_whole_store :
    ∃ c, Sods.WriteSeries.bulkWindow (fun p => decide (p<6))
            (.budget : Sods.WriteSeries.Terminal Unit) 0 (fun _ => false)
            [List.replicate 4 true,List.replicate 8 true] = some c
      ∧ c.attempted = 2 ∧ c.retired = 1 ∧ c.reason = .denied 6
      ∧ c.memory 3 = true ∧ c.memory 4 = false ∧ c.memory 5 = false := by
  exact ⟨_,rfl,rfl,rfl,rfl,rfl,rfl,rfl⟩

/-- Resource metadata is checked only before the denied store's start,
not before the denied *byte*. Thus a found resource boundary is strictly
an earlier store; a permission failure owns the entire tied store. -/
theorem resource_found_before_permission_rank (start : Nat → Nat)
    (ordered : ∀ a b, a ≤ b → start a ≤ start b)
    (resource permission addr : Nat) (inResource : start resource ≤ addr)
    (before : addr < start permission) : resource < permission := by
  by_cases earlier : resource < permission
  · exact earlier
  · have order := ordered permission resource (by omega)
    omega

#print axioms covered_adds_none
#print axioms covered_reservation
#print axioms capacity_split_counterexample
#print axioms first_denied_whole_store
#print axioms resource_found_before_permission_rank

end Sods.OwnedWriteSeries
