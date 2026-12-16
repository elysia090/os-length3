import Std

namespace Sods.TypedBank

/-- `B` can be a typed finite bank-and-lane index. `V` can be a word or
a packed lane, with widths enforced by that chosen representation.
Known observations can be affine functions (or constants) of scalar
entry state; the proof needs no instruction-specific formula. -/
inductive Atom (B S V : Type) where
  | copy (i : B)
  | known (value : S → V)

inductive Symbol (B V : Type) where
  | origin (i : B)
  | fixed (value : V)

abbrev Concrete (B S V : Type) := S × (B → V)
abbrev Abstract (B S V : Type) := S × (B → Symbol B V)

structure Transfer (B S V : Type) where
  scalar : S → S
  lanes : B → Atom B S V

variable {B S V : Type}

def identity : Transfer B S V := ⟨id,Atom.copy⟩

def eval (t : Transfer B S V) (x : Concrete B S V) : Concrete B S V :=
  (t.scalar x.1, fun i => match t.lanes i with
    | .copy origin => x.2 origin
    | .known value => value x.1)

def applySymbolic (t : Transfer B S V) (x : Abstract B S V) : Abstract B S V :=
  (t.scalar x.1, fun i => match t.lanes i with
    | .copy origin => x.2 origin
    | .known value => .fixed (value x.1))

def thenDo (before after : Transfer B S V) : Transfer B S V :=
  ⟨after.scalar ∘ before.scalar, fun i => match after.lanes i with
    | .copy origin => before.lanes origin
    | .known value => .known (value ∘ before.scalar)⟩

theorem composition (before after : Transfer B S V) (x : Concrete B S V) :
    eval (thenDo before after) x = eval after (eval before x) := by
  apply Prod.ext
  · rfl
  · funext i
    simp only [eval, thenDo]
    cases after.lanes i <;> rfl

def Symbol.value (entry : B → V) : Symbol B V → V
  | .origin i => entry i
  | .fixed value => value

def concretize (entry : B → V) (x : Abstract B S V) : Concrete B S V :=
  (x.1, fun i => (x.2 i).value entry)

def preserveOrigins (scalar : S) : Abstract B S V := (scalar,Symbol.origin)

theorem concretize_step (entry : B → V) (t : Transfer B S V) (x : Abstract B S V) :
    concretize entry (applySymbolic t x) = eval t (concretize entry x) := by
  apply Prod.ext
  · rfl
  · funext i
    simp only [eval, concretize, applySymbolic]
    cases t.lanes i <;> rfl

def runSymbolic (ts : List (Transfer B S V)) (x : Abstract B S V) : Abstract B S V :=
  ts.foldl (fun cur t => applySymbolic t cur) x

def runConcrete (ts : List (Transfer B S V)) (x : Concrete B S V) : Concrete B S V :=
  ts.foldl (fun cur t => eval t cur) x

theorem concretize_run (entry : B → V) (ts : List (Transfer B S V)) (x : Abstract B S V) :
    concretize entry (runSymbolic ts x) = runConcrete ts (concretize entry x) := by
  induction ts generalizing x with
  | nil => rfl
  | cons t ts ih =>
    simp only [runSymbolic,runConcrete,List.foldl_cons]
    exact (ih (applySymbolic t x)).trans (by rw [concretize_step]; rfl)

theorem every_funded_cut (entry : B → V) (scalar : S)
    (ts : List (Transfer B S V)) (pc fuel : Nat) :
    concretize entry (runSymbolic ((ts.drop pc).take fuel) (preserveOrigins scalar)) =
      runConcrete ((ts.drop pc).take fuel) (scalar, entry) :=
  concretize_run entry ((ts.drop pc).take fuel) (preserveOrigins scalar)

def Captured (legal : (B → V) → Prop) (a : Symbol B V) : Prop :=
  ∃ v, ∀ entry, legal entry → a.value entry = v

/-- An origin is not known when the caller is permitted two assignments
with different values for that specific lane. If an actual caller
profile constrains the lane, the theorem does not assume independence. -/
theorem origin_counterexample (legal : (B → V) → Prop) (i : B)
    (x y : B → V) (lx : legal x) (ly : legal y) (diff : x i ≠ y i) :
    ¬ Captured legal (.origin i) := by
  rintro ⟨v,h⟩
  exact diff ((h x lx).trans (h y ly).symm)

theorem known_iff_fixed (legal : (B → V) → Prop)
    (independent : ∀ i, ∃ x y, legal x ∧ legal y ∧ x i ≠ y i)
    (a : Symbol B V) :
    Captured legal a ↔ ∃ v, a = .fixed v := by
  cases a with
  | origin i =>
    obtain ⟨x,y,lx,ly,diff⟩ := independent i
    constructor
    · intro h
      exact (origin_counterexample legal i x y lx ly diff h).elim
    · rintro ⟨v,h⟩
      cases h
  | fixed v =>
    constructor
    · intro _
      exact ⟨v,rfl⟩
    · intro _
      exact ⟨v, fun _ _ => rfl⟩

section Availability

variable {M : Type}

structure Effect (B S V : Type) where
  demands : List B
  transfer : Transfer B S V

inductive Boundary (B : Type) where
  | budget
  | end
  | unavailable (lane : B)

structure Receipt (B S V : Type) where
  state : Concrete B S V
  used : Nat
  retired : Nat
  stop : Boundary B

/-- Availability is a property of the declared mode and owner view.
A funded unavailable demand stops before publishing or debiting that
effect. Zero budget never queries the mode/demand frontier. -/
def runAvailable (available : M → B → Bool) (mode : M) :
    Nat → List (Effect B S V) → Concrete B S V → Receipt B S V
  | 0, _, x => ⟨x,0,0,.budget⟩
  | _+1, [], x => ⟨x,0,0,.end⟩
  | fuel+1, effect :: rest, x =>
    match effect.demands.find? (fun i => !(available mode i)) with
    | some i => ⟨x,0,0,.unavailable i⟩
    | none =>
      let next := runAvailable available mode fuel rest (eval effect.transfer x)
      { next with used := next.used+1, retired := next.retired+1 }

theorem unpaid_no_demand (available : M → B → Bool) (mode : M)
    (effects : List (Effect B S V)) (x : Concrete B S V) :
    runAvailable available mode 0 effects x = ⟨x,0,0,.budget⟩ := rfl

theorem first_unavailable (available : M → B → Bool) (mode : M)
    (effect : Effect B S V) (rest : List (Effect B S V)) (fuel : Nat) (x : Concrete B S V)
    (lane : B) (first : effect.demands.find? (fun i => !(available mode i)) = some lane) :
    runAvailable available mode (fuel+1) (effect :: rest) x = ⟨x,0,0,.unavailable lane⟩ := by
  simp [runAvailable,first]

end Availability

#print axioms Sods.TypedBank.composition
#print axioms Sods.TypedBank.every_funded_cut
#print axioms Sods.TypedBank.known_iff_fixed
#print axioms Sods.TypedBank.unpaid_no_demand
#print axioms Sods.TypedBank.first_unavailable

end Sods.TypedBank
