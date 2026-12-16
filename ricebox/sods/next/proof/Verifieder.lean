import Model
import Std.Tactic

/-!
# Verifieder
One finite typed cut is checked against the source and a separate work cap.
The checker replays source *syntax* once, before any state import. A checked
plan runs embedded expressions and a single observation descriptor, not the
source, the checker, or a slow alternative. This is not a completeness
claim for all equivalent expressions or for all cheap program families.
-/
namespace Sods.Verifieder
open Sods.Model

private def projectedCost (inputCost : Nat) : Expr → Nat
  | .input => inputCost
  | .imm _ => 1
  | .add a b | .xor a b | .mul a b =>
    projectedCost inputCost a + projectedCost inputCost b + 1

theorem projected_exact (later earlier : Expr) :
    projectedCost earlier.cost later = (later.compose earlier).cost := by
  induction later <;> simp_all [projectedCost,Expr.compose,Expr.cost]

/-- Refuse an oversized substitution before building it. Computing its
size examines the input expression, not the substituted expression. -/
def composeWithin (cap : Nat) (later earlier : Expr) : Option Expr :=
  if projectedCost earlier.cost later ≤ cap then some (later.compose earlier) else none

theorem compose_within_iff (cap : Nat) (later earlier : Expr) :
    (composeWithin cap later earlier).isSome = true ↔ (later.compose earlier).cost ≤ cap := by
  simp [composeWithin,projected_exact]

theorem compose_within_value {cap : Nat} {later earlier out : Expr}
    (ok : composeWithin cap later earlier = some out) (x : Word) :
    out.eval x = later.eval (earlier.eval x) := by
  unfold composeWithin at ok
  split at ok
  · obtain rfl : later.compose earlier = out := Option.some.inj ok
    exact Expr.compose_exact later earlier x
  · contradiction

inductive Event where
  | budget
  | exit
  | request (service : Nat) (arg : Expr) (resume : Nat)
  | fault (why : Nat)
  deriving DecidableEq

def Event.observe (e : Event) (x : Word) : Stop :=
  match e with
  | .budget => .budget
  | .exit => .exit
  | .request service arg resume => .request service (arg.eval x) resume
  | .fault why => .fault why

def Event.work : Event → Nat
  | .request _ arg _ => arg.cost
  | _ => 0

structure Plan where
  word : Expr
  pc : Nat
  used : Nat
  retired : Nat
  event : Event
  deriving DecidableEq

def Plan.evaluate (p : Plan) (x : Word) : Result :=
  ⟨p.word.eval x,p.pc,p.used,p.retired,p.event.observe x⟩

def Plan.work (p : Plan) : Nat := p.word.cost + p.event.work

private def Plan.bump (p : Plan) : Plan :=
  {p with used := p.used + 1, retired := p.retired + 1}

private theorem Plan.evaluate_bump (p : Plan) (x : Word) :
    p.bump.evaluate x =
      {(p.evaluate x) with used := (p.evaluate x).used+1, retired := (p.evaluate x).retired+1} := rfl

/-- Generate the one symbolic contract to which this checker admits an
untrusted candidate. All authority, accounting and event checks are
against the original source. A request/fault is an attempted operation;
only exhausting the image is a free frontier. -/
def canonical : List Op → Nat → Nat → Expr → Nat → Option Plan
  | [], _, pc, now, _ => some ⟨now,pc,0,0,.exit⟩
  | _::_, 0, pc, now, _ => some ⟨now,pc,0,0,.budget⟩
  | .write e::rest, fuel+1, pc, now, cap => do
    let next ← composeWithin cap e now
    let tail ← canonical rest fuel (pc+1) next cap
    return tail.bump
  | .request service arg::_, _+1, pc, now, cap => do
    let arg' ← composeWithin cap arg now
    return ⟨now,pc,1,0,.request service arg' (pc+1)⟩
  | .fault why::_, _+1, pc, now, _ => some ⟨now,pc,1,0,.fault why⟩

theorem canonical_exact {code : List Op} {fuel pc cap : Nat} {now : Expr} {p : Plan}
    (found : canonical code fuel pc now cap = some p) (x : Word) :
    p.evaluate x = Model.run code fuel pc (now.eval x) := by
  induction code generalizing fuel pc now p with
  | nil =>
    have hp : (⟨now,pc,0,0,.exit⟩ : Plan) = p := by
      simpa only [canonical,Option.some.injEq] using found
    rw [←hp]
    cases fuel <;> rfl
  | cons head rest ih =>
    cases fuel with
    | zero =>
      have hp : (⟨now,pc,0,0,.budget⟩ : Plan) = p := by
        simpa only [canonical,Option.some.injEq] using found
      rw [←hp]
      rfl
    | succ fuel =>
      cases head with
      | write e =>
        cases h : composeWithin cap e now with
        | none => simp [canonical,h] at found
        | some step =>
          cases tail : canonical rest fuel (pc+1) step cap with
          | none => simp [canonical,h,tail] at found
          | some q =>
            have hp : q.bump = p := by simpa [canonical,h,tail] using found
            rw [←hp,Plan.evaluate_bump,ih tail,compose_within_value h]
            rfl
      | request service arg =>
        cases h : composeWithin cap arg now with
        | none => simp [canonical,h] at found
        | some a =>
          have hp : (⟨now,pc,1,0,.request service a (pc+1)⟩ : Plan) = p := by
            simpa [canonical,h] using found
          rw [←hp]
          simp [Plan.evaluate,Event.observe,Model.run,compose_within_value h]
      | fault code =>
        have hp : (⟨now,pc,1,0,.fault code⟩ : Plan) = p := by
          simpa only [canonical,Option.some.injEq] using found
        rw [←hp]
        rfl

