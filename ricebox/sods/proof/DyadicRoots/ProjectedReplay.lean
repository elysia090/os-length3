import DyadicRoots.WeightedPaid

/-!
# Exact bounded replay from a register projection

A completed returning arm determines the next head's registers and paid
length. It need not determine the same flags as the other returning arm.
The first unsummarized arm is replayed on the canonical interpreter, with
the reconstructed head registers and the original preserved context.
No incoming arithmetic flag may be read before an establishing write
on that arm. After each arithmetic flag is written, both canonical runs
have the same full state. An already paid terminal edge may be the last
step of this retained arm; it need not be a return.
-/

namespace SodsProjectedReplay

open SodsPaidPrefix
open SodsWeightedPaid (Law Queries Arm arm_run quietCut)

universe u v w p l c b

variable {S : Type u} {E : Type v} {W : Type w}
variable {P : Type p} {Location : Type l} {Context : Type c} {Bit : Type b}

/-- The lifted register write leaves control, immutable nonarithmetic
context, and the old arithmetic flags alone. The old flags are *not*
part of the arithmetic loop summary. Arbitrary interior entries use the
concrete interpreter until a head is reached. Context contains only
preserved fields; a fixed status bit normalized by an instruction is
either already canonical at admission or must be tracked as a replayed
bit, not assumed unchanged for arbitrary raw inputs. -/
structure View (S : Type u) (P : Type p) (Location : Type l) (Context : Type c) (Bit : Type b) where
  registers : S → P
  location : S → Location
  context : S → Context
  arithmetic : S → Bit → Bool
  replace : S → P → S
  registers_replace : ∀ s r, registers (replace s r) = r
  location_replace : ∀ s r, location (replace s r) = location s
  context_replace : ∀ s r, context (replace s r) = context s
  arithmetic_replace : ∀ s r i, arithmetic (replace s r) i = arithmetic s i
  exact_state : ∀ {s t}, registers s = registers t → location s = location t →
    context s = context t → (∀ i, arithmetic s i = arithmetic t i) → s = t

variable {view : View S P Location Context Bit}

def View.sameCore (view : View S P Location Context Bit) (s t : S) : Prop :=
  view.registers s = view.registers t ∧ view.location s = view.location t ∧
    view.context s = view.context t

theorem View.replace_self (view : View S P Location Context Bit) (s : S) :
    view.replace s (view.registers s) = s :=
  view.exact_state (view.registers_replace _ _) (view.location_replace _ _)
    (view.context_replace _ _) (view.arithmetic_replace _ _)

def WrittenBefore (writes : Nat → Bit → Prop) (j : Nat) (i : Bit) : Prop :=
  ∃ k, k < j ∧ writes k i

/-- A certificate of one selected arm of the canonical machine. It compares
two executions of the *same* selected arm, not the flags of distinct arms.
Its local law only needs agreement on flags actually read by that tick.
Nonwritten bits retain their individual values until a writer establishes
agreement. A real departure is represented by its actual next PC.

The path and masks are witnesses. The implementation of replay is still
SodsPaidPrefix.run; no symbolic step is used to publish a flag or a PC. -/
structure Replay (view : View S P Location Context Bit) (step : S → Tick S E W)
    (entry : S) (length : Nat) where
  path : Nat → S
  start : path 0 = entry
  reads : Nat → Bit → Prop
  writes : Nat → Bit → Prop
  initialized : ∀ j, j < length → ∀ i, reads j i → WrittenBefore writes j i
  kills : ∀ i, WrittenBefore writes length i
  refTick : ∀ j, j < length → step (path j) = .next (path (j+1)) true []
  preservesContext : ∀ j, j < length → view.context (path (j+1)) = view.context (path j)
  next : ∀ j, j < length → ∀ shadow,
    view.sameCore (path j) shadow →
    (∀ i, reads j i → view.arithmetic (path j) i = view.arithmetic shadow i) →
    ∃ dest, step shadow = .next dest true [] ∧ view.sameCore (path (j+1)) dest ∧
      ∀ i, (writes j i → view.arithmetic (path (j+1)) i = view.arithmetic dest i) ∧
        (¬ writes j i → view.arithmetic (path (j+1)) i = view.arithmetic (path j) i ∧
          view.arithmetic dest i = view.arithmetic shadow i)

