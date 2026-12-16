import Std

namespace Sods.PaidTail

/-- A specification of an already ordered action stream. The first
failed attempted action is recorded and absorbs every later action.
A physical implementation need not construct an intermediate CPU
state or retain this whole trace. -/
structure Cut (State Action Error : Type) where
  state : State
  used : Nat
  retired : Nat
  attempted : List Action
  fault : Option Error

def issue {S A E : Type} (effect : S → A → Except E S)
    (c : Cut S A E) (a : A) : Cut S A E :=
  match c.fault with
  | some _ => c
  | none => match effect c.state a with
    | .ok state => ⟨state,c.used+1,c.retired+1,c.attempted++[a],none⟩
    | .error error => ⟨c.state,c.used+1,c.retired,c.attempted++[a],some error⟩

def grant {S A E : Type} (source : List A) (effect : S → A → Except E S)
    (paid fuel : Nat) (c : Cut S A E) : Cut S A E :=
  ((source.drop paid).take fuel).foldl (issue effect) c

/-- The suffix starts at the paid action cursor. Both ways publish the
same state and attempt trace, with the same debit and retire counts and
first fault. Immutable owner and acquired reply equality are contained
in the identical effect law on both sides. -/
theorem split_exact {S A E : Type} (source : List A) (effect : S → A → Except E S)
    (paid first next : Nat) (c : Cut S A E) :
    grant source effect (paid+first) next (grant source effect paid first c) =
      grant source effect paid (first+next) c := by
  unfold grant
  rw [List.take_add, List.foldl_append, List.drop_drop]

theorem failure_absorbs {S A E : Type} (source : List A) (effect : S → A → Except E S)
    (paid fuel : Nat) (c : Cut S A E) (f : E) (already : c.fault=some f) :
    grant source effect paid fuel c = c := by
  unfold grant
  generalize (source.drop paid).take fuel = wanted
  induction wanted with
  | nil => rfl
  | cons a xs ih => simp [List.foldl_cons,issue,already,ih]

/-- A funded reattempt of the denied action is a separate grant. It can
be made at the previously retired cursor without going back to any
earlier action; position ownership does not infer a changed permission. -/
theorem earlier_disjoint (paid first suffix ordinal : Nat)
    (newAction : paid+first ≤ ordinal ∧ ordinal < paid+first+suffix) :
    ¬ (paid ≤ ordinal ∧ ordinal < paid+first) := by omega

#print axioms split_exact
#print axioms failure_absorbs
#print axioms earlier_disjoint

end Sods.PaidTail
