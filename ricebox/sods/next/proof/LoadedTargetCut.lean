import Std

namespace Sods.LoadedTargetCut

abbrev Word := BitVec 64

structure State (G : Type) where
  gpr : G
  rip : Word
  flags : Word

inductive Stop (E : Type) where
  | budget
  | denied (fault : E)
  | outside (target : Word)
  | continue

structure Receipt (G E : Type) where
  state : State G
  used : Nat
  retired : Nat
  reads : List Word
  stop : Stop E

abbrev Read (E : Type) := Word → Except E Word
abbrev SuccessorProfile := Word → Bool

/-- Only pure prestate projections, not an owner mutation or a fetch.
The same record contains the tentative outputs and the source address. -/
structure Prepared (G : Type) where
  gpr : G
  address : Word

def applyPrepared (profile : SuccessorProfile) (read : Read E) (old : State G)
    (prepared : Prepared G) (fund : Nat) : Receipt G E :=
  if fund = 0 then ⟨old, 0, 0, [], .budget⟩
  else match read prepared.address with
    | .error err => ⟨old, 1, 0, [prepared.address], .denied err⟩
    | .ok target =>
      if profile target then
        ⟨⟨prepared.gpr,target,old.flags⟩, 1, 1, [prepared.address], .continue⟩
      else ⟨old, 0, 0, [prepared.address], .outside target⟩

def reference (address : State G → Word) (update : State G → G)
    (profile : SuccessorProfile) (read : Read E) (old : State G) (fund : Nat) : Receipt G E :=
  match fund with
  | 0 => ⟨old, 0, 0, [], .budget⟩
  | _+1 => match read (address old) with
    | .error err => ⟨old, 1, 0, [address old], .denied err⟩
    | .ok target => match profile target with
      | false => ⟨old, 0, 0, [address old], .outside target⟩
      | true => ⟨{ old with gpr := update old, rip := target },
          1, 1, [address old], .continue⟩

/-- Proof seam for independently checked prepared outputs. It relates
all result fields against the architectural one-effect reference. -/
theorem prepared_exact (address : State G → Word) (update : State G → G)
    (profile : SuccessorProfile) (read : Read E) (make : State G → Prepared G)
    (sound : ∀ old, make old = ⟨update old,address old⟩)
    (old : State G) (fund : Nat) :
    applyPrepared profile read old (make old) fund = reference address update profile read old fund := by
  rw [sound]
  cases fund with
  | zero => rfl
  | succ fund =>
    simp only [applyPrepared, Nat.succ_ne_zero, ↓reduceIte, reference]
    cases response : read (address old) with
    | error err => rfl
    | ok target => cases h : profile target <;> simp [h]

theorem unpaid (profile : SuccessorProfile) (read : Read E) (old : State G) (prepared : Prepared G) :
    applyPrepared profile read old prepared 0 = ⟨old, 0, 0, [], .budget⟩ := rfl

theorem denied_untouched (profile : SuccessorProfile) (read : Read E)
    (old : State G) (prepared : Prepared G) (fund : Nat) (paid : fund > 0)
    (fault : E) (response : read prepared.address = .error fault) :
    applyPrepared profile read old prepared fund = ⟨old, 1, 0, [prepared.address], .denied fault⟩ := by
  simp [applyPrepared,Nat.ne_of_gt paid,response]

theorem rejected_target_untouched (profile : SuccessorProfile) (read : Read E)
    (old : State G) (prepared : Prepared G) (fund : Nat) (paid : fund > 0)
    (target : Word) (response : read prepared.address = .ok target) (reject : profile target = false) :
    applyPrepared profile read old prepared fund = ⟨old, 0, 0, [prepared.address], .outside target⟩ := by
  simp [applyPrepared,Nat.ne_of_gt paid,response,reject]

theorem accepted_with_only_source_read (profile : SuccessorProfile) (read : Read E)
    (old : State G) (prepared : Prepared G) (fund : Nat) (paid : fund > 0)
    (target : Word) (response : read prepared.address = .ok target) (accept : profile target = true) :
    applyPrepared profile read old prepared fund =
      ⟨⟨prepared.gpr,target,old.flags⟩, 1, 1, [prepared.address], .continue⟩ := by
  simp [applyPrepared,Nat.ne_of_gt paid,response,accept]

/-- If separate permitted writes preserve the acquired source reply, the
prepared effect is invariant to those writes. No hypothesis on target
bytes or on an owner fetch operation is needed. -/
theorem source_reply_suffices (profile : SuccessorProfile) (x y : Read E)
    (old : State G) (prepared : Prepared G) (fund : Nat)
    (same : x prepared.address = y prepared.address) :
    applyPrepared profile x old prepared fund = applyPrepared profile y old prepared fund := by
  simp [applyPrepared,same]

/-- Entering a successor is a separate cut. Only after successful
retirement may the caller evaluate that second cut against the
published state and the remainder; denial, rejection, and zero do not
evaluate any successor. -/
def andThen (fund : Nat) (r : Receipt G E)
    (next : State G → Nat → Receipt G E) : Receipt G E :=
  match r.stop with
  | .continue =>
    if r.used < fund then
      let tail := next r.state (fund - r.used)
      ⟨tail.state,r.used + tail.used,r.retired + tail.retired,r.reads ++ tail.reads,tail.stop⟩
    else r
  | _ => r

theorem composition_exact (address : State G → Word) (update : State G → G)
    (profile : SuccessorProfile) (read : Read E) (make : State G → Prepared G)
    (sound : ∀ old, make old = ⟨update old,address old⟩)
    (next : State G → Nat → Receipt G E) (old : State G) (fund : Nat) :
    andThen fund (applyPrepared profile read old (make old) fund) next =
      andThen fund (reference address update profile read old fund) next := by
  rw [prepared_exact address update profile read make sound old fund]

theorem one_grant_cannot_fetch (profile : SuccessorProfile) (read : Read E)
    (old : State G) (prepared : Prepared G) (next : State G → Nat → Receipt G E) :
    andThen 1 (applyPrepared profile read old prepared 1) next =
      applyPrepared profile read old prepared 1 := by
  cases h : read prepared.address with
  | error err => simp [applyPrepared,h,andThen]
  | ok target => cases accept : profile target <;> simp [applyPrepared,h,accept,andThen]

private def old : State Nat := ⟨7, 16, 2⟩
private def pre : Prepared Nat := ⟨8, 32⟩
private def source : Read Unit := fun _ => .ok 64
private def aliased : Read Unit := fun address => if address = 32 then .ok 128 else source address

/-- A permitted store to the same source word can change the successor:
a memory-writing prefix does not supply the unchanged-read hypothesis. -/
theorem alias_counterexample :
    (applyPrepared (fun _ => true) source old pre 1).state.rip = 64 ∧
    (applyPrepared (fun _ => true) aliased old pre 1).state.rip = 128 := by
  decide

/-- Publishing tentative GPRs before target admission without undoing
them is observably distinct on a rejected target. -/
theorem early_publication_counterexample :
    (applyPrepared (fun _ => false) source old pre 1).state.gpr = 7 ∧ pre.gpr = 8 ∧
    (applyPrepared (fun _ => false) source old pre 1).state.gpr ≠ pre.gpr := by
  decide

#print axioms Sods.LoadedTargetCut.prepared_exact
#print axioms Sods.LoadedTargetCut.composition_exact
#print axioms Sods.LoadedTargetCut.one_grant_cannot_fetch
#print axioms Sods.LoadedTargetCut.alias_counterexample
#print axioms Sods.LoadedTargetCut.early_publication_counterexample

end Sods.LoadedTargetCut