namespace Replay

variable {step : S → Tick S E W} {entry : S} {length : Nat}

theorem context_before (cert : Replay view step entry length) {j : Nat} (inside : j ≤ length) :
    view.context (cert.path j) = view.context entry := by
  induction j with
  | zero => rw [cert.start]
  | succ j ih =>
    exact (cert.preservesContext j (by omega)).trans (ih (by omega))

theorem reference (cert : Replay view step entry length) :
    run step length entry = quietCut (cert.path length) length :=
  arm_run ⟨cert.path,cert.start,rfl,cert.refTick⟩

/-- Agreement grows exactly at writes. Reads before an establishing
write are excluded by the certificate, not guessed from the entry flags. -/
theorem replay_prefix (cert : Replay view step entry length) {shadow : S}
    (same : view.sameCore entry shadow) {j : Nat} (inside : j ≤ length) :
    ∃ actual, run step j shadow = quietCut actual j ∧
      view.sameCore (cert.path j) actual ∧
      ∀ i, WrittenBefore cert.writes j i →
        view.arithmetic (cert.path j) i = view.arithmetic actual i := by
  classical
  induction j with
  | zero =>
    refine ⟨shadow,rfl,?_,?_⟩
    · simpa only [cert.start] using same
    · intro i written
      obtain ⟨k,before,_⟩ := written
      exact False.elim (Nat.not_lt_zero k before)
  | succ j ih =>
    obtain ⟨current,prior,core,agrees⟩ := ih (by omega)
    have stepInside : j < length := by omega
    obtain ⟨dest,concrete,newCore,bit⟩ :=
      cert.next j stepInside current core (fun i read =>
        agrees i (cert.initialized j stepInside i read))
    refine ⟨dest,?_,newCore,?_⟩
    · change run step (j+1) shadow = quietCut dest (j+1)
      rw [restart_at_paid_cut, prior]
      simp [continuation, quietCut, run, concrete, Cut.empty, Cut.before]
    · intro i written
      by_cases fresh : cert.writes j i
      · exact (bit i).1 fresh
      · obtain ⟨k,before,write⟩ := written
        have earlier : k < j := by
          by_cases equal : k = j
          · subst k
            exact False.elim (fresh write)
          · omega
        have unchanged := (bit i).2 fresh
        exact unchanged.1.trans ((agrees i ⟨k,earlier,write⟩).trans unchanged.2.symm)

/-- At the end of the retained arm every arithmetic bit is equal; all
other fields already agree. Both runs charged and retired its actual length. -/
theorem sealed (cert : Replay view step entry length) {shadow : S}
    (same : view.sameCore entry shadow) :
    run step length shadow = run step length entry := by
  obtain ⟨actual,trace,core,agrees⟩ := cert.replay_prefix same (Nat.le_refl length)
  have equal := view.exact_state core.1 core.2.1 core.2.2 (fun i => agrees i (cert.kills i))
  rw [trace, cert.reference, equal]

theorem sealed_context (cert : Replay view step entry length) {shadow : S}
    (same : view.sameCore entry shadow) :
    view.context (run step length shadow).state = view.context entry := by
  rw [cert.sealed same, cert.reference]
  exact cert.context_before (Nat.le_refl length)

/-- Once the retained arm is fully paid, any remaining prefix uses the
same full state and the same canonical interpreter. This theorem includes
a possible genuine stop/effect in the suffix without pretending it quiet. -/
theorem after_prefix (cert : Replay view step entry length) {shadow : S}
    (same : view.sameCore entry shadow) {fuel : Nat} (funded : length ≤ fuel) :
    run step fuel shadow = run step fuel entry := by
  have split : length+(fuel-length) = fuel := Nat.add_sub_of_le funded
  simpa only [split] using (show
    run step (length+(fuel-length)) shadow = run step (length+(fuel-length)) entry from by
      rw [restart_at_paid_cut, restart_at_paid_cut, cert.sealed same])

end Replay


/-! ## Exact summaries on loop heads