private def Event.counted (e : Event) (x : Word) : Stop × Nat :=
  match e with
  | .request service arg resume =>
    let (value,work) := arg.evalMeasured x
    (.request service value resume,work)
  | e => (e.observe x,0)

def Plan.counted (p : Plan) (x : Word) : Result × Nat :=
  let (w,wc) := p.word.evalMeasured x
  let (event,ec) := p.event.counted x
  (⟨w,p.pc,p.used,p.retired,event⟩,wc+ec)

theorem Plan.counted_exact (p : Plan) (x : Word) :
    p.counted x = (p.evaluate x,p.work) := by
  rcases p with ⟨w,pc,used,retired,e⟩
  cases e <;> simp [Plan.counted,Event.counted,Plan.evaluate,Plan.work,
    Event.observe,Event.work,Expr.measured_exact]

structure Candidate where
  authority : Authority
  plan : Plan

/-- Compare owner and generation explicitly, not a claimed hash. -/
def Same (a b : Authority) : Prop := a.owner = b.owner ∧ a.generation = b.generation

instance (a b : Authority) : Decidable (Same a b) := by
  unfold Same
  infer_instance

theorem same_iff (a b : Authority) : Same a b ↔ a = b := by
  cases a
  cases b
  simp [Same]

structure Checked (image : Image) (pc fuel cap : Nat) where
  plan : Plan
  validPC : pc ≤ image.code.length
  sound : ∀ x : Word, plan.evaluate x = Model.run (image.code.drop pc) fuel pc x
  bounded : plan.work ≤ cap

def Admitted (image : Image) (pc fuel cap : Nat) (claim : Candidate) : Prop :=
  claim.authority = image.authority ∧ pc ≤ image.code.length ∧
  canonical (image.code.drop pc) fuel pc .input cap = some claim.plan ∧ claim.plan.work ≤ cap

instance (image : Image) (pc fuel cap : Nat) (claim : Candidate) :
    Decidable (Admitted image pc fuel cap claim) := by
  unfold Admitted
  infer_instance

/-- Executable and independent of source-state values. It checks a finite
candidate, not arbitrary program equivalence. -/
def verify (image : Image) (pc fuel cap : Nat) (claim : Candidate) :
    Option (Checked image pc fuel cap) :=
  if valid : Admitted image pc fuel cap claim then
    some ⟨claim.plan,valid.2.1,
      fun x => by simpa [Expr.eval] using (canonical_exact valid.2.2.1 x),valid.2.2.2⟩
  else none

theorem verify_iff (image : Image) (pc fuel cap : Nat) (claim : Candidate) :
    (verify image pc fuel cap claim).isSome = true ↔ Admitted image pc fuel cap claim := by
  unfold verify
  split <;> simp_all

/-- Execution receives only Checked. A stale authority publishes nothing.
The same walk computes value and actual expression-node work. -/
def invoke {image : Image} {pc fuel cap : Nat} (checked : Checked image pc fuel cap)
    (current : Authority) (x : Word) : Option (Result × Nat) :=
  if current = image.authority then some (checked.plan.counted x) else none

theorem invoke_exact {image : Image} {pc fuel cap : Nat} (checked : Checked image pc fuel cap)
    (current : Authority) (x : Word) (out : Result × Nat) :
    invoke checked current x = some out ↔
      current = image.authority ∧
      out = (Model.run (image.code.drop pc) fuel pc x,checked.plan.work) := by
  by_cases h : current = image.authority
  · simp [invoke,h,Plan.counted_exact,checked.sound,eq_comm]
  · simp [invoke,h]

theorem invoke_cost {image : Image} {pc fuel cap : Nat} (checked : Checked image pc fuel cap)
    {current : Authority} {x : Word} {result : Result} {work : Nat}
    (out : invoke checked current x = some (result,work)) : work ≤ cap := by
  have h := (invoke_exact checked current x (result,work)).mp out
  have hw : work = checked.plan.work := congrArg Prod.snd h.2
  rw [hw]
  exact checked.bounded

private def demo : Image :=
  ⟨⟨7,2⟩,[.write (.add .input (.imm 2)),.request 5 .input,.fault 19]⟩

private def requestClaim : Candidate :=
  ⟨⟨7,2⟩,⟨.add .input (.imm 2),1,2,1,.request 5 (.add .input (.imm 2)) 2⟩⟩

example : (verify demo 0 2 6 requestClaim).isSome = true := by decide
example : (verify demo 0 2 5 requestClaim).isSome = false := by decide
example : (verify demo 0 1 6 requestClaim).isSome = false := by decide
example : (verify demo 0 2 6 {requestClaim with authority := ⟨7,3⟩}).isSome = false := by decide
example : (verify demo 0 2 6
    {requestClaim with plan := {requestClaim.plan with event := .request 5 .input 2}}).isSome = false := by decide

end Sods.Verifieder

#print axioms Sods.Verifieder.compose_within_iff
#print axioms Sods.Verifieder.canonical_exact
#print axioms Sods.Verifieder.Plan.counted_exact
#print axioms Sods.Verifieder.verify_iff
#print axioms Sods.Verifieder.invoke_exact
#print axioms Sods.Verifieder.invoke_cost
