import Std

/-!
# Local copy forwarding within a checked window

An instruction reads its operand list before its optional register write.
It may change external state, emit an effect, or halt. The optimizer changes
only register names in the reads. Control enters through the start of the
given window; CFG predecessor and live-out checks belong to the caller.
-/

namespace CopyWindow

structure Outcome (Value World Effect : Type) where
  value : Value
  world : World
  effect : Effect
  halted : Bool

structure Instr (Reg Value World Effect : Type) where
  reads : List Reg
  dst : Option Reg
  eval : List Value → World → Outcome Value World Effect

structure State (Reg Value World : Type) where
  regs : Reg → Value
  world : World

structure Result (Reg Value World Effect : Type) where
  state : State Reg Value World
  trace : List Effect
  halted : Bool

variable {R V W E : Type}

private def update [DecidableEq R] (regs : R → V) (dst : Option R) (v : V) : R → V :=
  fun r => if dst = some r then v else regs r

def copy [DecidableEq R] (d s : R) (st : State R V W) : State R V W :=
  {st with regs := update st.regs (some d) (st.regs s)}

private def finish [DecidableEq R] (dst : Option R) (st : State R V W)
    (o : Outcome V W E) : State R V W :=
  ⟨fun r => if o.halted then st.regs r else update st.regs dst o.value r, o.world⟩

private def evaluate (i : Instr R V W E) (st : State R V W) : Outcome V W E :=
  i.eval (i.reads.map st.regs) st.world

/-- A halt is observable and prevents both the register write and the suffix. -/
def run [DecidableEq R] : List (Instr R V W E) → State R V W → Result R V W E
  | [], st => ⟨st, [], false⟩
  | i :: rest, st =>
    let o := evaluate i st
    let next := finish i.dst st o
    if o.halted then ⟨next, [o.effect], true⟩
    else
      let r := run rest next
      {r with trace := o.effect :: r.trace}

def redirect [DecidableEq R] (d s : R) (i : Instr R V W E) : Instr R V W E :=
  {i with reads := i.reads.map (fun r => if r = d then s else r)}

structure SameOutside (d : R) (a b : State R V W) : Prop where
  regs : ∀ r, r ≠ d → a.regs r = b.regs r
  world : a.world = b.world

structure SameResult (d : R) (a b : Result R V W E) : Prop where
  state : SameOutside d a.state b.state
  trace : a.trace = b.trace
  halted : a.halted = b.halted

private def Refers (d s : R) (orig opt : State R V W) : Prop :=
  SameOutside d orig opt ∧ orig.regs d = opt.regs s

private theorem copied_refers [DecidableEq R] (d s : R) (st : State R V W) :
    Refers d s (copy d s st) st := by
  constructor
  · exact ⟨fun r neq => by simp [copy, update, Ne.symm neq], rfl⟩
  · simp [copy, update]

private theorem redirected_eval [DecidableEq R] {d s : R} {a b : State R V W}
    (rel : Refers d s a b) (i : Instr R V W E) :
    evaluate i a = evaluate (redirect d s i) b := by
  simp only [evaluate, redirect, List.map_map, rel.1.world]
  congr 1
  apply List.map_congr_left
  intro r _
  by_cases h : r = d
  · subst r
    simpa using rel.2
  · simpa [h] using rel.1.regs r h

private theorem untouched_eval [DecidableEq R] {d : R} {a b : State R V W}
    (rel : SameOutside d a b) (i : Instr R V W E) (notRead : d ∉ i.reads) :
    evaluate i a = evaluate i b := by
  simp only [evaluate, rel.world]
  congr 1
  apply List.map_congr_left
  intro r member
  exact rel.regs r (fun eq => notRead (eq ▸ member))

private theorem finish_outside [DecidableEq R] {d : R} {a b : State R V W}
    (rel : SameOutside d a b) (dst : Option R) (o : Outcome V W E) :
    SameOutside d (finish dst a o) (finish dst b o) := by
  refine ⟨fun r neq => ?_, rfl⟩
  simp [finish, update, rel.regs r neq]

private theorem finish_refers [DecidableEq R] {d s : R} {a b : State R V W}
    (rel : Refers d s a b) {dst : Option R} (nd : dst ≠ some d) (ns : dst ≠ some s)
    (o : Outcome V W E) : Refers d s (finish dst a o) (finish dst b o) :=
  ⟨finish_outside rel.1 dst o, by simp [finish, update, nd, ns, rel.2]⟩

private theorem finish_overwrite [DecidableEq R] {d : R} {a b : State R V W}
    (rel : SameOutside d a b) (o : Outcome V W E) (go : o.halted = false) :
    finish (some d) a o = finish (some d) b o := by
  simp only [finish, go, Bool.false_eq_true, if_false, State.mk.injEq, and_true]
  funext r
  by_cases h : r = d
  · subst r
    simp [update]
  · simp [update, Ne.symm h, rel.regs r h]