The algebra is instantiated on register tuples, not on whole states.
The intermediate states, control and retirement are still actual ticks.
Consequently an arbitrary mid-arm entry must establish a head by
concrete execution before any of these theorems apply.
-/

structure HeadCertificate (view : View S P Location Context Bit)
    (head : Location) (law : Law P) (step : S → Tick S E W) where
  quiet : P → Prop
  quiet_adjust : ∀ r, quiet r → quiet (law.adjust r)
  selected : ∀ s, view.location s = head → quiet (view.registers s) →
    ∃ dest, Arm step s dest (law.length (law.chooseShort (view.registers s))) ∧
      view.registers dest = law.chosen (view.registers s) ∧
      view.location dest = head ∧ view.context dest = view.context s

namespace HeadCertificate

variable {step : S → Tick S E W} {law : Law P} {head : Location}

theorem quiet_shift (cert : HeadCertificate view head law step)
    {r : P} (base : cert.quiet r) (k : Nat) : cert.quiet (law.shift k r) := by
  induction k with
  | zero => exact base
  | succ k ih => exact cert.quiet_adjust (law.shift k r) ih

/-- The actual interpreter pays, retires, and returns exactly as specified
in the register projection. No value of the resulting flags is inferred. -/
theorem completed (cert : HeadCertificate view head law step)
    {s : S} (atHead : view.location s = head) (n : Nat)
    (quiet : ∀ j, j < n → cert.quiet (law.orbit (view.registers s) j)) :
    let base := view.registers s
    ∃ actual, run step (law.paid base n) s = quietCut actual (law.paid base n) ∧
      view.registers actual = law.restored base n ∧
      view.location actual = head ∧ view.context actual = view.context s := by
  dsimp only
  induction n with
  | zero =>
    exact ⟨s,rfl,rfl,atHead,rfl⟩
  | succ n ih =>
    let base := view.registers s
    obtain ⟨current,trace,reg,whereNow,context⟩ := ih (fun j before => quiet j (by omega))
    have allowed : cert.quiet (view.registers current) := by
      rw [reg]
      exact cert.quiet_shift (quiet n (Nat.lt_succ_self _)) (law.hits base n)
    obtain ⟨dest,selected,dReg,dLocation,dContext⟩ := cert.selected current whereNow allowed
    have choice : law.chooseShort (view.registers current) = law.chooseShort (law.orbit base n) := by
      rw [reg]
      exact law.choice_shift _ _
    have paidArm := arm_run selected
    rw [choice] at paidArm
    dsimp only [base] at paidArm
    refine ⟨dest,?_,?_,dLocation,dContext.trans context⟩
    · rw [law.paid_next, restart_at_paid_cut, trace]
      simp [continuation, quietCut, paidArm, Cut.before]
    · rw [dReg, reg, law.restored_next]

end HeadCertificate

variable {step : S → Tick S E W} {law : Law P} {head : Location} {s : S} {horizon : Nat}

/-- One summary and a call to the original interpreter. The effect list
of the skipped prefix is the empty list supplied by Queries.recover.
A retained arm is not replaced by a projected or parallel evaluator. -/
def jumpAndReplay (view : View S P Location Context Bit) (step : S → Tick S E W)
    (s : S) (q : Queries law (view.registers s) horizon) (skip target : Nat) : Cut S E W :=
  let saved : Cut P E W := q.recover skip
  (run step (target-saved.paid) (view.replace s saved.state)).before
    saved.effects saved.paid saved.retired

/-- No skip is possible before any arm can be retained. Preserve live
entry flags and use the original machine even on a zero-sized grant. -/
theorem no_skip_exact (view : View S P Location Context Bit) (step : S → Tick S E W)
    (s : S) (q : Queries law (view.registers s) horizon) (target : Nat) :
    jumpAndReplay view step s q 0 target = run step target s := by
  unfold jumpAndReplay
  rw [q.recover_eq (Nat.zero_le horizon)]
  change (run step target (view.replace s (view.registers s))).before [] 0 0 = run step target s
  rw [view.replace_self]
  cases run step target s
  simp [Cut.before]

