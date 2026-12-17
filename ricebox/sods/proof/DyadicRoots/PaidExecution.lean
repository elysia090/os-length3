import Init

/- The semantic contract shared by a baseline interpreter and any verified
projection. Effect replies, authority, pending acknowledgements etc.
are part of the reference state if they matter to the transition. -/
namespace SodsPaidPrefix
universe u v w z

inductive Tick (S : Type u) (E : Type v) (Stop : Type w) where
  | next (state : S) (retired : Bool) (effects : List E)
  | stopped (state : S) (why : Stop) (charged retired : Bool) (effects : List E)

def Tick.map (f : S → P) : Tick S E W → Tick P E W
  | .next s r e => .next (f s) r e
  | .stopped s w c r e => .stopped (f s) w c r e

structure Cut (S : Type u) (E : Type v) (W : Type w) where
  state : S
  stop : Option W
  paid : Nat
  retired : Nat
  effects : List E

def Cut.map (f : S → P) (cut : Cut S E W) : Cut P E W :=
  ⟨f cut.state, cut.stop, cut.paid, cut.retired, cut.effects⟩

def Cut.empty (s : S) : Cut S E W := ⟨s, none, 0, 0, []⟩

def Cut.before (trace : List E) (paid retired : Nat) (afterCut : Cut S E W) : Cut S E W :=
  ⟨afterCut.state, afterCut.stop, paid + afterCut.paid,
    retired + afterCut.retired, trace ++ afterCut.effects⟩

def run (step : S → Tick S E W) : Nat → S → Cut S E W
  | 0, s => .empty s
  | fuel+1, s =>
    match step s with
    | .next t retired trace => (run step fuel t).before trace 1 retired.toNat
    | .stopped t why charged retired trace =>
      ⟨t, some why, charged.toNat, retired.toNat, trace⟩

theorem empty_budget (step : S → Tick S E W) (s : S) :
    run step 0 s = ⟨s, none, 0, 0, []⟩ := rfl

/-- An exact computation on a projection needs exactly a well-defined
single transfer on its fibers. If it fails, two equal projections have
different returned effects, stop/charge, retirement or projected state. -/
def Stable (step : S → Tick S E W) (project : S → P) : Prop :=
  ∀ s t, project s = project t → (step s).map project = (step t).map project

theorem backward_fiber_condition (step : S → Tick S E W) (project : S → P)
    (represent : P → S) (onFiber : ∀ p, project (represent p) = p) :
    Stable step project ↔
      ∃ interp : P → Tick P E W, ∀ s, interp (project s) = (step s).map project := by
  constructor
  · intro stable
    exact ⟨fun p => (step (represent p)).map project,
      fun s => stable (represent (project s)) s (onFiber (project s))⟩
  · intro existsInterp s t same
    obtain ⟨interp,law⟩ := existsInterp
    rw [← law s, ← law t, same]

theorem rejected_projection_has_pair (step : S → Tick S E W) (project : S → P) :
    ¬ Stable step project ↔ ∃ s t, project s = project t ∧
      (step s).map project ≠ (step t).map project := by
  classical
  unfold Stable
  constructor
  · intro rejected
    by_cases pair : ∃ s t, project s = project t ∧ (step s).map project ≠ (step t).map project
    · exact pair
    · apply False.elim
      apply rejected
      intro s t same
      by_cases eq : (step s).map project = (step t).map project
      · exact eq
      · exact (pair ⟨s,t,same,eq⟩).elim
  · intro pair stable
    obtain ⟨s,t,same,ne⟩ := pair
    exact ne (stable s t same)

theorem all_cuts_refine {step : S → Tick S E W} {project : S → P}
    {interp : P → Tick P E W}
    (law : ∀ s, interp (project s) = (step s).map project) (paid : Nat) (s : S) :
    run interp paid (project s) = (run step paid s).map project := by
  induction paid generalizing s with
  | zero => rfl
  | succ paid ih =>
    simp only [run, law s]
    cases step s with
    | next t retired trace =>
      simp only [Tick.map, ih]
      rfl
    | stopped t why charged retired trace => rfl

/-- Composition does not evaluate the second segment if the first one
encountered an FFI yield, a fault, or any other named stop. -/
def continuation (step : S → Tick S E W) (b : Nat) (a : Cut S E W) : Cut S E W :=
  match a.stop with
  | some _ => a
  | none => (run step b a.state).before a.effects a.paid a.retired

theorem restart_at_paid_cut (step : S → Tick S E W) (a b : Nat) (s : S) :
    run step (a+b) s = continuation step b (run step a s) := by
  induction a generalizing s with
  | zero => simp [run, continuation, Cut.empty, Cut.before, Nat.zero_add]
  | succ a ih =>
    rw [Nat.succ_add]
    simp only [run]
    cases step s with
    | stopped t why charged retired trace => rfl
    | next t retired trace =>
      change (run step (a+b) t).before trace 1 retired.toNat =
        continuation step b ((run step a t).before trace 1 retired.toNat)
      rw [ih]
      unfold continuation
      cases stop : (run step a t).stop with
      | none =>
        simp only [Cut.before, stop, Nat.add_assoc, List.append_assoc]
      | some why =>
        simp only [Cut.before, stop]

/-! ### A funded canonical effect between two resident segments

A resident prefix and its one ordinary effect can be settled separately.
The suffix starts at the actual full state returned by that effect. A
committed write may end reuse of the former resident continuation without
ending the reference run. This is distinct from an architectural stop.
-/

/-- A prefix cannot hide an incorrect next-state, stop, accounting, or
ordered effects in the remainder. -/
theorem Cut.before_eq_iff {x y : Cut S E W} (trace : List E) (paid retired : Nat) :
    x.before trace paid retired = y.before trace paid retired ↔ x = y := by
  cases x
  cases y
  simp [Cut.before]

