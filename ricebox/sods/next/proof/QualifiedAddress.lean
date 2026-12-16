import Init.Data.BitVec.Lemmas

namespace Sods.QualifiedAddress

abbrev Word := BitVec 64

def effective (base index scale displacement : Word) : Word :=
  base + index * scale + displacement

def qualified (ownerBase base index scale displacement : Word) : Word :=
  effective base index scale displacement + ownerBase

theorem projected_exact (ownerBase base index scale displacement : Word) :
    qualified ownerBase base index scale displacement =
      ownerBase + (base + index * scale + displacement) := by
  rw [qualified, effective, BitVec.add_comm]

theorem exact_owner_iff (a b base index scale displacement : Word) :
    qualified a base index scale displacement =
      qualified b base index scale displacement ↔ a = b := by
  exact BitVec.add_right_inj (effective base index scale displacement)

def observed (fuel : Nat) (ownerBase base index scale displacement : Word) : Option Word :=
  if fuel = 0 then none else some (qualified ownerBase base index scale displacement)

theorem unpaid (a base index scale displacement : Word) :
    observed 0 a base index scale displacement = none := by rfl

theorem different_owner_witness (a b base index scale displacement : Word)
    (h : a ≠ b) (fuel : Nat) (paid : fuel ≠ 0) :
    observed fuel a base index scale displacement ≠
      observed fuel b base index scale displacement := by
  simp only [observed, paid, if_false]
  exact fun eq => h ((exact_owner_iff a b base index scale displacement).mp (Option.some.inj eq))

#print axioms Sods.QualifiedAddress.projected_exact
#print axioms Sods.QualifiedAddress.exact_owner_iff
#print axioms Sods.QualifiedAddress.different_owner_witness

end Sods.QualifiedAddress
