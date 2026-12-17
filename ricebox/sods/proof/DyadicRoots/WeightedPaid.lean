import DyadicRoots.PaidExecution

/-! # Returning arms with different paid lengths

One nominal transfer drives the choices. A shorter arm differs only by
an adjustment commuting with that transfer and invisible to the choice.
The adjustment is an endomap here; additive word-state translation is
one instance. Concrete arm certificates still describe *every* tick.
Only empty-effect, fully retired arms are summarized. The original
interpreter handles the remainder, including a possible terminal arm.
-/

namespace SodsWeightedPaid

open SodsPaidPrefix

universe u v w

variable {S : Type u} {E : Type v} {W : Type w}

def iterate (next : S → S) (s : S) : Nat → S
  | 0 => s
  | n+1 => next (iterate next s n)

structure Law (S : Type u) where
  transfer : S → S
  adjust : S → S
  chooseShort : S → Bool
  long : Nat
  gap : Nat
  positive : gap < long
  commutes : ∀ s, transfer (adjust s) = adjust (transfer s)
  choiceInvariant : ∀ s, chooseShort (adjust s) = chooseShort s

namespace Law

def orbit (law : Law S) (s : S) (n : Nat) : S :=
  iterate law.transfer s n

def shift (law : Law S) (k : Nat) (s : S) : S :=
  iterate law.adjust s k

def chosen (law : Law S) (s : S) : S :=
  if law.chooseShort s then law.adjust (law.transfer s) else law.transfer s

def length (law : Law S) (short : Bool) : Nat :=
  law.long - if short then law.gap else 0

def hits (law : Law S) (s : S) : Nat → Nat
  | 0 => 0
  | n+1 => law.hits s n + if law.chooseShort (law.orbit s n) then 1 else 0

def restored (law : Law S) (s : S) (n : Nat) : S :=
  law.shift (law.hits s n) (law.orbit s n)

theorem transfer_shift (law : Law S) (s : S) (k : Nat) :
    law.transfer (law.shift k s) = law.shift k (law.transfer s) := by
  induction k with
  | zero => rfl
  | succ k ih =>
    change law.transfer (law.adjust (law.shift k s)) = law.adjust (law.shift k (law.transfer s))
    rw [law.commutes, ih]

theorem choice_shift (law : Law S) (s : S) (k : Nat) :
    law.chooseShort (law.shift k s) = law.chooseShort s := by
  induction k with
  | zero => rfl
  | succ k ih =>
    change law.chooseShort (law.adjust (law.shift k s)) = law.chooseShort s
    rw [law.choiceInvariant, ih]

theorem chosen_iterate (law : Law S) (s : S) (n : Nat) :
    iterate law.chosen s n = law.restored s n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    change law.chosen (iterate law.chosen s n) = law.restored s (n+1)
    rw [ih]
    unfold chosen restored
    rw [law.choice_shift, law.transfer_shift, hits]
    cases law.chooseShort (law.orbit s n) <;> simp [orbit, shift, iterate]

theorem restored_next (law : Law S) (s : S) (n : Nat) :
    law.chosen (law.restored s n) = law.restored s (n+1) := by
  rw [← law.chosen_iterate s n, ← law.chosen_iterate s (n+1)]
  rfl

def paid (law : Law S) (s : S) (n : Nat) : Nat :=
  law.long * n - law.gap * law.hits s n

def paidSum (law : Law S) (s : S) : Nat → Nat
  | 0 => 0
  | n+1 => law.paidSum s n + law.length (law.chooseShort (law.orbit s n))

theorem hits_le (law : Law S) (s : S) (n : Nat) : law.hits s n ≤ n := by
  induction n with
  | zero => simp [hits]
  | succ n ih =>
    simp only [hits]
    split <;> omega

/-- The cost is the exact sum of the selected lengths, not a worst-case debit. -/
theorem paid_sum_eq (law : Law S) (s : S) (n : Nat) : law.paidSum s n = law.paid s n := by
  induction n with
  | zero => simp [paidSum, paid, hits]
  | succ n ih =>
    have lengthBound := Nat.le_of_lt law.positive
    have affordableSub : law.gap * law.hits s n ≤ law.long * n :=
      Nat.le_trans (Nat.mul_le_mul_left law.gap (law.hits_le s n))
        (Nat.mul_le_mul_right n lengthBound)
    rw [paidSum, ih]
    simp only [paid, length, hits, Nat.mul_succ]
    cases law.chooseShort (law.orbit s n) with
    | false =>
      simp only [Bool.false_eq_true, ↓reduceIte, Nat.sub_zero, Nat.add_zero]
      omega
    | true =>
      simp only [↓reduceIte, Nat.mul_succ]
      omega