/-- A continuing effect is attempted once and commits its own receipt,
whatever evaluator takes the remaining positive budget. This is an iff
on the full suffix receipt, not just equality of control or retirement. -/
theorem canonical_tail_after_next_iff {step : S → Tick S E W}
    {s landed : S} {before remaining : Nat} {saved tail : Cut S E W}
    {retired : Bool} {effects : List E}
    (reached : run step before s = saved) (openPrefix : saved.stop = none)
    (effect : step saved.state = .next landed retired effects) :
    ((tail.before effects 1 retired.toNat).before saved.effects saved.paid saved.retired
        = run step (before+(remaining+1)) s) ↔
      tail = run step remaining landed := by
  rw [restart_at_paid_cut, reached, continuation, openPrefix, run, effect]
  simp only [Cut.before_eq_iff]

/-- A real stop consumes only its stated charge and never evaluates a
suffix. A funded fault is the case charged = true, retired = false;
an uncharged stop also keeps its original receipt. -/
theorem canonical_stop_after_prefix {step : S → Tick S E W}
    {s landed : S} {before remaining : Nat} {saved : Cut S E W}
    {why : W} {charged retired : Bool} {effects : List E}
    (reached : run step before s = saved) (openPrefix : saved.stop = none)
    (effect : step saved.state = .stopped landed why charged retired effects) :
    run step (before+(remaining+1)) s =
      (⟨landed,some why,charged.toNat,retired.toNat,effects⟩ : Cut S E W).before
        saved.effects saved.paid saved.retired := by
  rw [restart_at_paid_cut, reached, continuation, openPrefix, run, effect]

/-- The retained evaluator is used only with positive credit and eligibility
at the *landed* state. The false branch runs the canonical continuation,
not the committed effect again. The zero branch sees exactly the landed
state with no trailing effect. Eligibility is a supplied decision about
reuse, not a proof of owner, permission or host behavior. -/
theorem retained_tail_after_next_iff {step : S → Tick S E W}
    {s landed : S} {before remaining : Nat} {saved : Cut S E W}
    {retired : Bool} {effects : List E}
    (reached : run step before s = saved) (openPrefix : saved.stop = none)
    (effect : step saved.state = .next landed retired effects)
    (eligible : S → Bool) (retain : Nat → S → Cut S E W) :
    let tail :=
      match remaining with
      | 0 => Cut.empty landed
      | n+1 => if eligible landed then retain (n+1) landed else run step (n+1) landed
    ((tail.before effects 1 retired.toNat).before saved.effects saved.paid saved.retired
        = run step (before+(remaining+1)) s) ↔
      (0 < remaining → eligible landed = true → retain remaining landed = run step remaining landed) := by
  dsimp only
  apply (canonical_tail_after_next_iff reached openPrefix effect).trans
  cases remaining with
  | zero =>
    exact ⟨fun _ impossible => False.elim (Nat.not_lt_zero _ impossible), fun _ => rfl⟩
  | succ n =>
    change ((if eligible landed then retain (n+1) landed else run step (n+1) landed) =
        run step (n+1) landed) ↔
      (0 < n+1 → eligible landed = true → retain (n+1) landed = run step (n+1) landed)
    split
    · rename_i eligibleNow
      exact ⟨fun equal _ _ => equal, fun exactOnEligible => exactOnEligible
        (Nat.zero_lt_succ _) eligibleNow⟩
    · rename_i revoked
      exact ⟨fun _ _ eligibleNow => False.elim (revoked eligibleNow), fun _ => rfl⟩

/-! A three-tick example. The first receipt emits 10. The store either
pays without retiring at the same location or retires and emits 20.
Revoking reuse still allows the canonical successor to emit 30 if funded. -/

private def spliceDemo (writable : Bool) : Nat → Tick Nat Nat Unit
  | 0 => .next 1 true [10]
  | 1 => if writable then .next 2 true [20] else .stopped 1 () true false []
  | n+2 => .next (n+3) true [30]

example : run (spliceDemo true) 1 0 = ⟨1,none,1,1,[10]⟩ := rfl
example : run (spliceDemo true) 2 0 = ⟨2,none,2,2,[10,20]⟩ := rfl
example : run (spliceDemo false) 3 0 = ⟨1,some (),2,1,[10]⟩ := rfl

private def demoEligible (state : Nat) : Bool := state != 2
private def demoStale (fuel state : Nat) : Cut Nat Nat Unit := ⟨state,none,fuel,fuel,[99]⟩

example :
    let tail := if demoEligible 2 then demoStale 1 2 else run (spliceDemo true) 1 2
    (tail.before [20] 1 1).before [10] 1 1 = run (spliceDemo true) 3 0 := by
  exact (retained_tail_after_next_iff
    (step := spliceDemo true) (s := 0) (landed := 2) (before := 1) (remaining := 1)
    (saved := ⟨1,none,1,1,[10]⟩) (retired := true) (effects := [20])
    rfl rfl rfl demoEligible demoStale).mpr (fun _ revoked => nomatch revoked)

#print axioms SodsPaidPrefix.Cut.before_eq_iff
#print axioms SodsPaidPrefix.canonical_tail_after_next_iff
#print axioms SodsPaidPrefix.canonical_stop_after_prefix
#print axioms SodsPaidPrefix.retained_tail_after_next_iff
#print axioms SodsPaidPrefix.backward_fiber_condition
#print axioms SodsPaidPrefix.rejected_projection_has_pair
#print axioms SodsPaidPrefix.all_cuts_refine
#print axioms SodsPaidPrefix.restart_at_paid_cut
end SodsPaidPrefix

namespace SodsLazyFlags
universe u v z

inductive Cell (Recipe : Type u) (Value : Type v) where
  | known (value : Value)
  | pending (recipe : Recipe)

def decode (formula : R → V) : Cell R V → V
  | .known v => v
  | .pending r => formula r

def evaluatedNow : Cell R V → Nat
  | .known _ => 0
  | .pending _ => 1

def force (formula : R → V) (x : Cell R V) : V × Cell R V × Nat :=
  let v := decode formula x
  (v, .known v, evaluatedNow x)