/-- If an arm was skipped, the retained, selected arm must be fully
funded. Its reference starts from the true head state after the paid
prefix. Its replay starts from the same register projection with the
original context and old arithmetic flags. They agree after that arm;
the exact budget, state, stop, retirement and effects then follow from
canonical prefix composition. The retained arm may finish outside head. -/
theorem jump_exact (cert : HeadCertificate view head law step)
    (atHead : view.location s = head) (q : Queries law (view.registers s) horizon)
    {skip target : Nat} (inside : skip ≤ horizon)
    (quiet : ∀ j, j < skip → cert.quiet (law.orbit (view.registers s) j))
    (replay : ∀ actual, view.location actual = head → view.context actual = view.context s →
      view.registers actual = law.restored (view.registers s) skip →
      Replay view step actual (law.length (law.chooseShort (view.registers actual))))
    (funded : law.paid (view.registers s) (skip+1) ≤ target) :
    jumpAndReplay view step s q skip target = run step target s := by
  let base := view.registers s
  let paid := law.paid base skip
  obtain ⟨actual,truePrefix,sameRegs,headHere,ctx⟩ := cert.completed atHead skip quiet
  let shadow := view.replace s (law.restored base skip)
  have same : view.sameCore actual shadow := by
    exact ⟨sameRegs.trans (view.registers_replace _ _).symm,
      headHere.trans (atHead.symm.trans (view.location_replace _ _).symm),
      ctx.trans (view.context_replace _ _).symm⟩
  have cost := law.paid_next base skip
  have choose : law.chooseShort (view.registers actual) = law.chooseShort (law.orbit base skip) := by
    rw [sameRegs]
    exact law.choice_shift _ _
  have enough : law.length (law.chooseShort (view.registers actual)) ≤ target-paid := by
    rw [choose]
    change law.paid base (skip+1) ≤ target at funded
    dsimp only [paid]
    omega
  have tailEq := (replay actual headHere ctx sameRegs).after_prefix same enough
  have used : paid ≤ target := by
    exact Nat.le_trans (law.paid_mono base (Nat.le_succ _)) funded
  have split : paid+(target-paid) = target := Nat.add_sub_of_le used
  have whole := restart_at_paid_cut step paid (target-paid) s
  rw [split,truePrefix] at whole
  unfold jumpAndReplay
  rw [q.recover_eq inside]
  change (run step (target-paid) shadow).before [] paid paid = run step target s
  rw [whole]
  change (run step (target-paid) shadow).before [] paid paid =
    (run step (target-paid) actual).before [] paid paid
  rw [tailEq]


/-! ## What exactly bounds the residual?

For a returning budget the inverse must be maximal even at the funded
horizon. A truncated certificate alone does not suffice. The arithmetic
sentinel follows from the positive minimum arm length. For a terminal
arm selected inside the funded window, retain that actual arm and stop
the batched prefix after its paid terminal instruction.
-/

private theorem arm_length_upper (law : Law P) (short : Bool) :
    law.length short ≤ law.long := Nat.sub_le _ _

theorem minimum_paid (law : Law P) (base : P) (n : Nat) :
    (law.long-law.gap)*n ≤ law.paid base n := by
  have loss := Nat.mul_le_mul_left law.gap (law.hits_le base n)
  rw [Nat.mul_sub_right_distrib]
  unfold Law.paid
  omega

theorem funded_horizon_sentinel (law : Law P) (base : P) (fuel : Nat) :
    fuel < law.paid base (fuel/(law.long-law.gap)+1) := by
  have positive : 0 < law.long-law.gap := by have h := law.positive; omega
  have gt := (Nat.div_lt_iff_lt_mul positive).1
    (Nat.lt_succ_self (fuel/(law.long-law.gap)))
  rw [Nat.mul_comm] at gt
  exact Nat.lt_of_lt_of_le gt (minimum_paid law base _)