theorem paid_next (law : Law S) (s : S) (n : Nat) :
    law.paid s (n+1) = law.paid s n + law.length (law.chooseShort (law.orbit s n)) := by
  rw [← law.paid_sum_eq s (n+1), ← law.paid_sum_eq s n]
  rfl

theorem paid_strict_step (law : Law S) (s : S) (n : Nat) : law.paid s n < law.paid s (n+1) := by
  rw [law.paid_next s n]
  have h := law.positive
  cases law.chooseShort (law.orbit s n) <;> simp [length] <;> omega

theorem paid_mono (law : Law S) (s : S) {i j : Nat} (earlier : i ≤ j) :
    law.paid s i ≤ law.paid s j := by
  induction j with
  | zero =>
    have eq : i = 0 := by omega
    simp [eq]
  | succ j ih =>
    by_cases before : i ≤ j
    · exact Nat.le_trans (ih before) (Nat.le_of_lt (law.paid_strict_step s j))
    · have eq : i = j+1 := by omega
      simp [eq]

theorem paid_strict (law : Law S) (s : S) (i j : Nat) (earlier : i < j) :
    law.paid s i < law.paid s j :=
  Nat.lt_of_lt_of_le (law.paid_strict_step s i) (law.paid_mono s (by omega))

end Law

/-- A witness for the actual normalized interpreter along the selected arm.
The guard, both arm bodies and the rejoin are accounted for by ordinary
ticks. A charged stop, missing retirement or effect invalidates this witness. -/
def Arm (step : S → Tick S E W) (entry joined : S) (len : Nat) : Prop :=
  ∃ path : Nat → S, path 0 = entry ∧ path len = joined ∧
    ∀ i, i < len → step (path i) = .next (path (i+1)) true []

def quietCut (s : S) (paid : Nat) : Cut S E W :=
  ⟨s, none, paid, paid, []⟩

private def quietTrace (path : Nat → S) : SodsOrderedCut.Trace S E :=
  ⟨path, fun _ => true, fun _ => []⟩

private theorem quiet_retired (t : SodsOrderedCut.Trace S E)
    (quiet : ∀ j, t.retires j = true) (start len : Nat) :
    SodsOrderedCut.retired t start len = len := by
  induction len generalizing start with
  | zero => rfl
  | succ len ih =>
    simp [SodsOrderedCut.retired, quiet, ih, Nat.add_comm 1 len]

private theorem quiet_effects (t : SodsOrderedCut.Trace S E)
    (quiet : ∀ j, t.emitted j = []) (start len : Nat) :
    SodsOrderedCut.effects t start len = [] := by
  induction len generalizing start with
  | zero => rfl
  | succ len ih =>
    simp [SodsOrderedCut.effects, quiet, ih]

theorem arm_run {step : S → Tick S E W} {entry joined : S} {len : Nat}
    (witness : Arm step entry joined len) :
    run step len entry = quietCut joined len := by
  obtain ⟨path, start, ending, exactTick⟩ := witness
  let trace : SodsOrderedCut.Trace S E := quietTrace path
  have runTrace := SodsOrderedCut.run_quiet (t := trace) (hit := fun i => len ≤ i)
    (fun i below => exactTick i (by omega)) 0 len (fun i _ funded => by omega)
  have spent := quiet_retired trace (fun _ => rfl) 0 len
  have silent := quiet_effects trace (fun _ => rfl) 0 len
  rw [SodsOrderedCut.summarized, spent, silent] at runTrace
  simpa [quietCut, quietTrace, trace, start, ending] using runTrace

structure Certificate (law : Law S) (step : S → Tick S E W) where
  quiet : S → Prop
  quiet_adjust : ∀ s, quiet s → quiet (law.adjust s)
  selected_arm : ∀ s, quiet s →
    Arm step s (law.chosen s) (law.length (law.chooseShort s))

namespace Certificate