theorem force_sound (formula : R → V) (x : Cell R V) :
    (force formula x).1 = decode formula x ∧
    decode formula (force formula x).2.1 = decode formula x ∧
    evaluatedNow (force formula x).2.1 = 0 := by
  cases x <;> exact ⟨rfl, rfl, rfl⟩

abbrev Bank (I : Type z) (R : Type u) (V : Type v) := I → Cell R V

def set [DecidableEq I] (b : I → V) (i : I) (v : V) : I → V :=
  fun j => if j = i then v else b j

def snap (formula : R → V) (b : Bank I R V) : I → V :=
  fun j => decode formula (b j)

theorem snap_set [DecidableEq I] (formula : R → V) (b : Bank I R V) (i : I) (x : Cell R V) :
    snap formula (set b i x) = set (snap formula b) i (decode formula x) := by
  funext j
  by_cases h : j = i <;> simp [snap, set, h]

-- Defined (or already chosen) values only; a reference rule supplies
-- reads, bits that really change, and any choice of undefined value.
inductive FlagOp (I : Type z) (R : Type u) (V : Type v) where
  | read (i : I)
  | define (i : I) (r : R)
  | putKnown (i : I) (v : V)

def eager [DecidableEq I] (formula : R → V) (b : I → V) :
    FlagOp I R V → (I → V) × Option V × Nat
  | .read i => (b, some (b i), 0)
  | .define i r => (set b i (formula r), none, 1)
  | .putKnown i v => (set b i v, none, 0)

def lazy [DecidableEq I] (formula : R → V) (b : Bank I R V) :
    FlagOp I R V → Bank I R V × Option V × Nat
  | .read i =>
    let answer := force formula (b i)
    (set b i answer.2.1, some answer.1, answer.2.2)
  | .define i r => (set b i (.pending r), none, 0)
  | .putKnown i v => (set b i (.known v), none, 0)

-- Every untouched bit keeps its old value. The observation of a read is
-- evaluated before any later writes in the same instruction.
theorem step_sound [DecidableEq I] (formula : R → V) (b : Bank I R V) (op : FlagOp I R V) :
    snap formula (lazy formula b op).1 = (eager formula (snap formula b) op).1 ∧
    (lazy formula b op).2.1 = (eager formula (snap formula b) op).2.1 := by
  cases op with
  | read i =>
    change snap formula (set b i (force formula (b i)).2.1) = snap formula b ∧
      some (force formula (b i)).1 = some (decode formula (b i))
    refine ⟨?_, congrArg some (force_sound formula (b i)).1⟩
    rw [snap_set, (force_sound formula (b i)).2.1]
    funext j
    by_cases h : j = i
    · subst j; simp [set, snap]
    · simp [set, h]
  | define i r =>
    exact ⟨snap_set formula b i (.pending r), rfl⟩
  | putKnown i v =>
    exact ⟨snap_set formula b i (.known v), rfl⟩

def replay (step : S → Op → S × Option V × Nat)
    (s : S) : List Op → S × List (Option V) × Nat
  | [] => (s, [], 0)
  | op :: tail =>
    let next := step s op
    let rest := replay step next.1 tail
    (rest.1, next.2.1 :: rest.2.1, next.2.2 + rest.2.2)

-- All trace prefixes, not merely a whole block. In particular each paid
-- instruction cut can publish the exact bank, even in mid-block.
theorem replay_sound [DecidableEq I] (formula : R → V) (b : Bank I R V)
    (ops : List (FlagOp I R V)) :
    snap formula (replay (lazy formula) b ops).1 = (replay (eager formula) (snap formula b) ops).1 ∧
    (replay (lazy formula) b ops).2.1 = (replay (eager formula) (snap formula b) ops).2.1 := by
  induction ops generalizing b with
  | nil => exact ⟨rfl, rfl⟩
  | cons op tail ih =>
    have next := step_sound formula b op
    have rest := ih (lazy formula b op).1
    simp only [replay]
    rw [← next.1, next.2]
    exact ⟨rest.1, congrArg (fun xs => (eager formula (snap formula b) op).2.1 :: xs) rest.2⟩

theorem exact_paid_cut [DecidableEq I] (formula : R → V) (b : Bank I R V)
    (ops : List (FlagOp I R V)) (paid : Nat) :
    snap formula (replay (lazy formula) b (ops.take paid)).1 =
      (replay (eager formula) (snap formula b) (ops.take paid)).1 ∧
    (replay (lazy formula) b (ops.take paid)).2.1 =
      (replay (eager formula) (snap formula b) (ops.take paid)).2.1 :=
  replay_sound formula b (ops.take paid)

-- Formula evaluations only: recipe creation, operand capture and
-- mandatory semantic steps are NOT included in this counter.
def definitions (i : I) : List R → List (FlagOp I R V)
  | [] => []
  | r :: rs => .define i r :: definitions i rs

theorem eager_redefinitions_cost [DecidableEq I] (formula : R → V) (b : I → V)
    (i : I) (rs : List R) :
    (replay (eager formula) b (definitions i rs ++ [.read i])).2.2 = rs.length := by
  induction rs generalizing b with
  | nil => rfl
  | cons r rs ih =>
    simp only [definitions, List.cons_append, replay, eager, List.length_cons]
    rw [ih]; omega

theorem lazy_redefinitions_cost [DecidableEq I] (formula : R → V) (b : Bank I R V)
    (i : I) (rs : List R) :
    (replay (lazy formula) b (definitions i rs ++ [.read i])).2.2 =
      if rs.isEmpty then evaluatedNow (b i) else 1 := by
  induction rs generalizing b with
  | nil => rfl
  | cons r rs ih =>
    simp only [definitions, List.cons_append, replay, lazy, Nat.zero_add]
    rw [ih]
    cases rs <;> simp [set, evaluatedNow]