theorem selected_rank_next_unfunded (q : Queries law (view.registers s) horizon) (fuel : Nat)
    (sentinel : fuel < law.paid (view.registers s) (horizon+1)) :
    let n := SodsOrderedCut.affordable q.cost horizon fuel
    n ≤ horizon ∧ law.paid (view.registers s) n ≤ fuel ∧
      fuel < law.paid (view.registers s) (n+1) := by
  rw [q.affordable_eq fuel]
  have initial : law.paid (view.registers s) 0 = 0 := rfl
  have bounds := SodsOrderedCut.affordable_brackets initial horizon fuel
  refine ⟨bounds.1,bounds.2.1,?_⟩
  cases bounds.2.2 with
  | inl reached => rwa [reached]
  | inr before => exact before

/-- A nonempty returning grant keeps one fully funded arm followed by
strictly less than another arm. If even the first complete arm is
unfunded, there is no skip, and the entire budget is shorter than one
long arm. -/
theorem returning_bounds (law : Law P) (base : P) {complete fuel : Nat}
    (funded : law.paid base complete ≤ fuel)
    (nextUnfunded : fuel < law.paid base (complete+1)) :
    let skip := complete-1
    let tail := fuel-law.paid base skip
    law.paid base skip ≤ fuel ∧ tail < 2*law.long ∧
      (complete = 0 → tail < law.long) ∧
      (0 < complete → law.paid base (skip+1) ≤ fuel ∧
        tail-law.length (law.chooseShort (law.orbit base skip)) <
          law.length (law.chooseShort (law.orbit base complete))) := by
  dsimp only
  have seed := law.paid_mono base (Nat.sub_le complete 1)
  have upcoming := law.paid_next base complete
  have upcomingUpper := arm_length_upper law (law.chooseShort (law.orbit base complete))
  by_cases empty : complete = 0
  · subst complete
    have initial : law.paid base 0 = 0 := rfl
    change fuel < law.paid base (0+1) at nextUnfunded
    have short : fuel < law.long := by omega
    simp [initial, short]
    omega
  · have count : complete-1+1 = complete := by omega
    have kept := law.paid_next base (complete-1)
    rw [count] at kept
    have keptUpper := arm_length_upper law (law.chooseShort (law.orbit base (complete-1)))
    have canSkip : law.paid base (complete-1) ≤ fuel := by omega
    refine ⟨canSkip,by omega,?_ ,?_⟩
    · intro impossible
      exact False.elim (empty impossible)
    · intro _
      exact ⟨count.symm ▸ funded,by omega⟩

theorem terminal_bounds (law : Law P) (base : P) {complete departed fuel : Nat}
    (hit : departed < complete) (funded : law.paid base complete ≤ fuel) :
    let target := law.paid base (departed+1)
    target ≤ fuel ∧ target-law.paid base departed =
      law.length (law.chooseShort (law.orbit base departed)) ∧
      target-law.paid base departed ≤ law.long := by
  have arm := law.paid_next base departed
  have fit := law.paid_mono base (Nat.succ_le_of_lt hit)
  change law.paid base (departed+1) ≤ law.paid base complete at fit
  have size := arm_length_upper law (law.chooseShort (law.orbit base departed))
  dsimp only
  omega

/-- Return without a departure inside the funded complete arms. The proof
of a bounded suffix explicitly uses the first unaffordable rank, not
just existence of a certificate through the selected rank. -/
theorem returning_exact (cert : HeadCertificate view head law step)
    (atHead : view.location s = head) (q : Queries law (view.registers s) horizon)
    {complete fuel : Nat} (chosen : complete = SodsOrderedCut.affordable q.cost horizon fuel)
    (sentinel : fuel < law.paid (view.registers s) (horizon+1))
    (quiet : ∀ j, j < complete-1 → cert.quiet (law.orbit (view.registers s) j))
    (replay : 0 < complete-1 → ∀ actual, view.location actual = head →
      view.context actual = view.context s →
      view.registers actual = law.restored (view.registers s) (complete-1) →
      Replay view step actual (law.length (law.chooseShort (view.registers actual)))) :
    jumpAndReplay view step s q (complete-1) fuel = run step fuel s ∧
      fuel-law.paid (view.registers s) (complete-1) < 2*law.long := by
  have selected := selected_rank_next_unfunded q fuel sentinel
  rw [← chosen] at selected
  have costs := returning_bounds law (view.registers s) selected.2.1 selected.2.2
  refine ⟨?_,costs.2.1⟩
  by_cases none : complete-1 = 0
  · rw [none]
    exact no_skip_exact view step s q fuel
  · have positive : 0 < complete-1 := by omega
    exact jump_exact cert atHead q (by omega : complete-1 ≤ horizon)
      quiet (replay positive) (costs.2.2.2 (by omega)).1