theorem quiet_shift {law : Law S} {step : S → Tick S E W}
    (cert : Certificate law step) (s : S) (h : cert.quiet s) (k : Nat) :
    cert.quiet (law.shift k s) := by
  induction k with
  | zero => exact h
  | succ k ih => exact cert.quiet_adjust (law.shift k s) ih

/-- Recover all completed arms on the actual interpreter, not on a separate
machine. Full states, ordered effects, retirement and debit all match. -/
theorem run_complete {law : Law S} {step : S → Tick S E W}
    (cert : Certificate law step) (s : S) (n : Nat)
    (quiet : ∀ j, j < n → cert.quiet (law.orbit s j)) :
    run step (law.paid s n) s = quietCut (law.restored s n) (law.paid s n) := by
  induction n with
  | zero => simp [Law.paid, Law.hits, Law.restored, Law.orbit, Law.shift, iterate,
                  run, Cut.empty, quietCut]
  | succ n ih =>
    let cost := law.length (law.chooseShort (law.orbit s n))
    have pre := ih (fun j within => quiet j (by omega))
    have allowed : cert.quiet (law.restored s n) :=
      cert.quiet_shift _ (quiet n (by omega)) _
    have pick : law.chooseShort (law.restored s n) = law.chooseShort (law.orbit s n) :=
      law.choice_shift _ _
    have arm := arm_run (cert.selected_arm (law.restored s n) allowed)
    rw [pick, law.restored_next] at arm
    change run step cost (law.restored s n) = quietCut (law.restored s (n+1)) cost at arm
    change run step (law.paid s (n+1)) s = quietCut (law.restored s (n+1)) (law.paid s (n+1))
    rw [law.paid_next]
    change run step (law.paid s n + cost) s = quietCut (law.restored s (n+1)) (law.paid s n + cost)
    rw [restart_at_paid_cut, pre]
    simp [continuation, quietCut, Cut.before, arm]

end Certificate

/-- Count and restore through certified queries. Defining the specification
by iteration does not grant an efficient implementation of these oracles.
Only queries inside the checked horizon are required to match it. -/
structure Queries (law : Law S) (s : S) (horizon : Nat) where
  count : Nat → Nat
  nominal : Nat → S
  correctState : Nat → S → S
  count_exact : ∀ n, n ≤ horizon → count n = law.hits s n
  nominal_exact : ∀ n, n ≤ horizon → nominal n = law.orbit s n
  correct_exact : ∀ k t, correctState k t = law.shift k t

namespace Queries

variable {law : Law S} {s : S} {horizon : Nat}

def cost (q : Queries law s horizon) (n : Nat) : Nat :=
  law.long*n - law.gap*q.count n

def recover (q : Queries law s horizon) (n : Nat) : Cut S E W :=
  quietCut (q.correctState (q.count n) (q.nominal n)) (q.cost n)

theorem cost_eq (q : Queries law s horizon) {n : Nat} (within : n ≤ horizon) :
    q.cost n = law.paid s n := by simp [cost, Law.paid, q.count_exact n within]

theorem cost_zero (q : Queries law s horizon) : q.cost 0 = 0 := by
  rw [q.cost_eq (Nat.zero_le _)]
  simp [Law.paid, Law.hits]

theorem recover_eq (q : Queries law s horizon) {n : Nat} (within : n ≤ horizon) :
    (q.recover n : Cut S E W) = quietCut (law.restored s n) (law.paid s n) := by
  simp [recover, q.cost_eq within, q.count_exact n within, q.nominal_exact n within,
    q.correct_exact, Law.restored]

/-- The sentinel prevents a count lookup outside the certificate. No global
monotonicity assumption on the implementation of the query is needed. -/
theorem affordable_eq (q : Queries law s horizon) (fuel : Nat) :
    SodsOrderedCut.affordable q.cost horizon fuel =
    SodsOrderedCut.affordable (law.paid s) horizon fuel := by
  unfold SodsOrderedCut.affordable
  have same : (fun n => decide (n ≤ horizon ∧ q.cost n ≤ fuel)) =
      (fun n => decide (n ≤ horizon ∧ law.paid s n ≤ fuel)) := by
    funext n
    by_cases inside : n ≤ horizon
    · rw [q.cost_eq inside]
    · simp [inside]
  rw [same]