theorem exact_observation_fewer_formula_calls [DecidableEq I] (formula : R → V)
    (b : Bank I R V) (i : I) (r : R) (rs : List R) :
    let ops := definitions (V := V) i (r :: rs) ++ [.read i]
    (replay (eager formula) (snap formula b) ops).2.2 = rs.length + 1 ∧
    (replay (lazy formula) b ops).2.2 = 1 ∧
    (replay (lazy formula) b ops).2.1 = (replay (eager formula) (snap formula b) ops).2.1 := by
  dsimp only
  exact ⟨eager_redefinitions_cost formula (snap formula b) i (r :: rs),
    lazy_redefinitions_cost formula b i (r :: rs),
    (replay_sound formula b _).2⟩

#print axioms exact_paid_cut
#print axioms exact_observation_fewer_formula_calls
end SodsLazyFlags

/-! ## Ordered stops and exact reconstruction at a paid cut

A candidate is the offset of the instruction to test, not the number of
instructions already charged. A stop is observable only if that offset
is inside the grant. Keep the stop test, the no-stop prefix and its one
terminal transfer separate. The reference interpreter specifies these
laws; the selector never searches by advancing the machine state.
-/
/-! ### From a carrier to a paid result

The proof of the interpreter relation is in SodsPaidPrefix. For the
observable carrier, the single-relation and exact-coordinate statements
are in SodsMinimalCyclic; the effective-degree and shadow assumptions are
made explicit in EffectiveDegree and IntegerLift. The results below define
the ordered cut once for all carriers.

The downstream SodsFundedPhases section connects these parts in the order
used at entry: clip the phases to paid ranks, compute only their funded
coefficients, select the first event, and restore/continue with this same
Tick. Its final bound keeps shared and mandatory work separate.
-/
namespace SodsOrderedCut

open SodsPaidPrefix

def First (hit : Nat → Prop) (fuel : Nat) : Option Nat → Prop
  | none => ∀ j, j < fuel → ¬ hit j
  | some i => i < fuel ∧ hit i ∧ ∀ j, j < i → ¬ hit j

def earlier (a b : Option Nat) : Option Nat :=
  match a, b with
  | none, other => other
  | some i, none => some i
  | some i, some j => some (min i j)

theorem earlier_is_first {f g : Nat → Prop} {fuel : Nat} {a b : Option Nat}
    (aOK : First f fuel a) (bOK : First g fuel b) :
    First (fun k => f k ∨ g k) fuel (earlier a b) := by
  cases a with
  | none =>
    cases b with
    | none =>
      intro k within h
      exact h.elim (aOK k within) (bOK k within)
    | some j =>
      refine ⟨bOK.1, Or.inr bOK.2.1, ?_⟩
      intro k low h
      exact h.elim (aOK k (Nat.lt_trans low bOK.1)) (bOK.2.2 k low)
  | some i =>
    cases b with
    | none =>
      refine ⟨aOK.1, Or.inl aOK.2.1, ?_⟩
      intro k low h
      exact h.elim (aOK.2.2 k low) (bOK k (Nat.lt_trans low aOK.1))
    | some j =>
      by_cases order : i ≤ j
      · simp only [earlier, Nat.min_eq_left order, First]
        refine ⟨aOK.1, Or.inl aOK.2.1, ?_⟩
        intro k low h
        exact h.elim (aOK.2.2 k low) (bOK.2.2 k (Nat.lt_of_lt_of_le low order))
      · have reverse : j ≤ i := by omega
        simp only [earlier, Nat.min_eq_right reverse, First]
        refine ⟨bOK.1, Or.inr bOK.2.1, ?_⟩
        intro k low h
        exact h.elim (aOK.2.2 k (Nat.lt_of_lt_of_le low reverse)) (bOK.2.2 k low)

def select (seek : G → Option Nat) : List G → Option Nat
  | [] => none
  | g :: rest => earlier (seek g) (select seek rest)

theorem select_is_first {fires : G → Nat → Prop} (gs : List G)
    (seek : G → Option Nat) (fuel : Nat)
    (check : ∀ g, g ∈ gs → First (fires g) fuel (seek g)) :
    First (fun k => ∃ g, g ∈ gs ∧ fires g k) fuel (select seek gs) := by
  induction gs with
  | nil => simp [select, First]
  | cons g rest ih =>
    have restOK := ih (fun h seen => check h (List.mem_cons_of_mem _ seen))
    have both := earlier_is_first (check g (List.mem_cons_self ..)) restOK
    have equivalent : (fun k => (∃ h, h ∈ g :: rest ∧ fires h k)) =
        (fun k => fires g k ∨ ∃ h, h ∈ rest ∧ fires h k) := by
      funext k
      apply propext
      constructor
      · intro h
        cases h with
        | intro h law =>
          cases List.mem_cons.mp law.1 with
          | inl same => exact Or.inl (same ▸ law.2)
          | inr present => exact Or.inr ⟨h, present, law.2⟩
      · intro h
        cases h with
        | inl here => exact ⟨g, List.mem_cons_self .., here⟩
        | inr there =>
          cases there with
          | intro h res => exact ⟨h, List.mem_cons_of_mem _ res.1, res.2⟩
    rw [select, equivalent]
    exact both