/-- A funded first departing arm can be the one retained for flag replay.
The canonical terminal tick is executed, with its real successor and
without requiring that it return to the head. -/
theorem terminal_exact (cert : HeadCertificate view head law step)
    (atHead : view.location s = head) (q : Queries law (view.registers s) horizon)
    {complete departed fuel : Nat} (chosen : complete = SodsOrderedCut.affordable q.cost horizon fuel)
    (first : SodsOrderedCut.First (fun k => ¬ cert.quiet (law.orbit (view.registers s) k))
      complete (some departed))
    (replay : 0 < departed → ∀ actual, view.location actual = head →
      view.context actual = view.context s →
      view.registers actual = law.restored (view.registers s) departed →
      Replay view step actual (law.length (law.chooseShort (view.registers actual)))) :
    let target := law.paid (view.registers s) (departed+1)
    jumpAndReplay view step s q departed target = run step target s ∧ target ≤ fuel ∧
      target-law.paid (view.registers s) departed ≤ law.long := by
  dsimp only
  have funded := q.rank_exact fuel
  rw [← chosen] at funded
  have cost := terminal_bounds law (view.registers s) first.1 funded.2.1
  refine ⟨?_,cost.1,cost.2.2⟩
  by_cases initial : departed = 0
  · subst departed
    apply no_skip_exact
  · have early : departed ≤ horizon := Nat.le_trans (Nat.le_of_lt first.1) funded.1
    have quiet j before : cert.quiet (law.orbit (view.registers s) j) :=
      Classical.byContradiction (fun bad => first.2.2 j before bad)
    exact jump_exact cert atHead q early quiet (replay (by omega)) (Nat.le_refl _)


/-! ## A worked retained terminal arm

The first arm pays three ordinary ticks and returns with carry clear.
The second arm pays two, increments the short-arm total, and departs
with carry set. The latch actually reads that carry. Starting from a
shadow with the correct registers but the old carry is sound because
the selected arm explicitly establishes carry before the latch reads it.
At budget five, the terminal arm is fully paid and no following output
tick has executed. The preserved nonarithmetic marker stays unchanged.
-/

private inductive DemoPC
  | head | extra | latch | outside
  deriving DecidableEq

private structure DemoRegisters where
  round : Nat
  total : Nat
  deriving DecidableEq

private structure DemoState where
  registers : DemoRegisters
  pc : DemoPC
  marker : Nat
  carry : Bool
  deriving DecidableEq

private def demoView : View DemoState DemoRegisters DemoPC Nat Unit where
  registers := DemoState.registers
  location := DemoState.pc
  context := DemoState.marker
  arithmetic := fun s _ => s.carry
  replace s r := {s with registers := r}
  registers_replace _ _ := rfl
  location_replace _ _ := rfl
  context_replace _ _ := rfl
  arithmetic_replace _ _ _ := rfl
  exact_state := by
    intro s t regs pc marker flag
    have carry := flag ()
    cases s
    cases t
    simp_all

private def demoLaw : Law DemoRegisters where
  transfer r := ⟨r.round+1,r.total⟩
  adjust r := {r with total := r.total+1}
  chooseShort r := r.round % 2 == 1
  long := 3
  gap := 1
  positive := by decide
  commutes _ := rfl
  choiceInvariant _ := rfl

private def demoShort (s : DemoState) : DemoState :=
  {s with registers := demoLaw.adjust s.registers, pc := .latch, carry := true}

private def demoLong (s : DemoState) : DemoState :=
  {s with pc := .extra, carry := true}

private def demoExtra (s : DemoState) : DemoState :=
  {s with pc := .latch, carry := false}

private def demoLatch (s : DemoState) : DemoState :=
  let next := demoLaw.transfer s.registers
  {s with registers := next, pc := if next.round == 2 && s.carry then .outside else .head}