theorem rank_exact (q : Queries law s horizon) (fuel : Nat) :
    let k := SodsOrderedCut.affordable q.cost horizon fuel
    k ≤ horizon ∧ law.paid s k ≤ fuel ∧
      ∀ n, n ≤ horizon → law.paid s n ≤ fuel → n ≤ k := by
  rw [q.affordable_eq fuel]
  have zero : law.paid s 0 = 0 := by simp [Law.paid, Law.hits]
  have bounds := SodsOrderedCut.affordable_brackets zero horizon fuel
  exact ⟨bounds.1, bounds.2.1, fun n within funded =>
    SodsOrderedCut.affordable_is_maximum zero (law.paid_strict s) horizon fuel n within funded⟩

theorem remainder_fits (q : Queries law s horizon) (fuel : Nat)
    (notHorizon : SodsOrderedCut.affordable q.cost horizon fuel < horizon) :
    let k := SodsOrderedCut.affordable q.cost horizon fuel
    fuel - law.paid s k < law.length (law.chooseShort (law.restored s k)) := by
  let k := SodsOrderedCut.affordable q.cost horizon fuel
  change fuel-law.paid s k < law.length (law.chooseShort (law.restored s k))
  have inside : k < horizon := notHorizon
  have bound := SodsOrderedCut.finishBlocks_bounded_remainder q.cost_zero horizon fuel inside
  change fuel-q.cost k < q.cost (k+1)-q.cost k at bound
  rw [q.cost_eq (Nat.le_of_lt inside), q.cost_eq (by omega : k+1 ≤ horizon), law.paid_next] at bound
  unfold Law.restored
  rw [law.choice_shift]
  omega

def execute (step : S → Tick S E W) (q : Queries law s horizon) (fuel : Nat) : Cut S E W :=
  SodsOrderedCut.finishBlocks step q.cost q.recover horizon fuel

/-- Weighted selection and exact restoration instantiate the existing paid
cut. The residual uses the original interpreter and therefore preserves
the actual paid/unpaid stop, retirement, effects, and final state. -/
theorem execute_exact {step : S → Tick S E W}
    (cert : Certificate law step) (q : Queries law s horizon)
    (quiet : ∀ j, j < horizon → cert.quiet (law.orbit s j)) (fuel : Nat) :
    execute step q fuel = run step fuel s := by
  apply SodsOrderedCut.finishBlocks_exact q.cost_zero q.recover horizon fuel s
  intro n within _
  rw [q.recover_eq within, q.cost_eq within]
  exact (cert.run_complete s n (fun j before => quiet j (Nat.lt_of_lt_of_le before within))).symm

/-- A separately certified first departure may shorten the quiet horizon.
The departure itself is not speculatively charged or made quiet. -/
theorem execute_at_departure {step : S → Tick S E W}
    (cert : Certificate law step) (bound : Nat) {departure : Option Nat}
    (first : SodsOrderedCut.First (fun i => ¬ cert.quiet (law.orbit s i)) bound departure)
    (q : Queries law s (departure.getD bound)) (fuel : Nat) :
    execute step q fuel = run step fuel s := by
  apply execute_exact cert q _ fuel
  intro i within
  apply Classical.byContradiction
  cases departure with
  | none => exact first i within
  | some _ => exact first.2.2 i within

end Queries

/-! ## Two returning arms and a funded stop

The first arm pays two ticks and the second pays one. Only the short
arm increases the sum. The returned boundary charges are 0, 2, 3.
At budget 1 the original interpreter is inside the long arm. At budget
3 the terminal tick is not funded; budget 4 reports its actual effect.
-/

private structure ExampleState where
  round : Nat
  total : Nat
  inside : Bool
  deriving DecidableEq

private def exampleLaw : Law ExampleState where
  transfer s := ⟨s.round+1, s.total, false⟩
  adjust s := {s with total := s.total+1}
  chooseShort s := s.round % 2 == 1
  long := 2
  gap := 1
  positive := by decide
  commutes _ := rfl
  choiceInvariant _ := rfl

private def exampleStep (s : ExampleState) : Tick ExampleState Nat Unit :=
  if 2 ≤ s.round then .stopped s () true true [s.total]
  else if s.inside || exampleLaw.chooseShort s then .next (exampleLaw.chosen s) true []
  else .next {s with inside := true} true []