/-- Fixed-lap ranks preserve the original order, rather than the enumeration
order of guard solvers or phase tables. -/
theorem rank_lt_iff {span lap lap' pos pos' : Nat} (lo : pos < span)
    (hi : pos' < span) :
    lap*span + pos < lap'*span + pos' ↔ lap < lap' ∨ lap = lap' ∧ pos < pos' := by
  have across (a b p q : Nat) (early : a < b) (fits : p < span) :
      a*span+p < b*span+q := by
    have h := Nat.mul_le_mul_right span (Nat.succ_le_of_lt early)
    rw [Nat.succ_mul] at h
    omega
  constructor
  · intro ranked
    by_cases lower : lap < lap'
    · exact Or.inl lower
    · by_cases eq : lap = lap'
      · exact Or.inr ⟨eq, by rw [eq] at ranked; omega⟩
      · have opposite := across lap' lap pos' pos (by omega) hi
        omega
  · intro order
    cases order with
    | inl earlierLap => exact across lap lap' pos pos' earlierLap lo
    | inr same =>
      rw [same.1]
      exact Nat.add_lt_add_left same.2 _

structure Trace (S : Type u) (E : Type v) where
  state : Nat → S
  retires : Nat → Bool
  emitted : Nat → List E

def retired (t : Trace S E) (start : Nat) : Nat → Nat
  | 0 => 0
  | n+1 => (t.retires start).toNat + retired t (start+1) n

def effects (t : Trace S E) (start : Nat) : Nat → List E
  | 0 => []
  | n+1 => t.emitted start ++ effects t (start+1) n

def summarized (t : Trace S E) (start len : Nat) : Cut S E W :=
  ⟨t.state (start+len), none, len, retired t start len, effects t start len⟩

theorem run_quiet {step : S → Tick S E W} {t : Trace S E} {hit : Nat → Prop}
    (sound : ∀ j, ¬hit j → step (t.state j) = .next (t.state (j+1)) (t.retires j) (t.emitted j))
    (start len : Nat) (quiet : ∀ j, start ≤ j → j < start+len → ¬hit j) :
    run step len (t.state start) = (summarized t start len : Cut S E W) := by
  induction len generalizing start with
  | zero => rfl
  | succ len ih =>
    have next := sound start (quiet start (Nat.le_refl _) (by omega))
    have rest := ih (start+1) (fun j lower upper => quiet j (by omega) (by omega))
    rw [run, next]
    change (run step len (t.state (start+1))).before _ _ _ = _
    rw [rest]
    have idx : start+1+len = start+(len+1) := by omega
    simp [summarized, Cut.before, retired, effects, idx, Nat.add_comm 1 len]

/-- Reconstruct just the funded prefix, then compute a terminal tick only
when the least stop is funded. The tick preserves its actual effects,
retirement and charged/uncharged distinction. -/
def execute (step : S → Tick S E W) (recover : Nat → Cut S E W)
    (fuel : Nat) (candidate : Option Nat) : Cut S E W :=
  match candidate with
  | none => recover fuel
  | some k =>
    let pre := recover k
    (run step 1 pre.state).before pre.effects pre.paid pre.retired

theorem execute_exact {step : S → Tick S E W} {t : Trace S E} {hit : Nat → Prop}
    (sound : ∀ j, ¬hit j → step (t.state j) = .next (t.state (j+1)) (t.retires j) (t.emitted j))
    (stops : ∀ j, hit j → ∃ s w c r e, step (t.state j) = .stopped s w c r e)
    (recover : Nat → Cut S E W)
    (recovered : ∀ q, (∀ j, j < q → ¬hit j) → recover q = summarized t 0 q)
    (fuel : Nat) (candidate : Option Nat) (first : First hit fuel candidate) :
    execute step recover fuel candidate = run step fuel (t.state 0) := by
  cases candidate with
  | none =>
    rw [execute, recovered fuel first]
    exact (run_quiet sound 0 fuel (fun j _ hj => first j (by omega))).symm
  | some k =>
    have quiet : ∀ j, j < k → ¬hit j := first.2.2
    have cut := run_quiet sound 0 k (fun j _ hj => quiet j (by omega))
    have equation : fuel = k + (fuel-k) := by have funded := first.1; omega
    have positive : 1 ≤ fuel-k := by have funded := first.1; omega
    have here := stops k first.2.1
    cases here with
    | intro s h =>
      cases h with
      | intro w h =>
        cases h with
        | intro c h =>
          cases h with
          | intro r h =>
            cases h with
            | intro e tick =>
              have once : run step (fuel-k) (t.state k) = run step 1 (t.state k) := by
                have n : fuel-k = (fuel-k-1)+1 := by omega
                conv => lhs; rw [n]
                simp only [run, tick]
              rw [execute, recovered k quiet]
              conv => rhs; rw [equation, restart_at_paid_cut, cut]
              simp [continuation, summarized, once]

/-- The initial suffix uses the live incoming state, including flags.
It is not replaced by a guard at the next aligned lap. This is the
standalone executable definition; the suffix callback can itself be
a checked bounded reconstruction. -/
def enter (suffixCut : Nat → S → Cut S E W) (aligned : Nat → S → Cut S E W)
    (suffix fuel : Nat) (s : S) : Cut S E W :=
  let pre := suffixCut (min fuel suffix) s
  if fuel ≤ suffix then pre
  else match pre.stop with
    | some _ => pre
    | none => (aligned (fuel-suffix) pre.state).before pre.effects pre.paid pre.retired

theorem interrupted_initial_suffix {suffixCut aligned : Nat → S → Cut S E W}
    {suffix fuel : Nat} {s : S} (interrupted : fuel ≤ suffix) :
    enter suffixCut aligned suffix fuel s = suffixCut fuel s := by
  simp [enter, interrupted, Nat.min_eq_left interrupted]

theorem enter_exact {step : S → Tick S E W}
    {suffixCut aligned : Nat → S → Cut S E W} (suffix fuel : Nat) (s : S)
    (suffixOK : ∀ q, q ≤ suffix → suffixCut q s = run step q s)
    (alignedOK : (run step suffix s).stop = none →
      aligned (fuel-suffix) (run step suffix s).state =
        run step (fuel-suffix) (run step suffix s).state) :
    enter suffixCut aligned suffix fuel s = run step fuel s := by
  by_cases within : fuel ≤ suffix
  · rw [interrupted_initial_suffix within, suffixOK fuel within]
  · have small : suffix ≤ fuel := by omega
    have equation : fuel = suffix + (fuel-suffix) := by omega
    simp only [enter, within, if_false, Nat.min_eq_right small, suffixOK suffix (Nat.le_refl _)]
    conv => rhs; rw [equation, restart_at_paid_cut]
    unfold continuation
    cases h : (run step suffix s).stop with
    | none => rw [alignedOK h]
    | some _ => rfl

#print axioms select_is_first
#print axioms rank_lt_iff
#print axioms execute_exact
#print axioms enter_exact

end SodsOrderedCut

/-! ### Positive variable-length blocks and two cuts around an attempt -/

namespace SodsOrderedCut
open SodsPaidPrefix

/-- With strictly increasing cumulative cost, a within-block rank preserves
the lexicographic order even when adjacent blocks take different lengths. -/
theorem variable_rank_lt_iff {cost : Nat → Nat} (mono : ∀ i j, i < j → cost i < cost j)
    {a b p q : Nat} (withinA : cost a+p < cost (a+1)) (withinB : cost b+q < cost (b+1)) :
    cost a+p < cost b+q ↔ a < b ∨ a=b ∧ p<q := by
  have crosses (i j x y : Nat) (e : i < j) (inside : cost i+x < cost (i+1)) :
      cost i+x < cost j+y := by
    by_cases next : i+1=j
    · rw [next] at inside; omega
    · have h := mono (i+1) j (by omega)
      omega
  constructor
  · intro rank
    by_cases le : a<b
    · exact Or.inl le
    · by_cases eq : a=b
      · exact Or.inr ⟨eq,by rw [eq] at rank; omega⟩
      · have h := crosses b a q p (by omega) withinB
        omega
  · intro order
    cases order with
    | inl sooner => exact crosses a b p q sooner withinA
    | inr here =>
      rw [here.1]
      exact Nat.add_lt_add_left here.2 _

/-- Search a funded lower bound and an unfunded upper bound. The test is
evaluated once per midpoint; the function does not scan block indices. -/
def bisect (allowed : Nat → Bool) (lo hi : Nat) : Nat :=
  if hi ≤ lo+1 then lo
  else
    let mid := lo + (hi-lo)/2
    if allowed mid then bisect allowed mid hi else bisect allowed lo mid
termination_by hi-lo
decreasing_by all_goals simp_wf; all_goals omega

theorem bisect_brackets {allowed : Nat → Bool} {lo hi : Nat}
    (bounds : lo < hi) (left : allowed lo = true) (right : allowed hi = false) :
    let k := bisect allowed lo hi
    lo ≤ k ∧ k < hi ∧ allowed k = true ∧ allowed (k+1) = false := by
  rw [bisect.eq_def]
  by_cases done : hi ≤ lo+1
  · simp only [done, if_true]
    have id : hi=lo+1 := by omega
    exact ⟨Nat.le_refl _, bounds, left, id ▸ right⟩
  · simp only [done, if_false]
    let mid := lo+(hi-lo)/2
    have l : lo<mid := by dsimp [mid]; omega
    have r : mid<hi := by dsimp [mid]; omega
    change let k := if allowed mid=true then bisect allowed mid hi else bisect allowed lo mid
      lo ≤ k ∧ k < hi ∧ allowed k = true ∧ allowed (k+1) = false
    by_cases funded : allowed mid=true
    · rw [if_pos funded]
      have claim := bisect_brackets r funded right
      exact ⟨Nat.le_trans (Nat.le_of_lt l) claim.1, claim.2⟩
    · rw [if_neg funded]
      have empty : allowed mid=false := Bool.eq_false_iff.mpr funded
      have claim := bisect_brackets l left empty
      exact ⟨claim.1, Nat.lt_trans claim.2.1 r, claim.2.2⟩
termination_by hi-lo
decreasing_by all_goals simp_wf; all_goals omega

/-- The finite horizon is represented by a sentinel, not an assumed value
of the cost outside the available block certificate. -/
def affordable (cost : Nat → Nat) (horizon fuel : Nat) : Nat :=
  bisect (fun n => decide (n ≤ horizon ∧ cost n ≤ fuel)) 0 (horizon+1)

theorem affordable_brackets {cost : Nat → Nat} (entry : cost 0=0) (horizon fuel : Nat) :
    let k := affordable cost horizon fuel
    k ≤ horizon ∧ cost k ≤ fuel ∧ (k=horizon ∨ fuel < cost (k+1)) := by
  let allowed := fun n => decide (n ≤ horizon ∧ cost n ≤ fuel)
  have first : allowed 0 = true := by simp [allowed, entry]
  have beyond : allowed (horizon+1) = false := by
    simp [allowed, show ¬ horizon+1 ≤ horizon by omega]
  have law := bisect_brackets (by omega : 0 < horizon+1) first beyond
  let k := affordable cost horizon fuel
  change k ≤ horizon ∧ cost k ≤ fuel ∧ (k=horizon ∨ fuel < cost (k+1))
  change _ ∧ k < horizon+1 ∧ allowed k = true ∧ allowed (k+1)=false at law
  have yes : k ≤ horizon ∧ cost k ≤ fuel := of_decide_eq_true law.2.2.1
  have no : ¬ (k+1 ≤ horizon ∧ cost (k+1) ≤ fuel) := of_decide_eq_false law.2.2.2
  refine ⟨yes.1,yes.2,?_⟩
  by_cases endOfCertificate : k = horizon
  · exact Or.inl endOfCertificate
  · exact Or.inr (by omega)

theorem affordable_is_maximum {cost : Nat → Nat} (entry : cost 0=0)
    (mono : ∀ i j, i < j → cost i < cost j) (horizon fuel n : Nat)
    (within : n ≤ horizon) (funded : cost n ≤ fuel) :
    n ≤ affordable cost horizon fuel := by
  let k := affordable cost horizon fuel
  have bracket := affordable_brackets entry horizon fuel
  change k ≤ horizon ∧ cost k ≤ fuel ∧ (k=horizon ∨ fuel < cost (k+1)) at bracket
  by_cases early : n ≤ k
  · exact early
  · cases bracket.2.2 with
    | inl endReached => omega
    | inr stops =>
      by_cases next : k+1=n
      · rw [next] at stops; omega
      · have h := mono (k+1) n (by omega)
        omega

/-- Replay only the residual grant from the returned block boundary.
The continuation preserves an already-recorded stop, not just the state.
The interior proof must justify the actual charged/effectful prefix. -/
def finishBlocks (step : S → Tick S E W) (cost : Nat → Nat)
    (recover : Nat → Cut S E W) (horizon fuel : Nat) : Cut S E W :=
  let k := affordable cost horizon fuel
  continuation step (fuel-cost k) (recover k)

theorem finishBlocks_exact {step : S → Tick S E W} {cost : Nat → Nat}
    (entry : cost 0=0) (recover : Nat → Cut S E W) (horizon fuel : Nat) (s : S)
    (checked : ∀ i, i ≤ horizon → cost i ≤ fuel → recover i = run step (cost i) s) :
    finishBlocks step cost recover horizon fuel = run step fuel s := by
  let k := affordable cost horizon fuel
  have bracket := affordable_brackets entry horizon fuel
  change k ≤ horizon ∧ cost k ≤ fuel ∧ (k=horizon ∨ fuel < cost (k+1)) at bracket
  have eq : fuel = cost k + (fuel-cost k) := by have h := bracket.2.1; omega
  change continuation step (fuel-cost k) (recover k) = _
  rw [checked k bracket.1 bracket.2.1]
  conv => rhs; rw [eq, restart_at_paid_cut]

theorem finishBlocks_bounded_remainder {cost : Nat → Nat} (entry : cost 0=0)
    (horizon fuel : Nat) (nonfinal : affordable cost horizon fuel < horizon) :
    let k := affordable cost horizon fuel
    fuel-cost k < cost (k+1)-cost k := by
  let k := affordable cost horizon fuel
  have bracket := affordable_brackets entry horizon fuel
  change k ≤ horizon ∧ cost k ≤ fuel ∧ (k=horizon ∨ fuel < cost (k+1)) at bracket
  change fuel-cost k < cost (k+1)-cost k
  cases bracket.2.2 with
  | inl eq => omega
  | inr h => have funded := bracket.2.1; omega

/-- Both observations require an attempted tick. The even stamp is its
before-effect cut (a possible uncharged fault); the odd stamp is the
after-effect cut of that _same_ attempt (a paid exit can already be
visible at the full budget). The earlier stamp wins at equal offset. -/
def beforeStamp (k : Nat) : Nat := 2*k
def afterStamp (k : Nat) : Nat := 2*k+1

theorem stamp_funding (k fuel : Nat) :
    (beforeStamp k < 2*fuel ↔ k < fuel) ∧
    (afterStamp k < 2*fuel ↔ k+1 ≤ fuel) := by
  unfold beforeStamp afterStamp
  omega

theorem stamps_at_one_budget (k : Nat) :
    afterStamp k < 2*(k+1) ∧ 2*(k+1) ≤ beforeStamp (k+1) := by
  unfold beforeStamp afterStamp
  omega

def Attempt (event : Nat → Prop) (k : Nat) : Prop :=
  event (beforeStamp k) ∨ event (afterStamp k)

theorem first_stamp_picks_attempt {event : Nat → Prop} {fuel : Nat} {hit : Option Nat}
    (exactStamp : First event (2*fuel) hit) :
    First (Attempt event) fuel (hit.map (· / 2)) := by
  cases hit with
  | none =>
    intro i funded h
    have marks := stamp_funding i fuel
    exact h.elim (exactStamp _ (marks.1.mpr funded)) (exactStamp _ (marks.2.mpr (by omega)))
  | some p =>
    change p/2 < fuel ∧ Attempt event (p/2) ∧
      ∀ j, j < p/2 → ¬ Attempt event j
    have pays := exactStamp.1
    have order : p = beforeStamp (p/2) ∨ p = afterStamp (p/2) := by
      unfold beforeStamp afterStamp; omega
    refine ⟨by omega, ?_, ?_⟩
    · cases order with
      | inl before => exact Or.inl (before ▸ exactStamp.2.1)
      | inr after => exact Or.inr (after ▸ exactStamp.2.1)
    · intro i earlier h
      unfold Attempt beforeStamp afterStamp at h
      exact h.elim (exactStamp.2.2 _ (by omega)) (exactStamp.2.2 _ (by omega))

/-- Stop semantics and both budget fences compose with every guard's
independent exact candidate; no assumptions about affine arithmetic. -/
theorem execute_ordered_exact
    {step : S → Tick S E W} {t : Trace S E} {fires : G → Nat → Prop}
    (gs : List G) (seek : G → Option Nat) (recover : Nat → Cut S E W)
    (fuel : Nat)
    (each : ∀ g, g ∈ gs → First (fires g) (2*fuel) (seek g))
    (sound : ∀ j, ¬ Attempt (fun k => ∃ g, g ∈ gs ∧ fires g k) j →
      step (t.state j) = .next (t.state (j+1)) (t.retires j) (t.emitted j))
    (stops : ∀ j, Attempt (fun k => ∃ g, g ∈ gs ∧ fires g k) j →
      ∃ s w c r e, step (t.state j) = .stopped s w c r e)
    (recovered : ∀ q, (∀ j, j < q → ¬ Attempt (fun k => ∃ g, g ∈ gs ∧ fires g k) j) →
      recover q = summarized t 0 q) :
    execute step recover fuel ((select seek gs).map (· / 2)) = run step fuel (t.state 0) :=
  execute_exact sound stops recover recovered fuel _ (first_stamp_picks_attempt (select_is_first gs seek _ each))

#print axioms affordable_is_maximum
#print axioms finishBlocks_exact
#print axioms first_stamp_picks_attempt
#print axioms execute_ordered_exact

end SodsOrderedCut

namespace SodsCoarsestProjection
open SodsPaidPrefix
universe u v w a p

/-- The state actually saved by either kind of tick. Watching a later
receipt from a stopped saved state denotes a new permitted observation,
not continuation through the stop in `run`. -/
def saved : Tick S E W → S
  | .next s _ _ => s
  | .stopped s _ _ _ _ => s

/-- Exact metadata of the canonical tick, with only its saved state erased. -/
def label (t : Tick S E W) : Tick Unit E W := t.map (fun _ => ())

theorem tick_eq {project : S → P} {x y : Tick S E W}
    (hl : label x = label y) (hs : project (saved x) = project (saved y)) :
    x.map project = y.map project := by
  cases x <;> cases y <;> simp_all [label, saved, Tick.map]

theorem label_of_map {project : S → P} {x y : Tick S E W}
    (h : x.map project = y.map project) : label x = label y := by
  have e := congrArg label h
  cases x <;> cases y <;> simp_all [label, Tick.map]

theorem saved_of_map {project : S → P} {x y : Tick S E W}
    (h : x.map project = y.map project) : project (saved x) = project (saved y) := by
  have e := congrArg saved h
  cases x <;> cases y <;> simp_all [saved, Tick.map]

/-- All observations of a bounded unfolding. Depth zero observes the
required view. Further depth also retains each canonical tick's metadata. -/
def viewAt (step : S → Tick S E W) (observe : S → A) : Nat → S → List (A × Option (Tick Unit E W))
  | 0, s => [(observe s, none)]
  | n+1, s => (observe s, some (label (step s))) :: viewAt step observe n (saved (step s))

def Same (step : S → Tick S E W) (observe : S → A) (s t : S) : Prop :=
  ∀ n, viewAt step observe n s = viewAt step observe n t

def viewSetoid (step : S → Tick S E W) (observe : S → A) : Setoid S where
  r := Same step observe
  iseqv :=
    ⟨fun _ _ => rfl, fun h n => (h n).symm, fun h k n => (h n).trans (k n)⟩

def key (step : S → Tick S E W) (observe : S → A) (s : S) : Quotient (viewSetoid step observe) :=
  Quotient.mk _ s

theorem same_iff_key {step : S → Tick S E W} {observe : S → A} {s t : S} :
    Same step observe s t ↔ key step observe s = key step observe t := by
  constructor
  · intro h
    change Quotient.mk (viewSetoid step observe) s = Quotient.mk (viewSetoid step observe) t
    exact Quotient.sound h
  · intro h
    change Quotient.mk (viewSetoid step observe) s = Quotient.mk (viewSetoid step observe) t at h
    exact Quotient.exact h

theorem same_unfold {step : S → Tick S E W} {observe : S → A} {s t : S}
    (h : Same step observe s t) :
    observe s = observe t ∧ label (step s) = label (step t) ∧
      Same step observe (saved (step s)) (saved (step t)) := by
  have z := h 0
  have z' : observe s = observe t := by simpa [viewAt] using z
  have l : label (step s) = label (step t) := by
    have e := h 1
    simp only [viewAt, List.cons.injEq, Prod.mk.injEq, Option.some.injEq] at e
    exact e.1.2
  refine ⟨z', l, ?_⟩
  intro n
  have e := h (n+1)
  exact (List.cons.inj e).2

theorem key_stable (step : S → Tick S E W) (observe : S → A) :
    Stable step (key step observe) := by
  intro s t e
  obtain ⟨_, tags, next⟩ := same_unfold (same_iff_key.mpr e)
  exact tick_eq tags (same_iff_key.mp next)

theorem key_preserves_view {step : S → Tick S E W} {observe : S → A} {s t : S}
    (e : key step observe s = key step observe t) : observe s = observe t :=
  (same_unfold (same_iff_key.mpr e)).1

/-- Any stable view-preserving key is at least as discriminating as the
canonical quotient; no assumption about the arithmetic of `step`. -/
theorem no_coarser_stable_key {step : S → Tick S E W} {observe : S → A}
    {project : S → P} (stable : Stable step project)
    (visible : ∀ s t, project s = project t → observe s = observe t)
    {s t : S} (e : project s = project t) : key step observe s = key step observe t := by
  apply same_iff_key.mp
  intro n
  induction n generalizing s t with
  | zero => simp [viewAt, visible s t e]
  | succ n ih =>
    have h := stable s t e
    simp only [viewAt, visible s t e, label_of_map h, ih (saved_of_map h)]

/-- A pair that the canonical quotient separates has a finite, explicit
observation depth; this is a witness existential, not a search algorithm. -/
theorem finite_distinction {step : S → Tick S E W} {observe : S → A} {s t : S}
    (ne : key step observe s ≠ key step observe t) :
    ∃ n, viewAt step observe n s ≠ viewAt step observe n t := by
  classical
  by_cases h : ∃ n, viewAt step observe n s ≠ viewAt step observe n t
  · exact h
  · exact False.elim (ne (same_iff_key.mp (fun n => by
      by_cases eq : viewAt step observe n s = viewAt step observe n t
      · exact eq
      · exact False.elim (h ⟨n, eq⟩))))

/-- Any proposed further merge has an actual finite distinguishing view
and cannot preserve both the requested view and canonical tick semantics. -/
theorem rejected_merge {step : S → Tick S E W} {observe : S → A}
    {project : S → P} {s t : S} (e : project s = project t)
    (different : key step observe s ≠ key step observe t) :
    (∃ n, viewAt step observe n s ≠ viewAt step observe n t) ∧
    ¬ (Stable step project ∧ ∀ x y, project x = project y → observe x = observe y) := by
  exact ⟨finite_distinction different, fun h => different (no_coarser_stable_key h.1 h.2 e)⟩

def quotientTick (step : S → Tick S E W) (observe : S → A) :
    Quotient (viewSetoid step observe) → Tick (Quotient (viewSetoid step observe)) E W :=
  Quotient.lift (fun s => (step s).map (key step observe))
    (fun x y same => key_stable step observe x y (same_iff_key.mp same))

theorem quotient_all_cuts (step : S → Tick S E W) (observe : S → A) (fuel : Nat) (s : S) :
    run (quotientTick step observe) fuel (key step observe s) =
      (run step fuel s).map (key step observe) :=
  all_cuts_refine (step := step) (project := key step observe)
    (interp := quotientTick step observe) (fun _ => rfl) fuel s

#print axioms key_stable
#print axioms no_coarser_stable_key
#print axioms rejected_merge
#print axioms quotient_all_cuts
end SodsCoarsestProjection