private def demoStep (s : DemoState) : Tick DemoState Nat Unit :=
  match s.pc with
  | .head => .next (if demoLaw.chooseShort s.registers then demoShort s else demoLong s) true []
  | .extra => .next (demoExtra s) true []
  | .latch => .next (demoLatch s) true []
  | .outside => .stopped s () true true [s.registers.total]

private def demoEntry : DemoState := ⟨⟨0,0⟩,.head,42,true⟩

private def demoCertificate : HeadCertificate demoView .head demoLaw demoStep where
  quiet r := r.round = 0
  quiet_adjust _ quiet := quiet
  selected s atHead quiet := by
    change s.pc = .head at atHead
    change s.registers.round = 0 at quiet
    have notShort : demoLaw.chooseShort s.registers = false := by simp [demoLaw, quiet]
    change ∃ dest, Arm demoStep s dest (demoLaw.length (demoLaw.chooseShort s.registers)) ∧
      dest.registers = demoLaw.chosen s.registers ∧ dest.pc = .head ∧ dest.marker = s.marker
    rw [notShort]
    let dest := demoLatch (demoExtra (demoLong s))
    let path := fun j : Nat =>
      if j=0 then s else if j=1 then demoLong s else if j=2 then demoExtra (demoLong s) else dest
    refine ⟨dest,?_,?_,?_,?_⟩
    · refine ⟨path,rfl,rfl,?_⟩
      intro j inside
      change j < 3 at inside
      have whereStep : j=0 ∨ j=1 ∨ j=2 := by omega
      rcases whereStep with atZero | atOne | atTwo <;> subst j <;>
        simp [path, dest, demoStep, atHead, notShort, demoLong, demoExtra]
    · simp [dest, demoLatch, demoExtra, demoLong, Law.chosen, notShort]
    · simp [dest, demoLatch, demoExtra, demoLong]
    · rfl

private def short_replay (s : DemoState) (atHead : s.pc = .head)
    (selected : s.registers.round = 1) : Replay demoView demoStep s 2 := by
  let path := fun j : Nat => if j=0 then s else if j=1 then demoShort s else demoLatch (demoShort s)
  have atOne : path 1 = demoShort s := rfl
  have atTwo : path 2 = demoLatch (demoShort s) := rfl
  have isShort : demoLaw.chooseShort s.registers = true := by simp [demoLaw, selected]
  refine {
    path := path
    start := rfl
    reads := fun j _ => j=1
    writes := fun j _ => j=0
    initialized := ?_
    kills := ?_
    refTick := ?_
    preservesContext := ?_
    next := ?_
  }
  · intro j _ _ read
    exact ⟨0,by omega,rfl⟩
  · intro _
    exact ⟨0,by decide,rfl⟩
  · intro j inside
    have pos : j=0 ∨ j=1 := by omega
    rcases pos with zero | one <;> subst j
    · rw [show path 0 = s by rfl, atOne]
      simp [demoStep, atHead, isShort]
    · rw [atOne, atTwo]
      rfl
  · intro j inside
    have pos : j=0 ∨ j=1 := by omega
    rcases pos with zero | one <;> subst j <;> rfl
  · intro j inside shadow core agrees
    have pos : j=0 ∨ j=1 := by omega
    rcases pos with zero | one <;> subst j
    · have sameRegs : s.registers = shadow.registers := core.1
      have samePc : s.pc = shadow.pc := core.2.1
      have sameMarker : s.marker = shadow.marker := core.2.2
      have shadowHead := samePc.symm.trans atHead
      have shadowShort : demoLaw.chooseShort shadow.registers = true := by rwa [← sameRegs]
      have eq : demoShort s = demoShort shadow := by
        cases s; cases shadow
        simp_all [demoShort]
      refine ⟨demoShort shadow,?_,?_⟩
      · simp [demoStep, shadowHead, shadowShort]
      · rw [atOne, eq]
        exact ⟨⟨rfl,rfl,rfl⟩, fun _ => ⟨fun _ => rfl, fun no => False.elim (no rfl)⟩⟩
    · have eq : path 1 = shadow :=
        demoView.exact_state core.1 core.2.1 core.2.2 (fun i => agrees i rfl)
      subst shadow
      refine ⟨path 2,?_,⟨rfl,rfl,rfl⟩,?_⟩
      · rw [atOne,atTwo]
        rfl
      · intro _
        exact ⟨fun _ => rfl,fun _ => ⟨rfl,rfl⟩⟩