private def exampleCert : Certificate exampleLaw exampleStep where
  quiet s := s.round < 2 ∧ s.inside = false
  quiet_adjust _ h := h
  selected_arm s quiet := by
    have active : ¬ 2 ≤ s.round := by have h := quiet.1; omega
    have fresh := quiet.2
    by_cases short : exampleLaw.chooseShort s = true
    · have len : exampleLaw.length (exampleLaw.chooseShort s) = 1 := by
        rw [short]
        rfl
      rw [len]
      let path := fun j : Nat => if j = 0 then s else exampleLaw.chosen s
      refine ⟨path, by simp [path], by simp [path], ?_⟩
      intro j inside
      have zero : j = 0 := by omega
      subst j
      simp [path, exampleStep, active, short]
    · have long : exampleLaw.chooseShort s = false := Bool.eq_false_iff.mpr short
      have len : exampleLaw.length (exampleLaw.chooseShort s) = 2 := by
        rw [long]
        rfl
      rw [len]
      let middle : ExampleState := {s with inside := true}
      let path := fun j : Nat => if j=0 then s else if j=1 then middle else exampleLaw.chosen s
      refine ⟨path, by simp [path], by simp [path], ?_⟩
      intro j inside
      have position : j=0 ∨ j=1 := by omega
      cases position with
      | inl zero =>
        subst j
        simp [path, middle, exampleStep, active, long, fresh]
      | inr one =>
        subst j
        have same : exampleLaw.chosen middle = exampleLaw.chosen s := rfl
        simp [path, middle, exampleStep, active, same]

private def exampleEntry : ExampleState := ⟨0, 0, false⟩

private def exampleQueries : Queries exampleLaw exampleEntry 2 where
  count n := n / 2
  nominal n := ⟨n, 0, false⟩
  correctState k s := {s with total := s.total+k}
  count_exact n bound := by
    have small : n=0 ∨ n=1 ∨ n=2 := by omega
    rcases small with eq | eq | eq <;> subst n <;> rfl
  nominal_exact n bound := by
    have small : n=0 ∨ n=1 ∨ n=2 := by omega
    rcases small with eq | eq | eq <;> subst n <;> rfl
  correct_exact k s := by
    induction k with
    | zero => rfl
    | succ k ih =>
      change _ = exampleLaw.adjust (exampleLaw.shift k s)
      rw [← ih]
      rfl

private theorem exampleFirst :
    SodsOrderedCut.First (fun i => ¬ exampleCert.quiet (exampleLaw.orbit exampleEntry i)) 3 (some 2) := by
  refine ⟨by decide, ?_, ?_⟩
  · simp [exampleCert, exampleLaw, exampleEntry, Law.orbit, iterate]
  · intro j earlier
    have rank : j=0 ∨ j=1 := by omega
    rcases rank with eq | eq <;> subst j <;>
      simp [exampleCert, exampleLaw, exampleEntry, Law.orbit, iterate]

private theorem exampleExact (fuel : Nat) :
    Queries.execute exampleStep exampleQueries fuel = run exampleStep fuel exampleEntry :=
  Queries.execute_at_departure exampleCert 3 exampleFirst exampleQueries fuel

#guard SodsOrderedCut.affordable exampleQueries.cost 2 1 == 0
#guard SodsOrderedCut.affordable exampleQueries.cost 2 2 == 1
#guard SodsOrderedCut.affordable exampleQueries.cost 2 3 == 2

example : (Queries.execute exampleStep exampleQueries 1).state.inside = true := by
  rw [exampleExact]
  decide

example :
    (Queries.execute exampleStep exampleQueries 3).stop = none ∧
    (Queries.execute exampleStep exampleQueries 3).paid = 3 ∧
    (Queries.execute exampleStep exampleQueries 3).effects = [] := by
  rw [exampleExact]
  decide

example :
    (Queries.execute exampleStep exampleQueries 4).stop = some () ∧
    (Queries.execute exampleStep exampleQueries 4).paid = 4 ∧
    (Queries.execute exampleStep exampleQueries 4).effects = [1] := by
  rw [exampleExact]
  decide

#print axioms Law.chosen_iterate
#print axioms Law.paid_sum_eq
#print axioms arm_run
#print axioms Certificate.run_complete
#print axioms Queries.rank_exact
#print axioms Queries.remainder_fits
#print axioms Queries.execute_exact
#print axioms Queries.execute_at_departure

end SodsWeightedPaid