private theorem result_refl (d : R) (r : Result R V W E) : SameResult d r r :=
  ⟨⟨fun _ _ => rfl, rfl⟩, rfl, rfl⟩

private theorem halt_false (b : Bool) (h : ¬ b = true) : b = false := by
  cases b <;> simp_all

private theorem prepend (d : R) (e : E) {a b : Result R V W E}
    (rel : SameResult d a b) :
    SameResult d {a with trace := e :: a.trace} {b with trace := e :: b.trace} :=
  ⟨rel.state, congrArg (List.cons e) rel.trace, rel.halted⟩

/-- The incoming value of d is not observed by this successor path. A
    redefinition is safe only if its own (earlier) read list excludes d.
    This certificate is a premise, not a CFG liveness algorithm. -/
inductive NoIncomingUse (d : R) : List (Instr R V W E) → Prop where
  | done : NoIncomingUse d []
  | skip {i rest} : d ∉ i.reads → NoIncomingUse d rest → NoIncomingUse d (i :: rest)
  | overwrite {i rest} : d ∉ i.reads → i.dst = some d → NoIncomingUse d (i :: rest)

theorem run_ignores_dead [DecidableEq R] {d : R} {tail : List (Instr R V W E)}
    (safe : NoIncomingUse d tail) {a b : State R V W} (rel : SameOutside d a b) :
    SameResult d (run tail a) (run tail b) := by
  induction safe generalizing a b with
  | done => exact ⟨rel, rfl, rfl⟩
  | @skip i tail no _ ih =>
    have ev := (untouched_eval rel i no).symm
    simp only [run, ev]
    split
    · exact ⟨finish_outside rel i.dst _, rfl, rfl⟩
    · exact prepend d _ (ih (finish_outside rel i.dst _))
  | @overwrite i tail no dst =>
    have ev := (untouched_eval rel i no).symm
    simp only [run, ev, dst]
    split
    · exact ⟨finish_outside rel (some d) _, rfl, rfl⟩
    · rename_i go
      rw [finish_overwrite rel _ ((halt_false _ go))]
      exact result_refl d _

private theorem forward_window [DecidableEq R] {d s : R} (pre : List (Instr R V W E))
    (last : Instr R V W E) (tail : List (Instr R V W E))
    (stable : ∀ i ∈ pre, i.dst ≠ some d ∧ i.dst ≠ some s)
    (out : last.dst = some d ∨ NoIncomingUse d tail)
    {a b : State R V W} (rel : Refers d s a b) :
    SameResult d (run (pre ++ last :: tail) a)
      (run (pre.map (redirect d s) ++ redirect d s last :: tail) b) := by
  induction pre generalizing a b with
  | nil =>
    have ev := (redirected_eval rel last).symm
    simp only [List.nil_append, List.map_nil, run, ev]
    change SameResult d
      (if (evaluate last a).halted then ⟨_, _, true⟩ else _)
      (if (evaluate last a).halted then ⟨_, _, true⟩ else _)
    split
    · exact ⟨finish_outside rel.1 last.dst _, rfl, rfl⟩
    · rename_i go
      rcases out with write | dead
      · simp only [redirect, write]
        rw [finish_overwrite rel.1 _ ((halt_false _ go))]
        exact result_refl d _
      · exact prepend d _ (run_ignores_dead dead (finish_outside rel.1 last.dst _))
  | cons i pre ih =>
    have ev := (redirected_eval rel i).symm
    have preserves := stable i (by simp)
    simp only [List.cons_append, List.map_cons, run, ev]
    split
    · exact ⟨finish_outside rel.1 i.dst _, rfl, rfl⟩
    · exact prepend d _ (ih (fun j mem => stable j (by simp [mem]))
        (finish_refers rel preserves.1 preserves.2 _))

/-- Deleting a silent copy and renaming its uses preserves effects, traps,
    external state, and every register other than d. Before the final use,
    neither s nor this definition of d may be clobbered. The final
    instruction may itself write s or d: all operands are read first.
    Check live-out on every successor, unless the last step overwrites d. -/
theorem delete_copy [DecidableEq R] (d s : R) (start : State R V W)
    (pre : List (Instr R V W E)) (last : Instr R V W E) (tail : List (Instr R V W E))
    (stable : ∀ i ∈ pre, i.dst ≠ some d ∧ i.dst ≠ some s)
    (out : last.dst = some d ∨ NoIncomingUse d tail) :
    SameResult d (run (pre ++ last :: tail) (copy d s start))
      (run (pre.map (redirect d s) ++ redirect d s last :: tail) start) :=
  forward_window pre last tail stable out (copied_refers d s start)

/-- No reads of this definition at all: the whole window may be empty. -/
theorem delete_dead_copy [DecidableEq R] (d s : R) (start : State R V W)
    (tail : List (Instr R V W E)) (dead : NoIncomingUse d tail) :
    SameResult d (run tail (copy d s start)) (run tail start) :=
  run_ignores_dead dead (copied_refers d s start).1

end CopyWindow