private def demoQueries : Queries demoLaw (demoView.registers demoEntry) 2 where
  count n := n/2
  nominal n := ⟨n,0⟩
  correctState k r := {r with total := r.total+k}
  count_exact n bound := by
    have small : n=0 ∨ n=1 ∨ n=2 := by omega
    rcases small with eq | eq | eq <;> subst n <;> rfl
  nominal_exact n bound := by
    have small : n=0 ∨ n=1 ∨ n=2 := by omega
    rcases small with eq | eq | eq <;> subst n <;> rfl
  correct_exact k r := by
    induction k with
    | zero => rfl
    | succ k ih =>
      change _ = demoLaw.adjust (demoLaw.shift k r)
      rw [← ih]
      rfl

private theorem demoFirst : SodsOrderedCut.First
    (fun k => ¬ demoCertificate.quiet (demoLaw.orbit (demoView.registers demoEntry) k)) 2 (some 1) := by
  refine ⟨by decide,?_,?_⟩
  · simp [demoCertificate, demoView, demoEntry, demoLaw, Law.orbit, SodsWeightedPaid.iterate]
  · intro j before
    have z : j = 0 := by omega
    subst j
    simp [demoCertificate, demoView, demoEntry, Law.orbit, SodsWeightedPaid.iterate]

private theorem demoTerminalExact :
    jumpAndReplay demoView demoStep demoEntry demoQueries 1 5 = run demoStep 5 demoEntry := by
  have bound := demoQueries.rank_exact 5
  have chosen : 2 = SodsOrderedCut.affordable demoQueries.cost 2 5 :=
    Nat.le_antisymm (bound.2.2 2 (Nat.le_refl _) (by decide)) bound.1
  have exact := terminal_exact demoCertificate (s := demoEntry) rfl demoQueries
    (complete := 2) (departed := 1) (fuel := 5) chosen demoFirst
  apply (exact ?_).1
  intro _ actual atHead _ regs
  have round : actual.registers.round = 1 := congrArg DemoRegisters.round regs
  have short : demoLaw.chooseShort actual.registers = true := by simp [demoLaw, round]
  change Replay demoView demoStep actual (demoLaw.length (demoLaw.chooseShort actual.registers))
  rw [short]
  exact short_replay actual atHead round

#guard SodsOrderedCut.affordable demoQueries.cost 2 5 == 2
#guard (run demoStep 3 demoEntry).state.carry == false
#guard (run demoStep 5 demoEntry).state.carry == true
#guard (jumpAndReplay demoView demoStep demoEntry demoQueries 1 5).state.marker == 42

example :
    (jumpAndReplay demoView demoStep demoEntry demoQueries 1 5).state.pc = .outside ∧
    (jumpAndReplay demoView demoStep demoEntry demoQueries 1 5).paid = 5 ∧
    (jumpAndReplay demoView demoStep demoEntry demoQueries 1 5).effects = [] := by
  rw [demoTerminalExact]
  decide

-- One tick less than the terminal prefix lands before the latch.
-- The retained arm is not fully paid, so the proved plan does not skip.
example :
    (jumpAndReplay demoView demoStep demoEntry demoQueries 0 4).state.pc = .latch ∧
    (jumpAndReplay demoView demoStep demoEntry demoQueries 0 4).state.carry = true := by
  rw [no_skip_exact]
  decide

example :
    (run demoStep 6 demoEntry).stop = some () ∧ (run demoStep 6 demoEntry).effects = [1] := by decide

#print axioms Replay.replay_prefix
#print axioms Replay.sealed
#print axioms HeadCertificate.completed
#print axioms no_skip_exact
#print axioms jump_exact
#print axioms returning_exact
#print axioms terminal_exact
#print axioms demoTerminalExact

end SodsProjectedReplay
