/-!
# How many steps to advance until a condition holds

Lean 4.37.0. Uses only the standard Init. Run it from this file's directory.

    lean Execution.lean
    lean --run Execution.lean
    lean --run Execution.lean 7 8

The last example has target 7 and budget 8. From 0 it updates 7 times and stops at the 8th check.
With budget 7 it reaches the same state but has not yet made the stopping check.

1. Define the result of executing one step at a time.
2. Find an interval to advance at once and run the rest by the same rule. Prove the results agree.
3. Choose the interval length from the high bits down, bounding the number of checks.
4. Build a concrete machine that sums squares and advances to a target value.
5. Solve congruences of integer polynomials and compact the tree of roots at a given precision.
6. Decide logical formulas over an interval.
7. Give execution examples and checks.
The appendices prove the conversion from finite differences, bounds by degree, and the bit cost of doubling precision.

Root finding is defined by grow and build; minimality is proved by first_root.
height_bound applies directly to the height of a built tree.
charged_nodes_upper is a theorem about degree sequences satisfying Plan.
Let d be the degree of the input polynomial with trailing zeros removed, and at least 1.
Appendix B proves, for every precision and without assumptions:
  Compact.leaves_bound   at most d congruence classes
  Compact.storage_linear at most 2d−1 stored nodes
  Compact.height_linear  height at most d−1
  Compact.degree_work    the bound by the degree sequence when the root is assigned d
All concern the compacted tree, as distinct from bounds on temporary space before compaction.

The general agreement theorem is runBatched_eq. For the target value see target_correct;
for formulas see Formula.execute_eq. target_calls counts
interval checks; it excludes the time for polynomial root finding and arbitrary-precision arithmetic.

The equations proved in this file hold for Lean functions.
The compiler and runtime are not part of what is verified.

Parts of sequential execution, minimum selection and the polynomial lemmas reuse the
execution proof in elysia090/os-length3 (commit b0928a5a2e0540e7acf1b03134b6c2338e9fad36).
-/

namespace Execution

/-! ## 1. Executing one step at a time

Continuing consumes one unit of budget. A stop states whether it consumes one.
Completed instructions are counted separately from consumed budget, and output is kept in order.
-/

inductive Step (S : Type u) (E : Type v) (Stop : Type w) where
  | next (state : S) (completed : Bool) (output : List E)
  | stopped (state : S) (why : Stop) (consumesStep completed : Bool) (output : List E)
  deriving Repr, DecidableEq

structure Result (S : Type u) (E : Type v) (Reason : Type w) where
  state : S
  stop : Option Reason
  used : Nat
  completed : Nat
  output : List E
  deriving Repr, DecidableEq

def Result.empty (s : S) : Result S E Reason := ⟨s, none, 0, 0, []⟩

def Result.before (trace : List E) (used completed : Nat) (rest : Result S E Reason) : Result S E Reason :=
  ⟨rest.state, rest.stop, used + rest.used,
    completed + rest.completed, trace ++ rest.output⟩

def run (step : S → Step S E Reason) : Nat → S → Result S E Reason
  | 0, s => .empty s
  | remaining+1, s =>
    match step s with
    | .next t completed trace => (run step remaining t).before trace 1 completed.toNat
    | .stopped t why consumesStep completed trace => ⟨t, some why, consumesStep.toNat, completed.toNat, trace⟩

/-- On resumption, a result that has already stopped is returned unchanged. -/
def continuation (step : S → Step S E Reason) (b : Nat) (a : Result S E Reason) : Result S E Reason :=
  match a.stop with
  | some _ => a
  | none => (run step b a.state).before a.output a.used a.completed

theorem run_add (step : S → Step S E Reason) (a b : Nat) (s : S) :
    run step (a+b) s = continuation step b (run step a s) := by
  induction a generalizing s with
  | zero => simp [run, continuation, Result.empty, Result.before, Nat.zero_add]
  | succ a ih =>
    rw [Nat.succ_add]
    simp only [run]
    cases step s with
    | stopped t why consumesStep completed trace => rfl
    | next t completed trace =>
      change (run step (a+b) t).before trace 1 completed.toNat =
        continuation step b ((run step a t).before trace 1 completed.toNat)
      rw [ih]
      unfold continuation
      cases stop : (run step a t).stop with
      | none => simp only [Result.before, stop, Nat.add_assoc, List.append_assoc]
      | some why => simp only [Result.before, stop]

/-! ## 2. When advancing at once does not change the result

The length chooser choose always returns a value within the limit.
It suffices to compute the result at the chosen length exactly, including an early stop.
Length 0 is allowed. One ordinary step always remains, so execution ends even when nothing can be skipped.
-/

structure Batch (step : S → Step S E R) where
  choose : Nat → S → Nat
  result : S → Nat → Result S E R
  within : ∀ n x, choose n x ≤ n
  correct : ∀ n x, run step (choose n x) x = result x (choose n x)

section
variable {step : S → Step S E R}

/-- Advance without deepening the call stack even when skippable intervals are short.
    Output is accumulated in reverse and restored to order once, at the stop. -/
private def loop (batch : Batch step) : Nat → S → Nat → Nat → List E → Result S E R
  | 0, x, used, done, rev => ⟨x, none, used, done, rev.reverse⟩
  | n+1, x, used, done, rev =>
    let k := batch.choose n x
    let r := batch.result x k
    let spent := used + r.used
    let count := done + r.completed
    let out := r.output.reverseAux rev
    match r.stop with
    | some why => ⟨r.state, some why, spent, count, out.reverse⟩
    | none =>
      match step r.state with
      | .next y ok events =>
        loop batch (n-k) y (spent+1) (count+ok.toNat) (events.reverseAux out)
      | .stopped y why cost ok events =>
        ⟨y, some why, spent+cost.toNat, count+ok.toNat, out.reverse ++ events⟩
termination_by n _ _ _ _ => n
decreasing_by omega

def runBatched (batch : Batch step) (n : Nat) (x : S) :=
  loop batch n x 0 0 []

private theorem loop_eq (batch : Batch step) (n : Nat) (x : S)
    (used done : Nat) (rev : List E) :
    loop batch n x used done rev = (run step n x).before rev.reverse used done := by
  induction n using Nat.strongRecOn generalizing x used done rev with
  | ind n ih =>
    cases n with
    | zero => simp [loop, run, Result.empty, Result.before]
    | succ n =>
      let k := batch.choose n x
      have le : k ≤ n := batch.within n x
      have splitRun : run step (n+1) x =
          continuation step (n-k+1) (batch.result x k) := by
        rw [← show run step k x = batch.result x k from batch.correct n x,
          ← run_add, show k+(n-k+1) = n+1 by omega]
      rw [loop, splitRun]
      simp only [continuation, run, k]
      cases hs : (batch.result x (batch.choose n x)).stop <;>
        cases step (batch.result x (batch.choose n x)).state <;>
        simp [hs, ih (n - batch.choose n x) (by omega), Result.before,
          List.reverseAux_eq, List.append_assoc, Nat.add_assoc]

/-- State, stop reason, consumption, completed count and output all agree. -/
theorem runBatched_eq (batch : Batch step) (n : Nat) (x : S) :
    runBatched batch n x = run step n x := by
  simp [runBatched, loop_eq, Result.before]

end

/-! ### A prefix that does not look at its input

`put` supplies an input. While no step looks at it, supplying the input before
or after the prefix gives the same result. One run of the prefix therefore
serves every input, however long the prefix is and whatever it computes.
-/

section
variable {step : S → Step S E R} {put : S → S}

def Result.map (f : S → S) (r : Result S E R) : Result S E R := ⟨f r.state, r.stop, r.used, r.completed, r.output⟩

/-- None of the first n steps from x can tell whether the input was supplied. -/
def Blind (step : S → Step S E R) (put : S → S) : Nat → S → Prop
  | 0, _ => True
  | n+1, x =>
    match step x with
    | .next y ok out => step (put x) = .next (put y) ok out ∧ Blind step put n y
    | .stopped y why cost ok out => step (put x) = .stopped (put y) why cost ok out

theorem run_blind (n : Nat) (x : S) (h : Blind step put n x) :
    run step n (put x) = (run step n x).map put := by
  induction n generalizing x with
  | zero => rfl
  | succ n ih =>
    simp only [Blind] at h
    simp only [run]
    cases e : step x with
    | stopped y why cost ok out => rw [e] at h; simp only at h; rw [h]; rfl
    | next y ok out =>
      rw [e] at h
      simp only at h
      rw [h.1]
      simp only [ih y h.2]
      rfl

/-- Resuming the saved prefix with an input equals running the whole request with it. -/
theorem prepared_eq (a b : Nat) (x : S) (h : Blind step put a x) :
    run step (a+b) (put x) = continuation step b ((run step a x).map put) := by
  rw [run_add, run_blind a x h]

end

/-! ### When repeated requests may translate

Requests are numbered from 1. What earlier requests observed is used only
in requests 1, 2, 4, 8 and so on. -/

/-- Requests 1..r contain only the reviews 2^0 .. 2^(log2 r). -/
theorem review_count (r k : Nat) (h : 2^k ≤ r) : k < r.log2 + 1 := by
  have hr : r ≠ 0 := by
    intro e
    have := Nat.two_pow_pos k
    omega
  exact Nat.lt_succ_of_le ((Nat.le_log2 hr).2 h)

/-- Requests visit a start c times each, and a review takes what was visited T
times. The original refused it after R requests, and a copy counts from
nothing. For R more requests of the same kind the copy refuses it too. -/
theorem copy_quiet (c T R r : Nat) (refused : c * R < T) (hr : r ≤ R) : c * r < T :=
  Nat.lt_of_le_of_lt (Nat.mul_le_mul_left c hr) refused

/-- Frames, what some of them held at the checkpoint, and which were written
since the last rollback. -/
structure Undo (α : Type) where
  mem : Nat → α
  kept : Nat → Option α
  dirty : Nat → Bool

/-- The first write after a rollback keeps the frame unless it is kept already. -/
def Undo.write (u : Undo α) (i : Nat) (v : α) : Undo α where
  mem j := if j = i then v else u.mem j
  kept j := if j = i ∧ u.dirty i = false ∧ u.kept i = none then some (u.mem i) else u.kept j
  dirty j := j = i ∨ u.dirty j

def Undo.rollback (u : Undo α) : Undo α where
  mem i := if u.dirty i then (u.kept i).getD (u.mem i) else u.mem i
  kept := u.kept
  dirty _ := false

/-- `none` ends a request, `some (i, v)` writes. -/
def Undo.run (u : Undo α) (ops : List (Option (Nat × α))) : Undo α :=
  ops.foldl (fun u op => match op with | none => u.rollback | some (i, v) => u.write i v) u

/-- However many requests ran, a rollback returns the checkpoint, although a
frame is copied only in the first request that writes it. -/
theorem rollback_kept (c : Nat → α) (ops : List (Option (Nat × α))) :
    ((Undo.mk c (fun _ => none) (fun _ => false)).run ops).rollback.mem = c := by
  let Good (u : Undo α) := ∀ i, (u.dirty i = false → u.mem i = c i) ∧
    (u.kept i = none ∨ u.kept i = some (c i)) ∧ (u.dirty i = true → u.kept i ≠ none)
  have restored (u : Undo α) (h : Good u) : u.rollback.mem = c := by
    funext i
    have := h i
    simp only [Undo.rollback]
    split <;> grind
  have step (u : Undo α) (h : Good u) (op : Option (Nat × α)) :
      Good (match op with | none => u.rollback | some (i, v) => u.write i v) := by
    cases op with
    | none =>
      intro i
      exact ⟨fun _ => congrFun (restored u h) i, (h i).2.1, by simp [Undo.rollback]⟩
    | some w =>
      intro j
      have := h j
      simp only [Undo.write]
      grind
  have all (u : Undo α) (h : Good u) : Good (u.run ops) := by
    induction ops generalizing u with
    | nil => exact h
    | cons op ops ih => exact ih _ (step u h op)
  exact restored _ (all _ (fun _ => ⟨fun _ => rfl, .inl rfl, by simp⟩))

/-- A start that costs c in each request and is due at request n waits for a
review. By then it has cost less than twice what it cost when due. -/
theorem review_wait (n c : Nat) (hn : 0 < n) (hc : 0 < c) :
    ∃ k, n ≤ 2^k ∧ c * 2^k < 2 * (c * n) := by
  have key : ∃ k, n ≤ 2^k ∧ 2^k < 2 * n := by
    induction n with
    | zero => omega
    | succ m ih =>
      cases m with
      | zero => exact ⟨0, by decide, by decide⟩
      | succ m =>
        obtain ⟨k, lo, hi⟩ := ih (by omega)
        by_cases h : m + 2 ≤ 2^k
        · exact ⟨k, h, by omega⟩
        · exact ⟨k+1, by rw [Nat.pow_succ]; omega, by rw [Nat.pow_succ]; omega⟩
  obtain ⟨k, lo, hi⟩ := key
  refine ⟨k, lo, ?_⟩
  calc c * 2^k < c * (2 * n) := Nat.mul_lt_mul_of_pos_left hi hc
    _ = 2 * (c * n) := Nat.mul_left_comm c 2 n

/-- A loop runs `length` instructions in its own code, or asks its owner for a
look that costs `price` and answers for the rest. A latch that asks once the
loop has run for one price pays at most twice the better choice, and it need
not know the length. -/
theorem look_wait (length price : Nat) :
    (if length < price then length else price + price) ≤ 2 * min length price := by
  split <;> omega

/-- A look that gains nothing waits for as much work as the loop has run so
far, so the loop has run `price * 2^k` before look `k + 1`. All these looks
together cost no more than the loop itself. -/
theorem look_debt (price k : Nat) : (k + 1) * price ≤ price * 2^k := by
  rw [Nat.mul_comm]
  exact Nat.mul_le_mul_left price Nat.lt_two_pow_self

/-! ### Fused trees

A tree is a graph of labels. Each label stands for one instruction address and
may occur many times, for example once per call that leads to it. After an
instruction the tree guesses the next label, from profiles or from the calls it
followed, and goes on only if that label's address is the actual one. The guess
decides how long a run stays inside, never what it computes. -/

/-- One instruction at the address the state holds. -/
def plain (code : P → S → S) (pc : S → P) (s : S) : S := code (pc s) s

def plainRun (code : P → S → S) (pc : S → P) : Nat → S → S
  | 0, s => s
  | n+1, s => plainRun code pc n (plain code pc s)

/-- Run from label l with n paid instructions: how many ran, and the state. -/
def tree [DecidableEq P] (code : P → S → S) (pc : S → P) (address : L → P)
    (guess : L → S → Option L) : Nat → L → S → Nat × S
  | 0, _, s => (0, s)
  | n+1, l, s =>
    let t := code (address l) s
    match guess l t with
    | none => (1, t)
    | some m =>
      if address m = pc t then
        let r := tree code pc address guess n m t
        (r.1 + 1, r.2)
      else (1, t)

/-- Whatever a tree guesses, it runs a prefix of the plain execution and never
more than was paid. -/
theorem tree_eq [DecidableEq P] (code : P → S → S) (pc : S → P) (address : L → P)
    (guess : L → S → Option L) (n : Nat) (l : L) (s : S) (h : address l = pc s) :
    (tree code pc address guess n l s).2
        = plainRun code pc (tree code pc address guess n l s).1 s
      ∧ (tree code pc address guess n l s).1 ≤ n := by
  induction n generalizing l s with
  | zero => exact ⟨rfl, Nat.le_refl 0⟩
  | succ n ih =>
    simp only [tree]
    cases guess l (code (address l) s) with
    | none => exact ⟨by simp [plainRun, plain, h], by simp⟩
    | some m =>
      by_cases hm : address m = pc (code (address l) s)
      · have := ih m (code (address l) s) hm
        simp only [hm, ite_true]
        refine ⟨?_, Nat.succ_le_succ this.2⟩
        rw [this.1]
        simp [plainRun, plain, h]
      · simp only [hm, ite_false]
        exact ⟨by simp [plainRun, plain, h], by simp⟩

/-- Evidence a i allows attempt i. The first needs `hot` observations and each
further one twice the evidence of the last, so N observations of an edge pay
for at most log2 (N / hot) + 1 attempts. -/
theorem tree_attempts (a : Nat → Nat) (hot : Nat) (first : hot ≤ a 0)
    (again : ∀ i, 2 * a i ≤ a (i+1)) (i : Nat) : hot * 2^i ≤ a i := by
  induction i with
  | zero => simpa using first
  | succ i ih =>
    have := again i
    rw [Nat.pow_succ, ← Nat.mul_assoc]
    omega

/-! ## 2a. Keeping a result that was found by following pointers

A page walk, or any chain of pointers, reads a cell and lets its value choose
the next one. The result depends on nothing but the cells it read. So it
still holds in another state, even with those cells at other addresses, as
long as each has the value it had.
-/

inductive Walk (A V R : Type) where
  | done : R → Walk A V R
  | read : A → (V → Walk A V R) → Walk A V R

namespace Walk
variable {A V R : Type}

def run (m : A → V) : Walk A V R → R
  | done r => r
  | read a next => run m (next (m a))

/-- The cells read, in order. -/
def cells (m : A → V) : Walk A V R → List A
  | done _ => []
  | read a next => a :: cells m (next (m a))

/-- The same walk with each cell a at address f a. -/
def move (f : A → A) : Walk A V R → Walk A V R
  | done r => done r
  | read a next => read (f a) fun v => move f (next v)

end Walk

/-- With f = id the walk runs again after a rollback or a store. With f
    taking one top-level table to another it runs from another root. -/
theorem walk_moved {A V R : Type} (f : A → A) (m m' : A → V) (w : Walk A V R)
    (same : ∀ a ∈ w.cells m, m' (f a) = m a) :
    (w.move f).run m' = w.run m ∧ (w.move f).cells m' = (w.cells m).map f := by
  induction w with
  | done r => exact ⟨rfl, rfl⟩
  | read a next ih =>
    have first : m' (f a) = m a := same a (by simp [Walk.cells])
    have rest := ih (m a) fun b hb => same b (by simp [Walk.cells, hb])
    simp only [Walk.move, Walk.run, Walk.cells, first, List.map_cons]
    exact ⟨rest.1, by rw [rest.2]⟩

/-- One number answers for all walks. Each step either leaves every watched
    cell alone or advances the generation. Then an equal generation is proof
    enough that a walk whose cells were watched still gives its result. -/
theorem generation_keeps_walk {A V R : Type} (m : Nat → A → V) (g : Nat → Nat)
    (watched : Nat → A → Prop) (w : Walk A V R) (i j : Nat) (hij : i ≤ j)
    (forward : ∀ n, g n ≤ g (n+1))
    (step : ∀ n, g (n+1) = g n →
      ∀ a, watched n a → watched (n+1) a ∧ m (n+1) a = m n a)
    (seen : ∀ a ∈ w.cells (m i), watched i a) (equal : g j = g i) :
    w.run (m j) = w.run (m i) := by
  have grows : ∀ k, g i ≤ g (i+k) := by
    intro k
    induction k with
    | zero => exact Nat.le_refl _
    | succ k ih => exact Nat.le_trans ih (forward (i+k))
  have kept : ∀ k, g (i+k) = g i →
      ∀ a, watched i a → watched (i+k) a ∧ m (i+k) a = m i a := by
    intro k
    induction k with
    | zero => intro _ a h; exact ⟨h, rfl⟩
    | succ k ih =>
      intro h a ha
      have up := forward (i+k)
      have low := grows k
      have h' : g (i+k+1) = g i := h
      have now : g (i+k) = g i := by omega
      have old := ih now a ha
      have new := step (i+k) (by omega) a old.1
      exact ⟨new.1, new.2.trans old.2⟩
  obtain ⟨k, rfl⟩ := Nat.exists_eq_add_of_le hij
  have id_move : ∀ w : Walk A V R, w.move id = w := by
    intro w
    induction w with
    | done r => rfl
    | read a next ih => simp only [Walk.move, id, ih]
  have h := (walk_moved id (m i) (m (i+k)) w fun a ha => (kept k equal a (seen a ha)).2).1
  rwa [id_move] at h

/-! ## 2b. Laps on cells, invariant slices, composed laps and control state

Four facts let one proof advance many laps of loops that keep words in
memory, compute words that never change, choose arms with a period, or
execute system instructions.

* cells_frame and cells_run: a lap that reads and writes memory only at a
  fixed set of cells leaves every other cell alone, and its laps agree with
  laps from any state with the same registers and the same cells. So the
  cells can be read once into registers, advanced with them, and written
  back once. A cell's address is fixed when its origin is a register the lap
  never writes, or a word read from a cell the lap never writes; by
  generation_keeps_walk the second kind stays fixed while the generation does.
* slice_run: a word that every lap computes from inputs no lap changes, and
  that no lap reads before computing it, can be computed once before the laps.
* composed_run: s laps are one lap. A proof about the composed lap advances
  s laps at a time, and with search_correct any s > 0 is allowed.
* control_run: while a step leaves the control state σ alone, it is a fixed
  function of the rest of the state. The interval ends at the first step
  that writes σ.
-/

/-- n laps, the last one outermost. -/
def laps {α : Type u} (f : α → α) : Nat → α → α
  | 0, x => x
  | n+1, x => f (laps f n x)

theorem laps_add {α : Type u} (f : α → α) (m n : Nat) (x : α) :
    laps f (m + n) x = laps f m (laps f n x) := by
  induction m with
  | zero => rw [Nat.zero_add]; rfl
  | succ m ih => rw [Nat.succ_add, laps, ih]; rfl

/-- s laps composed k times are s·k laps. -/
theorem composed_run {α : Type u} (f : α → α) (s k : Nat) (x : α) :
    laps (laps f s) k x = laps f (s * k) x := by
  induction k with
  | zero => rw [Nat.mul_zero]; rfl
  | succ k ih => rw [laps, ih, ← laps_add, Nat.mul_succ, Nat.add_comm]

structure Machine (R A V : Type) where
  regs : R
  mem : A → V

theorem Machine.ext' {R A V : Type} {x y : Machine R A V}
    (h1 : x.regs = y.regs) (h2 : x.mem = y.mem) : x = y := by
  cases x; cases y; cases h1; cases h2; rfl

/-- A lap on the cells `inside`: its effect on the registers and on those
    cells depends on nothing else, and it leaves every other cell alone. -/
structure OnCells {R A V : Type} (lap : Machine R A V → Machine R A V) (inside : A → Prop) : Prop where
  agree : ∀ x y : Machine R A V, x.regs = y.regs → (∀ a, inside a → x.mem a = y.mem a) →
    (lap x).regs = (lap y).regs ∧ ∀ a, inside a → (lap x).mem a = (lap y).mem a
  frame : ∀ (x : Machine R A V) a, ¬ inside a → (lap x).mem a = x.mem a

theorem cells_frame {R A V : Type} {lap : Machine R A V → Machine R A V} {inside : A → Prop}
    (h : OnCells lap inside) (n : Nat) (x : Machine R A V) (a : A) (out : ¬ inside a) :
    (laps lap n x).mem a = x.mem a := by
  induction n with
  | zero => rfl
  | succ n ih => rw [laps, h.frame _ a out, ih]

theorem cells_agree {R A V : Type} {lap : Machine R A V → Machine R A V} {inside : A → Prop}
    (h : OnCells lap inside) (n : Nat) (x y : Machine R A V)
    (hr : x.regs = y.regs) (hm : ∀ a, inside a → x.mem a = y.mem a) :
    (laps lap n x).regs = (laps lap n y).regs ∧
      ∀ a, inside a → (laps lap n x).mem a = (laps lap n y).mem a := by
  induction n with
  | zero => exact ⟨hr, hm⟩
  | succ n ih => exact h.agree _ _ ih.1 ih.2

/-- Read the cells once into a state y with the same registers and cells,
    advance y by n laps, then write the cells back over the old memory. -/
theorem cells_run {R A V : Type} {lap : Machine R A V → Machine R A V} {inside : A → Prop}
    [DecidablePred inside] (h : OnCells lap inside) (n : Nat) (x y : Machine R A V)
    (hr : x.regs = y.regs) (hm : ∀ a, inside a → x.mem a = y.mem a) :
    laps lap n x = ⟨(laps lap n y).regs,
      fun a => if inside a then (laps lap n y).mem a else x.mem a⟩ := by
  have ag := cells_agree h n x y hr hm
  refine Machine.ext' (y := ⟨(laps lap n y).regs,
    fun a => if inside a then (laps lap n y).mem a else x.mem a⟩) ag.1 ?_
  funext a
  show (laps lap n x).mem a = if inside a then (laps lap n y).mem a else x.mem a
  by_cases ha : inside a
  · simp only [ha, ite_true]; exact ag.2 a ha
  · simp only [ha, ite_false]; exact cells_frame h n x a ha

/-- A word set by `set` and computed in every lap as `h` of inputs that no
    lap and no setting of the word changes. Each lap ignores the word's old
    value. Setting it to its value first changes no lap, and from that state
    every lap keeps it. -/
theorem slice_run {S W : Type} (lap : S → S) (set : W → S → S) (h : S → W)
    (ignores : ∀ s c, lap (set c s) = lap s)
    (keeps : ∀ s, h (lap s) = h s) (inputs : ∀ s c, h (set c s) = h s)
    (idem : ∀ s c, set c (set c s) = set c s)
    (computes : ∀ s, set (h s) (lap s) = lap s) (n : Nat) (s : S) :
    laps lap (n+1) (set (h s) s) = laps lap (n+1) s ∧
      ∀ m, set (h s) (laps lap m (set (h s) s)) = laps lap m (set (h s) s) := by
  have same : ∀ m, h (laps lap m (set (h s) s)) = h s := by
    intro m
    induction m with
    | zero => exact inputs s (h s)
    | succ m ih => rw [laps, keeps, ih]
  refine ⟨?_, ?_⟩
  · rw [show n + 1 = n + 1 from rfl, laps_add lap n 1, laps_add lap n 1]
    simp only [laps]
    rw [ignores]
  · intro m
    cases m with
    | zero => exact idem s (h s)
    | succ m =>
      have := computes (laps lap m (set (h s) s))
      rw [same m] at this
      exact this

/-- While the steps leave the control state σ alone, they are a fixed
    function of the rest of the state. -/
theorem control_run {C U : Type} (step : C × U → C × U) (σ : C) (u : U) (n : Nat)
    (still : ∀ i, i ≤ n → (laps step i (σ, u)).1 = σ) :
    laps step n (σ, u) = (σ, laps (fun v => (step (σ, v)).2) n u) := by
  induction n with
  | zero => rfl
  | succ n ih =>
    have before := ih fun i hi => still i (Nat.le_succ_of_le hi)
    have after := still (n+1) (Nat.le_refl _)
    rw [laps, before] at after
    show step (laps step n (σ, u)) = (σ, (step (σ, laps (fun v => (step (σ, v)).snd) n u)).2)
    rw [before]
    generalize laps (fun v => (step (σ, v)).snd) n u = v at after ⊢
    cases e : step (σ, v) with
    | mk a b =>
      rw [e] at after
      rw [← after]

/-- A step that chooses by a condition, such as a conditional move, is the
    step with that choice fixed for as long as the condition keeps its
    value. The lap departs where it would change. -/
theorem held_run {S : Type} (step : Bool → S → S) (cond : S → Bool) (b : Bool) (n : Nat) (s : S)
    (holds : ∀ i, i < n → cond (laps (step b) i s) = b) :
    laps (fun t => step (cond t) t) n s = laps (step b) n s := by
  induction n with
  | zero => rfl
  | succ n ih =>
    have before := ih fun i hi => holds i (Nat.lt_succ_of_lt hi)
    show step (cond (laps (fun t => step (cond t) t) n s)) (laps (fun t => step (cond t) t) n s)
      = step b (laps (step b) n s)
    rw [before, holds n (Nat.lt_succ_self n)]

/-- A lap that agrees with a lap on fixed cells wherever a claim holds,
    and that keeps the claim, is that lap from a state where the claim
    holds. The claim is on bits of registers that address the cells. -/
theorem claimed_run {S : Type} (lap fixed : S → S) (P : S → Prop)
    (agree : ∀ s, P s → lap s = fixed s) (keeps : ∀ s, P s → P (fixed s))
    (n : Nat) (s : S) (h : P s) : laps lap n s = laps fixed n s ∧ P (laps fixed n s) := by
  induction n with
  | zero => exact ⟨rfl, h⟩
  | succ n ih =>
    obtain ⟨same, holds⟩ := ih
    show lap (laps lap n s) = fixed (laps fixed n s) ∧ P (fixed (laps fixed n s))
    rw [same]
    exact ⟨agree _ holds, keeps _ holds⟩

/-- Laps that lose part of the state. `near` relates states that differ only
    in what the fast lap leaves wrong, `close` those that differ only in what
    an ordinary lap copies from it. An ordinary lap rewrites the first before
    it reads it, and the next one the second, so two ordinary laps after any
    number of fast ones end in the state of ordinary laps alone. -/
theorem rewritten_run {S : Type} (lap fast : S → S) (near close : S → S → Prop)
    (same : ∀ s, near s s) (tracks : ∀ s t, near s t → near (fast s) (lap t))
    (first : ∀ s t, near s t → close (lap s) (lap t))
    (second : ∀ s t, close s t → lap s = lap t) (n : Nat) (s : S) :
    laps lap 2 (laps fast n s) = laps lap 2 (laps lap n s) := by
  have after : near (laps fast n s) (laps lap n s) := by
    induction n with
    | zero => exact same s
    | succ n ih => exact tracks _ _ ih
  exact second _ _ (first _ _ after)

/-- A part of the state that no lap changes. A last lap that reads words
    left at their start only through such a part computes what it would
    from the true words. -/
theorem kept_part {S W : Type} (lap : S → S) (part : S → W)
    (keeps : ∀ s, part (lap s) = part s) (n : Nat) (s : S) : part (laps lap n s) = part s := by
  induction n with
  | zero => rfl
  | succ n ih => rw [laps, keeps, ih]

/-- If a form stands for a state and stepping the form stands for stepping
    the state, any number of steps can be taken on the form. -/
theorem symbolic_run {F S : Type} (means : F → S) (form : F → F) (step : S → S)
    (sound : ∀ f, means (form f) = step (means f)) (n : Nat) (f : F) :
    means (laps form n f) = laps step n (means f) := by
  induction n with
  | zero => rfl
  | succ n ih =>
    show means (form (laps form n f)) = step (laps step n (means f))
    rw [sound, ih]

/-- An inner loop with a known count is one affine map: its laps compose on
    the coefficients, whatever the register holds. -/
theorem affine_run (a b n x : Nat) :
    laps (fun x => a * x + b) n x =
      (laps (fun p : Nat × Nat => (a * p.1, a * p.2 + b)) n (1, 0)).1 * x +
        (laps (fun p : Nat × Nat => (a * p.1, a * p.2 + b)) n (1, 0)).2 := by
  have run := symbolic_run (fun p : Nat × Nat => p.1 * x + p.2)
    (fun p => (a * p.1, a * p.2 + b)) (fun x => a * x + b)
    (fun p => by simp only [Nat.mul_add, Nat.mul_assoc, Nat.add_assoc]) n (1, 0)
  simp only [Nat.one_mul, Nat.add_zero] at run
  exact run.symm

/-- The triangular number of a count: what a sum of the counts 0..n-1 is. -/
def triangle (n : Nat) : Nat := n * (n - 1) / 2

theorem triangle_succ (n : Nat) : triangle (n + 1) = triangle n + n := by
  unfold triangle
  cases n with
  | zero => rfl
  | succ k =>
    have h : (k + 1 + 1) * (k + 1 + 1 - 1) = (k + 1) * (k + 1 - 1) + (k + 1) * 2 := by
      simp only [Nat.add_sub_cancel]
      rw [← Nat.mul_add, Nat.mul_comm]
    rw [h, Nat.add_mul_div_right _ _ (by decide)]

/-- An inner loop whose sum gains a multiple of a counter that itself moves
    by a constant: both words after n laps are one map of the words before
    them, of n and of its triangular number. The count n is no constant
    here, so it may differ in every outer lap. Any ring map, such as the
    residue modulo 2^w, preserves the equations. -/
theorem counted_run (a s x c : Int) (n : Nat) :
    laps (fun p : Int × Int => (p.1 + a * p.2, p.2 + s)) n (x, c) =
      (x + a * c * n + a * s * triangle n, c + s * n) := by
  induction n with
  | zero => simp [laps, triangle]
  | succ n ih =>
    show (fun p : Int × Int => (p.1 + a * p.2, p.2 + s)) (laps _ n (x, c)) = _
    rw [ih, triangle_succ]
    simp only [Int.natCast_add, Int.mul_add, Int.mul_assoc]
    refine Prod.ext ?_ ?_ <;> simp only [] <;> ac_rfl

/-- The triangular number of the next count, when the count moves by d. -/
theorem triangle_add (n d : Nat) : triangle (n + d) = triangle n + n * d + triangle d := by
  induction d with
  | zero => simp [triangle]
  | succ d ih => rw [← Nat.add_assoc, triangle_succ, triangle_succ, ih, Nat.mul_succ]; omega

/-- The low k bits of a sum or a difference come from the low k bits of
    its terms alone. -/
theorem low_bits_add (a b k : Nat) : (a + b) % 2^k = (a % 2^k + b % 2^k) % 2^k := Nat.add_mod a b (2^k)

/-- A byte held in the top eight bits of a word. A sum of two such words is
    the byte sum in the same place. Its carry, sign and zero test are those
    of the byte operation. -/
theorem top_byte_add (a b : Nat) (ha : a < 256) (hb : b < 256) :
    (a * 2^56 + b * 2^56) % 2^64 = ((a + b) % 256) * 2^56 ∧
      (2^64 ≤ a * 2^56 + b * 2^56 ↔ 256 ≤ a + b) := by
  have := ha; have := hb
  constructor <;> omega

theorem top_byte_tests (x : Nat) (hx : x < 256) :
    (x * 2^56) / 2^63 = x / 128 ∧ (x * 2^56 = 0 ↔ x = 0) ∧ x * 2^56 < 2^64 := by
  have := hx
  refine ⟨?_, ?_, ?_⟩ <;> omega

/-! ## 2c. What a state already holds

A claim about the state lets a step be replaced by a cheaper one that does
the same wherever the claim holds. claimed_run used this for the laps of a
loop. Here it covers straight code, whose claims change from step to step,
and places where paths meet.

* justified_run: a list of steps may be replaced one by one, each under the
  claims that the steps before it leave behind.
* meet_run: where two paths meet, what both of them claim still holds.
* held_load, held_after_store, held_after_other: when a register is a copy
  of a cell, when it becomes one, and which stores leave it one.
* truth_of_result: a result and the flag it left behind answer the same
  question, so no test is needed.
* early_choice: a value without effects may be computed before it is known
  to be wanted.
-/

/-- Steps in order, the first one first. -/
def runAll {S : Type u} : List (S → S) → S → S
  | [], s => s
  | f :: fs, s => runAll fs (f s)

theorem runAll_append {S : Type u} (fs gs : List (S → S)) (s : S) :
    runAll (fs ++ gs) s = runAll gs (runAll fs s) := by
  induction fs generalizing s with
  | nil => rfl
  | cons f fs ih => exact ih (f s)

/-- `Justified P fs gs Q`: from any state where P holds, each step of gs does
    what the step of fs in its place does, and Q holds at the end. -/
inductive Justified {S : Type u} : (S → Prop) → List (S → S) → List (S → S) → (S → Prop) → Prop
  | done {P : S → Prop} : Justified P [] [] P
  | step {P Q R : S → Prop} {f g : S → S} {fs gs : List (S → S)}
      (same : ∀ s, P s → f s = g s) (leaves : ∀ s, P s → Q (f s))
      (rest : Justified Q fs gs R) : Justified P (f :: fs) (g :: gs) R

theorem justified_run {S : Type u} {P Q : S → Prop} {fs gs : List (S → S)}
    (h : Justified P fs gs Q) (s : S) (hs : P s) :
    runAll fs s = runAll gs s ∧ Q (runAll fs s) := by
  induction h generalizing s with
  | done => exact ⟨rfl, hs⟩
  | step same leaves _ ih =>
    obtain ⟨equal, holds⟩ := ih _ (leaves s hs)
    refine ⟨?_, holds⟩
    simp only [runAll]
    rw [← same s hs]
    exact equal

/-- Two arms that end in claims P and Q leave whatever follows from both. -/
theorem meet_run {S : Type u} {P Q R : S → Prop} (cond : S → Bool) (yes no : S → S)
    (hyes : ∀ s, cond s = true → P (yes s)) (hno : ∀ s, cond s = false → Q (no s))
    (left : ∀ s, P s → R s) (right : ∀ s, Q s → R s) (s : S) :
    R (if cond s then yes s else no s) := by
  cases c : cond s with
  | true => exact left _ (hyes s c)
  | false => exact right _ (hno s c)

namespace Machine

/-- Named registers beside a memory. -/
abbrev Words (N A V : Type) := Machine (N → V) A V

variable {N A V : Type}

def setReg [DecidableEq N] (r : N) (v : V) (s : Words N A V) : Words N A V :=
  ⟨fun q => if q = r then v else s.regs q, s.mem⟩

def setMem [DecidableEq A] (a : A) (v : V) (s : Words N A V) : Words N A V :=
  ⟨s.regs, fun b => if b = a then v else s.mem b⟩

/-- Loading a cell into the register that already holds it does nothing. -/
theorem held_load [DecidableEq N] (r : N) (a : A) (s : Words N A V) (h : s.regs r = s.mem a) :
    setReg r (s.mem a) s = s := by
  refine Machine.ext' (funext fun q => ?_) rfl
  show (if q = r then s.mem a else s.regs q) = s.regs q
  by_cases e : q = r
  · rw [ite_eq_left e, e, h]
  · rw [ite_eq_right e]

/-- After a store the stored register is a copy of the cell. -/
theorem held_after_store [DecidableEq A] (r : N) (a : A) (s : Words N A V) :
    (setMem a (s.regs r) s).regs r = (setMem a (s.regs r) s).mem a := by
  show s.regs r = if a = a then s.regs r else s.mem a
  rw [ite_eq_left rfl]

/-- It stays one while nothing writes the register or that cell. -/
theorem held_after_other [DecidableEq N] [DecidableEq A] (r q : N) (a b : A) (v w : V) (s : Words N A V)
    (h : s.regs r = s.mem a) (hq : r ≠ q) (hb : a ≠ b) :
    (setMem b w (setReg q v s)).regs r = (setMem b w (setReg q v s)).mem a := by
  show (if r = q then v else s.regs r) = if a = b then w else s.mem a
  rw [ite_eq_right hq, ite_eq_right hb, h]

/-- Copying a register to another and back changes the register once. -/
theorem held_copy [DecidableEq N] (r q : N) (s : Words N A V) (h : r ≠ q) :
    setReg r ((setReg q (s.regs r) s).regs q) (setReg q (s.regs r) s) =
      setReg q (s.regs r) s := by
  refine Machine.ext' (funext fun p => ?_) rfl
  show (if p = r then (if q = q then s.regs r else s.regs q) else
    (if p = q then s.regs r else s.regs p)) = if p = q then s.regs r else s.regs p
  by_cases e : p = r
  · rw [ite_eq_left e, ite_eq_left rfl, e, ite_eq_right h]
  · rw [ite_eq_right e]

end Machine

/-- An operation that sets a flag from its own result answers the test of
    that result, until either is written. -/
theorem truth_of_result {S V : Type} (value : S → V) (flag : S → Bool) (zero : V → Bool)
    (s : S) (h : flag s = zero (value s)) {T : Type} (yes no : T) :
    (if zero (value s) then yes else no) = if flag s then yes else no := by rw [h]

/-- Computing both values first and choosing afterwards. -/
theorem early_choice {S V : Type} (cond : S → Bool) (yes no : S → V) (use : V → S → S) (s : S) :
    (if cond s then use (yes s) s else use (no s) s) =
      use (if cond s then yes s else no s) s := by
  cases cond s <;> rfl

/-! ### Where a value lives

Code that keeps variables in registers runs on another state than the one
the program describes. What matters is a relation between the two at every
point of the code: the places of the live values agree, by whatever name.
Nothing is asked of a place whose value nobody reads again, so another value
may move in, and one variable may live in several places in turn.
-/

/-- Point i of the code runs f i on one side and g i on the other. -/
def path {S : Type u} (f : Nat → S → S) : Nat → S → S
  | 0, s => s
  | n+1, s => f n (path f n s)

theorem related_run {S T : Type u} {R : Nat → S → T → Prop} {f : Nat → S → S} {g : Nat → T → T}
    (keep : ∀ i s t, R i s t → R (i+1) (f i s) (g i t)) (n : Nat) {s : S} {t : T} (h : R 0 s t) :
    R n (path f n s) (path g n t) := by
  induction n with
  | zero => exact h
  | succ n ih => exact keep n _ _ ih

/-- The words that `live` holds stand where `home` says. -/
def Housed {X P V : Type} (live : X → Prop) (home : X → P) (s : X → V) (t : P → V) : Prop :=
  ∀ x, live x → t (home x) = s x

/-- Writing x keeps every other live value if none of them has the same
    home. A value that is not live afterwards may lose its home to x. -/
theorem housed_write {X P V : Type} [DecidableEq X] [DecidableEq P] {live after : X → Prop}
    {home home' : X → P} {s : X → V} {t : P → V} (h : Housed live home s t) (x : X) (v : V)
    (stays : ∀ y, after y → y ≠ x → live y ∧ home' y = home y ∧ home y ≠ home' x) :
    Housed after home' (fun y => if y = x then v else s y)
      (fun p => if p = home' x then v else t p) := by
  intro y hy
  by_cases e : y = x
  · subst e; simp
  · have ⟨lives, same, apart⟩ := stays y hy e
    show (if home' y = home' x then v else t (home' y)) = if y = x then v else s y
    rw [same, ite_eq_right apart, ite_eq_right e]
    exact h y lives

/-! ## 2d. Laps of every degree

A word that gains a fixed amount in each lap is a polynomial of degree one
in the lap, one that gains such a word is of degree two, and so on up.
counted_run stops at two, which leaves the outer loop of a nest: its lap
adds to a sum what the inner loop computed, a triangular number, and that
makes a third floor. tower_run has no top.
-/

/-- Binomial coefficients. -/
def choose : Nat → Nat → Nat
  | _, 0 => 1
  | 0, _+1 => 0
  | n+1, k+1 => choose n k + choose n (k+1)

theorem choose_zero (n : Nat) : choose n 0 = 1 := by cases n <;> rfl

theorem choose_one (n : Nat) : choose n 1 = n := by
  induction n with
  | zero => rfl
  | succ n ih => show choose n 0 + choose n 1 = n + 1; rw [choose_zero, ih, Nat.add_comm]

/-- The falling product that a program computes instead of the sum. -/
theorem choose_product (n k : Nat) : (k + 1) * choose n (k+1) = (n - k) * choose n k := by
  induction n generalizing k with
  | zero =>
    show (k + 1) * 0 = (0 - k) * choose 0 k
    rw [Nat.zero_sub, Nat.mul_zero, Nat.zero_mul]
  | succ n ih =>
    cases k with
    | zero => rw [choose_zero, choose_one, Nat.mul_one, Nat.zero_add, Nat.one_mul, Nat.sub_zero]
    | succ k =>
      show (k + 1 + 1) * (choose n (k+1) + choose n (k+2)) =
        (n + 1 - (k + 1)) * (choose n k + choose n (k+1))
      rw [Nat.add_sub_add_right, Nat.mul_add, Nat.mul_add, ← ih k, ih (k+1)]
      by_cases le : k + 1 ≤ n
      · have split : n - k = (n - (k + 1)) + 1 := by omega
        rw [split, Nat.add_mul (n - (k+1)) 1, Nat.add_mul (k+1) 1]
        omega
      · have none : ∀ (m j : Nat), m < j → choose m j = 0 := by
          intro m
          induction m with
          | zero => intro j lt; cases j with
            | zero => omega
            | succ j => rfl
          | succ m ihm => intro j lt; cases j with
            | zero => omega
            | succ j => show choose m j + choose m (j+1) = 0; rw [ihm j (by omega), ihm (j+1) (by omega)]
        have gone : n - k = 0 := by omega
        rw [none n (k+1) (by omega), gone]
        simp only [Nat.mul_zero]

/-- The k-th word of a tower after n laps: a sum over the floors above. -/
def raised (x : Nat → Int) (n : Nat) : Nat → Nat → Int
  | 0, _ => 0
  | d+1, k => raised x n d k + choose n d * x (k + d)

theorem raised_zero (x : Nat → Int) (d k : Nat) : raised x 0 (d+1) k = x k := by
  induction d with
  | zero => show 0 + ((choose 0 0 : Nat) : Int) * x (k + 0) = x k; simp [choose]
  | succ d ih =>
    show raised x 0 (d+1) k + ((choose 0 (d+1) : Nat) : Int) * x (k + (d+1)) = x k
    rw [ih]; simp [choose]

theorem raised_succ (x : Nat → Int) (n d k : Nat) :
    raised x (n+1) (d+1) k = raised x n (d+1) k + raised x n d (k+1) := by
  induction d with
  | zero =>
    show 0 + ((choose (n+1) 0 : Nat) : Int) * x (k + 0) =
      0 + ((choose n 0 : Nat) : Int) * x (k + 0) + 0
    rw [choose_zero, choose_zero, Int.add_zero]
  | succ d ih =>
    show raised x (n+1) (d+1) k + ((choose n d + choose n (d+1) : Nat) : Int) * x (k + (d+1)) =
      (raised x n (d+1) k + ((choose n (d+1) : Nat) : Int) * x (k + (d+1))) +
        (raised x n d (k+1) + ((choose n d : Nat) : Int) * x (k + 1 + d))
    rw [ih, show k + 1 + d = k + (d + 1) by omega, Int.natCast_add, Int.add_mul]
    omega

/-- In a lap each word gains the word on the floor above it. If there is
    nothing above floor `top`, then after n laps the word on floor k is
    x k + n * x (k+1) + n(n-1)/2 * x (k+2) + ..., as far as the top. Any ring
    map, such as the residue modulo 2^w, preserves the equation. -/
theorem tower_run (top : Nat) (x : Nat → Int) (above : ∀ k, top < k → x k = 0) (n k : Nat) :
    laps (fun (y : Nat → Int) k => y k + y (k+1)) n x k = raised x n (top+1) k := by
  have extra : ∀ m j, raised x m (top+2) j = raised x m (top+1) j := by
    intro m j
    show raised x m (top+1) j + ((choose m (top+1) : Nat) : Int) * x (j + (top+1)) = _
    rw [above _ (by omega), Int.mul_zero, Int.add_zero]
  induction n generalizing k with
  | zero => rw [raised_zero]; rfl
  | succ n ih =>
    show laps _ n x k + laps _ n x (k+1) = _
    rw [ih, ih, ← extra (n+1) k, raised_succ, extra n k]

/-! ### Coefficients modulo a power of two

A machine word holds a product modulo 2^w, and that no longer tells the
quotient by an even number. choose_halves leaves odd divisors only, which
have an inverse: half of the factors of n(n-1)...(n-2m+1) are even, and
halving them gives the factors of a coefficient of n/2. choose_add takes the
coefficient of a sum apart, so that a trip count that is itself a sum, or
moves from lap to lap, needs no new formula.
-/

theorem choose_above (n k : Nat) (lt : n < k) : choose n k = 0 := by
  induction n generalizing k with
  | zero => cases k with
    | zero => omega
    | succ k => rfl
  | succ n ih => cases k with
    | zero => omega
    | succ k => show choose n k + choose n (k+1) = 0; rw [ih k (by omega), ih (k+1) (by omega)]

/-- 1 * 3 * ... * (2m-1). -/
def odds : Nat → Nat
  | 0 => 1
  | m+1 => odds m * (2*m + 1)

/-- The odd ones of the 2m factors that count down from 2h + b. -/
def oddFactors (h b : Nat) : Nat → Nat
  | 0 => 1
  | m+1 => oddFactors h b m * (2*(h-m) + 2*b - 1)

theorem choose_halves (h b m : Nat) (bit : b < 2) :
    odds m * choose (2*h+b) (2*m) = choose h m * oddFactors h b m := by
  induction m with
  | zero => rw [choose_zero, choose_zero]; rfl
  | succ m ih =>
    by_cases le : h ≤ m
    · rw [choose_above (2*h+b) (2*(m+1)) (by omega), choose_above h (m+1) (by omega),
        Nat.mul_zero, Nat.zero_mul]
    · have first := choose_product (2*h+b) (2*m)
      have second := choose_product (2*h+b) (2*m+1)
      have half := choose_product h m
      have even_odd : (2*h+b - (2*m+1)) * (2*h+b - 2*m) = 2 * (h-m) * (2*(h-m) + 2*b - 1) := by
        obtain ⟨d, rfl⟩ : ∃ d, h = m + (d + 1) := ⟨h - m - 1, by omega⟩
        rw [show m + (d+1) - m = d + 1 by omega]
        cases b with
        | zero =>
          rw [show 2*(m+(d+1))+0 - (2*m+1) = 2*(d+1) + 2*0 - 1 by omega,
            show 2*(m+(d+1))+0 - 2*m = 2*(d+1) by omega, Nat.mul_comm]
        | succ b =>
          have : b = 0 := by omega
          subst this
          rw [show 2*(m+(d+1))+(0+1) - (2*m+1) = 2*(d+1) by omega,
            show 2*(m+(d+1))+(0+1) - 2*m = 2*(d+1) + 2*(0+1) - 1 by omega]
      show odds m * (2*m+1) * choose (2*h+b) (2*m+1+1) =
        choose h (m+1) * (oddFactors h b m * (2*(h-m) + 2*b - 1))
      apply Nat.eq_of_mul_eq_mul_left (show 0 < 2*m+1+1 by omega)
      calc (2*m+1+1) * (odds m * (2*m+1) * choose (2*h+b) (2*m+1+1))
          = odds m * (2*m+1) * ((2*m+1+1) * choose (2*h+b) (2*m+1+1)) := by ac_rfl
        _ = odds m * (2*h+b - (2*m+1)) * ((2*m+1) * choose (2*h+b) (2*m+1)) := by
            rw [second]; ac_rfl
        _ = ((2*h+b - (2*m+1)) * (2*h+b - 2*m)) * (odds m * choose (2*h+b) (2*m)) := by
            rw [first]; ac_rfl
        _ = 2 * ((h-m) * choose h m) * (oddFactors h b m * (2*(h-m) + 2*b - 1)) := by
            rw [even_odd, ih]; ac_rfl
        _ = (2*m+1+1) * (choose h (m+1) * (oddFactors h b m * (2*(h-m) + 2*b - 1))) := by
            rw [← half, show 2*m+1+1 = 2*(m+1) by omega]; ac_rfl

/-- f 0 * g k + f 1 * g (k-1) + ... + f k * g 0. -/
def crossed (f g : Nat → Nat) : Nat → Nat
  | 0 => f 0 * g 0
  | k+1 => f 0 * g (k+1) + crossed (fun i => f (i+1)) g k

theorem crossed_add (f f' g : Nat → Nat) (k : Nat) :
    crossed (fun i => f i + f' i) g k = crossed f g k + crossed f' g k := by
  induction k generalizing f f' with
  | zero => exact Nat.add_mul _ _ _
  | succ k ih =>
    show (f 0 + f' 0) * g (k+1) + crossed (fun i => f (i+1) + f' (i+1)) g k = _
    rw [ih (fun i => f (i+1)) (fun i => f' (i+1)), Nat.add_mul]
    show _ = (f 0 * g (k+1) + _) + (f' 0 * g (k+1) + _)
    omega

theorem choose_add (m n k : Nat) : choose (m+n) k = crossed (choose m) (choose n) k := by
  induction m generalizing k with
  | zero =>
    have none : ∀ j, crossed (fun i => choose 0 (i+1)) (choose n) j = 0 := by
      have zero : ∀ (f : Nat → Nat), (∀ i, f i = 0) → ∀ j, crossed f (choose n) j = 0 := by
        intro f h j
        induction j generalizing f with
        | zero => show f 0 * _ = 0; rw [h, Nat.zero_mul]
        | succ j ih => show f 0 * _ + _ = 0; rw [h, Nat.zero_mul, ih _ (fun i => h (i+1))]
      exact zero _ (fun _ => rfl)
    cases k with
    | zero => rw [choose_zero]; show 1 = 1 * choose n 0; rw [choose_zero]
    | succ k =>
      show choose (0+n) (k+1) = 1 * choose n (k+1) + _
      rw [none, Nat.zero_add, Nat.one_mul]; rfl
  | succ m ih =>
    cases k with
    | zero => rw [choose_zero]; show 1 = 1 * choose n 0; rw [choose_zero]
    | succ k =>
      rw [show m + 1 + n = (m + n) + 1 by omega]
      show choose (m+n) k + choose (m+n) (k+1) = 1 * choose n (k+1) +
        crossed (fun i => choose m i + choose m (i+1)) (choose n) k
      rw [crossed_add (choose m) (fun i => choose m (i+1)), ih k, ih (k+1)]
      show _ + (choose m 0 * choose n (k+1) + _) = _
      rw [choose_zero]
      show crossed (choose m) (choose n) k + _ = _
      omega

/-! ### Exclusive or of consecutive numbers

Four consecutive numbers from a multiple of four on cancel, so the exclusive
or of all numbers below n is known from the last two bits of n, and that of
the numbers from a up to b is the one below b against the one below a.
-/

def toggled : Nat → Nat
  | 0 => 0
  | n+1 => toggled n ^^^ n

theorem even_xor_one (a : Nat) : (2*a) ^^^ 1 = 2*a + 1 := by
  apply Nat.eq_of_testBit_eq
  intro i
  cases i with
  | zero => simp
  | succ i =>
    rw [Nat.testBit_xor, Nat.testBit_succ, Nat.testBit_succ, Nat.testBit_succ,
      show 2*a/2 = a by omega, show (2*a+1)/2 = a by omega, show 1/2 = 0 by omega]
    simp

theorem toggled_below (k : Nat) :
    toggled (4*k) = 0 ∧ toggled (4*k+1) = 4*k ∧ toggled (4*k+2) = 1 ∧ toggled (4*k+3) = 4*k+3 := by
  have lap : ∀ k, toggled (4*k) = 0 →
      toggled (4*k+1) = 4*k ∧ toggled (4*k+2) = 1 ∧ toggled (4*k+3) = 4*k+3 := by
    intro k zero
    have one : toggled (4*k+1) = 4*k := by
      show toggled (4*k) ^^^ (4*k) = _; rw [zero, Nat.zero_xor]
    have two : toggled (4*k+2) = 1 := by
      show toggled (4*k+1) ^^^ (4*k+1) = _
      have e := even_xor_one (2*k)
      rw [show 2*(2*k) = 4*k by omega] at e
      rw [one, ← e, ← Nat.xor_assoc, Nat.xor_self, Nat.zero_xor]
    refine ⟨one, two, ?_⟩
    show toggled (4*k+2) ^^^ (4*k+2) = _
    have e := even_xor_one (2*k+1)
    rw [show 2*(2*k+1) = 4*k+2 by omega] at e
    rw [two, Nat.xor_comm, e]
  have zero : toggled (4*k) = 0 := by
    induction k with
    | zero => rfl
    | succ k ih =>
      show toggled (4*k+3) ^^^ (4*k+3) = 0
      rw [(lap k ih).2.2, Nat.xor_self]
  exact ⟨zero, lap k zero⟩

/-- The numbers a, a+1, ..., a+n-1. -/
def toggledRun (a : Nat) : Nat → Nat
  | 0 => 0
  | n+1 => toggledRun a n ^^^ (a+n)

theorem toggled_run (a n : Nat) : toggledRun a n = toggled (a+n) ^^^ toggled a := by
  induction n with
  | zero => exact (Nat.xor_self _).symm
  | succ n ih =>
    show toggledRun a n ^^^ (a+n) = (toggled (a+n) ^^^ (a+n)) ^^^ toggled a
    rw [ih, Nat.xor_assoc, Nat.xor_assoc, Nat.xor_comm (toggled a)]

/-! ## 3. Choosing the interval length

If the condition first holds at position i, it never holds in the first k steps
exactly when k ≤ i. The condition itself may change value any number of times.

interval_is_safe needs only that a true check implies safety.
When the converse also holds, longest_interval and find_first give maximality and minimality.
-/

end Execution

namespace PolynomialRoots
/-! ## Selecting the least solution
none means no solution. Binary trees, phases and multiple guards compose through the same three operations.
-/
structure First (P : Nat → Prop) (a : Option Nat) : Prop where
  sound : ∀ i, a = some i → P i
  least : ∀ i, P i → ∃ j, a = some j ∧ j ≤ i
def earlier : Option Nat → Option Nat → Option Nat
  | none, b => b
  | a, none => a
  | some i, some j => some (min i j)
def clip (B : Nat) (a : Option Nat) : Option Nat := a.filter (· < B)
def select (seek : α → Option Nat) : List α → Option Nat
  | [] => none
  | g :: gs => earlier (seek g) (select seek gs)

namespace First
variable {P Q : Nat → Prop} {a b : Option Nat}
theorem congr (h : First P a) (e : ∀ j, P j ↔ Q j) : First Q a :=
  ⟨fun i hi => (e i).mp (h.sound i hi), fun i hi => h.least i ((e i).mpr hi)⟩
theorem unique (ha : First P a) (hb : First P b) : a = b := by
  cases a <;> cases b <;> grind [First]
theorem union (ha : First P a) (hb : First Q b) : First (fun j => P j ∨ Q j) (earlier a b) := by
  cases a <;> cases b <;> constructor <;> simp only [earlier] <;> grind [First]
theorem map (h : First P a) (f : Nat → Nat) (mono : ∀ i j, i ≤ j → f i ≤ f j) :
    First (fun k => ∃ i, k = f i ∧ P i) (a.map f) := by
  constructor
  · intro k hk
    obtain ⟨i, hi, rfl⟩ := Option.map_eq_some_iff.mp hk
    exact ⟨i, rfl, h.sound _ hi⟩
  · rintro k ⟨i, rfl, hi⟩
    obtain ⟨j, hj, le⟩ := h.least _ hi
    exact ⟨f j, by rw [hj]; rfl, mono _ _ le⟩

theorem bounded (h : First P a) (B : Nat) : First (fun j => j < B ∧ P j) (clip B a) := by
  constructor
  · intro i hi
    obtain ⟨ha, lt⟩ := Option.filter_eq_some_iff.mp hi
    exact ⟨of_decide_eq_true lt, h.sound _ ha⟩
  · rintro i ⟨lt, hi⟩
    obtain ⟨j, hj, le⟩ := h.least _ hi
    exact ⟨j, Option.filter_eq_some_iff.mpr ⟨hj, decide_eq_true (by omega)⟩, le⟩

theorem select_ok {F : α → Nat → Prop} {seek : α → Option Nat} (gs : List α)
    (ok : ∀ g ∈ gs, First (F g) (seek g)) : First (fun k => ∃ g ∈ gs, F g k) (select seek gs) := by
  induction gs with
  | nil => constructor <;> simp [select]
  | cons g gs ih =>
    have rest := ih (fun j hj => ok j (by simp [hj]))
    apply ((ok g (by simp)).union rest).congr
    intro j
    simp [or_and_right, exists_or]

theorem quiet {B : Nat} (h : First (fun j => j < B ∧ P j) a) :
    a.getD B ≤ B ∧ ∀ j, j < a.getD B → ¬ P j := by
  cases a with
  | none =>
    refine ⟨Nat.le_refl _, fun j lt hj => ?_⟩
    obtain ⟨_, impossible, _⟩ := h.least j ⟨lt, hj⟩
    contradiction
  | some k =>
    have hk := (h.sound k rfl).1
    refine ⟨Nat.le_of_lt hk, fun j lt hj => ?_⟩
    change j < k at lt
    obtain ⟨i, e, le⟩ := h.least j ⟨by omega, hj⟩
    cases e
    omega
end First
end PolynomialRoots

namespace Execution
open PolynomialRoots (First)

def NoEvent (hit : Nat → Prop) (n : Nat) := ∀ i, i < n → ¬hit i

/-- Check whether 2^d more steps can be added. Returns the length and the number of checks.
    Candidates beyond the budget never call the check. -/
def probe (q : Nat → Bool) (budget : Nat) : Nat → Nat → Nat × Nat
  | 0, lo => (lo, 0)
  | d+1, lo =>
    let mid := lo + 2^d
    if mid ≤ budget then
      let next := probe q budget d (if q mid then mid else lo)
      (next.1, next.2+1)
    else probe q budget d lo

theorem probe_calls (q : Nat → Bool) (b d lo : Nat) :
    (probe q b d lo).2 ≤ d := by
  induction d generalizing lo with
  | zero => simp [probe]
  | succ d ih =>
    simp only [probe]
    split
    · exact Nat.succ_le_succ (ih _)
    · exact Nat.le.step (ih _)

theorem interval_is_safe {hit : Nat → Prop} {q : Nat → Bool} (b : Nat)
    (ok : ∀ k, k ≤ b → q k = true → NoEvent hit k)
    (d lo : Nat) (le : lo ≤ b) (safe : NoEvent hit lo) :
    (probe q b d lo).1 ≤ b ∧ NoEvent hit (probe q b d lo).1 := by
  induction d generalizing lo with
  | zero => exact ⟨le,safe⟩
  | succ d ih =>
    simp only [probe]
    split
    · next bound =>
      split
      · next yes => exact ih _ bound (ok _ bound yes)
      · exact ih _ le safe
    · exact ih _ le safe

theorem longest_interval {hit : Nat → Prop} {q : Nat → Bool} (b : Nat)
    (ok : ∀ k, k ≤ b → (q k = true ↔ NoEvent hit k))
    (d lo : Nat) (le : lo ≤ b) (safe : NoEvent hit lo)
    (cap : ∀ k, k ≤ b → NoEvent hit k → k < lo + 2^d) :
    let r := (probe q b d lo).1
    r ≤ b ∧ NoEvent hit r ∧ ∀ k, k ≤ b → NoEvent hit k → k ≤ r := by
  induction d generalizing lo with
  | zero =>
    refine ⟨le, safe, ?_⟩
    intro k hk h
    exact Nat.le_of_lt_succ (by simpa [probe] using cap k hk h)
  | succ d ih =>
    simp only [probe]
    split
    · next bound =>
      split
      · next yes =>
        apply ih _ bound ((ok _ bound).mp yes)
        intro k hk h
        have a := cap k hk h
        rw [Nat.pow_succ] at a
        omega
      · next no =>
        apply ih _ le safe
        intro k hk h
        apply Nat.lt_of_not_ge
        intro big
        exact no ((ok _ bound).mpr (fun i hi => h i (by omega)))
    · next over =>
      apply ih _ le safe
      intro k hk _
      omega

def search (q : Nat → Bool) (b : Nat) := probe q b (b.log2+1) 0

def found (q : Nat → Bool) (b : Nat) : Option Nat :=
  let k := (search q b).1
  if k < b then some k else none

theorem search_calls (q : Nat → Bool) (b : Nat) :
    (search q b).2 ≤ b.log2+1 := probe_calls ..

theorem find_first {hit : Nat → Prop} {q : Nat → Bool} {b : Nat}
    (ok : ∀ k, k ≤ b → (q k = true ↔ NoEvent hit k)) :
    First (fun i => i < b ∧ hit i) (found q b) := by
  have cap : b < 2^(b.log2+1) := Nat.lt_log2_self
  have best := longest_interval b ok (b.log2+1) 0 (Nat.zero_le _) (by intro i h; omega)
    (fun k le _ => by omega)
  change (search q b).1 ≤ b ∧ NoEvent hit (search q b).1 ∧
    (∀ k, k ≤ b → NoEvent hit k → k ≤ (search q b).1) at best
  obtain ⟨le,safe,top⟩ := best
  simp only [found]
  split
  · next lt =>
    constructor
    · intro i e
      cases e
      refine ⟨lt, ?_⟩
      apply Classical.byContradiction
      intro miss
      have bad := top ((search q b).1+1) lt (by
        intro j hj
        by_cases h : j = (search q b).1
        · exact h ▸ miss
        · exact safe j (by omega))
      omega
    · rintro i ⟨_,hi⟩
      refine ⟨_,rfl,?_⟩
      exact Nat.le_of_not_gt fun l => safe i l hi
  · next ge =>
    constructor
    · intro i e; contradiction
    · rintro i ⟨lt,hi⟩
      exact (safe i (by omega) hi).elim

/-- Unless the condition holds within the first k steps, the batched result equals sequential execution.
    A proof for any length follows from the one-step update. -/
theorem interval_correct (step : S → Step S E R) (x : S)
    (hit : Nat → Prop) (result : Nat → Result S E R)
    (start : result 0 = .empty x)
    (update : ∀ i, ¬hit i → result (i+1) = continuation step 1 (result i))
    (k : Nat) (safe : NoEvent hit k) : run step k x = result k := by
  induction k with
  | zero => exact start.symm
  | succ i ih =>
    rw [run_add, ih (fun j lt => safe j (by omega)), update i (safe i (by omega))]

/-! ## 4. Stopping when a target value is reached

Each time x increases by 1, add the square of the old x and switch the instruction position.
The caller decides what happens when the condition holds; it may output and continue.
-/

structure State where
  x : Nat
  sumSquares : Nat
  pc : Bool
  deriving DecidableEq, Repr

def next (s : State) : State := ⟨s.x+1, s.sumSquares+s.x*s.x, !s.pc⟩

/-- The sum of squares from 0 to n−1. -/
def squares : Nat → Nat
  | 0 => 0
  | n+1 => (n*(n+1)*(2*n+1))/6

theorem squares_succ (n : Nat) : squares (n+1) = squares n + n*n := by
  cases n with
  | zero => rfl
  | succ k =>
    simp only [squares]
    have eq : (k+1)*(k+1+1)*(2*(k+1)+1) =
        k*(k+1)*(2*k+1) + 6*((k+1)*(k+1)) := by grind
    rw [eq]
    omega

def advance (s : State) (i : Nat) : State :=
  ⟨s.x+i, s.sumSquares+(squares (s.x+i)-squares s.x),
    if i%2=0 then s.pc else !s.pc⟩

theorem advance_zero (s : State) : advance s 0 = s := by simp [advance]

theorem advance_next (s : State) (i : Nat) : advance s (i+1) = next (advance s i) := by
  have mono : squares s.x ≤ squares (s.x+i) := by
    induction i with
    | zero => exact Nat.le_refl _
    | succ i ih => rw [← Nat.add_assoc,squares_succ];omega
  simp only [advance,next,← Nat.add_assoc,squares_succ,State.mk.injEq]
  refine ⟨trivial,by omega,?_⟩
  split <;> split <;> simp_all <;> omega

abbrev Handler := State → Step State Nat Nat

def step (condition : Nat → Bool) (handler : Handler) (s : State) : Step State Nat Nat :=
  if condition s.x then handler s else .next (next s) true []

def ordinarySteps (s : State) (i : Nat) : Result State Nat Nat :=
  ⟨advance s i,none,i,i,[]⟩

def batchFor (condition : Nat → Bool) (handler : Handler)
    (test : State → Nat → Bool)
    (law : ∀ s k, test s k = true → NoEvent (fun i => condition (s.x+i) = true) k) :
    Batch (step condition handler) where
  choose n s := (search (test s) n).1
  result := ordinarySteps
  within n s := (interval_is_safe n (fun i _ => law s i) (n.log2+1) 0
    (Nat.zero_le _) (by intro i h; omega)).1
  correct n s := by
    have h := interval_is_safe n (fun i _ => law s i) (n.log2+1) 0
      (Nat.zero_le _) (by intro i hi; omega)
    refine interval_correct _ s _ (ordinarySteps s) ?_ ?_ _ h.2
    · simp [ordinarySteps,advance_zero,Result.empty]
    · intro i hi
      have f : condition (advance s i).x = false := Bool.eq_false_iff.mpr hi
      simp [ordinarySteps,continuation,step,f,run,Result.before,Result.empty,advance_next]

/-- If the target lies outside [x, x+k), k ordinary updates can be done at once. -/
def beforeTarget (target : Nat) (s : State) (k : Nat) :=
  decide (target < s.x ∨ s.x+k ≤ target)

theorem beforeTarget_iff (target : Nat) (s : State) (k : Nat) :
    beforeTarget target s k = true ↔ NoEvent (fun i => s.x+i = target) k := by
  unfold beforeTarget
  rw [decide_eq_true_eq]
  constructor
  · intro h j hj; omega
  · intro h
    by_cases p : target < s.x
    · exact .inl p
    · exact .inr (by
        have nh : ¬ target-s.x < k := fun hlt => h (target-s.x) hlt (by omega)
        omega)

def targetBatch (target : Nat) (handler : Handler) :=
  batchFor (fun x => decide (x = target)) handler (beforeTarget target)
    (by
      intro s k h i hi
      simpa using (beforeTarget_iff target s k).mp h i hi)

def halt : Handler := fun s => .stopped s 17 false false [s.x]

/-- When the run is known to stop, one search determines the final result. -/
def finish (b : Nat) (s : State) (k : Nat) : Result State Nat Nat :=
  let y := advance s k
  if k < b then ⟨y,some 17,k,k,[y.x]⟩ else ordinarySteps s k

def runToTarget (target b : Nat) (s : State) : Result State Nat Nat × Nat :=
  let r := search (beforeTarget target s) b
  (finish b s r.1, r.2)

theorem target_calls (target b : Nat) (s : State) :
    (runToTarget target b s).2 ≤ b.log2+1 := search_calls _ _

theorem target_correct (target b : Nat) (s : State) :
    (runToTarget target b s).1 = run (step (fun x => decide (x = target)) halt) b s := by
  let k := (search (beforeTarget target s) b).1
  let one := step (fun x => decide (x = target)) halt
  have le : k ≤ b := (targetBatch target halt).within b s
  have before : run one k s = ordinarySteps s k := (targetBatch target halt).correct b s
  have restart : run one b s = continuation one (b-k) (ordinarySteps s k) := by
    rw [← before, ← run_add, Nat.add_sub_of_le le]
  change finish b s k = run one b s
  rw [restart]
  simp only [finish]
  split
  · next h =>
    have first : First (fun i => i < b ∧ s.x+i = target) (found (beforeTarget target s) b) :=
      find_first (fun i _ => beforeTarget_iff target s i)
    have hit : (advance s k).x = target := (first.sound k (ite_eq_left h)).2
    have tick : one (advance s k) =
        .stopped (advance s k) 17 false false [(advance s k).x] := by
      simp [one,step,hit,halt]
    rw [show b-k = (b-k-1)+1 by omega]
    simp [continuation,ordinarySteps,run,tick,Result.before]
  · next h =>
    rw [show b-k = 0 by omega]
    simp [continuation,ordinarySteps,run,Result.empty,Result.before]


end Execution

/-! ## 5. The first time a polynomial value is divisible by a given power of 2

Coefficients are listed from low degree. For input starting at x, p(x+i) is converted to a
polynomial in i. Roots and non-roots are both searched in the same tree.

1. Define least-solution selection and polynomial conversion.
2. Double the precision of simple roots and reduce coefficients to the needed degree.
3. Define the meaning of the tree and prove when several digits can be advanced at once.
4. Combine these and prove the least solution correct.
-/

namespace PolynomialRoots
/-- The modulus for width w. -/
abbrev W (w : Nat) : Int := 2 ^ w
theorem weaken {k n : Nat} {x : Int} (h : k ≤ n) (d : W n ∣ x) : W k ∣ x := by
  obtain ⟨m, rfl⟩ := Nat.le.dest h
  exact Int.dvd_trans ⟨W m, Int.pow_add 2 k m⟩ d
theorem shadow {d x y : Int} (e : d ∣ x - y) : d ∣ x ↔ d ∣ y := by
  constructor
  · intro h
    simpa only [show x - (x - y) = y by omega] using Int.dvd_sub h e
  · intro h
    simpa using Int.dvd_add e h
theorem factor_shift (k a : Nat) (x : Int) : W k ∣ W a * x ↔ W (k-a) ∣ x := by
  by_cases h : a ≤ k
  · have e : W k = W a * W (k-a) := by rw [W, W, W, ← Int.pow_add, Nat.add_sub_of_le h]
    rw [e, Int.mul_dvd_mul_iff_left (Int.ne_of_gt (Int.pow_pos (by decide)))]
  · rw [show k-a = 0 by omega]
    exact iff_of_true (weaken (by omega) (Int.dvd_mul_right ..)) (by simp [W])

theorem odd_cancel {u : Int} (ho : u % 2 = 1) (w : Nat) (z : Int) : W w ∣ u*z ↔ W w ∣ z := by
  induction w generalizing z with
  | zero => simp [W]
  | succ w ih =>
    refine ⟨fun h => ?_, fun h => Int.dvd_mul_of_dvd_right h⟩
    have even : (2 : Int) ∣ u*z := weaken (k := 1) (by omega) h
    rw [Int.dvd_iff_emod_eq_zero, Int.mul_emod, ho] at even
    have hz : z = 2 * (z / 2) := by omega
    rw [show W (w+1) = 2 * W w by simp [W, Int.pow_succ, Int.mul_comm],
      hz, Int.mul_left_comm u, Int.mul_dvd_mul_iff_left (by decide : (2 : Int) ≠ 0)] at h
    rw [show W (w+1) = 2 * W w by simp [W, Int.pow_succ, Int.mul_comm], hz]
    exact Int.mul_dvd_mul (Int.dvd_refl 2) ((ih _).mp h)

theorem pow_ne (n : Nat) : W n ≠ 0 := Int.ne_of_gt (Int.pow_pos (by decide))
theorem tz_iff {x : Int} (nz : x ≠ 0) (k : Nat) : k ≤ x.trailingZeros ↔ W k ∣ x := by
  refine ⟨fun e => weaken e (Int.two_pow_trailingZeros_dvd nz), fun d => ?_⟩
  by_cases h : k ≤ x.trailingZeros
  · exact h
  · exact (Int.two_pow_trailingZeros_add_one_not_dvd nz (weaken (by omega) d)).elim
def valuation (n : Nat) (x : Int) := if x = 0 then n else min n x.trailingZeros
theorem valuation_iff (n k : Nat) (x : Int) : k ≤ valuation n x ↔ k ≤ n ∧ W k ∣ x := by
  by_cases z : x = 0
  · simp [z, valuation]
  · simp [valuation, z, Nat.le_min, tz_iff z]
theorem mod_preserves {k n : Nat} (le : k ≤ n) (x : Int) : W k ∣ x % W n ↔ W k ∣ x := by
  apply shadow
  apply weaken le
  exact ⟨-(x/W n), by rw [Int.mul_neg]; have := Int.emod_add_mul_ediv x (W n); omega⟩
end PolynomialRoots

namespace PolynomialRoots
/-! ## Shared polynomial operations -/
abbrev Poly := List Int
def eval : Poly → Int → Int
  | [], _ => 0
  | c :: p, x => c + x * eval p x

/-- c + (a + bX)P, shared by substitution and the Newton basis conversion. -/
def push (a b : Int) : Int → Poly → Poly
  | c, [] => [c]
  | c, u :: p => (c + a*u) :: push a b (b*u) p
theorem eval_push (a b c x : Int) (p : Poly) :
    eval (push a b c p) x = c + (a + b*x) * eval p x := by
  induction p generalizing c with
  | nil => simp [push, eval]
  | cons u p ih => rw [push, eval, ih, eval]; grind
def affine (a b : Int) : Poly → Poly
  | [] => []
  | c :: p => push a b c (affine a b p)
theorem eval_affine (p : Poly) (a b x : Int) : eval (affine a b p) x = eval p (a + b*x) := by
  induction p with
  | nil => rfl
  | cons c p ih => rw [affine, eval_push, ih, eval]
theorem length_push (p : Poly) (a b c : Int) : (push a b c p).length = p.length + 1 := by
  induction p generalizing c <;> simp_all [push]
theorem length_affine (p : Poly) (a b : Int) : (affine a b p).length = p.length := by
  induction p <;> simp_all [affine, length_push]
def reduce (n : Nat) (p : Poly) : Poly := p.map (· % W n)
theorem reduce_ok (p : Poly) (m x : Int) : m ∣ eval p x - eval (p.map (· % m)) x := by
  induction p with
  | nil => simp [eval]
  | cons a p ih =>
    obtain ⟨q,hq⟩ := ih
    have := Int.emod_add_mul_ediv a m
    refine ⟨x*q+a/m,?_⟩
    rw [List.map_cons,eval,eval]
    grind

theorem eval_reduce (n : Nat) (p : Poly) (x : Int) : W n ∣ eval (reduce n p) x - eval p x := by
  rw [← Int.neg_sub]
  exact Int.dvd_neg.mpr (reduce_ok p (W n) x)

-- Substituting 2X or 1+2X makes every coefficient except the constant even.
def EvenCoeffs (p : Poly) : Prop := ∀ c ∈ p, (2 : Int) ∣ c
instance (p : Poly) : Decidable (EvenCoeffs p) := by
  unfold EvenCoeffs
  infer_instance
private theorem tail_push {p : Poly} (h : EvenCoeffs p.tail) (a c : Int) :
    EvenCoeffs (push a 2 c p).tail := by
  induction p generalizing c with
  | nil => simp [push, EvenCoeffs]
  | cons u p ih =>
    change EvenCoeffs p at h
    change EvenCoeffs (push a 2 (2*u) p)
    cases p with
    | nil => simp [push, EvenCoeffs]
    | cons v p =>
      have ev := h v (by simp)
      have rest := ih (fun z hz => h z (by simp_all)) (2*u)
      rw [push]
      exact List.forall_mem_cons.mpr
        ⟨Int.dvd_add (Int.dvd_mul_right _ _) (Int.dvd_mul_of_dvd_right ev), rest⟩

theorem tail_affine (a : Int) (p : Poly) : EvenCoeffs (affine a 2 p).tail := by
  induction p with
  | nil => simp [affine, EvenCoeffs]
  | cons c p ih => exact tail_push ih a c
def divide (s : Nat) (p : Poly) : Poly := p.map (· / W s)
theorem eval_divide {s : Nat} {p : Poly} (h : ∀ c ∈ p, W s ∣ c) (x : Int) :
    eval p x = W s * eval (divide s p) x := by
  induction p with
  | nil => simp [divide, eval]
  | cons a p ih =>
    obtain ⟨ha, hp⟩ := List.forall_mem_cons.mp h
    change a + x * eval p x = W s * (a / W s + x * eval (divide s p) x)
    rw [ih hp, Int.mul_add, Int.mul_ediv_cancel' ha]
    grind
theorem eval_half (p : Poly) (x : Int) (h : EvenCoeffs p) :
    eval p x = 2 * eval (p.map (· / 2)) x := by exact eval_divide (s:=1) h x
theorem eval_parity (p : Poly) (x : Int) (h : EvenCoeffs p.tail) :
    (2 : Int) ∣ eval p x ↔ (2 : Int) ∣ p.headD 0 := by
  cases p with
  | nil => rfl
  | cons c p =>
    rw [eval, eval_half p x h]
    simp only [List.headD_cons]
    exact shadow ⟨x * eval (p.map (· / 2)) x, by grind⟩

/-! ### Extracting a common factor at once -/
def content (n : Nat) : Poly → Nat
  | [] => n
  | a :: p => min (valuation n a) (content n p)
theorem content_iff (n k : Nat) (p : Poly) : k ≤ content n p ↔ k ≤ n ∧ ∀ c ∈ p, W k ∣ c := by
  induction p with
  | nil => simp [content]
  | cons a p ih =>
    simp only [content, Nat.le_min, valuation_iff, ih, List.forall_mem_cons]
    grind

/-- Remove zeros at the high-degree end of the coefficients. -/
def trim : Poly → Poly
  | [] => []
  | a :: p =>
    let q := trim p
    if a = 0 ∧ q = [] then [] else a :: q
theorem eval_trim (p : Poly) (x : Int) : eval (trim p) x = eval p x := by
  induction p with
  | nil => rfl
  | cons a p ih =>
    rw [trim, eval, ← ih]
    dsimp only
    split
    · next h => rw [h.1, h.2]; simp [eval]
    · rfl

/-- One more than the highest degree with an odd coefficient; 0 if all are even. -/
def topOdd : Poly → Nat
  | [] => 0
  | a :: p =>
    let i := topOdd p
    if i > 0 then i+1 else if a%2 = 1 then 1 else 0

/-! ### Returning roots as congruence classes
Searching the same tree from a different start can reuse the result of classes.
-/
structure Coset where
  base : Int
  bits : Nat
  deriving Repr, DecidableEq

namespace Coset
def Contains (c : Coset) (x : Int) := W c.bits ∣ x - c.base
def delay (c : Coset) (start : Int) := ((c.base - start) % W c.bits).toNat
theorem delay_first (c : Coset) (start : Int) :
    First (fun i => c.Contains (start+i)) (some (c.delay start)) := by
  let m := W c.bits
  have pos : 0 < m := Int.pow_pos (by decide)
  have nn := Int.emod_nonneg (c.base-start) (Int.ne_of_gt pos)
  have lt := Int.emod_lt_of_pos (c.base-start) pos
  have decomp := Int.emod_add_mul_ediv (c.base-start) m
  have hit : c.Contains (start+c.delay start) := by
    refine ⟨-((c.base-start) / m), ?_⟩
    change start + ↑((c.base-start) % m).toNat - c.base = m * _
    rw [Int.mul_neg]
    omega
  constructor
  · rintro i e; cases e; exact hit
  · intro i hi
    refine ⟨_, rfl, ?_⟩
    have d : m ∣ (c.delay start : Int) - i := by
      obtain ⟨q, h⟩ := Int.dvd_sub hit hi
      exact ⟨q, by unfold m; omega⟩
    have small : (c.delay start : Int) < m := by unfold delay; exact Int.toNat_of_nonneg nn ▸ lt
    by_cases h : c.delay start ≤ i
    · exact h
    · have := Int.le_of_dvd (by omega) d
      omega
end Coset

def nextRoot (cs : List Coset) (start : Int) : Option Nat :=
  select (fun c => some (c.delay start)) cs
end PolynomialRoots

namespace PolynomialRoots
/-! ## Doubling the precision of a simple root
If the derivative at a root given mod 2 is odd, all roots of that parity form one congruence class.
A representative is found without building a tree. Each update reduces both the root and the inverse.
-/

namespace Factor
/-- The precision used at each stage at run time. Only the last stage is clipped to the limit. -/
def schedule (k n : Nat) : List Nat :=
  if 1 ≤ k ∧ k < n then
    if 2*k < n then 2*k :: schedule (2*k) n else [n]
  else []
termination_by n-k
decreasing_by omega

theorem schedule_bound (k n : Nat) (ok : 1 ≤ k ∧ k < n) :
    let xs := schedule k n
    xs.sum + 2*k < 3*n ∧ k*2^(xs.length-1) < n := by
  rw [schedule,ite_eq_left ok]
  split
  · next h =>
    have e := schedule_bound (2*k) n ⟨by omega,h⟩
    have pos : (schedule (2*k) n).length > 0 := by
      rw [schedule,ite_eq_left (by omega)]; split <;> simp
    simp only [List.sum_cons,List.length_cons,Nat.add_sub_cancel]
    refine ⟨by omega,?_⟩
    have a := e.2
    rw [Nat.mul_assoc,Nat.mul_left_comm 2 k,← Nat.pow_succ', Nat.succ_eq_add_one,Nat.sub_add_cancel pos] at a
    exact a
  · simp; omega
termination_by n-k
decreasing_by omega

theorem rounds_le (n : Nat) : (schedule 1 n).length ≤ (n-1).log2+1 := by
  by_cases h : 1<n
  · have e := (schedule_bound 1 n ⟨Nat.le_refl _,h⟩).2
    rw [Nat.one_mul] at e
    have := (Nat.le_log2 (show n-1 ≠ 0 by omega)).mpr (Nat.le_sub_one_of_lt e)
    omega
  · rw [schedule,ite_eq_right (by omega)]; simp
end Factor

namespace Hensel

-- One Horner evaluation gives both the value and the derivative.
private def jet : Poly → Int → Int × Int
  | [], _ => (0, 0)
  | c :: p, x =>
    let z := jet p x
    (c + x*z.1, z.1 + x*z.2)
def slope (p : Poly) (x : Int) := (jet p x).2
theorem slope_cons (c : Int) (p : Poly) (x : Int) :
    slope (c :: p) x = eval p x + x * slope p x := by
  have h : (jet p x).1 = eval p x := by induction p <;> simp_all [jet, eval]
  simp only [slope, jet, h]
theorem taylor (p : Poly) (x h : Int) :
    (∃ q, eval p (x+h) = eval p x + slope p x*h + h*h*q) ∧
    (∃ r, slope p (x+h) = slope p x + h*r) := by
  induction p with
  | nil => exact ⟨⟨0, by simp [eval, slope, jet]⟩, ⟨0, by simp [slope, jet]⟩⟩
  | cons c p ih =>
    obtain ⟨⟨q, hq⟩, ⟨r, hr⟩⟩ := ih
    exact ⟨⟨slope p x + (x+h)*q, by simp only [eval, slope_cons, hq]; grind⟩,
           ⟨2*slope p x + h*q + (x+h)*r, by simp only [slope_cons, hq, hr]; grind⟩⟩

structure Good (p : Poly) (d x v : Int) : Prop where
  root : d ∣ eval p x
  inv : d ∣ 1 - slope p x * v
private theorem trim {p : Poly} {d x v : Int} (ok : Good p d x v) : Good p d (x % d) (v % d) := by
  let h := -(d * (x / d))
  have ex : x % d = x+h := by have := Int.emod_add_mul_ediv x d; unfold h; omega
  have ev : v % d = v-d*(v/d) := by have := Int.emod_add_mul_ediv v d; omega
  obtain ⟨⟨q, hq⟩, ⟨r, hr⟩⟩ := taylor p x h
  constructor
  · rw [ex, hq]
    refine Int.dvd_add (Int.dvd_add ok.root ?_) ?_
    · exact ⟨-(x/d)*slope p x, by unfold h; grind⟩
    · exact ⟨-(x/d)*h*q, by unfold h; grind⟩
  · apply (shadow (y := 1 - slope p x*v) ?_).mpr ok.inv
    refine ⟨(x/d)*r*v + slope p (x%d)*(v/d), ?_⟩
    rw [ev, ex, hr]
    unfold h
    grind

-- Each Horner stage reduces the value and the derivative mod m.
private def jetMod (m x : Int) : Poly → Int × Int
  | [] => (0,0)
  | c :: p =>
    let z := jetMod m x p
    ((c%m + x*z.1) % m, (z.1 + x*z.2) % m)
theorem mul_mod (a b m : Int) : a%m * b % m = a*b % m := by
  rw [Int.mul_emod, Int.emod_emod, ← Int.mul_emod]
private theorem mul_mod' (a b m : Int) : a * (b%m) % m = a*b % m := by
  rw [Int.mul_comm, mul_mod, Int.mul_comm]
private theorem jet_mod (p : Poly) (m x : Int) :
    jetMod m (x%m) p = (eval p x % m, slope p x % m) := by
  have horner (c y : Int) : (c + x%m * (y%m)) % m = (c+x*y)%m := by
    rw [← Int.add_emod_emod c, mul_mod, mul_mod', Int.add_emod_emod]
  induction p with
  | nil => simp [jetMod, eval, slope, jet]
  | cons c p ih => simp only [jetMod, ih, eval, slope_cons, Int.emod_add_emod, horner]
private def atMod (p : Poly) (m x v : Int) : Int × Int :=
  let y := (x - (jetMod m (x%m) p).1 * v % m) % m
  let z := (jetMod m y p).2
  (y, v * ((2 - z*v % m) % m) % m)
private theorem atMod_eq (p : Poly) (d x v : Int) :
    atMod p d x v =
      let y := x + -(eval p x * v)
      (y % d, (v * (2 - slope p y * v)) % d) := by
  simp only [atMod, jet_mod, mul_mod, mul_mod', Int.sub_emod_emod]
  rfl
private theorem refine_ok {p : Poly} {d m x v : Int} (ok : Good p d x v)
    (lo : d ∣ m) (hi : m ∣ d*d) :
    Good p m (atMod p m x v).1 (atMod p m x v).2 ∧ d ∣ (atMod p m x v).1 - x := by
  rw [atMod_eq]
  let h := -(eval p x * v)
  let y := x+h
  have hd : d ∣ h := Int.dvd_neg.mpr (Int.dvd_mul_of_dvd_left ok.root)
  obtain ⟨⟨q, hq⟩, ⟨r, hr⟩⟩ := taylor p x h
  have inv : d ∣ 1 - slope p y * v := by
    rw [show slope p y = slope p x + h*r from hr,
        show 1 - (slope p x+h*r)*v = 1 - slope p x*v - h*(r*v) by grind]
    exact Int.dvd_sub ok.inv (Int.dvd_mul_of_dvd_left hd)
  constructor
  · apply trim
    constructor
    · have main := Int.mul_dvd_mul ok.root ok.inv
      have rest : d*d ∣ h*h*q := Int.dvd_mul_of_dvd_left (Int.mul_dvd_mul hd hd)
      change m ∣ eval p (x+h)
      rw [hq, show eval p x + slope p x*h = eval p x*(1-slope p x*v) by unfold h; grind]
      exact Int.dvd_trans hi (Int.dvd_add main rest)
    · change m ∣ 1 - slope p y * (v * (2 - slope p y * v))
      rw [show 1 - slope p y * (v * (2 - slope p y * v)) =
          (1-slope p y*v)*(1-slope p y*v) by grind]
      exact Int.dvd_trans hi (Int.mul_dvd_mul inv inv)
  · change d ∣ y % m - x
    have h := Int.emod_add_mul_ediv y m
    rw [show y%m-x = -(eval p x*v) - m*(y/m) by unfold y at *; omega]
    exact Int.dvd_sub hd (Int.dvd_mul_of_dvd_left lo)

def step (p : Poly) (d x v : Int) := atMod p (d*d) x v
theorem double {p : Poly} {d x v : Int} (ok : Good p d x v) :
    Good p (d*d) (step p d x v).1 (step p d x v).2 ∧ d ∣ (step p d x v).1 - x :=
  refine_ok ok (Int.dvd_mul_right ..) (Int.dvd_refl _)
private def runLift (p : Poly) (k n : Nat) (x v : Int) :=
  (Factor.schedule k n).foldl (fun z t => atMod p (W t) z.1 z.2) (x,v)
def lift (p : Poly) (a : Int) (rounds : Nat) := runLift p 1 (2^rounds) a 1
private theorem even_trans {x y z : Int} (a : W 1 ∣ x-y) (b : (2 : Int) ∣ y-z) :
    (2 : Int) ∣ x-z := by
  change (2 : Int) ∣ x-y at a
  omega
private theorem lift_ok {p : Poly} {k n : Nat} {x v : Int}
    (seed : Good p (W k) x v) (pos : 1 ≤ k) (le : k ≤ n) :
    let z := runLift p k n x v
    Good p (W n) z.1 z.2 ∧ (2 : Int) ∣ z.1 - x := by
  unfold runLift
  rw [Factor.schedule]
  split
  · have next (t : Nat) (lo : k ≤ t) (hi : t ≤ 2*k) :=
      refine_ok seed (weaken lo (Int.dvd_refl _))
        (weaken hi (by rw [Nat.two_mul,W,Int.pow_add]; exact Int.dvd_refl _))
    split
    · next h =>
      obtain ⟨good,near⟩ := next (2*k) (by omega) (Nat.le_refl _)
      obtain ⟨a,b⟩ := lift_ok good (by omega) (Nat.le_of_lt h)
      exact ⟨a,even_trans b (weaken pos near)⟩
    · obtain ⟨a,b⟩ := next n le (by omega)
      exact ⟨a,weaken pos b⟩
  · have := show k=n by omega
    subst n; exact ⟨seed,by simp⟩
termination_by n-k
decreasing_by omega

def root (p : Poly) (a : Int) (w : Nat) : Coset := ⟨(runLift p 1 w a 1).1 % W w,w⟩
theorem root_iff {p : Poly} {a : Int} (seed : Good p 2 a 1) {w : Nat} (pos : 0 < w)
    (x : Int) : (root p a w).Contains x ↔ (2 : Int) ∣ x-a ∧ W w ∣ eval p x := by
  let z := runLift p 1 w a 1
  obtain ⟨ok,near⟩ := lift_ok (k:=1) seed (Nat.le_refl _) pos
  have good : Good p (W w) (z.1 % W w) (z.2 % W w) := trim ok
  let b := z.1 % W w
  have same : (2 : Int) ∣ b-a := by
    have h : W w ∣ z.1 - b := ⟨z.1 / W w, by
      have := Int.emod_add_mul_ediv z.1 (W w); unfold b; omega⟩
    change (2 : Int) ∣ z.1 - a at near
    have e := Int.dvd_sub near (weaken (k := 1) pos h)
    rwa [show z.1 - a - (z.1 - b) = b-a by omega] at e
  let t := x-b
  obtain ⟨q, hq⟩ := (taylor p b t).1
  have link : W w ∣ eval p x ↔ W w ∣ (slope p b + t*q)*t := by
    apply shadow
    rw [show b+t = x by unfold t; omega] at hq
    rw [hq, show eval p b + slope p b*t + t*t*q - (slope p b + t*q)*t = eval p b by grind]
    exact good.root
  change W w ∣ x-b ↔ _
  rw [link]
  constructor
  · intro h
    exact ⟨even_trans (weaken (k := 1) pos h) same,
           Int.dvd_mul_of_dvd_right h⟩
  · rintro ⟨h, u⟩
    have odd : (slope p b + t*q) % 2 = 1 := by
      have inv : (2 : Int) ∣ 1 - slope p b * (z.2 % W w) := weaken (k := 1) pos good.inv
      have st : slope p b % 2 = 1 := by
        by_cases e : slope p b % 2 = 0
        · have d : (2 : Int) ∣ slope p b * (z.2 % W w) :=
            Int.dvd_mul_of_dvd_left (Int.dvd_iff_emod_eq_zero.mpr e)
          omega
        · omega
      have d : (2 : Int) ∣ t*q := Int.dvd_mul_of_dvd_left (by unfold t; omega)
      omega
    exact (odd_cancel odd w t).mp u
end Hensel
end PolynomialRoots

namespace PolynomialRoots
/-! ## Monic division and the falling factorial basis
The leading coefficient 1 of the divisor Q is not stored. One Horner stage updates the remainder;
passing the extracted digit through the same stage again also gives the remainder by Q².
-/
structure Monic where
  lower : Poly
  deriving Repr, DecidableEq

namespace Monic
def degree (q : Monic) := q.lower.length
def coefficients (q : Monic) := q.lower ++ [1]
def parse (p : Poly) : Option Monic :=
  if p.getLast? = some 1 then some ⟨p.dropLast⟩ else none
theorem parse_iff (p : Poly) (q : Monic) : parse p = some q ↔ p = q.coefficients := by
  by_cases zero : p = []
  · simp [zero, parse, coefficients]
  · conv => lhs; rw [← List.dropLast_concat_getLast zero]
    conv => rhs; rw [← List.dropLast_concat_getLast zero]
    cases q
    simp [parse, coefficients]
    grind
private theorem snoc (p : Poly) (a x : Int) : eval (p ++ [a]) x = eval p x + x^p.length * a := by
  induction p with
  | nil => simp [eval]
  | cons b p ih =>
    rw [List.cons_append, eval, eval, ih, List.length_cons, Int.pow_succ]
    grind
private def cancel (c m : Int) : Poly → Poly → Poly
  | x::p, y::q => (x-c*y)%m :: cancel c m p q
  | _, _ => []
private theorem cancel_ok (c m x : Int) (p q : Poly) (h : p.length = q.length) :
    (cancel c m p q).length = q.length ∧
    m ∣ eval p x - c*eval q x - eval (cancel c m p q) x := by
  induction p generalizing q with
  | nil => cases q <;> simp_all [eval,cancel]
  | cons a p ih =>
    cases q with
    | nil => simp at h
    | cons b q =>
      obtain ⟨len,t,ht⟩ := ih q (by simpa using h)
      have := Int.emod_add_mul_ediv (a-c*b) m
      refine ⟨by simp [cancel,len], x*t+(a-c*b)/m, ?_⟩
      simp only [eval,cancel]
      grind

/-- m = 0 is unbounded integer arithmetic. m = W w reduces to w bits after each update. -/
def step (q : Monic) (m root a : Int) (r : Poly) : Int × Poly :=
  let p := push (-root) 1 a r
  if r.length < q.degree then (0, p.map (· % m)) else
  let c := p.getLast?.getD 0
  (c, cancel c m p.dropLast q.lower)
theorem step_ok (q : Monic) (m root a x : Int) (r : Poly) (fit : r.length ≤ q.degree) :
    let z := q.step m root a r
    z.2.length = min q.degree (r.length+1) ∧
    m ∣ a + (x-root)*eval r x - (eval q.coefficients x * z.1 + eval z.2 x) := by
  let p := push (-root) 1 a r
  have len : p.length = r.length+1 := length_push ..
  have val : eval p x = a+(x-root)*eval r x := by unfold p; rw [eval_push]; grind
  unfold step
  dsimp only
  split
  · next lt =>
    refine ⟨by simp [length_push, Nat.min_eq_right lt], ?_⟩
    simpa [val] using reduce_ok p m x
  · next full =>
    have sz : p.dropLast.length = q.lower.length := by
      rw [List.length_dropLast, len, Nat.add_sub_cancel]
      exact Nat.le_antisymm fit (Nat.le_of_not_gt full)
    have nz : p ≠ [] := by intro e; rw [e] at len; simp at len
    let c := p.getLast?.getD 0
    have dec : eval p x = eval p.dropLast x + x^q.lower.length*c := by
      have e := snoc p.dropLast (p.getLast nz) x
      rw [List.dropLast_concat_getLast, sz] at e
      simpa [c,List.getLast?_eq_some_getLast nz] using e
    have qx : eval q.coefficients x = eval q.lower x + x^q.lower.length := by
      simp [coefficients, snoc]
    obtain ⟨size,t,ht⟩ := cancel_ok c m x p.dropLast q.lower sz
    refine ⟨size.trans (Nat.min_eq_left (by omega : q.degree ≤ r.length+1)).symm,t,?_⟩
    change a + (x-root)*eval r x -
      (eval q.coefficients x*c + eval (cancel c m p.dropLast q.lower) x) = _
    grind

def evalAt (root : Nat → Int) : Poly → Nat → Int → Int
  | [], _, _ => 0
  | a :: p, i, x => a+(x-root i)*evalAt root p (i+1) x
private theorem evalAt_zero (p : Poly) (i : Nat) (x : Int) :
    evalAt (fun _ => 0) p i x = eval p x := by
  induction p generalizing i <;> simp_all [evalAt, eval]
def sweep (next : α → Nat → Int → α) (init : α) (p : Poly) (i : Nat) :=
  (p.zipIdx i).reverse.foldl (fun s t => next s t.2 t.1) init
private theorem sweep_cons (next : α → Nat → Int → α) (init : α) (p : Poly) (i : Nat) (a : Int) :
    sweep next init (a::p) i = next (sweep next init p (i+1)) i a := by
  simp [sweep, List.zipIdx_cons]

/-- Ordinary division. The quotient is also listed from low degree, with no zeros beyond its degree. -/
private def divStep (q : Monic) (s : Poly × Poly) (_ : Nat) (a : Int) :=
  let y := q.step 0 0 a s.2
  (if s.2.length < q.degree then s.1 else y.1 :: s.1, y.2)
def divMod (q : Monic) (p : Poly) := sweep q.divStep ([],[]) p 0
private theorem div_spec (q : Monic) (p : Poly) (i : Nat) :
    let s := sweep q.divStep ([],[]) p i
    s.1.length = p.length - q.degree ∧ s.2.length = min q.degree p.length ∧
      ∀ x, eval p x = eval q.coefficients x * eval s.1 x + eval s.2 x := by
  induction p generalizing i with
  | nil => simp [sweep, eval]
  | cons a p ih =>
    let s := sweep q.divStep ([],[]) p (i+1)
    obtain ⟨u,v,e⟩ := ih (i+1)
    have lu : s.1.length = p.length - q.degree := u
    have lv : s.2.length = min q.degree p.length := v
    have eq (x : Int) : eval p x = eval q.coefficients x * eval s.1 x + eval s.2 x := e x
    let z := q.step 0 0 a s.2
    have fit : s.2.length ≤ q.degree := by omega
    have len : z.2.length = min q.degree (s.2.length+1) := (step_ok q 0 0 a 0 _ fit).1
    have stepEq (x : Int) :
        a + x*eval s.2 x = eval q.coefficients x*z.1 + eval z.2 x := by
      have t := (step_ok q 0 0 a x _ fit).2
      simpa [z, Int.sub_eq_zero] using t
    rw [sweep_cons]
    change (q.divStep s i a).1.length = _ ∧ (q.divStep s i a).2.length = _ ∧ _
    simp only [divStep, List.length_cons]
    refine ⟨?_, by change z.2.length = _; omega, ?_⟩
    · split <;> (try simp) <;> omega
    · intro x
      have a1 := eq x
      have a2 := stepEq x
      change eval (a::p) x = eval q.coefficients x *
        eval (if s.2.length < q.degree then s.1 else z.1::s.1) x + eval z.2 x
      rw [eval]
      split
      · next short =>
        have zero : s.1 = [] := List.eq_nil_of_length_eq_zero (by omega)
        have digit : z.1 = 0 := by simp [z, step, short]
        rw [zero,eval] at a1 ⊢
        grind
      · rw [eval]; grind

theorem divMod_exact (q : Monic) (p : Poly) :
    (q.divMod p).1.length = p.length - q.degree ∧
    (q.divMod p).2.length = min q.degree p.length ∧
    ∀ x, eval p x = eval q.coefficients x * eval (q.divMod p).1 x + eval (q.divMod p).2 x :=
  q.div_spec p 0

/-- Update the second remainder only when asked. The product Q² is never expanded. -/
private def next (q : Monic) (m : Int) (root : Nat → Int) (two : Bool)
    (s : Poly × Poly) (i : Nat) (a : Int) : Poly × Poly :=
  let z := q.step m (root i) a s.2
  (if two then (q.step m (root i) z.1 s.1).2 else [], z.2)
def remainder (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) : Poly :=
  (sweep (q.next m root false) ([],[]) p 0).2
def squarePass (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) : Poly × Poly :=
  sweep (q.next m root true) ([],[]) p 0
/-- Take falling factorial coefficients in descending order and run one round of division by Q² in the low t bits. -/
def squarePassLow (q : Monic) (t : Nat) (inputs : List (Int × Nat)) :=
  let mask := 2^t-1
  let pass := q.next (W t) (fun i => ↑(i &&& mask : Nat)) true
  inputs.foldl (fun z (a,i) => pass z i ↑(a.toNat &&& mask : Nat)) ([],[])
private theorem same (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) (i : Nat) :
    (sweep (q.next m root true) ([],[]) p i).2 = (sweep (q.next m root false) ([],[]) p i).2 := by
  induction p generalizing i with
  | nil => rfl
  | cons a p ih => simp only [sweep_cons, next, ih]
private theorem square_spec (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) (i : Nat) :
    let z := sweep (q.next m root true) ([],[]) p i
    z.1.length ≤ q.degree ∧ z.2.length ≤ q.degree ∧ ∃ s : Poly, ∀ x,
      m ∣ evalAt root p i x -
      (eval q.coefficients x * (eval q.coefficients x * eval s x + eval z.1 x) + eval z.2 x) := by
  induction p generalizing i with
  | nil => exact ⟨Nat.zero_le _,Nat.zero_le _,[],by simp [eval,evalAt,sweep]⟩
  | cons a p ih =>
    let z := sweep (q.next m root true) ([],[]) p (i+1)
    obtain ⟨u,v,s,e⟩ := ih (i+1)
    let l := q.step m (root i) a z.2
    let t := q.step m (root i) l.1 z.1
    have lo (x : Int) := step_ok q m (root i) a x z.2 v
    have hi (x : Int) := step_ok q m (root i) l.1 x z.1 u
    rw [sweep_cons]
    refine ⟨?_, ?_, push (-(root i)) 1 t.1 s, ?_⟩
    · exact Nat.le_trans (Nat.le_of_eq (hi 0).1) (Nat.min_le_left ..)
    · exact Nat.le_trans (Nat.le_of_eq (lo 0).1) (Nat.min_le_left ..)
    · intro x
      obtain ⟨b,hb⟩ := e x
      obtain ⟨c,hc⟩ := (lo x).2
      obtain ⟨d,hd⟩ := (hi x).2
      refine ⟨(x-root i)*b + c + eval q.coefficients x*d, ?_⟩
      change evalAt root p (i+1) x -
        (eval q.coefficients x * (eval q.coefficients x * eval s x + eval z.1 x) + eval z.2 x) = _ at hb
      change a+(x-root i)*eval z.2 x - (eval q.coefficients x*l.1 + eval l.2 x) = _ at hc
      change l.1+(x-root i)*eval z.1 x - (eval q.coefficients x*t.1 + eval t.2 x) = _ at hd
      change evalAt root (a::p) i x - (eval q.coefficients x *
        (eval q.coefficients x * eval (push (-(root i)) 1 t.1 s) x + eval t.2 x) + eval l.2 x) = _
      rw [evalAt, eval_push]
      grind

theorem squarePass_exact (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) :
    let z := q.squarePass m root p
    z.1.length ≤ q.degree ∧ z.2.length ≤ q.degree ∧ ∃ s : Poly, ∀ x,
      m ∣ evalAt root p 0 x -
      (eval q.coefficients x * (eval q.coefficients x * eval s x + eval z.1 x) + eval z.2 x) :=
  q.square_spec m root p 0
theorem remainder_exact (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) :
    (q.remainder m root p).length ≤ q.degree ∧ ∃ s : Poly, ∀ x,
      m ∣ evalAt root p 0 x - (eval q.coefficients x * eval s x + eval (q.remainder m root p) x) := by
  unfold remainder
  generalize 0 = i
  induction p generalizing i with
  | nil => exact ⟨Nat.zero_le _, [], by simp [eval,evalAt,sweep]⟩
  | cons a p ih =>
    let r := (sweep (q.next m root false) ([],[]) p (i+1)).2
    obtain ⟨le,s,e⟩ := ih (i+1)
    let z := q.step m (root i) a r
    have ok (x : Int) := step_ok q m (root i) a x r le
    rw [sweep_cons]
    refine ⟨Nat.le_trans (Nat.le_of_eq (ok 0).1) (Nat.min_le_left ..), push (-(root i)) 1 z.1 s, ?_⟩
    intro x
    obtain ⟨b,hb⟩ := e x
    obtain ⟨c,hc⟩ := (ok x).2
    change evalAt root p (i+1) x - (eval q.coefficients x * eval s x + eval r x) = _ at hb
    change a+(x-root i)*eval r x - (eval q.coefficients x*z.1 + eval z.2 x) = _ at hc
    refine ⟨(x-root i)*b+c, ?_⟩
    change evalAt root (a::p) i x - (eval q.coefficients x * eval (push (-(root i)) 1 z.1 s) x +
      eval z.2 x) = _
    rw [evalAt,eval_push]
    grind

theorem square_remainder (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) :
    (q.squarePass m root p).2 = q.remainder m root p := same ..
theorem reduction (q : Monic) (p : Poly) (w : Nat) (x : Int) (h : W w ∣ eval q.coefficients x) :
    W w ∣ eval p x - eval (q.remainder (W w) (fun _ => 0) p) x := by
  obtain ⟨s,e⟩ := (q.remainder_exact (W w) (fun _ => 0) p).2
  have a := e x
  rw [evalAt_zero] at a
  obtain ⟨u,hu⟩ := Int.dvd_add a (Int.dvd_mul_of_dvd_left h : W w ∣ eval q.coefficients x * eval s x)
  exact ⟨u, by omega⟩
private theorem step_range (q : Monic) (root a : Int) (r : Poly) {m : Int} (pos : 0 < m) :
    ∀ b ∈ (q.step m root a r).2, 0 ≤ b ∧ b < m := by
  have range (c : Int) : 0 ≤ c%m ∧ c%m < m :=
    ⟨Int.emod_nonneg _ (Int.ne_of_gt pos), Int.emod_lt_of_pos _ pos⟩
  have bounded (c : Int) (p t : Poly) : ∀ b ∈ cancel c m p t, 0 ≤ b ∧ b < m := by
    induction p generalizing t with
    | nil => simp [cancel]
    | cons d p ih =>
      cases t with
      | nil => simp [cancel]
      | cons y t => rw [cancel, List.forall_mem_cons]; exact ⟨range _, ih t⟩
  unfold step
  dsimp only
  split
  · simpa using fun b (_ : b ∈ push (-root) 1 a r) => range b
  · exact bounded _ _ _

theorem square_range (q : Monic) {m : Int} (pos : 0 < m) (root : Nat → Int) (p : Poly) :
    let z := q.squarePass m root p
    ∀ b ∈ z.1 ++ z.2, 0 ≤ b ∧ b < m := by
  cases p with
  | nil => simp [squarePass,sweep]
  | cons a p =>
    simp only [squarePass, sweep_cons, next, ite_true, List.mem_append]
    intro b hb
    rcases hb with l | r
    · exact step_range _ _ _ _ pos _ l
    · exact step_range _ _ _ _ pos _ r

theorem source_steps (p : Poly) (i : Nat) : (p.zipIdx i).reverse.length = p.length := by simp

/-- Build (X-a)Q without its leading coefficient 1. -/
def timesLinear (q : Monic) (a : Int) : Monic := ⟨(push (-a) 1 0 q.coefficients).dropLast⟩
private theorem timesLinear_eq (q : Monic) (a : Int) :
    (q.timesLinear a).coefficients = push (-a) 1 0 q.coefficients := by
  suffices ∀ (p : Poly) (c : Int), (push (-a) 1 c (p++[1])).dropLast ++ [1] =
      push (-a) 1 c (p++[1]) from this _ _
  intro p c
  induction p generalizing c with
  | nil => simp [push]
  | cons b p ih =>
    rw [List.cons_append, push]
    have nz : push (-a) 1 (1*b) (p ++ [1]) ≠ [] := by
      intro h
      have l := length_push (p++[1]) (-a) 1 (1*b)
      rw [h] at l; simp at l
    rw [List.dropLast_cons_of_ne_nil nz, List.cons_append, ih]

theorem timesLinear_degree (q : Monic) (a : Int) :
    (q.timesLinear a).degree = q.degree+1 := by
  have := congrArg List.length (timesLinear_eq q a)
  simp only [length_push, coefficients, List.length_append, List.length_cons, List.length_nil] at this
  unfold degree
  omega

/-- X(X−1) is even on all integers. Only the remainder after dividing by its w-th power is kept for width w. -/
def nullPoly : Nat → Monic
  | 0 => ⟨[]⟩
  | w+1 => ((nullPoly w).timesLinear 1).timesLinear 0
theorem null_degree (w : Nat) : (nullPoly w).degree = 2*w := by
  induction w with
  | zero => rfl
  | succ w ih => rw [nullPoly, timesLinear_degree, timesLinear_degree, ih]; omega
theorem null_zero (w : Nat) (x : Int) : W w ∣ eval (nullPoly w).coefficients x := by
  induction w with
  | zero => simp [W]
  | succ w ih =>
    have even : (2 : Int) ∣ x*(x-1) := by
      by_cases h : (2 : Int) ∣ x
      · exact Int.dvd_mul_of_dvd_left h
      · exact Int.dvd_mul_of_dvd_right (by omega)
    rw [nullPoly, timesLinear_eq, timesLinear_eq, eval_push, eval_push, W, Int.pow_succ]
    obtain ⟨a,ha⟩ := ih
    obtain ⟨b,hb⟩ := even
    refine ⟨a*b, ?_⟩
    unfold W at ha
    grind
end Monic

def shorten (w : Nat) (p : Poly) :=
  if p.length ≤ 2*w then p else (Monic.nullPoly w).remainder (W w) (fun _ => 0) p
theorem shorten_length (w : Nat) (p : Poly) : (shorten w p).length ≤ 2*w := by
  unfold shorten
  split
  · assumption
  · rw [← Monic.null_degree w]; exact (Monic.remainder_exact ..).1
theorem shorten_correct (w : Nat) (p : Poly) (x : Int) :
    W w ∣ eval p x - eval (shorten w p) x := by
  unfold shorten
  split
  · simp
  · exact Monic.reduction _ _ _ _ (Monic.null_zero ..)
end PolynomialRoots

namespace PolynomialRoots
/-! ## A tree that records valuations
jump merges consecutive branches of the same multiplicity. The outer part needs the distance
to the center; the inner part only the remaining tree. gain is the exponent of the extracted common factor.
-/
structure Jump where
  center : Int
  mult : Nat
  depth : Nat
  hm : 0 < mult
  hd : 0 < depth
  deriving Repr, DecidableEq
def Jump.paid (j : Jump) := j.mult * j.depth

inductive Tree where
  | flat (order : Nat)
  | fork (gain : Nat) (even odd : Tree)
  | jump (gain : Nat) (block : Jump) (child : Tree)
  deriving Repr, BEq

namespace Tree
def orderAt : Tree → Int → Nat
  | .flat v, _ => v
  | .fork g l r, x => g + (if x % 2 = 0 then l.orderAt (x / 2) else r.orderAt (x / 2))
  | .jump g j child, x =>
    let z := x - j.center
    g + (if W j.depth ∣ z then j.paid + child.orderAt (z / W j.depth)
         else j.mult * z.trailingZeros)
def raiseBy (s : Nat) : Tree → Tree
  | .flat v => .flat (s+v)
  | .fork g l r => .fork (s+g) l r
  | .jump g j t => .jump (s+g) j t
theorem order_raise (s : Nat) (t : Tree) (x : Int) :
    (t.raiseBy s).orderAt x = s + t.orderAt x := by
  cases t <;> simp [raiseBy, orderAt, Nat.add_assoc]
def join : Tree → Tree → Tree
  | .flat a, .flat b => if a = b then .flat a else .fork 0 (.flat a) (.flat b)
  | l, r => .fork 0 l r
theorem order_join (l r : Tree) (x : Int) :
    (join l r).orderAt x =
    if x % 2 = 0 then l.orderAt (x / 2) else r.orderAt (x / 2) := by
  cases l <;> cases r <;> simp [join, orderAt]
  split <;> simp_all [orderAt]
end Tree

/-- One invariant combines the valuation bound and the meaning at full precision. -/
def Represents (n : Nat) (p : Poly) (t : Tree) : Prop :=
  ∀ x k, k ≤ t.orderAt x ↔ k ≤ n ∧ W k ∣ eval p x

theorem Tree.scaled {n s : Nat} (le : s ≤ n) {v : Nat} {z : Int}
    (spec : ∀ k, k ≤ v ↔ k ≤ n-s ∧ W k ∣ z) (k : Nat) : k ≤ s+v ↔ k ≤ n ∧ W k ∣ W s * z := by
  rw [← Nat.sub_le_iff_le_add',factor_shift,spec]
  exact and_congr_left fun _ => by omega

/-! ### Low-precision queries and residual coordinates -/
def Jump.width (j : Jump) (k : Nat) := (k+j.mult-1)/j.mult
theorem Jump.width_le (j : Jump) (k i : Nat) : j.width k ≤ i ↔ k ≤ j.mult*i := by
  have h := Nat.div_lt_iff_lt_mul (x := k+j.mult-1) (y := i+1) j.hm
  rw [Nat.succ_mul, Nat.mul_comm i] at h
  have := j.hm
  unfold width
  omega
theorem Jump.shallow (j : Jump) (t : Tree) (x : Int) {k : Nat} (le : k ≤ j.paid) :
    k ≤ (Tree.jump 0 j t).orderAt x ↔ W (j.width k) ∣ x-j.center := by
  rw [Tree.orderAt]
  simp only [Nat.zero_add]
  split
  · next h => exact iff_of_true (by omega) (weaken ((j.width_le _ _).mpr le) h)
  · next h =>
    have nz : x-j.center ≠ 0 := fun e => h (by rw [e]; simp)
    rw [← tz_iff nz, j.width_le]

theorem Jump.deep (j : Jump) (t : Tree) (x : Int) {k : Nat} (gt : j.paid < k) :
    k ≤ (Tree.jump 0 j t).orderAt x ↔ W j.depth ∣ x-j.center ∧
      k-j.paid ≤ t.orderAt ((x-j.center) / W j.depth) := by
  rw [Tree.orderAt]
  simp only [Nat.zero_add]
  split
  · next h => rw [and_iff_right h, Nat.sub_le_iff_le_add']
  · next h =>
    have nz : x-j.center ≠ 0 := fun e => h (by rw [e]; simp)
    have b : (x-j.center).trailingZeros < j.depth :=
      Nat.lt_of_not_ge (fun e => h ((tz_iff nz _).mp e))
    have bound : j.mult * (x-j.center).trailingZeros ≤ j.paid :=
      Nat.mul_le_mul_left _ (Nat.le_of_lt b)
    simp only [h, false_and, iff_false]; omega

private theorem Jump.offset (j : Jump) (g : Nat) (t : Tree) (x : Int) (k : Nat) :
    k ≤ (Tree.jump g j t).orderAt x ↔ k-g ≤ (Tree.jump 0 j t).orderAt x := by
  simp only [Tree.orderAt, Nat.zero_add, Nat.sub_le_iff_le_add']
private theorem coset_mod (a x : Int) (d : Nat) : W d ∣ x - (a % W d) ↔ W d ∣ x - a := by
  apply shadow
  have e := Int.emod_add_mul_ediv a (W d)
  exact ⟨a / W d, by omega⟩

/-- Once k bits are settled, branches beyond are not examined. -/
def Tree.query : Tree → Nat → Int → Bool
  | .flat v, k, _ => decide (k ≤ v)
  | .fork g l r, k, x =>
    if k ≤ g then true else if x%2 = 0 then l.query (k-g) (x/2) else r.query (k-g) (x/2)
  | .jump g j t, k, x =>
    let b := k-g
    if b ≤ j.paid then decide (W (j.width b) ∣ x-j.center) else
    decide (W j.depth ∣ x-j.center) && t.query (b-j.paid) ((x-j.center) / W j.depth)

theorem Tree.query_iff (t : Tree) (k : Nat) (x : Int) : t.query k x = true ↔ k ≤ t.orderAt x := by
  induction t generalizing k x with
  | flat => simp [query,orderAt]
  | fork g l r il ir =>
    rw [query,orderAt,← Nat.sub_le_iff_le_add']
    split
    · next h => simp [Nat.sub_eq_zero_of_le h]
    · split <;> simp_all
  | jump g j t ih =>
    rw [query,j.offset]
    dsimp only
    split
    · next le => rw [j.shallow _ _ le, decide_eq_true_eq]
    · next no =>
      rw [j.deep _ _ (Nat.lt_of_not_ge no), Bool.and_eq_true, decide_eq_true_eq, ih]

/-! ### Maximum depth and stored node count
height counts levels excluding leaves; nodes counts stored nodes including leaves. A jump counts as one level.
-/
def Tree.height : Tree → Nat
  | .flat _ => 0
  | .fork _ l r => max l.height r.height + 1
  | .jump _ _ t => t.height+1
def Tree.nodes : Tree → Nat
  | .flat _ => 1
  | .fork _ l r => l.nodes+r.nodes+1
  | .jump _ _ t => t.nodes+1
theorem Tree.height_raise (g : Nat) (t : Tree) :
    (t.raiseBy g).height = t.height := by cases t <;> rfl
theorem Tree.height_join (l r : Tree) : (l.join r).height ≤ max l.height r.height + 1 := by
  cases l <;> cases r <;> simp [join,height]
  split <;> simp [height]

def Coset.compose (a b : Coset) : Coset := ⟨a.base + W a.bits * b.base, a.bits+b.bits⟩
private def Coset.coord (a : Coset) (x : Int) := (x-a.base) / W a.bits
private theorem Coset.composed (a b : Coset) (x : Int) :
    (a.compose b).Contains x ↔ a.Contains x ∧ b.Contains (a.coord x) := by
  simp only [Contains,compose,coord,show W (a.bits+b.bits) = W a.bits * W b.bits from Int.pow_add ..]
  constructor
  · rintro ⟨q,h⟩
    have e : x-a.base = W a.bits * (b.base + W b.bits*q) := by grind
    exact ⟨⟨_,e⟩,q,by rw [e, Int.mul_ediv_cancel_left _ (pow_ne _)]; omega⟩
  · rintro ⟨ok,q,h⟩
    have := congrArg (W a.bits * ·) h
    rw [Int.mul_sub, Int.mul_ediv_cancel' ok] at this
    exact ⟨q,by grind⟩
private theorem Coset.nested (a b : Coset) (x : Int) :
    (a.compose b).coord x = b.coord (a.coord x) := by
  simp only [coord,compose,show W (a.bits+b.bits) = W a.bits * W b.bits from Int.pow_add ..]
  rw [show x-(a.base + W a.bits*b.base) = x-a.base-W a.bits*b.base by omega,← Int.ediv_ediv_of_nonneg (show 0 ≤ W a.bits from Int.le_of_lt (Int.pow_pos (by decide))),
      Int.sub_mul_ediv_left _ _ (pow_ne _)]
private def Tree.gather : Tree → Nat → Coset → List Coset → List Coset
  | .flat v, k, a, rest => if k ≤ v then a :: rest else rest
  | .fork g l r, k, a, rest =>
    if k ≤ g then a :: rest else
    l.gather (k-g) (a.compose ⟨0,1⟩) (r.gather (k-g) (a.compose ⟨1,1⟩) rest)
  | .jump g j t, k, a, rest =>
    let b := k-g
    if b ≤ j.paid then a.compose ⟨j.center % W (j.width b), j.width b⟩ :: rest
    else t.gather (b-j.paid) (a.compose ⟨j.center,j.depth⟩) rest
private theorem Tree.gather_spec (t : Tree) (k : Nat) (a : Coset) (rest : List Coset) (x : Int) :
    (∃ c ∈ t.gather k a rest, c.Contains x) ↔
      a.Contains x ∧ k ≤ t.orderAt (a.coord x) ∨ ∃ c ∈ rest, c.Contains x := by
  induction t generalizing a k rest with
  | flat v => by_cases h : k ≤ v <;> simp [gather,orderAt,h,or_and_right,exists_or]
  | fork g l r il ir =>
    rw [gather,orderAt]
    split
    · next h =>
      simp only [List.mem_cons,or_and_right,exists_or,exists_eq_left]
      exact or_congr (and_iff_left (by omega)).symm Iff.rfl
    · have bit (b : Int) (hb : b=0 ∨ b=1) :
          (Coset.mk b 1).Contains (a.coord x) ↔ a.coord x%2=b := by
        change (2:Int) ∣ a.coord x - b ↔ _
        rw [Int.dvd_iff_emod_eq_zero]; omega
      have div (b : Int) (hb : b=0 ∨ b=1) (h : a.coord x%2=b) :
          (Coset.mk b 1).coord (a.coord x) = a.coord x/2 := by change (a.coord x-b)/2 = _; omega
      rw [il,ir,Coset.composed,Coset.composed,Coset.nested,Coset.nested,bit 0 (.inl rfl),
        bit 1 (.inr rfl),← Nat.sub_le_iff_le_add']
      by_cases b : a.coord x%2=0
      · rw [div 0 (.inl rfl) b]; grind
      · rw [div 1 (.inr rfl) (by omega)]; grind
  | jump g j t ih =>
    rw [gather,j.offset]
    dsimp only
    split
    · next h =>
      simp only [List.mem_cons,or_and_right,exists_or,exists_eq_left,Coset.composed,
        j.shallow t _ h]
      simp only [Coset.Contains,coset_mod]
    · next h =>
      rw [ih,Coset.composed,Coset.nested,j.deep t _ (Nat.lt_of_not_ge h),and_assoc]
      rfl

/-- Carry the outer coordinates and write each answer class once, at its leaf. -/
def Tree.classes (t : Tree) (k : Nat) := t.gather k ⟨0,0⟩ []
theorem Tree.classes_correct (t : Tree) (k : Nat) (x : Int) :
    (∃ c ∈ t.classes k, c.Contains x) ↔ k ≤ t.orderAt x := by
  rw [classes,gather_spec]
  simp [Coset.coord,Coset.Contains,W]

private theorem seek_classes (t : Tree) (k : Nat) :
    First (fun i => k ≤ t.orderAt i) (nextRoot (t.classes k) 0) := by
  refine (First.select_ok (F := fun c i => c.Contains (0+i)) _
    (fun c _ => c.delay_first 0)).congr ?_
  intro i
  rw [Int.zero_add, Tree.classes_correct]

-- A branch that merges one or more bits enters only one parity.
private theorem Jump.parity (j : Jump) (g : Nat) (t : Tree) (x : Int)
    (h : g < (Tree.jump g j t).orderAt x) : (2 : Int) ∣ x - j.center := by
  have a := (j.offset g t x (g+1)).mp h
  rw [Nat.add_sub_cancel_left] at a
  have le : 1 ≤ j.paid := Nat.mul_pos j.hm j.hd
  have bit : 1 ≤ j.width 1 := by
    have e := j.width_le 1 0
    rw [Nat.mul_zero] at e
    omega
  exact weaken (k := 1) bit ((j.shallow t x le).mp a)

/-- want = true seeks zero, false seeks nonzero. Children are not read once the valuation suffices. -/
def Tree.seek (want : Bool) : Tree → Nat → Option Nat
  | .flat v, k => if decide (k ≤ v) = want then some 0 else none
  | .fork g l r, k =>
    if k ≤ g then (if want then some 0 else none)
    else earlier ((l.seek want (k-g)).map (fun i => 2*i))
                 ((r.seek want (k-g)).map (fun i => 2*i+1))
  | .jump g j t, k =>
    let node := Tree.jump g j t
    if want then nextRoot (node.classes k) 0
    else if k ≤ g then none else some (if node.query k 0 then 1 else 0)

theorem Tree.seek_correct (t : Tree) (k : Nat) (want : Bool) :
    First (fun i => k ≤ t.orderAt i ↔ want = true) (t.seek want k) := by
  induction t generalizing k with
  | flat v => cases want <;> simp [seek, orderAt] <;> split <;> constructor <;> grind
  | fork g l r il ir =>
    rw [seek]
    split
    · next h =>
      cases want <;> simp [orderAt] <;> constructor <;> grind
    · next h =>
      have even := (il (k-g)).map (fun i => 2*i) (by intros; omega)
      have odd := (ir (k-g)).map (fun i => 2*i+1) (by intros; omega)
      apply (even.union odd).congr
      intro j
      rw [orderAt, ← Nat.sub_le_iff_le_add']
      constructor
      · rintro (⟨i, rfl, hi⟩ | ⟨i, rfl, hi⟩)
        · rw [ite_eq_left (by omega), show ((↑(2*i) : Int) / 2) = ↑i by omega]
          exact hi
        · rw [ite_eq_right (by omega), show ((↑(2*i+1) : Int) / 2) = ↑i by omega]
          exact hi
      · intro hj
        rw [show (↑j : Int) / 2 = ↑(j/2) by omega] at hj
        split at hj
        · exact .inl ⟨j/2, by omega, hj⟩
        · exact .inr ⟨j/2, by omega, hj⟩
  | jump g j t _ =>
    let node := Tree.jump g j t
    cases want with
    | true => exact (seek_classes node k).congr (fun _ => by simp [node])
    | false =>
      simp only [seek, query_iff, Bool.false_eq_true, ite_false, iff_false]
      split
      · next h =>
        have all (x : Nat) : k ≤ node.orderAt x := by
          apply (j.offset ..).mpr
          omega
        exact ⟨by simp, fun i hi => (hi (all i)).elim⟩
      · next high =>
        split
        · next atZero =>
          have even := j.parity g t 0 (Nat.lt_of_lt_of_le (Nat.lt_of_not_ge high) atZero)
          have miss : ¬ k ≤ node.orderAt 1 := fun hit => by
            have odd := j.parity g t 1 (Nat.lt_of_lt_of_le (Nat.lt_of_not_ge high) hit)
            omega
          constructor
          · intro i e; cases e; exact miss
          · intro i hi
            refine ⟨1, rfl, ?_⟩
            cases i with
            | zero => exact (hi atZero).elim
            | succ => omega
        · next miss =>
          exact ⟨fun i e => by cases e; exact miss, fun _ _ => ⟨0, rfl, Nat.zero_le _⟩⟩
end PolynomialRoots

namespace PolynomialRoots
/-! ### Local check of a jump
Examine the sequence c translated to center a. If cᵢ is a multiple of 2^((m-i)K) for i < m,
cₘ is odd and higher terms are even, the value at distance valuation j < K has valuation m*j.
-/
def stair (K : Nat) : Nat → Poly → Bool
  | _, [] => false
  | 0, a :: p => decide (a % 2 = 1 ∧ EvenCoeffs p)
  | m+1, a :: p => decide (W ((m+1)*K) ∣ a) && stair K m p
private theorem stair_outer {K m j : Nat} {p : Poly} (ok : stair K m p = true)
    (lt : j < K) {u : Int} (odd : u % 2 = 1) :
    ∃ v : Int, v % 2 = 1 ∧ eval p (W j*u) = W (m*j)*v := by
  induction m generalizing p with
  | zero =>
    cases p with
    | nil => contradiction
    | cons a p =>
      have h : a % 2 = 1 ∧ EvenCoeffs p := of_decide_eq_true ok
      refine ⟨eval (a::p) (W j*u), ?_, by simp [W]⟩
      rw [eval, eval_half _ _ h.2, Int.add_emod, Int.mul_emod, h.1]
      simp
  | succ m ih =>
    cases p with
    | nil => contradiction
    | cons a p =>
      rw [stair, Bool.and_eq_true, decide_eq_true_eq] at ok
      obtain ⟨v, hv, ev⟩ := ih ok.2
      have h := Nat.mul_le_mul_left (m+1) lt
      rw [Nat.mul_succ] at h
      obtain ⟨z, hz⟩ := weaken (show (m+1)*j+1 ≤ (m+1)*K by omega) ok.1
      refine ⟨2*z+u*v, by simp [Int.add_emod, Int.mul_emod, hv, odd], ?_⟩
      rw [eval, ev, hz, Nat.succ_mul, W, Int.pow_succ, Int.pow_add]
      unfold W
      grind

private theorem exact_order {e k : Nat} {v : Int} (odd : v % 2 = 1) : W k ∣ W e*v ↔ k ≤ e := by
  constructor
  · intro d
    by_cases h : k ≤ e
    · exact h
    have z := weaken (show e+1 ≤ k by omega) d
    rw [show W (e+1) = W e * 2 from Int.pow_succ .., Int.mul_dvd_mul_iff_left (pow_ne _)] at z
    omega
  · exact fun h => weaken h (Int.dvd_mul_right ..)

/-- Translation reduces at each Horner stage. -/
def affineMod (n : Nat) (a b : Int) : Poly → Poly
  | [] => []
  | c :: p => reduce n (push a b c (affineMod n a b p))
theorem affineMod_ok (n : Nat) (p : Poly) (a b x : Int) :
    W n ∣ eval (affineMod n a b p) x - eval p (a+b*x) := by
  induction p with
  | nil => simp [affineMod, eval]
  | cons c p ih =>
    have e := eval_reduce n (push a b c (affineMod n a b p)) x
    rw [eval_push] at e
    obtain ⟨t,ht⟩ := ih
    obtain ⟨u,hu⟩ := e
    refine ⟨u+(a+b*x)*t, ?_⟩
    rw [affineMod, eval]
    grind

/-- Scaling the variable takes one pass. Everything past the point where the factor is zero mod the modulus is skipped. -/
private def stretch (n : Nat) (b : Int) : Int → Poly → Poly
  | _, [] => []
  | t, c :: p => if t = 0 then [] else
    (c*t % W n) :: stretch n b (t*b % W n) p
private theorem eval_stretch (p : Poly) (n : Nat) (b t x : Int) :
    W n ∣ eval (stretch n b t p) x - t*eval p (b*x) := by
  induction p generalizing t with
  | nil => simp [eval,stretch]
  | cons c p ih =>
    rw [stretch]
    split
    · next z => simp [eval,z]
    · have a := Int.emod_add_mul_ediv (c*t) (W n)
      have e := Int.emod_add_mul_ediv (t*b) (W n)
      obtain ⟨u,hu⟩ := ih (t*b%W n)
      refine ⟨x*(u - (t*b / W n)*eval p (b*x)) - c*t / W n,?_⟩
      rw [eval, eval]
      grind

def Fits (n m : Nat) (p : Poly) (a : Int) (k : Nat) : Prop :=
  m*k ≤ n ∧ stair k m (affineMod n a 1 p) = true

/-- Substitute x = 2^depth y into the coefficients translated to the center, and remove the consumed digits. -/
private def Jump.descend (j : Jump) (n : Nat) (q : Poly) :=
  divide j.paid (stretch n (W j.depth) 1 q)
def Jump.inside (j : Jump) (n : Nat) (p : Poly) := j.descend n (affineMod n j.center 1 p)

private theorem integral {n d k : Nat} (le : d ≤ n) (p : Poly) (m : Nat)
    (ok : m = 0 ∨ stair k m p = true) (t : Int) (dt : W (d-m*k) ∣ t) :
    ∀ c ∈ stretch n (W k) t p, W d ∣ c := by
  have mul (i j : Nat) (ge : d ≤ i+j) {x y : Int} (a : W i ∣ x) (b : W j ∣ y) :
      W d ∣ x*y := by
    apply weaken ge
    rw [W,Int.pow_add]
    exact Int.mul_dvd_mul a b
  induction p generalizing m t with
  | nil => simp [stretch]
  | cons x p ih =>
    rw [stretch]
    split
    · simp
    · rw [List.forall_mem_cons]
      cases m with
      | zero =>
        simp only [Nat.zero_mul,Nat.sub_zero] at dt
        refine ⟨(mod_preserves le _).mpr (Int.dvd_mul_of_dvd_right dt),?_⟩
        apply ih 0 (.inl rfl)
        rw [Nat.zero_mul,Nat.sub_zero]
        exact (mod_preserves le _).mpr (Int.dvd_mul_of_dvd_left dt)
      | succ m =>
        have ok := ok.resolve_left (Nat.succ_ne_zero _)
        rw [stair,Bool.and_eq_true,decide_eq_true_eq] at ok
        refine ⟨(mod_preserves le _).mpr (mul _ _ (by omega) ok.1 dt), ih m (.inr ok.2) _ ?_⟩
        rw [mod_preserves (show d-m*k ≤ n by omega)]
        apply weaken (show d-m*k ≤ d-(m+1)*k+k by rw [Nat.succ_mul]; omega)
        rw [W,Int.pow_add]
        exact Int.mul_dvd_mul dt (Int.dvd_refl _)

theorem fits_content {n m k : Nat} {p : Poly} {a : Int} (h : Fits n m p a k) :
    m*k ≤ content (m*k) (stretch n (W k) 1 (affineMod n a 1 p)) :=
  (content_iff ..).mpr ⟨Nat.le_refl _,integral h.1 _ m (.inr h.2) 1 (by simp [W])⟩
theorem Fits.inside_ok {n : Nat} {p : Poly} {j : Jump} {t : Tree}
    (ok : Fits n j.mult p j.center j.depth) (ih : Represents (n-j.paid) (j.inside n p) t) :
    Represents n p (.jump 0 j t) := by
  have inner := fits_content ok
  obtain ⟨le,check⟩ := ok
  intro x k
  let z := x-j.center
  let q := affineMod n j.center 1 p
  have val : W n ∣ eval q z - eval p x := by
    have e := affineMod_ok n p j.center 1 z
    rw [Int.one_mul,show j.center + z = x by unfold z; omega] at e
    exact e
  rw [Tree.orderAt]
  apply Iff.trans _ (and_congr_right (a := k ≤ n) (fun le => shadow (weaken le val)))
  simp only [Nat.zero_add]
  split
  · next inside =>
    have y := Int.mul_ediv_cancel' inside
    have e := eval_divide ((content_iff _ _ _).mp inner).2 (z / W j.depth)
    have eq := eval_stretch q n (W j.depth) 1 (z / W j.depth)
    rw [Int.one_mul, show W j.depth * (z / W j.depth) = z from y] at eq
    rw [show eval (stretch n (W j.depth) 1 q) (z / W j.depth) = _ from e] at eq
    exact (Tree.scaled le (ih _) k).trans (and_congr_right (fun h => shadow (weaken h eq)))
  · next outside =>
    have nz : z ≠ 0 := fun he => outside (show W j.depth ∣ z by rw [he]; simp)
    have lt : z.trailingZeros < j.depth := Nat.lt_of_not_ge fun h =>
      outside ((tz_iff nz _).mp h)
    have odd : (z / W z.trailingZeros) % 2 = 1 := by
      have h := Int.shiftRight_trailingZeros_mod_two nz
      simpa [Int.shiftRight_eq_div_pow, W] using h
    obtain ⟨v, hv, e⟩ := stair_outer check lt odd
    rw [Int.mul_ediv_cancel' (Int.two_pow_trailingZeros_dvd nz)] at e
    rw [show eval q z = _ from e, exact_order hv]
    have bound := Nat.le_trans (Nat.mul_le_mul_left j.mult (Nat.le_of_lt lt)) le
    change k ≤ j.mult * z.trailingZeros ↔ _
    omega

/-- Check an external candidate. The divisibility of each coefficient follows from fits_content. -/
def checked (n : Nat) (p : Poly) (j : Jump) : Option Poly :=
  let q := affineMod n j.center 1 p
  if j.paid ≤ n ∧ stair j.depth j.mult q = true then some (j.descend n q) else none
theorem checked_ok {n : Nat} {p q : Poly} {j : Jump} (ok : checked n p j = some q) :
    j.paid ≤ n ∧ ∀ t, Represents (n-j.paid) q t → Represents n p (.jump 0 j t) := by
  simp only [checked] at ok
  split at ok
  · next h => cases ok; exact ⟨h.1,fun _ ih => Fits.inside_ok (j:=j) h ih⟩
  · contradiction

/-! ### Separating the proposal of a center from its check
The multiplicity m is bounded by the degree mod 2. The auxiliary polynomial is the (m−1)-th Hasse derivative.
The proof of maximal length does not depend on how the initial center is chosen.
-/

/-- Update b = binom(i+k,k) to the neighboring term. -/
private def weighted (k : Nat) : Nat → Int → Poly → Poly
  | _, _, [] => []
  | i, b, a :: xs => a*b :: weighted k (i+1) (b * ↑(i+k+1) / ↑(i+1)) xs
private def centerFor (p : Poly) (m n : Nat) (e : Int) : Int :=
  if m = 1 then (Hensel.root p e n).base else
  let k := m-1
  let aux := weighted k 0 1 (p.drop k)
  let v := affine e 2 aux
  let u := divide (content n v) v
  let seed := u.headD 0 % 2
  if eval u seed % 2 = 0 ∧ Hensel.slope u seed % 2 = 1 then
    e + 2 * (Hensel.root u seed (n/m)).base
  else e
private def radius (n : Nat) : Nat → Poly → Nat
  | 0, _ => n
  | _, [] => 0
  | i+1, a :: p => min (valuation n a / (i+1)) (radius n i p)

/-! ### Changing the center
Every representative of the same class gives the same coefficient check. First compose translations
over the integers, then show that the point where the modulus is taken may move.
-/
private theorem swap_push (t a : Int) (p : Poly) (c u : Int) :
    push t 1 (c+a*u) (push (a+t) 1 u p) = push (a+t) 1 c (push t 1 u p) := by
  induction p generalizing c u with
  | nil => simp only [push,Int.one_mul]; grind
  | cons v p ih =>
    simp only [push,Int.one_mul]
    congr 1
    · grind
    · rw [show u+(a+t)*v = u+t*v+a*v by grind, ih]

theorem compose_shift (t a : Int) (p : Poly) : affine t 1 (affine a 1 p) = affine (a+t) 1 p := by
  have aux (q : Poly) (c : Int) :
      affine t 1 (push a 1 c q) = push (a+t) 1 c (affine t 1 q) := by
    induction q generalizing c with
    | nil => rfl
    | cons u q ih => rw [push, Int.one_mul, affine, ih, swap_push, affine]
  induction p with
  | nil => rfl
  | cons c p ih => rw [affine, aux, ih, affine]
private theorem push_reduce (n : Nat) (a : Int) (p : Poly) (c d : Int)
    (h : c % W n = d % W n) : reduce n (push a 1 c (reduce n p)) = reduce n (push a 1 d p) := by
  induction p generalizing c d with
  | nil => simp [push,reduce,h]
  | cons x p ih =>
    change reduce n (push a 1 c (x%W n :: reduce n p)) = _
    rw [push, push, Int.one_mul, Int.one_mul]
    change _ :: reduce n _ = _ :: reduce n _
    congr 1
    · dsimp only; rw [Int.add_emod, h, Int.mul_emod,Int.emod_emod, ← Int.mul_emod, ← Int.add_emod]
    · exact ih _ _ (Int.emod_emod ..)

theorem shift_reduce (n : Nat) (a : Int) (p : Poly) :
    affineMod n a 1 p = reduce n (affine a 1 p) := by
  induction p with
  | nil => rfl
  | cons c p ih => rw [affineMod, affine, ih, push_reduce n a _ c c rfl]

private theorem stair_reduce {n K m : Nat} (pos : 0<n) (le : m*K ≤ n) (p : Poly) :
    stair K m (reduce n p) = stair K m p := by
  have ev (x : Int) : (2:Int) ∣ x % W n ↔ (2:Int) ∣ x := mod_preserves (k:=1) pos x
  induction m generalizing p with
  | zero =>
    cases p with
    | nil => rfl
    | cons a p =>
      have h : (a%W n)%2 = 1 ↔ a%2 = 1 := by have := ev a; omega
      change stair K 0 (a%W n :: reduce n p) = _
      rw [Bool.eq_iff_iff]
      simp [stair, reduce, EvenCoeffs, h, ev]
      exact ⟨fun H => decide_eq_true H,fun H => of_decide_eq_true H⟩
  | succ m ih =>
    cases p with
    | nil => rfl
    | cons a p =>
      change stair K (m+1) (a%W n :: reduce n p) = _
      rw [Bool.eq_iff_iff]
      simp only [stair, Bool.and_eq_true, decide_eq_true_eq, mod_preserves le, ih (by rw [Nat.succ_mul] at le; omega)]

private theorem stair_translate {K m : Nat} {t : Int} (dt : W K ∣ t)
    {p : Poly} (ok : stair K m p = true) : stair K m (affine t 1 p) = true := by
  have even (q : Poly) (c : Int) (e : EvenCoeffs q) (ec : (2:Int) ∣ c) :
      EvenCoeffs (push t 1 c q) := by
    induction q generalizing c with
    | nil => simpa [EvenCoeffs,push]
    | cons a q ih =>
      obtain ⟨ha,hq⟩ := List.forall_mem_cons.mp e
      rw [push,Int.one_mul]
      exact List.forall_mem_cons.mpr
        ⟨Int.dvd_add ec (Int.dvd_mul_of_dvd_right ha),ih _ hq ha⟩
  have odd (q : Poly) (c : Int) (e : EvenCoeffs q) (ec : c%2=1) :
      stair K 0 (push t 1 c q) = true := by
    cases q with
    | nil => simp [push,stair,EvenCoeffs,ec]
    | cons a q =>
      obtain ⟨ha,hq⟩ := List.forall_mem_cons.mp e
      rw [push,Int.one_mul,stair,decide_eq_true_eq]
      exact ⟨by have : (2:Int) ∣ t*a := Int.dvd_mul_of_dvd_right ha; omega, even q a hq ha⟩
  have step (r : Nat) (q : Poly) (c : Int) (h : stair K r q = true)
      (d : W ((r+1)*K) ∣ c) : stair K (r+1) (push t 1 c q) = true := by
    induction r generalizing q c with
    | zero =>
      cases q with
      | nil => contradiction
      | cons a q =>
        obtain ⟨ha,hq⟩ := of_decide_eq_true h
        rw [push,Int.one_mul,stair,Bool.and_eq_true,decide_eq_true_eq]
        rw [Nat.one_mul] at d ⊢
        exact ⟨Int.dvd_add d (Int.dvd_mul_of_dvd_left dt),odd q a hq ha⟩
    | succ r ih =>
      cases q with
      | nil => contradiction
      | cons a q =>
        rw [stair,Bool.and_eq_true,decide_eq_true_eq] at h
        rw [push,Int.one_mul,stair,Bool.and_eq_true,decide_eq_true_eq]
        refine ⟨Int.dvd_add d ?_,ih _ _ h.2 h.1⟩
        rw [Nat.succ_mul (r+1), Nat.add_comm, W, Int.pow_add]
        exact Int.mul_dvd_mul dt h.1
  induction m generalizing p with
  | zero =>
    cases p with
    | nil => contradiction
    | cons c p =>
      obtain ⟨hc,hp⟩ := of_decide_eq_true ok
      apply odd _ _ _ hc
      clear ok
      induction p with
      | nil => simp [affine,EvenCoeffs]
      | cons a p ih =>
        obtain ⟨ha,hp⟩ := List.forall_mem_cons.mp hp
        exact even _ _ (ih hp) ha
  | succ m ih =>
    cases p with
    | nil => contradiction
    | cons c p =>
      rw [stair,Bool.and_eq_true,decide_eq_true_eq] at ok
      exact step _ _ _ (ih ok.2) ok.1

/-! ### The longest jump over all centers
The first center is free. Let K be the deepest advance at that center.
Any deeper center agrees mod 2^K, and always differs in the next bit.
-/
def fixedDepth (n m : Nat) (p : Poly) (a : Int) :=
  let q := affineMod n a 1 p
  if stair 0 m q then min (n/m) (radius n m q) else 0
private theorem radius_spec {k n m : Nat} (le : m*k ≤ n) (kn : k ≤ n) (q : Poly) :
    stair k m q = true ↔ stair 0 m q = true ∧ k ≤ radius n m q := by
  induction m generalizing q with
  | zero => cases q <;> simp [stair, radius, kn]
  | succ m ih =>
    cases q with
    | nil => simp [stair]
    | cons a q =>
      have e := ih (by rw [Nat.succ_mul] at le; omega) q
      simp only [stair, Bool.and_eq_true, decide_eq_true_eq, Nat.mul_zero, radius, Nat.le_min,
        Nat.le_div_iff_mul_le (Nat.succ_pos m), valuation_iff, Nat.mul_comm k, le, e]
      simp [W]; grind

theorem fixedDepth_spec {n m k : Nat} (hm : 0<m) (hk : 0<k) (p : Poly) (a : Int) :
    k ≤ fixedDepth n m p a ↔ Fits n m p a k := by
  unfold fixedDepth Fits
  dsimp only
  by_cases le : m*k ≤ n
  · have kn := Nat.le_trans (Nat.le_mul_of_pos_left k hm) le
    rw [radius_spec le kn]
    split <;> simp_all [Nat.le_min,Nat.le_div_iff_mul_le hm,Nat.mul_comm k] <;> omega
  · split <;> simp_all [Nat.le_min,Nat.le_div_iff_mul_le hm,Nat.mul_comm k] <;> omega
private theorem Fits.move {n m k : Nat} {p : Poly} {a b : Int} (hn : 0<n)
    (ha : Fits n m p a k) (eq : W k ∣ b-a) : Fits n m p b k := by
  obtain ⟨le,h⟩ := ha
  refine ⟨le,?_⟩
  rw [shift_reduce, stair_reduce hn le] at h ⊢
  have e := stair_translate eq h
  rwa [compose_shift, show a+(b-a)=b by omega] at e
private theorem Fits.value {n m k : Nat} {p : Poly} {a : Int} (ha : Fits n m p a k) :
    W (m*k) ∣ eval p a := by
  have e := affineMod_ok n p a 1 0
  rw [Int.mul_zero,Int.add_zero] at e
  rw [← shadow (weaken ha.1 e)]
  have h := ha.2
  cases m with
  | zero => simp [W]
  | succ m =>
    cases he : affineMod n a 1 p with
    | nil => simp [eval]
    | cons c q =>
      rw [he,stair,Bool.and_eq_true,decide_eq_true_eq] at h
      simpa [eval] using h.1

theorem Fits.shared {n m k l : Nat} {p : Poly} {a b : Int} (hm : 0<m)
    (ha : Fits n m p a k) (hb : Fits n m p b l) (ge : k ≤ l) : W k ∣ b-a := by
  apply Classical.byContradiction; intro outside
  let z := b-a
  have nz : z ≠ 0 := fun h => outside (show W k ∣ z by rw [h]; simp)
  have lt : z.trailingZeros < k := Nat.lt_of_not_ge fun h => outside ((tz_iff nz _).mp h)
  have odd : (z / W z.trailingZeros) % 2 = 1 := by
    simpa [Int.shiftRight_eq_div_pow, W] using Int.shiftRight_trailingZeros_mod_two nz
  obtain ⟨v, hv, e⟩ := stair_outer ha.2 lt odd
  rw [Int.mul_ediv_cancel' (Int.two_pow_trailingZeros_dvd nz)] at e
  have d := affineMod_ok n p a 1 z
  rw [Int.one_mul,show a+z=b by unfold z; omega,e] at d
  have le := (exact_order hv).mp ((shadow (weaken hb.1 d)).mpr hb.value)
  exact Nat.not_lt_of_ge le (Nat.mul_lt_mul_of_pos_left (by omega) hm)

private def improve (n m : Nat) (p : Poly) : Nat → Int → Nat → Int × Nat
  | 0, a, k => (a,k)
  | fuel+1, a, k =>
    if n/m ≤ k then (a,k) else
    let b := a + W k
    let l := fixedDepth n m p b
    if k < l then improve n m p fuel b l else (a,k)
def longest (n m : Nat) (p : Poly) (a : Int) :=
  let k := fixedDepth n m p a
  improve n m p (n/m-k) a k
theorem longest_spec {n m : Nat} (hm : 0<m) (p : Poly) (seed : Int) :
    let z := longest n m p seed
    (0 < z.2 → Fits n m p z.1 z.2) ∧ ∀ b l, Fits n m p b l → l ≤ z.2 := by
  suffices ∀ fuel a k, k = fixedDepth n m p a → n/m ≤ k+fuel →
      let z := improve n m p fuel a k
      (0 < z.2 → Fits n m p z.1 z.2) ∧ ∀ b l, Fits n m p b l → l ≤ z.2 by
    exact this _ _ _ rfl (by omega)
  intro fuel
  induction fuel with
  | zero =>
    intro a k _eq pay
    refine ⟨fun h => (fixedDepth_spec hm h p a).mp (Nat.le_of_eq _eq), ?_⟩
    intro b l hb
    have le := (Nat.le_div_iff_mul_le hm).mpr (by rw [Nat.mul_comm]; exact hb.1)
    change l ≤ k
    omega
  | succ fuel ih =>
    intro a k eq pay
    have ok (h : 0<k) := (fixedDepth_spec hm h p a).mp (Nat.le_of_eq eq)
    rw [improve]
    dsimp only
    split
    · next done =>
      refine ⟨ok,fun b l hb => Nat.le_trans ((Nat.le_div_iff_mul_le hm).mpr ?_) done⟩
      rw [Nat.mul_comm]; exact hb.1
    · split
      · next more => exact ih _ _ rfl (by omega)
      · next stop =>
        refine ⟨ok,?_⟩
        intro b l hb
        change l ≤ k
        apply Nat.le_of_not_gt; intro too
        have deeper : k+1 ≤ l := by omega
        have hn := Nat.lt_of_lt_of_le (Nat.mul_pos hm (by omega)) hb.1
        have d : W k ∣ b-a := by
          by_cases z : k=0
          · simp [z,W]
          · exact (ok (by omega)).shared hm hb (by omega)
        obtain ⟨t,ht⟩ := d
        have fit := (fixedDepth_spec hm (Nat.succ_pos k) p b).mp
          (Nat.le_trans deeper ((fixedDepth_spec hm (by omega) p b).mpr hb))
        by_cases e : t%2 = 0
        · have near : W (k+1) ∣ a-b :=
            ⟨-(t/2), by rw [W,Int.pow_succ,Int.mul_assoc,Int.mul_neg,
              show 2*(t/2)=t by omega]; unfold W at ht; grind⟩
          have := (fixedDepth_spec hm (Nat.succ_pos k) p a).mpr (fit.move hn near)
          omega
        · apply stop
          apply (fixedDepth_spec hm (Nat.succ_pos k) p (a+W k)).mpr
          apply fit.move hn
          refine ⟨-(t/2),?_⟩
          unfold W at ht ⊢
          rw [Int.pow_succ,Int.mul_assoc,Int.mul_neg, show 2*(t/2)=t-1 by omega]
          grind

def offer (n m : Nat) (p : Poly) (a : Int) : Option Jump :=
  if hm : 0 < m then
    let z := longest n m p a
    if hk : 0 < z.2 then some ⟨z.1 % W z.2,m,z.2,hm,hk⟩ else none
  else none
theorem offer_spec {n m : Nat} (hm : 0<m) (p : Poly) (a : Int) :
    match offer n m p a with
    | none => ∀ b k, Fits n m p b k → k = 0
    | some j => j.mult = m ∧ Fits n m p j.center j.depth ∧
        (∀ b k, Fits n m p b k → k ≤ j.depth) ∧ ∃ q, checked n p j = some q := by
  have h := longest_spec (n:=n) hm p a
  unfold offer
  rw [dite_eq_left hm]
  dsimp only
  by_cases pos : 0 < (longest n m p a).2
  · rw [dite_eq_left pos]
    let z := longest n m p a
    have f0 := h.1 pos
    have e := Int.emod_add_mul_ediv z.1 (W z.2)
    have d : W z.2 ∣ z.1 % W z.2 - z.1 := ⟨-(z.1 / W z.2),by rw [Int.mul_neg];omega⟩
    have f := f0.move (Nat.lt_of_lt_of_le (Nat.mul_pos hm pos) f0.1) d
    unfold z at f
    refine ⟨rfl,f,h.2,?_⟩
    simp only [checked,Jump.paid, f.1,f.2,true_and,ite_true]
    exact ⟨_,rfl⟩
  · rw [dite_eq_right pos]
    intro b k fit
    have := h.2 b k fit
    omega

private theorem identifies {n : Nat} {p : Poly} {j : Jump}
    (fit : Fits n j.mult p j.center j.depth) :
    let e := p.headD 0 % 2
    topOdd p - 1 = j.mult ∧ j.mult ≤ n ∧ eval p e % 2 = 0 ∧ eval p (1-e) % 2 ≠ 0 := by
  have hn := Nat.lt_of_lt_of_le (Nat.mul_pos j.hm j.hd) fit.1
  have order (m : Nat) (q : Poly) (s : stair 0 m q = true) : topOdd q = m+1 := by
    induction m generalizing q with
    | zero =>
      cases q with
      | nil => contradiction
      | cons a q =>
        have ⟨odd,ev⟩ := of_decide_eq_true s
        have low (v : Poly) (h : EvenCoeffs v) : topOdd v = 0 := by
          induction v with
          | nil => rfl
          | cons b v ih =>
            obtain ⟨hb,hv⟩ := List.forall_mem_cons.mp h
            simp [topOdd,ih hv,show b%2≠1 by omega]
        simp [topOdd,low q ev,odd]
    | succ m ih =>
      cases q with
      | nil => contradiction
      | cons a q =>
        rw [stair,Bool.and_eq_true] at s
        simp [topOdd,ih _ s.2]
  have f0 : Fits n j.mult p j.center 0 := by
    have s := radius_spec fit.1 (Nat.le_trans (Nat.le_mul_of_pos_left _ j.hm) fit.1) (affineMod n j.center 1 p)
    exact ⟨by simp,(s.mp fit.2).1⟩
  have raw := (f0.move (b:=0) hn (by simp [W])).2
  have noop (q : Poly) : affine 0 1 q = q := by
    have step (xs : Poly) (c : Int) : push 0 1 c xs = c::xs := by
      induction xs generalizing c <;> simp_all [push]
    induction q <;> simp_all [affine]
  rw [shift_reduce,stair_reduce hn (by simp),noop] at raw
  have parity (x : Int) : (2:Int) ∣ eval p x ↔ (2:Int) ∣ x-j.center := by
    constructor
    · intro zero
      by_cases h : (2:Int) ∣ x-j.center
      · exact h
      obtain ⟨v,hv,e⟩ := stair_outer fit.2 (j.hd) (u:=x-j.center) (by omega)
      simp only [Nat.mul_zero, W,Int.pow_zero,Int.one_mul] at e
      have z := affineMod_ok n p j.center 1 (x-j.center)
      rw [Int.one_mul,show j.center+(x-j.center)=x by omega,e] at z
      have : (2:Int) ∣ v := (shadow (weaken (k:=1) hn z)).mpr zero
      omega
    · intro h
      have one := (fixedDepth_spec j.hm (by decide : 0<1) p j.center).mp
        (Nat.le_trans j.hd ((fixedDepth_spec j.hm j.hd p j.center).mpr fit))
      exact weaken (k:=1) (by rw [Nat.mul_one]; exact j.hm) (one.move (b:=x) hn h).value
  have z := parity 0
  rw [show eval p 0 = p.headD 0 by cases p <;> simp [eval]] at z
  have a := parity (p.headD 0 % 2)
  have b := parity (1-p.headD 0 % 2)
  have le := Nat.le_trans (Nat.le_mul_of_pos_right _ j.hd) fit.1
  exact ⟨by rw [order _ _ raw,Nat.add_sub_cancel],le,by omega,by omega⟩

def propose (n : Nat) (p : Poly) : Option Jump :=
  let m := topOdd p - 1
  let e := p.headD 0 % 2
  if 0<m ∧ m≤n ∧ eval p e % 2 = 0 ∧ eval p (1-e) % 2 ≠ 0 then
    offer n m p (centerFor p m n e)
  else none

/-- The caller chooses neither the multiplicity nor the center. -/
theorem propose_spec (n : Nat) (p : Poly) :
    match propose n p with
    | none => ∀ j : Jump, ¬Fits n j.mult p j.center j.depth
    | some j => Fits n j.mult p j.center j.depth ∧ (∃ q, checked n p j = some q) ∧
        ∀ b : Jump, Fits n b.mult p b.center b.depth → b.depth ≤ j.depth := by
  unfold propose
  dsimp only
  by_cases pass : 0<topOdd p-1 ∧ topOdd p-1≤n ∧ eval p (p.headD 0%2)%2=0 ∧
      eval p (1-p.headD 0%2)%2≠0
  · rw [ite_eq_left pass]
    have h := offer_spec (n:=n) pass.1 p (centerFor p (topOdd p-1) n (p.headD 0%2))
    cases e : offer n (topOdd p-1) p (centerFor p (topOdd p-1) n (p.headD 0%2)) with
    | none =>
      rw [e] at h
      intro j fit
      have d := h j.center j.depth (by rw [(identifies fit).1]; exact fit)
      exact Nat.ne_of_gt j.hd d
    | some j =>
      rw [e] at h
      obtain ⟨eq,fit,best,hq⟩ := h
      refine ⟨by rw [eq]; exact fit,hq,fun b hb => best b.center _ ?_⟩
      rw [(identifies hb).1]
      exact hb
  · rw [ite_eq_right pass]
    intro j h
    have info := identifies h
    exact pass ⟨info.1.symm ▸ j.hm,by rw [info.1];exact info.2.1,info.2.2⟩

end PolynomialRoots

namespace PolynomialRoots
/-! ## Building the root tree
build proceeds to grow. grow_spec combines the lemma of each branch.
-/
/-- The constant term is checked only when every other coefficient is even. -/
private def peel (next : Poly → Tree) (p : Poly) : Tree :=
  if (2 : Int) ∣ p.headD 0 then Tree.raiseBy 1 (next (p.map (· / 2))) else .flat 0
private theorem peel_ok {n : Nat} {next : Poly → Tree}
    (ih : ∀ p, Represents n p (next p)) (p : Poly) (h : EvenCoeffs p.tail) :
    Represents (n+1) p (peel next p) := by
  intro x k
  rw [peel]
  split
  · next he =>
    have allEven : EvenCoeffs p := by
      cases p with
      | nil => simp [EvenCoeffs]
      | cons c p => exact List.forall_mem_cons.mpr ⟨he, h⟩
    rw [Tree.order_raise, eval_half p x allEven]
    exact Tree.scaled (n:=n+1) (s:=1) (by omega) (ih _ x) k
  · next ho =>
    have odd := mt (eval_parity p x h).mp ho
    cases k with
    | zero => simp [W, Tree.orderAt]
    | succ k =>
      have no : ¬ W (k+1) ∣ eval p x := fun d => odd (weaken (k := 1) (by omega) d)
      simp [Tree.orderAt, no]

/-! ### Exactly one simple root of one parity
Hensel uniqueness applies directly, and translating all coefficients is skipped.
-/
private def simple (n : Nat) (p : Poly) : Option Tree :=
  let e := p.headD 0 % 2
  if eval p e % 2 = 0 ∧ Hensel.slope p e % 2 = 1 ∧ eval p (1-e) % 2 ≠ 0 then
    let a := (Hensel.root p e (n+1)).base
    some (.jump 0 ⟨a, 1, n+1, by decide, by omega⟩ (.flat 0))
  else none
private theorem simple_ok {p : Poly} {n : Nat} {t : Tree} (ok : simple n p = some t) :
    Represents (n+1) p t ∧ t.height ≤ n+1 := by
  let e := p.headD 0 % 2
  unfold simple at ok
  dsimp only at ok
  split at ok
  · next h =>
    cases ok
    refine ⟨?_,Nat.succ_le_succ (Nat.zero_le _)⟩
    have seed : Hensel.Good p 2 e 1 := by unfold e; constructor <;> omega
    have unique (k : Nat) (pos : 0 < k) (x : Int) :
        (Hensel.root p e k).Contains x ↔ W k ∣ eval p x := by
      rw [Hensel.root_iff seed pos]
      refine and_iff_right_of_imp (fun root => ?_)
      have even : (2 : Int) ∣ eval p x := weaken (k := 1) pos root
      by_cases same : (2 : Int) ∣ x-e
      · exact same
      have alt : (2 : Int) ∣ x-(1-e) := by unfold e at *; omega
      obtain ⟨q, eq⟩ := (Hensel.taylor p (1-e) (x-(1-e))).1
      rw [show 1-e+(x-(1-e)) = x by omega] at eq
      rw [eq] at even
      have a : (2 : Int) ∣ Hensel.slope p (1-e) * (x-(1-e)) := Int.dvd_mul_of_dvd_right alt
      have b : (2 : Int) ∣ (x-(1-e))*(x-(1-e))*q :=
        Int.dvd_mul_of_dvd_left (Int.dvd_mul_of_dvd_left alt)
      have y := Int.dvd_sub (Int.dvd_sub even b) a
      simp only [Int.add_sub_cancel] at y
      exact (h.2.2 (Int.emod_eq_zero_of_dvd y)).elim
    let a := (Hensel.root p e (n+1)).base
    let j : Jump := ⟨a, 1, n+1, by decide, by omega⟩
    intro x k
    change k ≤ (Tree.jump 0 j (.flat 0)).orderAt x ↔ _
    have pay : j.paid = n+1 := Nat.one_mul _
    by_cases le : k ≤ n+1
    · rw [j.shallow _ _ (by rw [pay]; exact le), and_iff_right le]
      have width : j.width k = k := by simp [Jump.width, j]
      rw [width]
      by_cases pos : 0 < k
      · have hit : W (n+1) ∣ eval p a :=
          (unique _ (by omega) a).mp (by simp [Coset.Contains, a])
        have eq := (unique k pos a).mpr (weaken le hit)
        rw [← unique k pos x]
        apply shadow
        change W k ∣ x-a-(x-(Hensel.root p e k).base)
        rw [show x-a-(x-(Hensel.root p e k).base) = -(a-(Hensel.root p e k).base) by omega]
        exact Int.dvd_neg.mpr eq
      · rw [show k = 0 by omega]; simp [W]
    · have bound : (Tree.jump 0 j (.flat 0)).orderAt x ≤ n+1 := by
        rw [Tree.orderAt, pay]
        dsimp only
        split
        · simp [Tree.orderAt]
        · next bad =>
          have nz : x-j.center ≠ 0 := fun z => bad (by rw [z]; simp)
          have small : (x-j.center).trailingZeros < j.depth :=
            Nat.lt_of_not_ge fun d => bad ((tz_iff nz _).mp d)
          simp only [j, Nat.one_mul, Nat.zero_add] at small ⊢
          omega
      omega
  · contradiction

/-! ### Removing an even cubic coefficient
Lift the reversed polynomial from an even simple root. The factor 1−yx is always odd.
-/
def foldCubic (n : Nat) (p : Poly) : Poly :=
  match p with
  | [a,b,c,d] =>
    if c%2 = 1 ∧ d%2 = 0 then
      let y := (Hensel.root [d,c,b,a] 0 n).base
      [a,b+y*a,c+y*(b+y*a)]
    else p
  | _ => p

theorem foldCubic_ok (n : Nat) (p : Poly) (x : Int) {k : Nat} (le : k ≤ n) :
    W k ∣ eval (foldCubic n p) x ↔ W k ∣ eval p x := by
  by_cases z : n = 0
  · rw [show k = 0 by omega]; simp [W]
  unfold foldCubic
  split
  · next a b c d =>
    split
    · next h =>
      let r := Hensel.root [d,c,b,a] 0 n
      have seed : Hensel.Good [d,c,b,a] 2 0 1 := by
        constructor <;> simp [eval,Hensel.slope_cons] <;> omega
      have near := (Hensel.root_iff seed (by omega : 0 < n) r.base).mp
        (by change r.Contains r.base; simp [Coset.Contains])
      let y := r.base
      have even : (2 : Int) ∣ y*x := Int.dvd_mul_of_dvd_left (by unfold y; omega)
      let q := [a,b+y*a,c+y*(b+y*a)]
      refine (odd_cancel (by omega : (1-y*x)%2 = 1) k (eval q x)).symm.trans ?_
      symm
      apply shadow
      rw [show eval [a,b,c,d] x - (1-y*x)*eval q x =
        x^3*eval [d,c,b,a] y by simp only [q,eval]; grind]
      exact Int.dvd_mul_of_dvd_right (weaken le near.2)
    · rfl
  · rfl

private def branch (next : Poly → Tree) (p : Poly) : Tree :=
  if EvenCoeffs p.tail then peel next p else
    Tree.join (peel next (affine 0 2 p)) (peel next (affine 1 2 p))
private theorem branch_ok {n : Nat} {next : Poly → Tree}
    (ih : ∀ p, Represents n p (next p)) (p : Poly) : Represents (n+1) p (branch next p) := by
  intro x k
  rw [branch]
  split
  · next h => exact peel_ok ih p h x k
  · rw [Tree.order_join]
    split
    · rw [peel_ok ih _ (tail_affine _ _), eval_affine, show 0 + 2 * (x / 2) = x by omega]
    · rw [peel_ok ih _ (tail_affine _ _), eval_affine, show 1 + 2 * (x / 2) = x by omega]

private theorem branch_height {f : Nat} {next : Poly → Tree} (ok : ∀ p, (next p).height ≤ f)
    (p : Poly) : (branch next p).height ≤ f+1 := by
  have small (q : Poly) : (peel next q).height ≤ f := by
    unfold peel
    split
    · rw [Tree.height_raise]; exact ok _
    · exact Nat.zero_le _
  rw [branch]
  split
  · exact Nat.le_succ_of_le (small _)
  · exact Nat.le_trans (Tree.height_join ..) (Nat.succ_le_succ (Nat.max_le.mpr ⟨small _,small _⟩))

/-- The recursion argument is the remaining precision. Tries a common factor, a simple root, a multi-bit jump, then a parity split. -/
private def grow : Nat → Poly → Tree
  | 0, _ => .flat 0
  | n+1, p =>
    let q := foldCubic (n+1) (trim (reduce (n+1) p))
    let g := content (n+1) q
    if _ : 0 < g then Tree.raiseBy g (grow (n+1-g) (divide g q)) else
    if let some t := simple n q then t else
    match propose (n+1) q with
    | some j => .jump 0 j (grow (n+1-j.paid) (j.inside (n+1) q))
    | none => branch (grow n) q
termination_by n _ => n
decreasing_by
  · exact Nat.sub_lt (Nat.succ_pos n) ‹0 < g›
  · exact Nat.sub_lt (Nat.succ_pos n) (Nat.mul_pos j.hm j.hd)
  · exact Nat.lt_succ_self n

private theorem grow_spec (n : Nat) (p : Poly) :
    Represents n p (grow n p) ∧ (grow n p).height ≤ n := by
  induction n using Nat.strongRecOn generalizing p with
  | ind n ih =>
    cases n with
    | zero =>
      rw [grow]
      refine ⟨?_,Nat.zero_le _⟩
      intro x k; cases k <;> simp [Tree.orderAt,W]
    | succ n =>
      let q := foldCubic (n+1) (trim (reduce (n+1) p))
      suffices Represents (n+1) q (grow (n+1) p) ∧ (grow (n+1) p).height ≤ n+1 by
        refine ⟨?_,this.2⟩
        intro x k
        rw [this.1 x k]
        apply and_congr_right
        intro h
        unfold q
        rw [foldCubic_ok _ _ _ h,eval_trim]
        exact shadow (weaken h (eval_reduce _ _ _))
      rw [grow]; dsimp only
      split
      · next pos =>
        let g := content (n+1) q
        have hg : 0 < g := pos
        have facts := (content_iff (n+1) g q).mp (Nat.le_refl _)
        obtain ⟨rep,ht⟩ := ih (n+1-g) (by omega) (divide g q)
        rw [Tree.height_raise]
        refine ⟨?_,Nat.le_trans ht (Nat.sub_le ..)⟩
        intro x k
        rw [Tree.order_raise,eval_divide facts.2]
        exact Tree.scaled facts.1 (rep x) k
      · split
        · next t ok => exact simple_ok ok
        · split
          · next j e =>
            have cert := propose_spec (n+1) q
            rw [show propose (n+1) q = some j from e] at cert
            have pay : 0 < j.paid := Nat.mul_pos j.hm j.hd
            obtain ⟨rep,ht⟩ := ih (n+1-j.paid) (by omega) (j.inside (n+1) q)
            exact ⟨Fits.inside_ok (j:=j) cert.1 rep,Nat.succ_le_succ (Nat.le_trans ht (by omega))⟩
          · have child := ih n (by omega)
            exact ⟨branch_ok (fun p => (child p).1) q,branch_height (fun p => (child p).2) q⟩

def build (n : Nat) (p : Poly) := grow n (shorten n p)
theorem build_correct (n : Nat) (p : Poly) : Represents n p (build n p) := by
  intro x k
  rw [build,(grow_spec n _).1]
  exact and_congr_right fun h => (shadow (weaken h (shorten_correct n p x))).symm
theorem height_bound (n : Nat) (p : Poly) : (build n p).height ≤ n := (grow_spec n _).2

/-- A bound on stored nodes, including leaves, from the height of a binary tree. -/
theorem Tree.size_bound (t : Tree) : t.nodes + 1 ≤ 2^(t.height+1) := by
  induction t with
  | flat => simp [Tree.nodes, Tree.height]
  | fork v l r hl hr =>
    have a := Nat.pow_le_pow_right (by decide : 0 < 2)
      (Nat.succ_le_succ (Nat.le_max_left l.height r.height))
    have b := Nat.pow_le_pow_right (by decide : 0 < 2)
      (Nat.succ_le_succ (Nat.le_max_right l.height r.height))
    simp only [Tree.nodes, Tree.height]
    rw [Nat.pow_succ]
    omega
  | jump v j t ih =>
    simp only [Tree.nodes, Tree.height]
    rw [Nat.pow_succ]
    omega

theorem storage_bound (n : Nat) (p : Poly) :
    (build n p).nodes + 1 ≤ 2^(n+1) :=
  Nat.le_trans (Tree.size_bound (build n p)) (Nat.pow_le_pow_right (by decide) (Nat.succ_le_succ (height_bound n p)))

theorem query_correct {k n : Nat} (le : k ≤ n) (p : Poly) (x : Int) :
    (build n p).query k x = true ↔ W k ∣ eval p x := by
  rw [Tree.query_iff, build_correct, and_iff_right le]
theorem order_bound (n : Nat) (p : Poly) (x : Int) : (build n p).orderAt x ≤ n :=
  ((build_correct n p x _).mp (Nat.le_refl _)).1

/-- The same builder works with a shifted origin or a different stride. -/
theorem query_affine {k n : Nat} (le : k ≤ n) (p : Poly) (a b x : Int) :
    (build n (affine a b p)).query k x = true ↔ W k ∣ eval p (a + b*x) := by
  rw [query_correct le, eval_affine]
theorem nextRoot_correct {k n : Nat} (le : k ≤ n) (p : Poly) (start : Int) :
    First (fun i => W k ∣ eval p (start+i)) (nextRoot ((build n p).classes k) start) := by
  refine (First.select_ok (F := fun c i => c.Contains (start+i)) _
    (fun c _ => c.delay_first start)).congr ?_
  intro i
  rw [Tree.classes_correct, build_correct, and_iff_right le]

theorem first_root {k n : Nat} (le : k ≤ n) (p : Poly) (want : Bool) :
    First (fun i => W k ∣ eval p i ↔ want = true) ((build n p).seek want k) := by
  apply (Tree.seek_correct _ _ _).congr
  intro j
  rw [build_correct, and_iff_right le]
end PolynomialRoots

/-! ## 5.1 Keeping only the roots at a given precision

Each node records the congruence of its incoming edge in the coordinates of the original variable.
When only one child remains, that child is returned directly. The edge into the root is treated the same way.
The empty set is none. When everything is a solution, as for the constant zero, there is one leaf of width 0.
-/
namespace PolynomialRoots
namespace Compact

inductive Node where
  | leaf (edge : Coset)
  | fork (edge : Coset) (left right : Node)
  deriving Repr

abbrev Index := Option Node

def join (a : Coset) : Index → Index → Index
  | none, r => r
  | l, none => l
  | some l, some r => some (.fork a l r)

def collect : Tree → Nat → Coset → Index
  | .flat v, k, a => if k ≤ v then some (.leaf a) else none
  | .fork g l r, k, a =>
    if k ≤ g then some (.leaf a) else
      join a (collect l (k-g) (a.compose ⟨0,1⟩))
             (collect r (k-g) (a.compose ⟨1,1⟩))
  | .jump g j t, k, a =>
    let b := k-g
    if b ≤ j.paid then
      some (.leaf (a.compose ⟨j.center % W (j.width b), j.width b⟩))
    else collect t (b-j.paid) (a.compose ⟨j.center,j.depth⟩)

def index (n : Nat) (p : Poly) := collect (build n p) n ⟨0,0⟩

/-- Enumerate edge endpoints for the proof. The actual search builds no list. -/
def Node.list : Node → List Coset
  | .leaf a => [a]
  | .fork _ l r => l.list ++ r.list

def classes : Index → List Coset
  | none => []
  | some t => t.list

theorem join_classes (a : Coset) (l r : Index) :
    classes (join a l r) = classes l ++ classes r := by
  cases l <;> cases r <;> simp [join,classes,Node.list]

theorem collect_eq (t : Tree) (k : Nat) (a : Coset) (rest : List Coset) :
    classes (collect t k a) ++ rest = t.gather k a rest := by
  induction t generalizing k a rest with
  | flat v => by_cases h : k ≤ v <;> simp [collect,Tree.gather,h,classes,Node.list]
  | fork g l r il ir =>
    by_cases h : k ≤ g
    · simp [collect,Tree.gather,h,classes,Node.list]
    · rw [collect,Tree.gather,ite_eq_right h,ite_eq_right h,join_classes,List.append_assoc,ir,il]
  | jump g j t ih =>
    by_cases h : k-g ≤ j.paid
    · simp [collect,Tree.gather,h,classes,Node.list]
    · simp only [collect,Tree.gather,ite_eq_right h,ih]

theorem index_eq (n : Nat) (p : Poly) :
    classes (index n p) = (build n p).classes n := by
  simpa [index,Tree.classes] using collect_eq (build n p) n ⟨0,0⟩ []

def Node.first (start : Int) : Node → Option Nat
  | .leaf a => some (a.delay start)
  | .fork _ l r => earlier (l.first start) (r.first start)

def first (start : Int) : Index → Option Nat
  | none => none
  | some t => t.first start

theorem Node.first_ok (start : Int) (t : Node) :
    First (fun i => ∃ c ∈ t.list, c.Contains (start+i)) (t.first start) := by
  induction t with
  | leaf a => simpa [list,first] using a.delay_first start
  | fork a l r il ir =>
    apply (il.union ir).congr
    intro i
    simp [list,or_and_right,exists_or]

theorem first_ok (start : Int) (t : Index) :
    First (fun i => ∃ c ∈ classes t, c.Contains (start+i)) (first start t) := by
  cases t with
  | none => constructor <;> simp [classes,first]
  | some t => exact t.first_ok start

theorem first_correct (n : Nat) (p : Poly) (start : Int) :
    First (fun i => W n ∣ eval p (start+i)) (first start (index n p)) := by
  apply (first_ok start (index n p)).congr
  intro i
  rw [index_eq,Tree.classes_correct,build_correct,and_iff_right (Nat.le_refl _)]

/-- Searching for nonzero at a fixed precision uses the original tree's dedicated search. -/
def seek (n : Nat) (p : Poly) (zero : Bool) :=
  if zero then first 0 (index n p) else (build n p).seek false n

theorem seek_correct (n : Nat) (p : Poly) (zero : Bool) :
    First (fun i => W n ∣ eval p i ↔ zero = true) (seek n p zero) := by
  cases zero
  · exact first_root (Nat.le_refl n) p false
  · simpa [seek] using first_correct n p 0

end Compact
end PolynomialRoots

namespace Execution
open PolynomialRoots (First Poly eval affine eval_affine first_root build W)

def solve (zero : Bool) (n : Nat) (p : Poly) : Option Nat :=
  PolynomialRoots.Compact.seek n p zero

theorem solve_correct (zero : Bool) (n : Nat) (p : Poly) :
    First (fun i => W n ∣ eval p i ↔ zero = true) (solve zero n p) := by
  exact PolynomialRoots.Compact.seek_correct n p zero

/-! ## 6. When a formula is constant over a whole interval

To show AND is false, it suffices that one side is false over the whole interval.
To show OR is false, check that both sides are false over the whole interval.
When undecided, shorten the length. Even at length 0 one ordinary step always runs.
-/

structure PolynomialTest where
  bits : Nat
  polynomial : Poly
  isZero : Bool  -- true: the remainder is zero; false: nonzero
  deriving Repr

def PolynomialTest.matchesAt (a : PolynomialTest) (x : Nat) :=
  decide (W a.bits ∣ eval a.polynomial x ↔ a.isZero = true)

def PolynomialTest.seek (a : PolynomialTest) (s : State) :=
  solve a.isZero a.bits (affine s.x 1 a.polynomial)

theorem PolynomialTest.correct (a : PolynomialTest) (s : State) :
    First (fun i => a.matchesAt (s.x+i) = true) (a.seek s) := by
  apply (solve_correct a.isZero a.bits (affine s.x 1 a.polynomial)).congr
  intro i
  simp only [eval_affine,Int.one_mul,PolynomialTest.matchesAt,decide_eq_true_eq,Int.natCast_add]

/-- If test k is true, f takes the value v on all of the first k inputs. -/

structure ConstantOnInterval (f : Nat → Bool) (v : Bool) where
  test : Nat → Bool
  sound : ∀ k, test k = true → ∀ i, i < k → f i = v

/-- The same value continues until the first position taking the opposite of the wanted value. -/
def testPolynomial (a : PolynomialTest) (s : State) (v : Bool) :
    ConstantOnInterval (fun i => a.matchesAt (s.x+i)) v :=
  let opposite := if v then {a with isZero := !a.isZero} else a
  let miss := opposite.seek s
  { test := fun k => match miss with
      | none => true
      | some j => decide (k ≤ j)
    sound := by
      intro k hk i hi
      have no : ¬(opposite.matchesAt (s.x+i) = true) := by
        intro hit
        obtain ⟨j,hj,le⟩ := (opposite.correct s).least i hit
        change (match opposite.seek s with | none => true | some j => decide (k ≤ j)) = true at hk
        rw [hj] at hk
        simp at hk
        omega
      cases v <;> cases hw : a.isZero <;> simp_all [opposite,PolynomialTest.matchesAt] }

inductive Formula where
  | atom (a : PolynomialTest)
  | other (f : Nat → Bool)
  | neg (a : Formula)
  | both (a b : Formula)
  | either (a b : Formula)

namespace Formula

def evalAt : Formula → Nat → Bool
  | atom a, t => a.matchesAt t
  | other f, t => f t
  | neg a, t => !(a.evalAt t)
  | both a b,t => a.evalAt t && b.evalAt t
  | either a b,t => a.evalAt t || b.evalAt t

/-- An arbitrary function other gets no interval-wide guarantee and is evaluated where needed. -/
def certify (s : State) : (g : Formula) → (v : Bool) →
    ConstantOnInterval (fun i => g.evalAt (s.x+i)) v
  | atom a,v => testPolynomial a s v
  | other _,_ => ⟨fun _ => false,by simp⟩
  | neg a,v =>
    let x := certify s a (!v)
    ⟨x.test, by
      intro k h i hi
      simp [evalAt,x.sound k h i hi]⟩
  | both a b, true =>
    let x := certify s a true
    let y := certify s b true
    ⟨fun k => x.test k && y.test k,by
      intro k h i hi
      obtain ⟨l,r⟩ := Bool.and_eq_true _ _ |>.mp h
      simp [evalAt,x.sound k l i hi,y.sound k r i hi]⟩
  | both a b, false =>
    let x := certify s a false
    let y := certify s b false
    ⟨fun k => x.test k || y.test k,by
      intro k h i hi
      rcases (Bool.or_eq_true _ _).mp h with l|r
      · simp [evalAt,x.sound k l i hi]
      · simp [evalAt,y.sound k r i hi]⟩
  | either a b, true =>
    let x := certify s a true
    let y := certify s b true
    ⟨fun k => x.test k || y.test k,by
      intro k h i hi
      rcases (Bool.or_eq_true _ _).mp h with l|r
      · simp [evalAt,x.sound k l i hi]
      · simp [evalAt,y.sound k r i hi]⟩
  | either a b, false =>
    let x := certify s a false
    let y := certify s b false
    ⟨fun k => x.test k && y.test k,by
      intro k h i hi
      obtain ⟨l,r⟩ := Bool.and_eq_true _ _ |>.mp h
      simp [evalAt,x.sound k l i hi,y.sound k r i hi]⟩

def plan (g : Formula) (handler : Handler) :=
  batchFor g.evalAt handler (fun s => (g.certify s false).test)
    (by
      intro s k hk i hi
      have e := (g.certify s false).sound k hk i hi
      simp [e])

def execute (g : Formula) (handler : Handler) (budget : Nat) (s : State) :=
  runBatched (g.plan handler) budget s

theorem execute_eq (g : Formula) (handler : Handler) (budget : Nat) (s : State) :
    g.execute handler budget s = run (step g.evalAt handler) budget s :=
  runBatched_eq ..

def anyOf : List PolynomialTest → Formula
  | [] => .other (fun _ => false)
  | [a] => .atom a
  | a :: b :: rest => .either (.atom a) (anyOf (b :: rest))

end Formula

end Execution

/-! ## 7. Execution and checks

Output x at the time x² mod 65536 becomes 9.
Stop when the instruction position is true and the quotient of x by 65536 is 1 mod 4.
Otherwise keep the output and continue. The step used by the check is not added to the completed count.
The formula example adds x ≥ 65536 to the condition and also checks at 100003.
-/

open Execution

namespace Demo

def start : State := ⟨0,5,false⟩

def listener : Handler := fun s =>
  if s.pc && (s.x / 65536) % 4 == 1 then .stopped s 23 true false [s.x]
  else .next (next s) false [s.x]

def polynomial : PolynomialTest := ⟨16,[-9,0,1],true⟩

def combined : Formula :=
  .either (.both (.atom polynomial) (.other (fun t => decide (t ≥ 65536))))
    (.neg (.atom ⟨60,[-100003,1],false⟩))

def showResult (c : Result State Nat Nat) :=
  s!"x={c.state.x} pc={c.state.pc} sumSquares={c.state.sumSquares} stop={repr c.stop} used={c.used} completed={c.completed} output={repr c.output}"

def check (tag : String) (fast slow : Result State Nat Nat) : IO Unit := do
  unless fast = slow do
    throw (IO.userError s!"{tag}: {showResult fast} differs from {showResult slow}")

open PolynomialRoots in
def testRoots : IO Unit := do
  let mut count := 0
  for n in [:8] do
    for a in [:5] do
      for b in [:5] do
        for c in [:5] do
          let p : Poly := [Int.ofNat a - 2, Int.ofNat b - 2, Int.ofNat c - 2]
          let tree := Compact.index n p
          unless (Compact.classes tree).length ≤ max 1 ((trim p).length - 1) do
            throw (IO.userError s!"too many leaves: {p}, {n}")
          for want in [true,false] do
            let slow := (List.range (2^n)).find? fun (i : Nat) =>
              decide (W n ∣ eval p i ↔ want = true)
            unless Compact.seek n p want == slow do
              throw (IO.userError s!"wrong first result: {p}, {n}, {want}")
            count := count + 1
  IO.println s!"root checks: {count} passed"
  for p in [[-3,1], [9,-6,1], [-9,0,1], [1], [0]] do
    let t := build 256 p
    let s := Compact.index 256 p
    let l := (Compact.classes s).length
    IO.println s!"{p}: nodes={t.nodes} -> {2*l-1}, leaves={l}, first={Compact.first 0 s}"

def tests : IO Unit := do
  testRoots
  let conditions := [
    (combined, listener),
    (Formula.both (.other fun _ => true) (.atom ⟨3,[-3,1],true⟩), listener),
    (Formula.either (.atom ⟨2,[-1,1],false⟩) (.other fun _ => false), halt),
    (Formula.other fun i => decide (i = 4), halt),
    (Formula.anyOf [polynomial,⟨4,[-1,1],true⟩],listener)]
  let mut cases := 0
  for x in [0,1,3,6,7,8,65535,65538,65539] do
    for pc in [false,true] do
      let s : State := ⟨x,5,pc⟩
      for b in [0,1,2,3,4,6,7,8,9,16,31,64] do
        for (g,handler) in conditions do
          check "condition" (g.execute handler b s) (run (step g.evalAt handler) b s)
          cases := cases+1
        for (t,handler) in [(7,halt),(0,listener)] do
          check "batch" (runBatched (targetBatch t handler) b s)
            (run (step (fun i => decide (i=t)) handler) b s)
          cases := cases+1
        check "exact" (runToTarget 7 b s).1 (run (step (fun i => decide (i=7)) halt) b s)
        cases := cases+1
  IO.println s!"differential checks: {cases} passed"
  let observed := (Formula.atom polynomial).execute listener 100000 start
  unless observed = (⟨⟨65539,squares 65539+5,true⟩,some 23,65540,65535,
      [3,32765,32771,65533,65539]⟩ : Result State Nat Nat) do
    throw (IO.userError (showResult observed))
  IO.println s!"polynomial: {showResult observed}"
  let booleanResult := combined.execute listener 100000 start
  IO.println s!"boolean: {showResult booleanResult}"
  unless booleanResult.output = [65539] && booleanResult.state.x == 65539 do
    throw (IO.userError "Boolean test failed")

def demo (target budget : Nat) : IO Unit := do
  let (ans,calls) := runToTarget target budget start
  unless ans.state.x == min target budget && ans.state.sumSquares == squares ans.state.x + 5 &&
      ans.stop == (if target < budget then some 17 else none) do
    throw (IO.userError "handler test failed")
  IO.println s!"result: {showResult ans}"
  IO.println s!"search: steps={ans.used} queries={calls} bound={budget.log2+1}"

end Demo

def main (args : List String) : IO UInt32 := do
  match args with
  | [] =>
    Demo.tests
    Demo.demo (2^60+3) (2^60+4)
    Demo.demo (2^60+3) (2^60+3)
    return 0
  | [a,b] =>
    if let (some t,some n) := (a.toNat?,b.toNat?) then
      Demo.demo t n
      return 0
    IO.eprintln "Expected two natural numbers"
    return 2
  | _ =>
    IO.eprintln "Usage: lean --run Execution.lean [target budget]"
    return 2

/-! ## Appendix A. Polynomials given by finite differences -/
namespace PolynomialRoots
/-! ## From the Newton basis to integer coefficients
C(x,i) and factorials appear only in the specification. At run time the falling factorial basis clears denominators.
-/
def choose : Nat → Nat → Int
  | _, 0 => 1
  | 0, _+1 => 0
  | x+1, i+1 => choose x i + choose x (i+1)
theorem choose_above {x i : Nat} (lt : x < i) : choose x i = 0 := by
  induction x generalizing i with
  | zero => cases i <;> simp_all [choose]
  | succ x ih =>
    cases i with
    | zero => omega
    | succ i => rw [choose, ih (by omega), ih (by omega), Int.zero_add]
theorem adjacent (x i : Nat) :
    ((x : Int) - i) * choose x i = ((i : Int)+1) * choose x (i+1) := by
  induction x generalizing i with
  | zero => cases i <;> simp [choose]
  | succ x ih =>
    cases i with
    | zero => have h := ih 0; simp [choose] at h ⊢; omega
    | succ i =>
      have h := ih i
      have g := ih (i+1)
      rw [choose, choose]
      simp only [Int.natCast_add, Int.natCast_one] at g ⊢
      grind

def series (x : Nat) : Nat → List Int → Int
  | _, [] => 0
  | i, c :: cs => c * choose x i + series x (i+1) cs
def newton (cs : List Int) (x : Nat) := series x 0 cs

/-- Returns the common denominator and the numerator coefficients. The last coefficient gets no extra factor. -/
def clearFrom : Nat → List Int → Nat × Poly
  | _, [] => (1, [])
  | _, [c] => (1, [c])
  | i, c :: b :: cs =>
    let (d, p) := clearFrom (i+1) (b :: cs)
    let m := (i+1)*d
    (m, push (-↑i) 1 (m*c) p)
private theorem cleared (x i : Nat) (cs : List Int) :
    choose x i * eval (clearFrom i cs).2 x = (clearFrom i cs).1 * series x i cs := by
  induction cs generalizing i with
  | nil => simp [clearFrom, eval, series]
  | cons c cs ih =>
    cases cs with
    | nil => simp [clearFrom, eval, series, Int.mul_comm]
    | cons b cs =>
      have h := ih (i+1)
      have a := adjacent x i
      rw [clearFrom, series]
      simp only [eval_push, Int.natCast_mul, Int.natCast_add, Int.natCast_one]
      grind

def fac : Nat → Nat
  | 0 => 1
  | n+1 => (n+1) * fac n
theorem clear_size (i : Nat) (cs : List Int) :
    fac i * (clearFrom i cs).1 = fac (i + (cs.length-1)) ∧
    (clearFrom i cs).2.length = cs.length := by
  induction cs generalizing i with
  | nil => simp [clearFrom]
  | cons c cs ih =>
    cases cs with
    | nil => simp [clearFrom]
    | cons b cs =>
      have h := ih (i+1)
      rw [fac] at h
      rw [clearFrom]
      simp only [List.length_cons, Nat.add_sub_cancel, length_push] at h ⊢
      rw [← Nat.mul_assoc, Nat.mul_comm (fac i), show i + (cs.length+1) = i+1+cs.length by omega]
      exact ⟨h.1, congrArg Nat.succ h.2⟩

def numerator (cs : List Int) : Poly := (clearFrom 0 cs).2
theorem numerator_length (cs : List Int) : (numerator cs).length = cs.length := (clear_size 0 cs).2
theorem numerator_exact (cs : List Int) (x : Nat) :
    eval (numerator cs) x = fac (cs.length-1) * newton cs x := by
  have d := (clear_size 0 cs).1
  simp [fac] at d
  simpa [numerator, newton, choose, d] using cleared x 0 cs

/-- v₂(d!) = ⌊d/2⌋ + ⌊d/4⌋ + …. -/
def loss (d : Nat) : Nat :=
  if d = 0 then 0 else d/2 + loss (d/2)
termination_by d
decreasing_by omega
theorem loss_le (d : Nat) : loss d ≤ d := by
  induction d using Nat.strongRecOn with
  | ind d ih =>
    rw [loss]
    split
    · omega
    · have := ih (d/2) (by omega); omega
private def oddFactors : Nat → Nat
  | 0 => 1
  | n+1 => (if (n+1)%2 = 0 then 1 else n+1) * oddFactors n
private theorem oddFactors_odd (n : Nat) : oddFactors n % 2 = 1 := by
  induction n with
  | zero => decide
  | succ n ih =>
    rw [oddFactors, Nat.mul_mod, ih]
    split
    · decide
    · rw [show (n+1)%2 = 1 by omega]
private theorem factorial_half (n : Nat) : fac n = 2^(n/2) * fac (n/2) * oddFactors n := by
  induction n with
  | zero => decide
  | succ n ih =>
    rw [fac, ih, oddFactors]
    split
    · have next : (n+1)/2 = n/2+1 := by omega
      have twice : n+1 = (n/2+1)*2 := by omega
      rw [next, fac, Nat.pow_succ, Nat.one_mul]
      grind
    · rw [show (n+1)/2 = n/2 by omega]; grind

theorem factorial_odd_part (d : Nat) : ∃ u : Nat, u%2 = 1 ∧ fac d = 2 ^ loss d * u := by
  induction d using Nat.strongRecOn with
  | ind d ih =>
    rw [loss]
    split
    · next h => subst d; exact ⟨1, by decide, by decide⟩
    · obtain ⟨u, hu, e⟩ := ih (d/2) (by omega)
      refine ⟨u * oddFactors d, by rw [Nat.mul_mod, hu, oddFactors_odd], ?_⟩
      rw [factorial_half d, e, Nat.pow_add]
      grind

theorem clear_iff (w d : Nat) (z : Int) : W (loss d + w) ∣ (fac d : Int) * z ↔ W w ∣ z := by
  obtain ⟨u, hu, e⟩ := factorial_odd_part d
  have nz : W (loss d) ≠ 0 := Int.ne_of_gt (Int.pow_pos (by decide : (0 : Int) < 2))
  rw [e, Int.natCast_mul, Int.natCast_pow, Int.mul_assoc, show W (loss d + w) = W (loss d) * W w from Int.pow_add ..]
  exact (Int.mul_dvd_mul_iff_left nz).trans (odd_cancel (by omega) w z)

/-- Keep only the coefficients actually needed before clearing denominators. -/
def compact (w : Nat) (cs : List Int) := trim (reduce w cs)
theorem compact_ok (w : Nat) (cs : List Int) (x : Nat) :
    W w ∣ newton (compact w cs) x ↔ W w ∣ newton cs x := by
  have t (ds : List Int) (i : Nat) : series x i (trim ds) = series x i ds := by
    induction ds generalizing i with
    | nil => rfl
    | cons d ds ih =>
      rw [trim, series, ← ih]
      dsimp only
      split
      · next h => rw [h.1, h.2]; simp [series]
      · rfl
  unfold newton compact
  rw [t]
  apply shadow
  generalize 0 = i
  induction cs generalizing i with
  | nil => simp [reduce, series]
  | cons c cs ih =>
    have e := Int.emod_add_mul_ediv c (W w)
    obtain ⟨q,hq⟩ := ih (i+1)
    change W w ∣ c % W w * choose x i + series x (i+1) (reduce w cs) -
      (c * choose x i + series x (i+1) cs)
    exact ⟨q - c / W w * choose x i, by grind⟩

/-- The binomial table is lower triangular with unit diagonal. The position of the first nonzero is invariant. -/
private def firstNZ (w : Nat) : Nat → List Int → Option Nat
  | _, [] => none
  | i, c::cs => if W w ∣ c then firstNZ w (i+1) cs else some i
private theorem firstNZ_ok (w i : Nat) (cs : List Int) :
    First (fun j => ¬W w ∣ series j i cs) (firstNZ w i cs) := by
  have above (ds : List Int) (x d : Nat) (lt : x < d) : series x d ds = 0 := by
    induction ds generalizing d with
    | nil => rfl
    | cons c ds ih => simp [series, choose_above lt, ih (d+1) (by omega)]
  have diag (x : Nat) : choose x x = 1 := by
    induction x with
    | zero => rfl
    | succ x ih => rw [choose, ih, choose_above (show x < x+1 by omega), Int.add_zero]
  induction cs generalizing i with
  | nil => constructor <;> simp [firstNZ, series]
  | cons c cs ih =>
    rw [firstNZ]
    split
    · next h =>
      apply (ih (i+1)).congr
      intro j
      apply not_congr
      symm
      apply shadow
      rw [series, Int.add_sub_cancel]
      exact Int.dvd_mul_of_dvd_left h
    · next miss =>
      constructor
      · intro j e
        cases e
        simpa [series, diag, above cs i (i+1) (by omega)] using miss
      · intro j hj
        refine ⟨i, rfl, Nat.le_of_not_gt (fun lt => hj ?_)⟩
        rw [above _ _ _ lt]
        simp

/-! ### Clear denominators and lift only the monic factor that determines the zeros -/
namespace Factor
open Monic

/-- Returns d!/i! and the falling factorial coefficients, both kept mod m. -/
def clear (m : Int) : Nat → Poly → Int × Poly
  | _, [] => (1, [])
  | _, [c] => (1, [c%m])
  | i, c::b::cs =>
    let z := clear m (i+1) (b::cs)
    let t := ((i+1 : Nat) * z.1)%m
    (t, t*c%m :: z.2)

abbrev falling := evalAt (fun i => ↑i)
theorem clear_ok (m x : Int) (i : Nat) (cs : Poly) :
    (clear m i cs).1%m = (↑(clearFrom i cs).1 : Int)%m ∧
    m ∣ falling (clear m i cs).2 i x - eval (clearFrom i cs).2 x := by
  induction cs generalizing i with
  | nil => simp [clear,clearFrom,falling,evalAt,eval]
  | cons c cs ih =>
    cases cs with
    | nil =>
      simp [clear,clearFrom,falling,evalAt,eval]
      exact ⟨-(c/m),by rw [Int.mul_neg];have := Int.emod_add_mul_ediv c m;omega⟩
    | cons b cs =>
      obtain ⟨e,⟨v,h⟩⟩ := ih (i+1)
      let t : Int := ↑(i+1) * ↑(clearFrom (i+1) (b::cs)).1
      have r : (↑(i+1) * (clear m (i+1) (b::cs)).1 : Int)%m = t%m := by
        unfold t; rw [Int.mul_emod, e, ← Int.mul_emod]
      rw [clear,clearFrom]
      simp only [Int.natCast_mul,r,Int.emod_emod]
      refine ⟨rfl, (x-i)*v - t*c/m, ?_⟩
      change t%m*c%m + (x-i)*falling _ _ x - eval (push _ 1 (t*c) _) x = _
      rw [eval_push,Hensel.mul_mod]
      have := Int.emod_add_mul_ediv (t*c) m
      grind only

private theorem strip (n : Nat) (p : Poly) (x : Int) :
    W n ∣ falling p 0 x ↔ W (n-content n p) ∣ falling (divide (content n p) p) 0 x := by
  generalize e : content n p = s
  obtain ⟨_,h⟩ := (content_iff n s p).mp (by omega)
  have eq (i : Nat) : falling p i x = W s * falling (divide s p) i x := by
    clear e
    induction p generalizing i with
    | nil => simp [falling,evalAt,divide]
    | cons a p ih =>
      obtain ⟨ha,hp⟩ := List.forall_mem_cons.mp h
      change a+(x-i)*falling p (i+1) x = W s*(a/W s+(x-i)*falling (divide s p) (i+1) x)
      rw [ih hp,Int.mul_add,Int.mul_ediv_cancel' ha]
      grind only
  rw [eq,factor_shift]

/-- Check in one pass that the quotient is odd at 0 and 1 and that the remainder vanishes at the target precision. -/
private def check (q : Monic) (m : Int) : Nat → Poly → Bool × Poly
  | i, [] => (decide (i ≠ 0), [])
  | i, a::p =>
    let t := check q m (i+1) p
    let z := q.step m i a t.2
    (t.1 && decide (i>1 ∨ z.1%2 = (if i=0 then 1 else 0)), z.2)
private theorem check_ok (q : Monic) (m x : Int) (i : Nat) (p : Poly) :
    let z := check q m i p
    z.2.length ≤ q.degree ∧ (z.1 → ∃ u : Int, (if i=0 then u%2=1 else i>1 ∨ (2:Int) ∣ x*u) ∧
      m ∣ falling p i x - (u * eval q.coefficients x + eval z.2 x)) := by
  induction p generalizing i with
  | nil =>
    simp only [check,List.length_nil,Nat.zero_le,true_and,decide_eq_true_eq]
    exact fun h => ⟨0,by simp [h],by simp [falling,evalAt,eval]⟩
  | cons a p ih =>
    let t := check q m (i+1) p
    let z := q.step m i a t.2
    obtain ⟨len,ok⟩ := ih (i+1)
    obtain ⟨sz,⟨v,hv⟩⟩ := q.step_ok m i a x t.2 len
    rw [check]
    refine ⟨Nat.le_trans (Nat.le_of_eq sz) (Nat.min_le_left ..),fun h => ?_⟩
    change (t.1 && decide (i>1 ∨ z.1%2 = (if i=0 then 1 else 0))) = true at h
    obtain ⟨pass,c⟩ := Bool.and_eq_true_iff.mp h
    obtain ⟨u,hu,⟨s,hs⟩⟩ := ok pass
    refine ⟨z.1+(x-i)*u,?_,v+(x-i)*s,?_⟩
    · have hit := of_decide_eq_true c
      cases i with
      | zero =>
        simp at hit hu ⊢
        omega
      | succ i =>
        by_cases r : i = 0
        · subst i; simp at hit ⊢
          by_cases ev : (2:Int) ∣ x
          · exact Int.dvd_mul_of_dvd_left ev
          · have : (2:Int) ∣ (x-1)*u := Int.dvd_mul_of_dvd_left (by omega)
            exact Int.dvd_mul_of_dvd_right (by omega)
        · simp [show i+1>1 by omega]
    · change a+(x-i)*falling p (i+1) x - (_ + eval z.2 x) = _
      change a+(x-i)*eval t.2 x - (eval q.coefficients x*z.1+eval z.2 x) = _ at hv
      change falling p (i+1) x - (_ + eval t.2 x) = _ at hs
      grind only

private def expand : Nat → Poly → Poly
  | _, [] => []
  | i, a::p => push (-↑i) 1 a (expand (i+1) p)
private theorem expansion (i : Nat) (p : Poly) (x : Int) :
    eval (expand i p) x = falling p i x := by
  induction p generalizing i with
  | nil => rfl
  | cons a p ih => rw [expand,eval_push,ih]; unfold falling; rw [evalAt]; grind only
private def plus : Poly → Poly → Poly
  | [], p | p, [] => p
  | a::p, b::r => (a+b)::plus p r
private def times (p : Poly) : Poly → Poly
  | [] => []
  | a::r => plus (p.map (· * a)) (0::times p r)

/-- Synthetic division by (X−e), keeping the falling factorial basis mod 2. -/
private def linearDiv (e : Int) (p : Poly) : Poly × Int :=
  sweep (fun (qs,r) i a => (r::qs, (a+(e-↑i)*r)%2)) ([],0) p 0

/-- Extract the factors vanishing at 0 and 1, as many times as their multiplicity. -/
private def splitRoots : Nat → Poly → Poly × Poly
  | 0, p => ([],p)
  | b+1, p =>
    let e := p.headD 0
    let (q,r) := linearDiv e p
    if r=0 then
      let (roots,u) := splitRoots b q
      (e::roots,u)
    else ([],p)

/-- Keep 1−Uv = Qr and add linear factors to Q one at a time. -/
private def seed (p : Poly) : Monic × Poly :=
  let (xs,u) := splitRoots (topOdd p - 1) (reduce 1 p)
  let (q,v,_) := (xs.foldl (fun (q,v,r) e =>
    let c := (linearDiv e r).2
    let err := if c=0 then r else plus r u
    (⟨reduce 1 (q.timesLinear e).lower⟩,
      if c=0 then v else reduce 1 (plus v q.coefficients),
      (linearDiv e err).1)) (⟨[]⟩,[],[1]) : Monic × Poly × Poly)
  (q,v)
private theorem seed_le (p : Poly) : (seed p).1.degree ≤ topOdd p - 1 := by
  have len (n : Nat) (a : Poly) : (splitRoots n a).1.length ≤ n := by
    induction n generalizing a with
    | zero => simp [splitRoots]
    | succ n ih =>
      rw [splitRoots]; dsimp only; split
      · exact Nat.succ_le_succ (ih _)
      · simp
  unfold seed; dsimp only
  refine Nat.le_trans ?_ (len _ (reduce 1 p))
  generalize (splitRoots _ _).1 = xs
  let init : Monic × Poly × Poly := (⟨[]⟩,[],[1])
  conv => rhs; rw [← Nat.zero_add xs.length]
  change _ ≤ init.1.degree + xs.length
  unfold init
  generalize ((⟨[]⟩,[],[1]) : Monic × Poly × Poly) = z
  induction xs generalizing z with
  | nil => exact Nat.le_refl _
  | cons e xs ih =>
    rw [List.foldl_cons,List.length_cons]
    apply Nat.le_trans (ih _)
    dsimp only [Monic.degree,reduce]
    rw [List.length_map,← Monic.degree,timesLinear_degree]
    unfold Monic.degree; omega

private structure LiftState where
  bits : Nat
  factor : Monic
  inverse : Poly

/-- Advance from k bits to t bits. The inverse needs only the correction σ = t−k bits. -/
private def liftRound (inputs : List (Int × Nat)) (state : LiftState) (t : Nat) : LiftState :=
  let ⟨k,q,v⟩ := state
  let σ := t-k
  let (u,r) := q.squarePassLow t inputs
  let mul := fun x y => q.remainder (W σ) (fun _ => 0) (times x y)
  let inv := if σ ≤ max 1 (k/2) then v else mul v (plus [2] ((mul u v).map (-·)))
  let delta := mul (divide k r) inv
  ⟨t,⟨plus q.lower (delta.map (W k * ·))⟩,inv⟩

private theorem round_degree (xs : List (Int × Nat)) (z : LiftState) (t : Nat) :
    (liftRound xs z t).factor.degree = z.factor.degree := by
  have add (a b : Poly) : (plus a b).length = max a.length b.length := by
    induction a generalizing b with
    | nil => simp [plus]
    | cons c a ih => cases b <;> simp [plus,ih] <;> omega
  dsimp only [liftRound,Monic.degree]
  rw [add,List.length_map]
  exact Nat.max_eq_left (Monic.remainder_exact ..).1

/-- Coefficients are put in descending order once. Degree 0 needs no lifting. -/
def lift (p : Poly) (n : Nat) : Monic × Poly :=
  let (q,v) := seed p
  if q.degree = 0 then (q,v) else
  let z := (schedule 1 n).foldl (liftRound p.zipIdx.reverse) ⟨1,q,v⟩
  (z.factor,z.inverse)
theorem lift_length (p : Poly) (n : Nat) : (lift p n).1.degree ≤ topOdd p - 1 := by
  unfold lift; dsimp only; split
  · exact seed_le p
  apply List.foldlRecOn (motive:=fun z : LiftState => z.factor.degree ≤ topOdd p - 1)
  · exact seed_le p
  · intro z le t _; rwa [round_degree]

def valid (n : Nat) (p : Poly) (q : Monic) : Bool :=
  let t := check q (W n) 0 p
  t.1 && t.2.all (· == 0)
def factor (n : Nat) (p : Poly) : Poly :=
  if n = 0 then [] else
  let q := (lift p n).1
  if valid n p q then q.coefficients else expand 0 p
theorem factor_ok (n : Nat) (p : Poly) (x : Int) :
    W n ∣ eval (factor n p) x ↔ W n ∣ falling p 0 x := by
  unfold factor
  split
  · next e => simp [e,W]
  · dsimp only
    split
    · next ok =>
      let q := (lift p n).1
      obtain ⟨a,b⟩ := Bool.and_eq_true_iff.mp ok
      obtain ⟨u,odd,eq⟩ := (check_ok q (W n) x 0 p).2 a
      have zero : eval (check q (W n) 0 p).2 x = 0 := by
        suffices ∀ r : Poly, r.all (· == 0) → eval r x = 0 from this _ b
        intro r
        induction r <;> simp_all [eval]
      rw [zero,Int.add_zero] at eq
      exact ((shadow eq).trans (odd_cancel (by simpa using odd : u%2=1) _ _)).symm
    · rw [expansion]

def prepare (w : Nat) (cs : Poly) : Nat × Poly :=
  let n := loss (cs.length-1)+w
  let p := (clear (W n) 0 cs).2
  let g := content n p
  (n-g,divide g p)
theorem prepare_ok (w : Nat) (cs : Poly) (j : Nat) :
    let (n,p) := prepare w cs
    W n ∣ eval (factor n p) j ↔ W w ∣ newton cs j := by
  simp only [prepare,factor_ok,← strip]
  rw [shadow (clear_ok _ _ 0 cs).2]
  change W _ ∣ eval (numerator cs) j ↔ _
  rw [numerator_exact,clear_iff]
end Factor

/-- Search for zeros in already compacted coefficients. Use solve for arbitrary input. -/
def solveZero (w : Nat) (cs : List Int) : Option Nat :=
  let (n,p) := Factor.prepare w cs
  (build n (Factor.factor n p)).seek true n
def solve (w : Nat) (want : Bool) (cs : List Int) : Option Nat :=
  if want then solveZero w (compact w cs) else firstNZ w 0 cs
theorem solve_correct (w : Nat) (want : Bool) (cs : List Int) :
    First (fun j => W w ∣ newton cs j ↔ want = true) (solve w want cs) := by
  cases want with
  | false => simpa [solve, newton] using firstNZ_ok w 0 cs
  | true =>
    let z := Factor.prepare w (compact w cs)
    apply (first_root (Nat.le_refl z.1) (Factor.factor z.1 z.2) true).congr
    exact fun j => iff_congr ((Factor.prepare_ok w (compact w cs) j).trans (compact_ok w cs j)) Iff.rfl
end PolynomialRoots

namespace PolynomialRoots
/-! ## The difference table
Take the head of each level from the first n samples. The full table is not stored.
The first n observations are recovered without assuming that later differences vanish.
-/
def delta (f : Nat → Int) (j : Nat) := f (j+1) - f j
def diff : Nat → (Nat → Int) → Nat → Int
  | 0, f => f
  | n+1, f => diff n (delta f)
def Vanishes (w n : Nat) (f : Nat → Int) : Prop := ∀ j, W w ∣ diff n f j
def triangle : Nat → List Int → List Int
  | 0, _ => []
  | _+1, [] => []
  | n+1, a :: row => a :: triangle n (List.zipWith (· - ·) row (a :: row))
def coeffs (n : Nat) (f : Nat → Int) := triangle n ((List.range n).map f)
theorem coeffs_succ (n : Nat) (f : Nat → Int) : coeffs (n+1) f = f 0 :: coeffs n (delta f) := by
  have e : ((List.range (n+1)).map f).tail = (List.range n).map (fun i => f (i+1)) := by
    simp [List.range_succ_eq_map, Function.comp_def]
  have z : List.zipWith (· - ·) ((List.range (n+1)).map f).tail
      ((List.range (n+1)).map f) = (List.range n).map (delta f) := by
    rw [e]
    apply List.ext_getElem
    · simp
    · intros; simp [delta]
  unfold coeffs
  rw [List.range_succ_eq_map, List.map_cons] at z ⊢
  rw [List.tail_cons] at z
  rw [triangle, z]

theorem coeffs_length (n : Nat) (f : Nat → Int) : (coeffs n f).length = n := by
  induction n generalizing f with
  | zero => rfl
  | succ n ih => rw [coeffs_succ, List.length_cons, ih]
theorem coeff_at (f : Nat → Int) (n i : Nat) (lt : i < (coeffs n f).length) :
    (coeffs n f)[i] = diff i f 0 := by
  induction n generalizing f i with
  | zero => simp [coeffs_length] at lt
  | succ n ih =>
    revert lt
    rw [coeffs_succ]
    intro lt
    cases i with
    | zero => rfl
    | succ i => exact ih (delta f) i (by simpa using lt)
private theorem series_zero (cs : List Int) (i : Nat) : series 0 (i+1) cs = 0 := by
  induction cs generalizing i <;> simp_all [series, choose]
private theorem series_step (cs : List Int) (x i : Nat) :
    series (x+1) (i+1) cs = series x (i+1) cs + series x i cs := by
  induction cs generalizing i with
  | nil => simp [series]
  | cons c cs ih =>
    rw [series, choose, ih]
    simp only [series]
    grind

theorem newton_step (a : Int) (cs : List Int) (x : Nat) :
    newton (a :: cs) (x+1) = newton (a :: cs) x + newton cs x := by
  simp [newton, series, choose, series_step, Int.add_assoc]

/-- Interpolation within range and extrapolation when differences vanish follow from the same induction. -/
theorem interpolate (w n : Nat) (f : Nat → Int) (x : Nat) (ok : x < n ∨ Vanishes w n f) :
    W w ∣ newton (coeffs n f) x - f x := by
  induction n generalizing f x with
  | zero =>
    have h : W w ∣ f x := ok.resolve_left (by omega) x
    change W w ∣ 0 - f x
    simpa using Int.dvd_neg.mpr h
  | succ n ih =>
    rw [coeffs_succ]
    induction x with
    | zero => simp [newton, series, series_zero, choose]
    | succ x prev =>
      have a := prev (ok.imp_left (by omega))
      have b := ih (delta f) x (ok.imp_left (by omega))
      rw [newton_step]
      rw [delta] at b
      obtain ⟨q, hq⟩ := Int.dvd_add a b
      refine ⟨q, ?_⟩
      omega

theorem funded_newton {w n B j : Nat} {f : Nat → Int} (h : Vanishes w n f) (lt : j < B) :
    W w ∣ newton (coeffs (min n B) f) j ↔ W w ∣ f j := by
  apply shadow
  apply interpolate
  by_cases e : n ≤ B
  · exact .inr (by rwa [Nat.min_eq_left e])
  · exact .inl (by omega)

/-! ### Stopping at an all-zero level
Each level is reduced mod 2^w. The truncated result equals the head column of the full
difference table with trailing zeros removed.
-/
private def shortRows (w : Nat) : Nat → List Int → List Int
  | 0, _ | _, [] => []
  | n+1, a :: row =>
    if a = 0 ∧ row.all (· == 0) then [] else
    a :: shortRows w n (List.zipWith (fun x y => (x-y) % W w) row (a::row))
def compactCoeffs (w n : Nat) (f : Nat → Int) :=
  shortRows w n ((List.range n).map (fun j => f j % W w))
private theorem prefix_delta {w n : Nat} {f : Nat → Int}
    (zero : ∀ i, i < n+1 → W w ∣ f i) (j : Nat) (lt : j < n) : W w ∣ delta f j :=
  Int.dvd_sub (zero _ (by omega)) (zero _ (by omega))
private theorem compact_step (w n : Nat) (f : Nat → Int) :
    compactCoeffs w (n+1) f =
      if (∀ j ∈ List.range (n+1), W w ∣ f j) then []
      else f 0 % W w :: compactCoeffs w n (delta f) := by
  let r := (List.range (n+1)).map (fun j => f j % W w)
  have z : List.zipWith (fun x y => (x-y) % W w) r.tail r =
      (List.range n).map (fun j => delta f j % W w) := by
    apply List.ext_getElem
    · simp [r]
    · intros; simp [r, delta, Int.emod_sub_emod, Int.sub_emod_emod]
  unfold compactCoeffs
  unfold r at z
  rw [List.range_succ_eq_map, List.map_cons] at z ⊢
  rw [List.tail_cons] at z
  rw [shortRows, z]
  simp [Int.dvd_iff_emod_eq_zero]

theorem compactCoeffs_eq (w n : Nat) (f : Nat → Int) :
    compactCoeffs w n f = trim (reduce w (coeffs n f)) := by
  have empty (m : Nat) (g : Nat → Int) :
      compactCoeffs w m g = [] ↔ ∀ i, i < m → W w ∣ g i := by
    cases m with
    | zero => simp [compactCoeffs, shortRows]
    | succ m => simp [compact_step]
  induction n generalizing f with
  | zero => rfl
  | succ n ih =>
    have cons (a : Int) (xs : List Int) : reduce w (a :: xs) = a % W w :: reduce w xs := rfl
    rw [compact_step, coeffs_succ, cons, trim]
    dsimp only
    simp only [← ih]
    split
    · next h =>
      have all : ∀ i, i < n+1 → W w ∣ f i := by simpa using h
      rw [ite_eq_left ⟨Int.emod_eq_zero_of_dvd (all 0 (by omega)), (empty ..).mpr (prefix_delta all)⟩]
    · next h =>
      rw [ite_eq_right]
      rintro ⟨base, tail⟩
      have d := (empty ..).mp tail
      apply h
      intro j hj
      have lt := List.mem_range.mp hj
      clear hj
      induction j with
      | zero => exact Int.dvd_iff_emod_eq_zero.mpr base
      | succ j prev =>
        have := Int.dvd_add (d j (by omega)) (prev (by omega))
        simpa [delta] using this

/-! ## Finite budgets and phases
Short budgets and nonzero searches read the head directly. Only zero extrapolation uses the difference table and the tree.
Both meet the same specification: the first one below the budget.
-/
def scanFrom (test : Nat → Bool) : Nat → Nat → Option Nat
  | _, 0 => none
  | j, n+1 => if test j then some j else scanFrom test (j+1) n
theorem scan_correct (test : Nat → Bool) (j n : Nat) :
    First (fun i => j ≤ i ∧ i < j+n ∧ test i = true) (scanFrom test j n) := by
  induction n generalizing j with
  | zero => constructor <;> simp [scanFrom] <;> omega
  | succ n ih =>
    rw [scanFrom]
    split
    · next h => constructor <;> grind
    · next h =>
      apply (ih (j+1)).congr
      intro i
      grind

def Hit (w : Nat) (want : Bool) (f : Nat → Int) (j : Nat) : Prop := W w ∣ f j ↔ want = true
def direct (w : Nat) (want : Bool) (B : Nat) (f : Nat → Int) : Option Nat :=
  scanFrom (fun j => decide (W w ∣ f j) == want) 0 B
theorem direct_correct (w : Nat) (want : Bool) (B : Nat) (f : Nat → Int) :
    First (fun j => j < B ∧ Hit w want f j) (direct w want B f) := by
  apply (scan_correct _ _ _).congr
  intro i
  cases want <;> simp [Hit]

/-- For a sequence that is all zero when its first n terms are, n terms suffice for a nonzero search. -/
theorem nonzero_prefix {w n : Nat} {f : Nat → Int}
    (extend : (∀ j, j < n → W w ∣ f j) → ∀ j, W w ∣ f j) (B : Nat) :
    direct w false (min n B) f = direct w false B f := by
  have d := direct_correct w false B f
  have small (i : Nat) (e : direct w false B f = some i) : i < n := by
    by_cases hi : i < n
    · exact hi
    have pre := d.quiet.2
    rw [e] at pre
    have z := extend (by
      intro j hj
      have no := pre j (show j < i by omega)
      simpa [Hit] using no)
    exact (Bool.false_ne_true ((d.sound i e).2.mp (z i))).elim
  apply First.unique (direct_correct ..)
  constructor
  · intro i e
    exact ⟨Nat.lt_min.mpr ⟨small _ e, (d.sound _ e).1⟩, (d.sound _ e).2⟩
  · intro i hi
    exact d.least i ⟨(Nat.lt_min.mp hi.1).2, hi.2⟩

theorem vanishing_prefix {w n : Nat} {f : Nat → Int} (v : Vanishes w n f)
    (zero : ∀ j, j < n → W w ∣ f j) (j : Nat) : W w ∣ f j := by
  induction n generalizing f j with
  | zero => exact v j
  | succ n ih =>
    have d := ih (f := delta f) v (prefix_delta zero)
    induction j with
    | zero => exact zero 0 (by omega)
    | succ j prev => simpa [delta] using Int.dvd_add (d j) prev

def localFirst (w : Nat) (want : Bool) (n B : Nat) (f : Nat → Int) : Option Nat :=
  if B ≤ n ∨ want = false then direct w want (min n B) f
  else clip B (solveZero w (compactCoeffs w n f))
theorem local_correct {w n B : Nat} {f : Nat → Int} (want : Bool)
    (ok : B ≤ n ∨ Vanishes w n f) :
    First (fun j => j < B ∧ Hit w want f j) (localFirst w want n B f) := by
  rw [localFirst]
  by_cases short : B ≤ n
  · rw [ite_eq_left (.inl short), Nat.min_eq_right short]
    exact direct_correct ..
  have v := ok.resolve_left short
  cases want with
  | false =>
    rw [ite_eq_left (.inr rfl), nonzero_prefix (vanishing_prefix v)]
    exact direct_correct ..
  | true =>
    rw [ite_eq_right (by simp [short]), compactCoeffs_eq]
    apply ((solve_correct w true (coeffs n f)).bounded B).congr
    intro j
    unfold Hit
    rw [shadow (interpolate w n f j (.inr v))]

def horizon (B s r : Nat) : Nat :=
  if r < s then B / s + (if r < B % s then 1 else 0) else 0
theorem rank_lt_iff {s i j r t : Nat} (hr : r < s) (ht : t < s) :
    i*s + r < j*s + t ↔ i < j ∨ i = j ∧ r < t := by
  have across (a b p q : Nat) (h : a < b) (hp : p < s) : a*s+p < b*s+q := by
    have h' := Nat.mul_le_mul_right s (Nat.succ_le_of_lt h)
    rw [Nat.succ_mul] at h'
    omega
  by_cases lt : i < j
  · exact iff_of_true (across i j r t lt hr) (.inl lt)
  by_cases eq : i = j
  · subst i; omega
  have := across j i t r (by omega) ht
  omega

theorem horizon_exact {B s r j : Nat} (hr : r < s) : j < horizon B s r ↔ j*s+r < B := by
  have pos : 0 < s := by omega
  have order := rank_lt_iff (i := j) (j := B/s) hr (Nat.mod_lt B pos)
  rw [Nat.mul_comm (B/s), Nat.add_comm (s * _), Nat.mod_add_div] at order
  rw [order, horizon, ite_eq_left hr]
  split <;> omega
def phase (f : Nat → Int) (s r j : Nat) := f (j*s+r)

/-- Find the first solution in each phase's half-open interval, map back to time j*s+r and take the least. -/
def mergePhases (s B : Nat) (seek : Nat → Nat → Option Nat) :=
  select (fun r => (seek r (horizon B s r)).map (fun j => j*s+r)) (List.range (min s B))
/-- n is the number of coefficients and s a positive stride. Extrapolation needs Admitted w n s f. -/
def search (w : Nat) (want : Bool) (n s B : Nat) (f : Nat → Int) : Option Nat :=
  mergePhases s B fun r b => localFirst w want n b (phase f s r)
def Admitted (w n s : Nat) (f : Nat → Int) : Prop := ∀ r, r < s → Vanishes w n (phase f s r)
theorem search_correct {w n s : Nat} {f : Nat → Int} (pos : 0 < s)
    (ok : Admitted w n s f) (want : Bool) (B : Nat) :
    First (fun k => k < B ∧ Hit w want f k) (search w want n s B f) := by
  let F := fun r k => ∃ j, k = j*s+r ∧ j < horizon B s r ∧ Hit w want (phase f s r) j
  unfold search mergePhases
  refine (First.select_ok (F := F) _ ?_).congr ?_
  · intro r hr
    have lt := (Nat.lt_min.mp (List.mem_range.mp hr)).1
    exact (local_correct want (.inr (ok r lt))).map _ (fun i j h =>
      Nat.add_le_add_right (Nat.mul_le_mul_right s h) r)
  · intro k
    constructor
    · rintro ⟨r, hr, j, rfl, hj, hit⟩
      have lt := (Nat.lt_min.mp (List.mem_range.mp hr)).1
      exact ⟨(horizon_exact lt).mp hj, hit⟩
    · rintro ⟨hk, hit⟩
      have hr := Nat.mod_lt k pos
      have small := Nat.mod_le k s
      have e : k / s * s + k % s = k := by
        rw [Nat.mul_comm, Nat.add_comm, Nat.mod_add_div]
      refine ⟨k%s, List.mem_range.mpr (by omega), k/s, e.symm, ?_, ?_⟩
      · exact (horizon_exact hr).mpr (by omega)
      · change Hit w want f (k/s*s+k%s)
        rwa [e]

theorem search_eq_direct {w n s : Nat} {f : Nat → Int} (pos : 0 < s)
    (ok : Admitted w n s f) (want : Bool) (B : Nat) : search w want n s B f = direct w want B f :=
  (search_correct pos ok want B).unique (direct_correct ..)

/-- The number of coefficients or directly read samples; an upper bound before early exit. -/
def count (B s n r : Nat) := min n (horizon B s r)
private theorem count_horizon {B s n r : Nat} (hr : r < s) :
    count B s n r = horizon (min B (n*s)) s r := by
  have e (j : Nat) : j < count B s n r ↔ j < horizon (min B (n*s)) s r := by
    rw [count, Nat.lt_min, horizon_exact hr, horizon_exact hr, Nat.lt_min]
    have h := rank_lt_iff (i := j) (j := n) hr (show 0 < s by omega)
    simp at h
    rw [h, and_comm]
  exact Nat.le_antisymm (by have := e (horizon (min B (n*s)) s r); omega)
    (by have := e (count B s n r); omega)
private theorem sum_horizon (B s m : Nat) (h : m ≤ s) :
    ((List.range m).map (horizon B s)).sum = m * (B/s) + min m (B%s) := by
  induction m with
  | zero => simp
  | succ m ih =>
    rw [List.range_succ, List.map_append, List.sum_append, ih (by omega), Nat.succ_mul]
    simp only [List.map_cons, List.map_nil, List.sum_cons, List.sum_nil, Nat.add_zero,
      horizon, ite_eq_left (show m < s by omega)]
    split <;> omega

theorem coefficientTotal_exact (B s n : Nat) (pos : 0 < s) :
    ((List.range s).map (count B s n)).sum = min B (n*s) := by
  have e : (List.range s).map (count B s n) =
      (List.range s).map (horizon (min B (n*s)) s) :=
    List.map_congr_left fun _ h => count_horizon (List.mem_range.mp h)
  rw [e, sum_horizon _ _ _ (Nat.le_refl _),
    Nat.min_eq_right (Nat.le_of_lt (Nat.mod_lt _ pos)), Nat.add_comm, Nat.mod_add_div]
end PolynomialRoots
namespace PolynomialRoots
/-! ## When a cubic simplifies on every input
Write the four Newton coefficients as a constant vector plus a column per input coordinate.
Congruences of the constant and of each column alone decide every state.
-/
namespace Cubic
structure Four where
  a : Int
  b : Int
  c : Int
  d : Int
  deriving Repr, DecidableEq
def Four.list (p : Four) := [p.a,p.b,p.c,p.d]
def mix (u : Int) (p q : Four) : Four := ⟨u*p.a+q.a,u*p.b+q.b,u*p.c+q.c,u*p.d+q.d⟩
def powers (p : Four) : Four := ⟨6*p.a,6*p.b-3*p.c+2*p.d,3*p.c-3*p.d,p.d⟩
theorem powers_ok (p : Four) : (powers p).list = numerator p.list := by
  simp only [powers, Four.list, numerator,clearFrom,push]
  simp
  grind
def gate (t : Nat) (v : Int) (p : Four) : Bool :=
  decide (W t ∣ p.a ∧ W t ∣ p.b ∧ W (t+1) ∣ p.c-v ∧ W (t+1) ∣ p.d)
def word (w : Nat) (p : Four) : Four := ⟨p.a%W w,p.b%W w,p.c%W w,p.d%W w⟩
theorem gate_word {t w : Nat} (lt : t<w) (v : Int) (p : Four) :
    gate t v (word w p) = gate t v p := by
  have e : W (t+1) ∣ (p.c%W w-v) - (p.c-v) := by
    apply weaken lt
    exact ⟨-(p.c/W w), by rw [Int.mul_neg]; have := Int.emod_add_mul_ediv p.c (W w);omega⟩
  rw [Bool.eq_iff_iff]
  simp only [gate,word,decide_eq_true_eq,mod_preserves lt,mod_preserves (Nat.le_of_lt lt),shadow e]
def atInput (base : Four) : List Four → List Int → Four
  | [], _ | _, [] => base
  | p::ps, u::us => mix u p (atInput base ps us)
def certify (w t : Nat) (base : Four) (cols : List Four) :=
  gate t (W t) (word w (powers base)) &&
    cols.all (fun p => gate t 0 (word w (powers p)))
theorem certify_iff {w t : Nat} (lt : t<w) (base : Four) (cols : List Four) :
    certify w t base cols = true ↔
      ∀ x, gate t (W t) (powers (atInput base cols x)) = true := by
  have linear (u : Int) (p q : Four) : powers (mix u p q) = mix u (powers p) (powers q) := by
    simp only [powers,mix]; grind
  have add (p q : Four) (u : Int) (a : gate t 0 p = true) (b : gate t (W t) q = true) :
      gate t (W t) (mix u p q) = true := by
    simp only [gate,decide_eq_true_eq] at *
    simp only [mix,Int.sub_zero] at *
    rw [Int.add_sub_assoc]
    exact ⟨Int.dvd_add (Int.dvd_mul_of_dvd_right a.1) b.1,
      Int.dvd_add (Int.dvd_mul_of_dvd_right a.2.1) b.2.1,
      Int.dvd_add (Int.dvd_mul_of_dvd_right a.2.2.1) b.2.2.1,
      Int.dvd_add (Int.dvd_mul_of_dvd_right a.2.2.2) b.2.2.2⟩
  simp only [certify,Bool.and_eq_true,List.all_eq_true,gate_word lt]
  induction cols with
  | nil => simp [atInput]
  | cons p ps ih =>
    rw [List.forall_mem_cons]
    constructor
    · rintro ⟨b,h,a⟩ x
      cases x with
      | nil => exact b
      | cons u us => rw [atInput,linear]; exact add _ _ _ h (ih.mp ⟨b,a⟩ us)
    · intro all
      have prev := ih.mpr fun x => by
        have z := all (0::x)
        rw [atInput,linear] at z
        simpa [mix] using z
      refine ⟨prev.1,?_,prev.2⟩
      have one := all [1]
      have b := prev.1
      rw [atInput,show atInput base ps [] = base by cases ps <;> rfl,linear] at one
      simp only [gate,decide_eq_true_eq] at *
      simp only [mix,Int.one_mul,Int.sub_zero,Int.add_sub_assoc] at *
      exact ⟨by simpa using Int.dvd_sub one.1 b.1,
        by simpa using Int.dvd_sub one.2.1 b.2.1,
        by simpa using Int.dvd_sub one.2.2.1 b.2.2.1,
        by simpa using Int.dvd_sub one.2.2.2 b.2.2.2⟩

theorem normalized {t : Nat} {p : Four} (h : gate t (W t) p = true) :
    let q := divide t p.list
    (∀ x, eval p.list x = W t * eval q x) ∧
      (p.c / W t)%2 = 1 ∧ (p.d / W t)%2 = 0 := by
  obtain ⟨a,b,c,d⟩ := of_decide_eq_true h
  obtain ⟨u,hu⟩ := c
  obtain ⟨v,hv⟩ := d
  rw [show W (t+1) = W t * 2 from Int.pow_succ .., Int.mul_assoc] at hu hv
  have e : p.c = W t * (1+2*u) := by rw [Int.mul_add,Int.mul_one]; omega
  have all : ∀ z ∈ p.list, W t ∣ z := by
    simp only [Four.list,List.forall_mem_cons]
    exact ⟨a,b,⟨_,e⟩,⟨_,hv⟩,by simp⟩
  refine ⟨eval_divide all,?_⟩
  rw [e,hv,Int.mul_ediv_cancel_left _ (pow_ne t),Int.mul_ediv_cancel_left _ (pow_ne t)]
  omega
end Cubic
end PolynomialRoots

/-! ## Appendix B. Bounds on degree sequences and arithmetic precision -/
namespace PolynomialRoots
/-! ## Total work charged by degree
A Plan list holds the positive degrees visited, in preorder. A single branch is recorded
when the degree drops. The height of the stored tree and zero leaves are not charged.
-/
namespace Budget

inductive Plan : Nat → List Nat → Prop
  | leaf {m} : 0<m → Plan m [m]
  | single {m a xs} : a<m → Plan a xs → Plan m (m::xs)
  | fork {m a b xs ys} : a+b≤m → Plan a xs → Plan b ys → Plan m (m::(xs++ys))
theorem pos {m xs} (t : Plan m xs) : 0<m := by induction t <;> omega
def hits (q : Nat) : List Nat → Nat
  | [] => 0
  | m::xs => (if q ∣ m then 1 else 0) + hits q xs
theorem count_bound {m xs} (t : Plan m xs) (q : Nat) (pq : 0<q) : hits q xs ≤ 2*(m/q)-1 := by
  have strict {a d : Nat} (lt : a<d) (dvd : q ∣ d) : a/q<d/q :=
    (Nat.div_lt_iff_lt_mul pq).mpr (by rwa [Nat.div_mul_cancel dvd])
  have app (l r : List Nat) : hits q (l++r) = hits q l + hits q r := by
    induction l <;> simp_all only [List.nil_append, List.cons_append,hits,Nat.zero_add,Nat.add_assoc]
  induction t with
  | @leaf m pm =>
    rw [hits,hits]
    split
    · next h => have z := strict pm h; rw [Nat.zero_div] at z; omega
    · omega
  | @single m a xs lt _ ih =>
    have le : a/q ≤ m/q := Nat.div_le_div_right (Nat.le_of_lt lt)
    rw [hits]
    split
    · next h => have := strict lt h; omega
    · omega
  | @fork m a b xs ys le l r ih jh =>
    have pa := pos l
    have pb := pos r
    have all : a/q+b/q ≤ m/q := by
      rw [Nat.le_div_iff_mul_le pq,Nat.add_mul]
      exact Nat.le_trans (Nat.add_le_add (Nat.div_mul_le_self ..) (Nat.div_mul_le_self ..)) le
    rw [hits,app]
    split
    · next h =>
      have := strict (show a<m by omega) h
      have := strict (show b<m by omega) h
      omega
    · omega

def cost (l : Nat) : List Nat → Nat
  | [] => 0
  | m::xs => valuation l m + cost l xs
private theorem layer (l : Nat) (xs : List Nat) :
    cost (l+1) xs = cost l xs + hits (2^(l+1)) xs := by
  induction xs with
  | nil => rfl
  | cons m xs ih =>
    rw [cost,cost,hits,ih]
    have e : l+1 ≤ valuation (l+1) m ↔ 2^(l+1) ∣ m := by
      rw [valuation_iff,and_iff_right (Nat.le_refl _), W, ← Int.ofNat_dvd (m:=2^(l+1)), Int.natCast_pow]
      rfl
    have f : valuation l m = min l (valuation (l+1) m) := by
      unfold valuation; split <;> omega
    rw [f]
    have le := ((valuation_iff (l+1) _ m).mp (Nat.le_refl _)).1
    split <;> omega

private def floors (d : Nat) : Nat → Nat
  | 0 => 0
  | l+1 => floors d l + d/2^(l+1)
private theorem floors_le (l d : Nat) : floors d l ≤ loss d := by
  have shift (a n : Nat) : floors a (n+1) = a/2 + floors (a/2) n := by
    induction n with
    | zero => simp [floors]
    | succ n ih =>
      rw [floors,ih,floors,Nat.div_div_eq_div_mul,Nat.pow_succ, Nat.mul_comm _ 2,
        Nat.add_assoc]
  induction l generalizing d with
  | zero => exact Nat.zero_le _
  | succ l ih =>
    rw [shift,loss]
    split
    · next h => subst d; simpa only [Nat.zero_div,Nat.zero_add,show loss 0 = 0 by rw [loss]; rfl] using ih 0
    · exact Nat.add_le_add_left (ih _) _

def work (d : Nat) (xs : List Nat) := cost d.log2 xs
def popcount (d : Nat) := d-loss d
theorem valuation_budget {d xs} (t : Plan d xs) : work d xs + d.log2 ≤ 2*loss d := by
  have aux (l : Nat) (le : l ≤ d.log2) : cost l xs + l ≤ 2*floors d l := by
    induction l with
    | zero =>
      have z (ys : List Nat) : cost 0 ys = 0 := by
        induction ys <;> simp_all [cost, valuation]
      simp [z,floors]
    | succ l ih =>
      have big := (Nat.le_log2 (Nat.ne_of_gt (pos t))).mp le
      have h : 1 ≤ d/2^(l+1) := (Nat.le_div_iff_mul_le (Nat.two_pow_pos _)).mpr (by simpa)
      have := count_bound t _ (Nat.two_pow_pos (l+1))
      rw [layer,floors]
      have := ih (by omega)
      omega
  exact Nat.le_trans (aux _ (Nat.le_refl _)) (Nat.mul_le_mul_left _ (floors_le ..))

theorem charged_nodes_upper {d xs} (t : Plan d xs) :
    xs.length + work d xs ≤ 4*d - 2*popcount d - d.log2 - 1 := by
  have one (ys : List Nat) : hits 1 ys = ys.length := by
    induction ys <;> simp_all [hits,Nat.add_comm]
  have h := count_bound t 1 (by decide)
  rw [one,Nat.div_one] at h
  have := valuation_budget t
  have := loss_le d
  have := pos t
  unfold popcount
  omega

theorem forest_budget (ps : List (Nat × Nat)) (ok : ∀ p ∈ ps, p.2+1 ≤ 2*p.1) :
    (ps.map Prod.snd).sum + ps.length ≤ 2*(ps.map Prod.fst).sum := by
  induction ps with
  | nil => decide
  | cons p ps ih =>
    obtain ⟨h,t⟩ := List.forall_mem_cons.mp ok
    simp only [List.map_cons,List.sum_cons,List.length_cons]
    have := ih t
    omega
end Budget
end PolynomialRoots
/-! ### The size of the compacted tree
Assign to each nonempty subtree the number of classes left in it. Both sides of a split are nonempty.
Bounding the leaves by the input degree next requires examining the coefficient conversion.
-/
namespace PolynomialRoots.Compact
open Budget

def Node.leaves : Node → Nat
  | .leaf _ => 1
  | .fork _ l r => l.leaves + r.leaves

def Node.nodes : Node → Nat
  | .leaf _ => 1
  | .fork _ l r => 1 + l.nodes + r.nodes

def Node.labels : Node → List Nat
  | .leaf _ => [1]
  | .fork _ l r => (l.leaves + r.leaves) :: (l.labels ++ r.labels)

theorem Node.plan (t : Node) : Plan t.leaves t.labels := by
  induction t with
  | leaf => exact Plan.leaf (by simp [leaves])
  | fork _ l r il ir => exact Plan.fork (Nat.le_refl _) il ir

theorem Node.count (t : Node) :
    t.labels.length = t.nodes ∧ t.nodes + 1 = 2*t.leaves ∧ t.list.length = t.leaves := by
  induction t <;> simp only [labels,nodes,leaves,list,List.length_cons,
    List.length_nil,List.length_append,and_self] <;> omega

theorem Node.work_bound (t : Node) :
    t.nodes + work t.leaves t.labels ≤
      4*t.leaves - 2*popcount t.leaves - t.leaves.log2 - 1 := by
  rw [← t.count.1]
  exact charged_nodes_upper t.plan

def size : Index → Nat
  | none => 0
  | some t => t.nodes

theorem size_exact (s : Index) : size s = 2*(classes s).length - 1 := by
  cases s with
  | none => rfl
  | some t =>
    simp only [size,classes]
    have := t.count
    omega

theorem storage (n : Nat) (p : Poly) :
    size (index n p) = 2*((build n p).classes n).length - 1 := by
  rw [size_exact,index_eq]

def degreeLimit (p : Poly) := max 1 ((trim p).length - 1)

end PolynomialRoots.Compact

/-! ### Bounding leaves by the input degree
1. Set conditions on coefficient divisibility, and handle remainders, cubic simplification and common factors.
2. Show the sum of the multiplicities of 0 and 1 mod 2 is at most the effective degree.
3. Show each child's substitution and multi-digit moves keep this bound.
4. Apply induction on the remaining precision to grow, and finally handle the initial degree reduction.
-/
namespace PolynomialRoots
namespace Degree

/-! If every coefficient is a multiple of 2^k, terms above degree d are divisible by
one more digit. In this form it applies even when all coefficients are zero and before removing a common factor. -/
def coeff : Poly → Nat → Int
  | [], _ => 0
  | c :: _, 0 => c
  | _ :: p, i+1 => coeff p i

theorem map_coeff (p : Poly) (f : Int → Int) (z : f 0 = 0) (i : Nat) :
    coeff (p.map f) i = f (coeff p i) := by
  induction p generalizing i with
  | nil => simp [coeff,z]
  | cons a p ih => cases i <;> simp [coeff,ih]

theorem all_coeff (p : Poly) (k : Nat) :
    (∀ i, W k ∣ coeff p i) ↔ ∀ c ∈ p, W k ∣ c := by
  induction p with
  | nil => simp [coeff]
  | cons a p ih =>
    rw [List.forall_mem_cons,← ih]
    exact ⟨fun h => ⟨h 0,fun i => h (i+1)⟩, fun h i => by cases i; exact h.1; exact h.2 _⟩

theorem outside (p : Poly) (i : Nat) (h : p.length ≤ i) : coeff p i = 0 := by
  induction p generalizing i with
  | nil => rfl
  | cons a p ih => cases i with
    | zero => simp at h
    | succ i => exact ih i (by simpa using h)

theorem trimmed (p : Poly) (i : Nat) : coeff (trim p) i = coeff p i := by
  induction p generalizing i with
  | nil => rfl
  | cons a p ih =>
    rw [trim]
    dsimp only
    split
    · next h => cases i <;> simp [coeff,h.1,← ih,h.2]
    · cases i <;> simp [coeff,ih]

def Limit (n d : Nat) (p : Poly) : Prop :=
  ∀ k, k < n → (∀ i, W k ∣ coeff p i) → ∀ i, d < i → W (k+1) ∣ coeff p i

theorem Limit.short {p : Poly} {d : Nat} (h : p.length ≤ d+1) (n : Nat) :
    Limit n d p := by
  intro k _ _ i hi
  rw [outside p i (by omega)]
  simp

theorem Limit.prepare {n d : Nat} {p : Poly} (h : Limit n d p) :
    Limit n d (foldCubic n (trim (reduce n p))) := by
  have ht : Limit n d (trim (reduce n p)) := by
    intro k hk all i hi
    simp only [trimmed,reduce,map_coeff p (fun x => x % W n) (Int.zero_emod _)] at *
    exact (mod_preserves hk _).mpr (h k hk (fun j => (mod_preserves (n:=n) (by omega) _).mp (all j)) i hi)
  unfold foldCubic
  split
  · next a b c e eq =>
    rw [eq] at ht
    split
    · next ok =>
      by_cases hn : n = 0
      · intro k hk; omega
      have hd : 2 ≤ d := by
        apply Classical.byContradiction; intro bad
        have hx := ht 0 (by omega) (by simp [W]) 2 (by omega)
        change (2:Int) ∣ c at hx
        omega
      exact Limit.short (by simp;omega) _
    · simpa only [eq] using ht
  · exact ht

theorem Limit.divideBy {p : Poly} {s n d : Nat} (h : Limit n d p)
    (a : ∀ c ∈ p, W s ∣ c) : Limit (n-s) d (divide s p) := by
  have e (i j : Nat) : W j ∣ coeff (divide s p) i ↔ W (s+j) ∣ coeff p i := by
    rw [divide,map_coeff p (fun x => x / W s) (Int.zero_ediv _), show W (s+j) = W s * W j from Int.pow_add ..]
    rw [← Int.mul_dvd_mul_iff_left (pow_ne s), Int.mul_ediv_cancel' ((all_coeff p s).mpr a i)]
  intro k hk all i hi
  exact (e i _).mpr (h (s+k) (by omega) (fun j => (e j k).mp (all j)) i hi)

/-! The first and last odd coefficients. The number of even ones from low degree is the multiplicity at the origin. -/
def low : Poly → Nat
  | [] => 0
  | a::p => if a%2 = 1 then 0 else low p + 1

theorem ends (p : Poly) (h : 0 < topOdd p) :
    low p < topOdd p ∧ coeff p (low p) % 2 = 1 ∧
    coeff p (topOdd p - 1) % 2 = 1 := by
  induction p with
  | nil => simp [topOdd] at h
  | cons a p ih =>
    by_cases hp : 0 < topOdd p
    · obtain ⟨lt,u,v⟩ := ih hp
      have e : topOdd p = topOdd p - 1 + 1 := by omega
      have last : coeff (a::p) (topOdd p) % 2 = 1 := by
        rw [e,coeff]; exact v
      by_cases ha : a%2=1 <;> simp [topOdd,hp,low,ha,last,coeff,u,lt]
    · simp [topOdd,hp] at h
      have ha : a%2=1 := by split at h <;> omega
      simp [topOdd,hp,low,ha,coeff]

theorem even_iff (p : Poly) : topOdd p = 0 ↔ EvenCoeffs p := by
  induction p with
  | nil => simp [topOdd,EvenCoeffs]
  | cons a p ih =>
    change topOdd (a::p) = 0 ↔ ∀ c ∈ a::p, (2:Int) ∣ c
    rw [List.forall_mem_cons]
    change _ ↔ _ ∧ EvenCoeffs p
    rw [← ih,topOdd]
    dsimp only; split <;> (try split) <;> omega

theorem shift_push (p : Poly) (a c : Int) :
    topOdd (push a 1 c p) = topOdd (c::p) := by
  induction p generalizing c with
  | nil => rfl
  | cons b p ih =>
    rw [push,Int.one_mul]
    simp only [topOdd,ih]
    by_cases h : 0 < topOdd (b::p)
    · simp [topOdd] at h; grind
    · have e := (even_iff _).mp (show topOdd (b::p) = 0 by omega)
      have : (2:Int) ∣ b := e b (by simp)
      have eq : (c+a*b)%2=c%2 := by
        rw [Int.add_emod,Int.mul_emod,Int.emod_eq_zero_of_dvd this]
        simp
      simp only [eq]
      rfl

theorem shift_top (p : Poly) (a : Int) : topOdd (affine a 1 p) = topOdd p := by
  induction p with
  | nil => rfl
  | cons c p ih => rw [affine,shift_push]; simp only [topOdd,ih]

theorem low_push (p : Poly) (c : Int) (hc : c%2 = 0) :
    low (push 1 1 c p) = low p ∨ topOdd p = 0 := by
  induction p generalizing c with
  | nil => exact .inr rfl
  | cons b p ih =>
    rw [push,Int.one_mul,low,low]
    by_cases hb : b%2 = 1
    · exact .inl (by rw [ite_eq_left hb,ite_eq_left (show (c+b)%2 = 1 by omega)])
    · rcases ih b (by omega) with e|e
      · left; rw [ite_eq_right hb,ite_eq_right (show (c+b)%2 ≠ 1 by omega),e]
      · right; simp [topOdd,e,hb]

theorem sum_low (p : Poly) (h : 0 < topOdd p) :
    low p + low (affine 1 1 p) < topOdd p := by
  induction p with
  | nil => simp [topOdd] at h
  | cons c p ih =>
    by_cases hc : c%2=1
    · have e := (ends (affine 1 1 (c::p)) (by rw [shift_top];exact h)).1
      rw [shift_top] at e
      rw [low,ite_eq_left hc,Nat.zero_add]; exact e
    · have hp : 0 < topOdd p := by
        rw [topOdd,ite_eq_right hc] at h
        dsimp only at h
        split at h <;> omega
      have a := (low_push (affine 1 1 p) c (by omega)).resolve_right (by rw [shift_top];omega)
      rw [affine,a,low,ite_eq_right hc,topOdd,ite_eq_left hp]
      have := ih hp
      omega

/-! Scaling the variable by 2^b multiplies the i-th coefficient by 2^(bi). If the m-th
coefficient is odd, higher coefficients are divisible by more 2s than the m-th. -/
theorem scaled {p q : Poly} {n b m : Nat} (hb : 0 < b)
    (odd : coeff p m % 2 = 1)
    (eq : ∀ i, W n ∣ coeff q i - W (i*b) * coeff p i) : Limit n m q := by
  intro k hk all i hi
  have transfer (j a : Nat) (ha : a ≤ n) :
      W a ∣ coeff q j ↔ W a ∣ W (j*b) * coeff p j := shadow (weaken ha (eq j))
  have km : k ≤ m*b := by
    apply Classical.byContradiction
    intro h
    have f := (transfer m k (by omega)).mp (all m)
    have g := weaken (show m*b+1 ≤ k by omega) f
    rw [show W (m*b+1) = W (m*b) * 2 from Int.pow_succ ..,
      Int.mul_dvd_mul_iff_left (pow_ne _)] at g
    omega
  have lt := Nat.mul_lt_mul_of_pos_right hi hb
  exact (transfer i (k+1) hk).mpr (weaken (show k+1 ≤ i*b by omega) (Int.dvd_mul_right ..))

theorem push_zero (a b c : Int) (p : Poly) :
    coeff (push a b c p) 0 = c + a * coeff p 0 := by
  cases p <;> simp [coeff,push]

theorem push_succ (a b c : Int) (p : Poly) (i : Nat) :
    coeff (push a b c p) (i+1) = b * coeff p i + a * coeff p (i+1) := by
  induction p generalizing c i with
  | nil => cases i <;> simp [coeff,push]
  | cons u p ih =>
    cases i with
    | zero => exact push_zero a b (b*u) p
    | succ i => rw [push,coeff,ih,coeff,coeff]

theorem affine_scale (a : Int) (p : Poly) (i : Nat) :
    coeff (affine a 2 p) i = W i * coeff (affine a 1 p) i := by
  induction p generalizing i with
  | nil => simp [affine,coeff]
  | cons c p ih =>
    cases i with
    | zero => simp only [affine,push_zero,ih,W,Int.pow_zero,Int.one_mul]
    | succ i =>
      rw [affine,affine,push_succ,push_succ,ih,ih,
        show W (i+1) = W i * 2 from Int.pow_succ ..]
      grind

theorem zero_shift (p : Poly) : affine 0 1 p = p := by
  have step (xs : Poly) (c : Int) : push 0 1 c xs = c::xs := by
    induction xs generalizing c <;> simp_all [push]
  induction p <;> simp_all [affine]

theorem stretch_coeff (n b : Nat) (p : Poly) (t : Int) (i : Nat) :
    W n ∣ coeff (stretch n (W b) t p) i - t * W (i*b) * coeff p i := by
  induction p generalizing i t with
  | nil => simp [coeff,stretch]
  | cons c p ih =>
    rw [stretch]
    split
    · next h => simp [h,coeff]
    · cases i with
      | zero =>
        simp only [coeff,Nat.zero_mul,W,Int.pow_zero,Int.mul_one]
        have := Int.emod_add_mul_ediv (c*t) (W n)
        exact ⟨-(c*t / W n),by unfold W at *; grind⟩
      | succ i =>
        rw [coeff,coeff,Nat.succ_mul,show W (i*b+b) = W (i*b)*W b from Int.pow_add ..]
        obtain ⟨z,hz⟩ := ih (t*W b % W n) i
        have := Int.emod_add_mul_ediv (t*W b) (W n)
        exact ⟨z-(t*W b / W n)*W (i*b)*coeff p i,by grind⟩

theorem stair_odd (p : Poly) (b m : Nat) (h : stair b m p = true) :
    coeff p m % 2 = 1 := by
  induction m generalizing p with
  | zero =>
    cases p with
    | nil => contradiction
    | cons c p => exact (show c%2=1 ∧ EvenCoeffs p from of_decide_eq_true h).1
  | succ m ih =>
    cases p with
    | nil => contradiction
    | cons c p => exact ih p ((Bool.and_eq_true _ _).mp h).2

theorem inside_limit {n : Nat} {q : Poly} {j : Jump}
    (h : Fits n j.mult q j.center j.depth) :
    Limit (n-j.paid) j.mult (j.inside n q) := by
  let p := affineMod n j.center 1 q
  have a := scaled (n:=n) (q:=stretch n (W j.depth) 1 p) j.hd
    (stair_odd p _ _ h.2) (fun i => by simpa using stretch_coeff n j.depth p 1 i)
  exact a.divideBy ((content_iff ..).mp (fits_content h)).2

/-! The leaf count of a tree at fixed precision. Changing the starting class does not change it. -/
def count : Tree → Nat → Nat
  | .flat v, k => if k ≤ v then 1 else 0
  | .fork g l r, k => if k ≤ g then 1 else count l (k-g) + count r (k-g)
  | .jump g j t, k => if k-g ≤ j.paid then 1 else count t (k-g-j.paid)

theorem count_collect (t : Tree) (k : Nat) (a : Coset) :
    (Compact.classes (Compact.collect t k a)).length = count t k := by
  induction t generalizing k a with
  | flat v =>
    by_cases h : k ≤ v <;> simp [Compact.collect,Compact.classes,Compact.Node.list,count,h]
  | fork g l r il ir =>
    by_cases h : k ≤ g
    · simp [Compact.collect,Compact.classes,Compact.Node.list,count,h]
    · rw [Compact.collect,count,ite_eq_right h,ite_eq_right h,Compact.join_classes,
        List.length_append,il,ir]
  | jump g j t ih =>
    by_cases h : k-g ≤ j.paid
    · simp [Compact.collect,Compact.classes,Compact.Node.list,count,h]
    · simp only [Compact.collect,count,ite_eq_right h,ih]

theorem count_raise (t : Tree) (s k : Nat) :
    count (t.raiseBy s) k = count t (k-s) := by
  cases t <;> simp only [Tree.raiseBy,count,Nat.sub_sub,Nat.sub_le_iff_le_add']

theorem count_join (l r : Tree) (n : Nat) :
    count (l.join r) (n+1) ≤ count l (n+1) + count r (n+1) := by
  cases l <;> cases r <;> simp [Tree.join,count]
  split <;> simp [count] <;> grind

theorem peel_count (n : Nat) (p : Poly) (a : Int) (h : 0 < topOdd p)
    (ih : ∀ q d, 0 < d → Limit n d q → count (grow n q) n ≤ d) :
    count (peel (grow n) (affine a 2 p)) (n+1) ≤ low (affine a 1 p) := by
  rw [peel]
  split
  · next e =>
    have odd := (ends (affine a 1 p) (by rw [shift_top];exact h)).2.1
    have lim := scaled (n:=n+1) (q:=affine a 2 p) (b:=1) (by decide)
      odd (fun i => by simp [affine_scale])
    have all : EvenCoeffs (affine a 2 p) := by
      have tail := tail_affine a p
      cases eq : affine a 2 p with
      | nil => simp [EvenCoeffs]
      | cons c q =>
        rw [eq] at e tail
        exact List.forall_mem_cons.mpr ⟨e,tail⟩
    have pos : 0 < low (affine a 1 p) := by
      have ev := (all_coeff _ 1).mpr all 0
      rw [affine_scale,show W 0 = 1 by rfl,Int.one_mul] at ev
      change (2:Int) ∣ coeff (affine a 1 p) 0 at ev
      by_cases hz : low (affine a 1 p) = 0
      · rw [hz] at odd; omega
      · omega
    rw [count_raise]
    exact ih _ _ pos (lim.divideBy (s:=1) all)
  · simp [count]

theorem branch_count (n : Nat) (p : Poly) (h : 0 < topOdd p)
    (ih : ∀ q d, 0 < d → Limit n d q → count (grow n q) n ≤ d) :
    count (branch (grow n) p) (n+1) < topOdd p := by
  rw [branch]
  split
  · next tail =>
    have odd : ¬(2:Int) ∣ p.headD 0 := by
      intro ev
      have full : EvenCoeffs p := by
        cases p with
        | nil => simp [EvenCoeffs]
        | cons c q => exact List.forall_mem_cons.mpr ⟨ev,tail⟩
      have := (even_iff p).mpr full
      omega
    rw [peel,ite_eq_right odd]; simpa [count] using h
  · apply Nat.lt_of_le_of_lt (count_join ..)
    have l := peel_count n p 0 h ih
    have r := peel_count n p 1 h ih
    rw [zero_shift] at l
    exact Nat.lt_of_le_of_lt (Nat.add_le_add l r) (sum_low p h)

theorem simple_count {n : Nat} {p : Poly} {t : Tree} (e : simple n p = some t) :
    count t (n+1) = 1 := by
  unfold simple at e
  dsimp only at e
  split at e
  · cases e; simp [count,Jump.paid]
  · contradiction

/-- Right after removing a common factor, the highest odd coefficient lies within the bound. -/
theorem top_bound {n d : Nat} {p : Poly} (h : Limit (n+1) d p)
    (nog : ¬0 < content (n+1) p) : 0 < topOdd p ∧ topOdd p ≤ d+1 := by
  have pos : 0 < topOdd p := by
    apply Nat.pos_of_ne_zero
    intro he
    exact nog ((content_iff (n+1) 1 p).mpr ⟨by omega,(even_iff p).mp he⟩)
  refine ⟨pos,?_⟩
  by_cases lt : d < topOdd p - 1
  · have e := h 0 (by omega) (by simp [W]) _ lt
    change (2:Int) ∣ coeff p (topOdd p - 1) at e
    have := (ends p pos).2.2
    omega
  · omega

/-- The induction variable is the remaining precision. Exhausted branches still inherit a positive bound. -/
theorem grow_bound (n : Nat) (p : Poly) (d : Nat) (hd : 0 < d) (hp : Limit n d p) :
    count (grow n p) n ≤ d := by
  induction n using Nat.strongRecOn generalizing p d with
  | ind n ih =>
    cases n with
    | zero => simp [grow,count]; omega
    | succ n =>
      let q := foldCubic (n+1) (trim (reduce (n+1) p))
      have lim : Limit (n+1) d q := hp.prepare
      rw [grow]; dsimp only
      split
      · next hg =>
        let g := content (n+1) q
        have pos : 0 < g := hg
        have facts := (content_iff (n+1) g q).mp (Nat.le_refl _)
        rw [count_raise]
        exact ih (n+1-g) (by omega) _ d hd (lim.divideBy facts.2)
      · next h =>
        obtain ⟨pos,le⟩ := top_bound lim h
        split
        · next t e => rw [simple_count e]; exact hd
        · split
          · next j e =>
            have cert := propose_spec (n+1) q
            rw [show propose (n+1) q = some j from e] at cert
            have fit : Fits (n+1) j.mult q j.center j.depth := cert.1
            have eq := (identifies (j:=j) fit).1
            have pay : 0 < j.paid := Nat.mul_pos j.hm j.hd
            rw [count,Nat.sub_zero]
            split
            · exact hd
            · exact Nat.le_trans
                (ih (n+1-j.paid) (by omega) _ j.mult j.hm (inside_limit fit)) (by omega)
          · exact Nat.le_of_lt_succ (Nat.lt_of_lt_of_le
              (branch_count n q pos (ih n (by omega))) le)

/-! Even with trailing zeros, division by a monic polynomial does not raise the degree. -/
def Below (b : Nat) (p : Poly) := ∀ i, b ≤ i → coeff p i = 0

theorem coeff_get (p : Poly) (i : Nat) : coeff p i = p[i]?.getD 0 := by
  induction p generalizing i with
  | nil => simp [coeff]
  | cons a p ih => cases i <;> simp [coeff,ih]

theorem cancel_zero (p q : Poly) (m : Int) (i : Nat) (h : coeff p i = 0) :
    coeff (Monic.cancel 0 m p q) i = 0 := by
  induction p generalizing q i with
  | nil => simp [Monic.cancel,coeff]
  | cons a p ih =>
    cases q with
    | nil => simp [Monic.cancel,coeff]
    | cons c q =>
      cases i with
      | zero => simp_all [coeff,Monic.cancel]
      | succ i => exact ih q i h

theorem step_below (q : Monic) (m c : Int) (r : Poly) (b : Nat) (le : b ≤ q.degree)
    (h : Below b (c::r)) : Below b (q.step m 0 c r).2 := by
  have noop (xs : Poly) (a : Int) : push 0 1 a xs = a::xs := by
    induction xs generalizing a <;> simp_all [push]
  intro i hi
  simp only [Monic.step,Int.neg_zero,noop]
  split
  · rw [map_coeff _ (fun x => x % m) (Int.zero_emod _),h i hi,Int.zero_emod]
  · next no =>
    have e := h r.length (by omega)
    rw [coeff_get] at e
    rw [List.getLast?_eq_getElem?,List.length_cons,Nat.add_sub_cancel,e]
    apply cancel_zero
    rw [coeff_get,List.getElem?_dropLast]
    split
    · rw [← coeff_get]; exact h i hi
    · rfl

theorem remainder_below (q : Monic) (m : Int) (p : Poly) (b : Nat)
    (le : b ≤ q.degree) (h : Below b p) (i : Nat) :
    Below b (Monic.sweep (q.next m (fun _ => 0) false) ([],[]) p i).2 := by
  induction p generalizing i b with
  | nil => intro j _; rfl
  | cons a p ih =>
    rw [Monic.sweep_cons]
    have tail : Below (b-1) p := fun j hj => h (j+1) (by omega)
    have r := ih (b-1) (by omega) tail (i+1)
    apply step_below q m a _ b le
    intro j hj
    cases j with
    | zero => exact h 0 hj
    | succ j => exact r j (by omega)

theorem initial (p : Poly) (n : Nat) : Limit n (Compact.degreeLimit p) (shorten n p) := by
  let d := Compact.degreeLimit p
  have h : Below (d+1) p := by
    intro i hi
    rw [← trimmed]
    apply outside
    unfold d Compact.degreeLimit at hi
    omega
  by_cases le : 2*n ≤ d+1
  · exact Limit.short (Nat.le_trans (shorten_length n p) le) n
  have short : Below (d+1) (shorten n p) := by
    rw [shorten]
    split
    · exact h
    · exact remainder_below (Monic.nullPoly n) (W n) p (d+1)
        (by rw [Monic.null_degree];omega) h 0
  intro k _ _ i hi
  rw [short i hi]
  simp

end Degree
namespace Compact

/-- The number of classes at fixed precision. Only constant expressions take 1 as the bound. -/
theorem leaves_bound (n : Nat) (p : Poly) :
    (classes (index n p)).length ≤ degreeLimit p := by
  rw [index,Degree.count_collect,build]
  exact Degree.grow_bound _ _ _ (by unfold degreeLimit; omega) (Degree.initial p n)

theorem storage_linear (n : Nat) (p : Poly) :
    size (index n p) ≤ 2 * max 1 ((trim p).length - 1) - 1 := by
  rw [size_exact]
  have h := leaves_bound n p
  unfold degreeLimit at h
  omega
end Compact
end PolynomialRoots

namespace PolynomialRoots.Compact
open Budget

/-- Height measured in edges. The empty tree and a lone leaf both have 0. -/
def Node.height : Node → Nat
  | .leaf _ => 0
  | .fork _ l r => max l.height r.height + 1

def height : Index → Nat
  | none => 0
  | some t => t.height

theorem Node.height_le (t : Node) : t.height + 1 ≤ t.leaves := by
  induction t <;> simp only [height,leaves] <;> first | decide | omega

theorem height_linear (n : Nat) (p : Poly) :
    height (index n p) ≤ degreeLimit p - 1 := by
  have h := leaves_bound n p
  cases e : index n p with
  | none => exact Nat.zero_le _
  | some t =>
    rw [e,classes,t.count.2.2] at h
    rw [height]
    have := t.height_le
    omega

/-! The root gets the bound of the input degree, and each child its own leaf count.
An empty tree does no work. This work is a quantity determined by the degree sequence;
it does not represent the run time of all operations building the tree, or the size of temporary space. -/
def weights (d : Nat) : Index → List Nat
  | none => []
  | some (.leaf _) => [d]
  | some (.fork _ l r) => d :: (l.labels ++ r.labels)

theorem Node.plan_at (t : Node) (d : Nat) (h : t.leaves ≤ d) :
    Plan d (weights d (some t)) ∧ (weights d (some t)).length = t.nodes := by
  cases t with
  | leaf a =>
    exact ⟨Plan.leaf (show 1 ≤ d from h),rfl⟩
  | fork a l r =>
    refine ⟨Plan.fork (show l.leaves + r.leaves ≤ d from h) l.plan r.plan,?_⟩
    simp only [weights,List.length_cons,List.length_append,l.count.1,r.count.1,nodes]
    omega

theorem degree_work (n : Nat) (p : Poly) :
    let d := degreeLimit p
    let t := index n p
    size t + work d (weights d t) ≤ 4*d - 2*popcount d - d.log2 - 1 := by
  dsimp only
  have h := leaves_bound n p
  cases e : index n p with
  | none =>
    simp [size,weights,work,cost]
  | some t =>
    rw [e,classes,t.count.2.2] at h
    obtain ⟨a,b⟩ := t.plan_at _ h
    rw [size,← b]
    exact charged_nodes_upper a

end PolynomialRoots.Compact

namespace BitCost

/-- The bit cost of one arithmetic operation at the stated precision.
    Uniform per-stage constants account for the operations counted in a stage. -/
structure MulModel where
  M : Nat → Nat
  mono : ∀ {a b : Nat}, a ≤ b → M a ≤ M b
  superlin : ∀ {a b : Nat}, 0 < a → a ≤ b → b * M a ≤ a * M b

/-- Precisions paid by the lifts after the seed. The last lift is capped. -/
def liftScheduleFrom (k prec : Nat) : List Nat :=
  if h : 1 ≤ k ∧ k < prec then
    if h₂ : 2 * k < prec then
      2 * k :: liftScheduleFrom (2 * k) prec
    else [prec]
  else []
termination_by prec - k
decreasing_by omega

theorem liftSchedule_sum_add_lt (k prec : Nat) (h : 1 ≤ k ∧ k < prec) :
    (liftScheduleFrom k prec).sum + 2 * k < 3 * prec := by
  rw [liftScheduleFrom, dite_eq_left h]
  by_cases hd : 2 * k < prec
  · rw [dite_eq_left hd, List.sum_cons]
    have ih := liftSchedule_sum_add_lt (2 * k) prec ⟨by omega, hd⟩
    omega
  · rw [dite_eq_right hd, List.sum_cons, List.sum_nil]
    omega
termination_by prec - k
decreasing_by omega

theorem liftSchedule_member (b k prec : Nat) (hb : b ∈ liftScheduleFrom k prec) :
    0 < b ∧ b ≤ prec := by
  by_cases h : 1 ≤ k ∧ k < prec
  · rw [liftScheduleFrom, dite_eq_left h] at hb
    by_cases hd : 2 * k < prec
    · rw [dite_eq_left hd, List.mem_cons] at hb
      cases hb with
      | inl hb => omega
      | inr hb => exact liftSchedule_member b (2 * k) prec hb
    · rw [dite_eq_right hd, List.mem_singleton] at hb
      omega
  · rw [liftScheduleFrom, dite_eq_right h] at hb
    simp at hb
termination_by prec - k
decreasing_by omega

private theorem scaled_sum (mul : MulModel) (prec : Nat) (xs : List Nat)
    (h : ∀ b ∈ xs, 0 < b ∧ b ≤ prec) :
    prec * (xs.map mul.M).sum ≤ xs.sum * mul.M prec := by
  induction xs with
  | nil => simp
  | cons b xs ih =>
    have hb := h b (List.mem_cons_self ..)
    have hrs := ih (fun x hx => h x (List.mem_cons_of_mem b hx))
    simp only [List.map_cons, List.sum_cons, Nat.mul_add, Nat.add_mul]
    exact Nat.add_le_add (mul.superlin hb.1 hb.2) hrs

/-- The multiplication bill for all refinements, excluding the seed. -/
def liftWork (mul : MulModel) (k prec : Nat) : Nat :=
  ((liftScheduleFrom k prec).map mul.M).sum

theorem liftWork_le_three (mul : MulModel) (k prec : Nat) (hp : 0 < prec) :
    liftWork mul k prec ≤ 3 * mul.M prec := by
  have hwidth : (liftScheduleFrom k prec).sum ≤ 3 * prec := by
    by_cases h : 1 ≤ k ∧ k < prec
    · have hs := liftSchedule_sum_add_lt k prec h
      omega
    · rw [liftScheduleFrom, dite_eq_right h, List.sum_nil]
      omega
  apply Nat.le_of_mul_le_mul_left _ hp
  calc
    prec * liftWork mul k prec
        ≤ (liftScheduleFrom k prec).sum * mul.M prec :=
          scaled_sum mul prec _ (fun b hb => liftSchedule_member b k prec hb)
    _ ≤ (3 * prec) * mul.M prec := Nat.mul_le_mul_right _ hwidth
    _ = prec * (3 * mul.M prec) := by simp only [Nat.mul_assoc, Nat.mul_left_comm]

theorem stage_sum_le (cost budget : Nat → Nat) (scale : Nat) (xs : List Nat)
    (h : ∀ b ∈ xs, cost b ≤ scale * budget b) :
    (xs.map cost).sum ≤ scale * (xs.map budget).sum := by
  induction xs with
  | nil => simp
  | cons b xs ih =>
    simp only [List.map_cons, List.sum_cons, Nat.mul_add]
    exact Nat.add_le_add (h b (List.mem_cons_self ..))
      (ih (fun t ht => h t (List.mem_cons_of_mem b ht)))

/-- If each stage is billed by the same multiplier of its own precision cost,
    the total stage bill is at most three final-precision bills. -/
theorem lift_charge_le (mul : MulModel) (cost : Nat → Nat) (scale k prec : Nat)
    (hp : 0 < prec) (h : ∀ b ∈ liftScheduleFrom k prec, cost b ≤ scale * mul.M b) :
    ((liftScheduleFrom k prec).map cost).sum ≤ scale * (3 * mul.M prec) := by
  exact Nat.le_trans (stage_sum_le cost mul.M scale _ h)
    (Nat.mul_le_mul_left scale (liftWork_le_three mul k prec hp))

/-- The rank encoding length used to make logarithmic surfaces explicit. -/
def rankWidth (N : Nat) : Nat := (N + 2).log2 + 1

theorem rankWidth_bounds (N : Nat) :
    2 ^ (rankWidth N - 1) ≤ N + 2 ∧ N + 2 < 2 ^ rankWidth N := by
  have h := @Nat.le_log2 (N + 2) ((N + 2).log2) (by omega)
  constructor
  · simpa [rankWidth] using h.mp (Nat.le_refl _)
  · by_cases ht : 2 ^ rankWidth N ≤ N + 2
    · have ht' := (@Nat.le_log2 (N + 2) (rankWidth N) (by omega)).mpr ht
      simp [rankWidth] at ht'
      omega
    · omega

/-- If a rank must fit in a fixed bounded encoding, the admissible horizon is
    bounded too. This does not constrain an external unbounded horizon. -/
theorem bounded_rank_of_fixed_capacity {N capacity : Nat} (h : rankWidth N ≤ capacity) :
    N + 2 < 2 ^ capacity := by
  exact Nat.lt_of_lt_of_le (rankWidth_bounds N).2
    (Nat.pow_le_pow_right (by decide) h)

private theorem log2_add_one_le (n : Nat) (hn : 0 < n) : n.log2 + 1 ≤ n := by
  by_cases h : n ≤ n.log2
  · have hp := (@Nat.le_log2 n n (by omega)).mp h
    have ht : n < 2 ^ n := Nat.lt_two_pow_self
    omega
  · omega

private theorem fourth_step (n : Nat) (hn : 6 ≤ n) :
    (n + 1) ^ 4 ≤ n ^ 4 * 2 := by
  have hratio : 6 * (n + 1) ≤ 7 * n := by omega
  have hpow := Nat.pow_le_pow_left hratio 4
  rw [Nat.mul_pow, Nat.mul_pow] at hpow
  apply Nat.le_of_mul_le_mul_left _ (show 0 < 6 ^ 4 by decide)
  calc
    6 ^ 4 * (n + 1) ^ 4 ≤ 7 ^ 4 * n ^ 4 := hpow
    _ ≤ (6 ^ 4 * 2) * n ^ 4 :=
      Nat.mul_le_mul_right _ (show 7 ^ 4 ≤ 6 ^ 4 * 2 by decide)
    _ = 6 ^ 4 * (n ^ 4 * 2) := by simp only [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]

private theorem fourth_le_pow_two (n : Nat) (hn : 16 ≤ n) : n ^ 4 ≤ 2 ^ n := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases h : 16 ≤ n
    · rw [Nat.pow_succ]
      exact Nat.le_trans (fourth_step n (by omega)) (Nat.mul_le_mul_right 2 (ih h))
    · have he : n = 15 := by omega
      subst n
      decide

/-- An explicit polylogarithmic majorant is eventually smaller than N even
    after multiplying it by any fixed natural scale A. -/
theorem polylog_little_o_linear (A : Nat) :
    ∃ N₀, ∀ N, N₀ ≤ N → A * ((N + 2).log2 + 1) ^ 3 < N := by
  let t := max 16 (8 * A + 3)
  refine ⟨2 ^ t, ?_⟩
  intro N hN
  let n := (N + 2).log2
  have htn : t ≤ n := (@Nat.le_log2 (N + 2) t (by omega)).mpr (by omega)
  have h16 : 16 ≤ n := Nat.le_trans (Nat.le_max_left _ _) htn
  have hA : 8 * A + 3 ≤ n := Nat.le_trans (Nat.le_max_right _ _) htn
  have hcube : (n + 1) ^ 3 ≤ 8 * n ^ 3 := by
    have h := Nat.pow_le_pow_left (show n + 1 ≤ 2 * n by omega) 3
    simpa only [Nat.mul_pow] using h
  have hnp : 1 ≤ n ^ 3 := Nat.pow_pos (by omega)
  have h₃ : 3 ≤ 3 * n ^ 3 := by
    simpa only [Nat.mul_one] using Nat.mul_le_mul_left 3 hnp
  have hlimit : A * (n + 1) ^ 3 + 3 ≤ n ^ 4 := by
    calc
      A * (n + 1) ^ 3 + 3 ≤ A * (8 * n ^ 3) + 3 * n ^ 3 :=
        Nat.add_le_add (Nat.mul_le_mul_left A hcube) h₃
      _ = (8 * A + 3) * n ^ 3 := by
        rw [Nat.add_mul, Nat.mul_comm 8 A, Nat.mul_assoc A 8]
      _ ≤ n * n ^ 3 := Nat.mul_le_mul_right _ hA
      _ = n ^ 4 := by rw [show n ^ 4 = n ^ 3 * n from Nat.pow_succ n 3, Nat.mul_comm]
  have hpow := fourth_le_pow_two n h16
  have hfloor : 2 ^ n ≤ N + 2 :=
    (@Nat.le_log2 (N + 2) n (by omega)).mp (Nat.le_refl _)
  change A * (n + 1) ^ 3 < N
  omega

/-- Genuine little-o: every fixed multiple of the modeled cost is eventually
    below the linear reference, not just one fixed comparison. -/
theorem every_scale_eventually (A : Nat) (cost : Nat → Nat)
    (h : ∀ N, cost N ≤ A * rankWidth N ^ 3) :
    ∀ K : Nat, ∃ N₀, ∀ N, N₀ ≤ N → K * cost N < N := by
  intro K
  cases polylog_little_o_linear (K * A) with
  | intro N₀ hN₀ =>
    refine ⟨N₀, ?_⟩
    intro N hN
    exact Nat.lt_of_le_of_lt (Nat.mul_le_mul_left K (h N))
      (by simpa only [rankWidth, Nat.mul_assoc] using hN₀ N hN)

/-- Six nonnegative charges. External observations are not included. -/
structure StageCosts where
  admission : Nat
  nonzero : Nat
  coefficients : Nat
  factor : Nat
  roots : Nat
  state : Nat

def StageCosts.total (cost : StageCosts) : Nat :=
  cost.admission + cost.nonzero + cost.coefficients + cost.factor + cost.roots + cost.state

/-- Interface between the algorithms' operation counts and this bit model.
    Each weight is independent of the varying horizon and arithmetic width.
    This structure is not an accounting theorem about particular machine code. -/
structure StageBounds (mul : MulModel) (weight : StageCosts)
    (N w d q seed prec : Nat) (cost : StageCosts) : Prop where
  admission : cost.admission ≤ weight.admission * (((w + 1).log2 + 1) * mul.M w)
  nonzero : cost.nonzero ≤ weight.nonzero * mul.M w
  coefficients : cost.coefficients ≤ weight.coefficients * (w * mul.M w)
  factor : cost.factor ≤ weight.factor * ((d + 1) * (q + 1) * liftWork mul seed prec)
  roots : cost.roots ≤ weight.roots * ((q + 1) ^ 3 * mul.M prec)
  state : cost.state ≤ weight.state * (rankWidth N * mul.M w)

/-- One precision dominating the data, shadow arithmetic, and rank widths. -/
def workWidth (N w prec : Nat) : Nat := max w (max prec (rankWidth N))

/-- Constants left once all terms are charged against the same width. -/
def workConstant (weight : StageCosts) (q : Nat) : Nat :=
  2 * weight.admission + weight.nonzero + weight.coefficients +
    weight.factor * (3 * (q + 1)) + weight.roots * (q + 1) ^ 3 + weight.state

theorem total_le_width (mul : MulModel) (weight cost : StageCosts)
    (N w d q seed prec : Nat) (hd : d + 1 ≤ w) (hp : 0 < prec)
    (bounds : StageBounds mul weight N w d q seed prec cost) :
    cost.total ≤ workConstant weight q * (workWidth N w prec * mul.M (workWidth N w prec)) := by
  let W := workWidth N w prec
  let B := W * mul.M W
  have hw : w ≤ W := Nat.le_max_left _ _
  have hpW : prec ≤ W := Nat.le_trans (Nat.le_max_left _ _) (Nat.le_max_right w _)
  have hr : rankWidth N ≤ W := Nat.le_trans (Nat.le_max_right _ _) (Nat.le_max_right w _)
  have hP : 0 < W := by omega
  have hMw : mul.M w ≤ mul.M W := mul.mono hw
  have hMp : mul.M prec ≤ mul.M W := mul.mono hpW
  have hLog := log2_add_one_le (w + 1) (by omega)
  have hAdmission : cost.admission ≤ (2 * weight.admission) * B := by
    calc
      cost.admission ≤ weight.admission * (((w + 1).log2 + 1) * mul.M w) :=
        bounds.admission
      _ ≤ weight.admission * ((2 * W) * mul.M W) :=
        Nat.mul_le_mul_left _ (Nat.mul_le_mul (by omega) hMw)
      _ = (2 * weight.admission) * B := by
        simp only [B, Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
  have hNonzero : cost.nonzero ≤ weight.nonzero * B :=
    Nat.le_trans bounds.nonzero
      (Nat.mul_le_mul_left _ (Nat.le_trans hMw (Nat.le_mul_of_pos_left _ hP)))
  have hCoefficients : cost.coefficients ≤ weight.coefficients * B :=
    Nat.le_trans bounds.coefficients (Nat.mul_le_mul_left _ (Nat.mul_le_mul hw hMw))
  have hFactor : cost.factor ≤ (weight.factor * (3 * (q + 1))) * B := by
    have hLift := Nat.le_trans (liftWork_le_three mul seed prec hp)
      (Nat.mul_le_mul_left 3 hMp)
    calc
      cost.factor ≤ weight.factor * ((d + 1) * (q + 1) * liftWork mul seed prec) :=
        bounds.factor
      _ ≤ weight.factor * (W * (q + 1) * (3 * mul.M W)) :=
        Nat.mul_le_mul_left _ (Nat.mul_le_mul
          (Nat.mul_le_mul_right _ (Nat.le_trans hd hw)) hLift)
      _ = (weight.factor * (3 * (q + 1))) * B := by
        simp only [B, Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
  have hRoots : cost.roots ≤ (weight.roots * (q + 1) ^ 3) * B := by
    calc
      cost.roots ≤ weight.roots * ((q + 1) ^ 3 * mul.M prec) := bounds.roots
      _ ≤ weight.roots * ((q + 1) ^ 3 * B) :=
        Nat.mul_le_mul_left _ (Nat.mul_le_mul_left _
          (Nat.le_trans hMp (Nat.le_mul_of_pos_left _ hP)))
      _ = (weight.roots * (q + 1) ^ 3) * B := (Nat.mul_assoc _ _ _).symm
  have hState : cost.state ≤ weight.state * B :=
    Nat.le_trans bounds.state (Nat.mul_le_mul_left _ (Nat.mul_le_mul hr hMw))
  change cost.total ≤ workConstant weight q * B
  simp only [StageCosts.total, workConstant, Nat.add_mul]
  omega

theorem workWidth_bounds (N w prec widthScale : Nat)
    (hw : w ≤ widthScale * rankWidth N) (hp : prec ≤ 2 * w) :
    rankWidth N ≤ workWidth N w prec ∧
      workWidth N w prec ≤ (2 * widthScale + 1) * rankWidth N := by
  constructor
  · exact Nat.le_trans (Nat.le_max_right _ _) (Nat.le_max_right w _)
  · have hwidth : widthScale * rankWidth N ≤ (2 * widthScale + 1) * rankWidth N :=
      Nat.mul_le_mul_right _ (by omega)
    have hshadow : 2 * w ≤ (2 * widthScale + 1) * rankWidth N := by
      calc
        2 * w ≤ 2 * (widthScale * rankWidth N) := Nat.mul_le_mul_left 2 hw
        _ = (2 * widthScale) * rankWidth N := (Nat.mul_assoc ..).symm
        _ ≤ _ := Nat.mul_le_mul_right _ (by omega)
    have hRank : rankWidth N ≤ (2 * widthScale + 1) * rankWidth N :=
      Nat.le_mul_of_pos_left _ (by omega)
    exact Nat.max_le.mpr ⟨Nat.le_trans hw hwidth,
      Nat.max_le.mpr ⟨Nat.le_trans hp hshadow, hRank⟩⟩

/-- A concrete regular cost model for schoolbook multiplication. -/
def schoolbook : MulModel where
  M n := n ^ 2
  mono := fun h => Nat.pow_le_pow_left h 2
  superlin := by
    intro a b _hab h
    rw [show a ^ 2 = a * a by simp [Nat.pow_succ],
      show b ^ 2 = b * b by simp [Nat.pow_succ]]
    calc
      b * (a * a) = (a * b) * a := by
        rw [Nat.mul_comm a b, Nat.mul_assoc]
      _ ≤ (a * b) * b := Nat.mul_le_mul_left _ h
      _ = a * (b * b) := Nat.mul_assoc ..

theorem total_le_polylog_cube (mul : MulModel) (weight cost : StageCosts)
    (N w d q seed prec widthScale mulScale : Nat)
    (hd : d + 1 ≤ w) (hp : 0 < prec) (hw : w ≤ widthScale * rankWidth N)
    (hshadow : prec ≤ 2 * w) (hM : ∀ n, mul.M n ≤ mulScale * n ^ 2)
    (bounds : StageBounds mul weight N w d q seed prec cost) :
    cost.total ≤
      (workConstant weight q * mulScale * (2 * widthScale + 1) ^ 3) * rankWidth N ^ 3 := by
  let W := workWidth N w prec
  let C := workConstant weight q
  let S := 2 * widthScale + 1
  have hW : W ≤ S * rankWidth N := (workWidth_bounds N w prec widthScale hw hshadow).2
  calc
    cost.total ≤ C * (W * mul.M W) := total_le_width mul weight cost N w d q seed prec hd hp bounds
    _ ≤ C * (W * (mulScale * W ^ 2)) := Nat.mul_le_mul_left _ (Nat.mul_le_mul_left _ (hM W))
    _ = (C * mulScale) * W ^ 3 := by
      rw [show W ^ 3 = W ^ 2 * W from Nat.pow_succ W 2]
      simp only [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
    _ ≤ (C * mulScale) * (S * rankWidth N) ^ 3 :=
      Nat.mul_le_mul_left _ (Nat.pow_le_pow_left hW 3)
    _ = (C * mulScale * S ^ 3) * rankWidth N ^ 3 := by
      simp only [Nat.mul_pow, Nat.mul_assoc]

/-- Overall little-o with the modeled six charges and bounded degree after
    factor extraction. The width scales with the rank and the constants do not.
    Mandatory I/O or observation charges require their own separate bound. -/
theorem total_little_o_linear (mul : MulModel) (weight : StageCosts)
    (w d seed prec : Nat → Nat) (cost : Nat → StageCosts) (q widthScale mulScale : Nat)
    (hd : ∀ N, d N + 1 ≤ w N) (hp : ∀ N, 0 < prec N)
    (hw : ∀ N, w N ≤ widthScale * rankWidth N) (hshadow : ∀ N, prec N ≤ 2 * w N)
    (hM : ∀ n, mul.M n ≤ mulScale * n ^ 2)
    (bounds : ∀ N, StageBounds mul weight N (w N) (d N) q (seed N) (prec N) (cost N)) :
    ∀ K : Nat, ∃ N₀, ∀ N, N₀ ≤ N → K * (cost N).total < N := by
  apply every_scale_eventually
    (workConstant weight q * mulScale * (2 * widthScale + 1) ^ 3)
  intro N
  exact total_le_polylog_cube mul weight (cost N) N (w N) (d N) q (seed N) (prec N)
    widthScale mulScale (hd N) (hp N) (hw N) (hshadow N) hM (bounds N)

end BitCost


/-! ## Appendix C. Direct search of compound guards over holed coset partitions, and the bridge to linear transitions

Uses only the standard `Init`, with no `sorry`.
-/

namespace PolynomialRoots
namespace CosetDiff

instance (c : Coset) (x : Int) : Decidable (c.Contains x) :=
  inferInstanceAs (Decidable (W c.bits ∣ x - c.base))

/-! ### Lamination, siblings and least common ancestors of cosets -/

theorem pow_dvd_pow_le {k m : Nat} (h : W k ∣ W m) : k ≤ m := by
  by_cases le : k ≤ m
  · exact le
  · have h' := weaken (k := m + 1) (by omega) h
    rw [show W (m + 1) = W m * 2 from Int.pow_succ ..] at h'
    have h2 : (2 : Int) ∣ 1 :=
      (Int.mul_dvd_mul_iff_left (pow_ne m)).mp (by simpa [Int.mul_one] using h')
    omega

/-- A computable test for c ⊆ d. -/
def sub (c d : Coset) : Bool :=
  decide (d.bits ≤ c.bits ∧ W d.bits ∣ c.base - d.base)

theorem sub_iff (c d : Coset) :
    sub c d = true ↔ ∀ x, c.Contains x → d.Contains x := by
  unfold sub
  rw [decide_eq_true_eq]
  constructor
  · rintro ⟨le, h⟩ x hx
    have hx' : W d.bits ∣ x - c.base := weaken le hx
    have sum := Int.dvd_add hx' h
    show W d.bits ∣ x - d.base
    simpa only [show (x - c.base) + (c.base - d.base) = x - d.base by omega] using sum
  · intro h
    have hb : d.Contains c.base := h c.base (by simp [Coset.Contains])
    have hs : d.Contains (c.base + W c.bits) :=
      h (c.base + W c.bits) ⟨1, by omega⟩
    have hd : W d.bits ∣ W c.bits := by
      have diff := Int.dvd_sub hs hb
      simpa only [show c.base + W c.bits - d.base - (c.base - d.base) = W c.bits by omega] using diff
    exact ⟨pow_dvd_pow_le hd, hb⟩

/-- A computable test for c ∩ d = ∅. -/
def disjoint (c d : Coset) : Bool :=
  decide (¬ W (min c.bits d.bits) ∣ c.base - d.base)

theorem disjoint_iff (c d : Coset) :
    disjoint c d = true ↔ ∀ x, ¬ (c.Contains x ∧ d.Contains x) := by
  unfold disjoint
  rw [decide_eq_true_eq]
  constructor
  · intro h x ⟨hc, hd⟩
    have hc' : W (min c.bits d.bits) ∣ x - c.base := weaken (Nat.min_le_left ..) hc
    have hd' : W (min c.bits d.bits) ∣ x - d.base := weaken (Nat.min_le_right ..) hd
    have diff := Int.dvd_sub hd' hc'
    apply h
    simpa only [show (x - d.base) - (x - c.base) = c.base - d.base by omega] using diff
  · intro h dmin
    by_cases le : c.bits ≤ d.bits
    · rw [Nat.min_eq_left le] at dmin
      exact h d.base ⟨Int.dvd_neg.mp (by simpa only [Int.neg_sub] using dmin), by simp [Coset.Contains]⟩
    · rw [Nat.min_eq_right (by omega)] at dmin
      exact h c.base ⟨by simp [Coset.Contains], dmin⟩

/-- Dyadic cosets form a laminar family: disjoint, or one contains the other. -/
theorem laminar (c d : Coset) :
    disjoint c d = true ∨ sub c d = true ∨ sub d c = true := by
  by_cases h : W (min c.bits d.bits) ∣ c.base - d.base
  · by_cases le : d.bits ≤ c.bits
    · rw [Nat.min_eq_right le] at h
      exact .inr (.inl (by simp [sub, le, h]))
    · rw [Nat.min_eq_left (by omega)] at h
      have h' : W c.bits ∣ d.base - c.base := by
        simpa only [Int.neg_sub] using Int.dvd_neg.mpr h
      exact .inr (.inr (by simp [sub, show c.bits ≤ d.bits by omega, h']))
  · exact .inl (by simp [disjoint, h])

/-- The sibling coset: for 0 < c.bits, the other child of the same parent. -/
def sibling (c : Coset) : Coset := ⟨c.base + W (c.bits - 1), c.bits⟩

theorem sibling_spec {a b : Coset} (hbits : b.bits = a.bits + 1) (hsub : a.Contains b.base)
    (x : Int) : (sibling b).Contains x ↔ a.Contains x ∧ ¬ b.Contains x := by
  have hb : b.bits - 1 = a.bits := by omega
  change W b.bits ∣ x - (b.base + W (b.bits - 1)) ↔ W a.bits ∣ x - a.base ∧ ¬ W b.bits ∣ x - b.base
  rw [hb, hbits, show W (a.bits + 1) = W a.bits * 2 from Int.pow_succ ..]
  obtain ⟨r, hr⟩ := hsub
  constructor
  · rintro ⟨q, hq⟩
    refine ⟨⟨r + 2 * q + 1, by grind⟩, ?_⟩
    rintro ⟨s, hs⟩
    have e : W a.bits * (2 * (s - q) - 1) = 0 := by grind
    have z : 2 * (s - q) - 1 = 0 := by
      rcases Int.mul_eq_zero.mp e with h0 | h1
      · exact (pow_ne a.bits h0).elim
      · exact h1
    omega
  · rintro ⟨⟨t, ht⟩, nbd⟩
    have e : x - b.base = W a.bits * (t - r) := by grind
    have odd : (t - r) % 2 = 1 := by
      by_cases ev : (t - r) % 2 = 0
      · exfalso
        apply nbd
        refine ⟨(t - r) / 2, ?_⟩
        have : 2 * ((t - r) / 2) = t - r := by omega
        grind
      · omega
    refine ⟨(t - r - 1) / 2, ?_⟩
    have : 2 * ((t - r - 1) / 2) = t - r - 1 := by omega
    grind

/-- The bit width of the LCA of disjoint b and c. -/
def lcaBits (b c : Coset) : Nat := (c.base - b.base).trailingZeros

theorem lca_spec {a b c : Coset}
    (hb : sub b a = true) (hc : sub c a = true) (hdisj : disjoint c b = true) :
    let k := lcaBits b c
    let L : Coset := ⟨b.base, k⟩
    let L0 : Coset := ⟨b.base, k + 1⟩
    let L1 : Coset := ⟨c.base, k + 1⟩
    sub L a = true ∧ sub b L0 = true ∧ sub c L1 = true ∧
    (∀ x, L.Contains x ↔ L0.Contains x ∨ L1.Contains x) ∧
    (∀ x, ¬ (L0.Contains x ∧ L1.Contains x)) := by
  intro k L L0 L1
  have hba : a.bits ≤ b.bits ∧ W a.bits ∣ b.base - a.base := of_decide_eq_true hb
  have hca : a.bits ≤ c.bits ∧ W a.bits ∣ c.base - a.base := of_decide_eq_true hc
  have hnd : ¬ W (min c.bits b.bits) ∣ c.base - b.base := of_decide_eq_true hdisj
  have hnz : c.base - b.base ≠ 0 := fun z => hnd (by rw [z]; simp)
  have hk_lt : k < min c.bits b.bits := by
    by_cases ge : min c.bits b.bits ≤ k
    · exact (hnd ((tz_iff hnz _).mp ge)).elim
    · omega
  have ha_le : a.bits ≤ k := by
    apply (tz_iff hnz _).mpr
    have d := Int.dvd_sub hca.2 hba.2
    simpa only [show c.base - a.base - (b.base - a.base) = c.base - b.base by omega] using d
  have hL_a : sub L a = true := by simp [sub, L, ha_le, hba.2]
  have hb_L0 : sub b L0 = true :=
    decide_eq_true ⟨show k + 1 ≤ b.bits by omega, show W (k + 1) ∣ b.base - b.base by simp⟩
  have hc_L1 : sub c L1 = true :=
    decide_eq_true ⟨show k + 1 ≤ c.bits by omega, show W (k + 1) ∣ c.base - c.base by simp⟩
  have hdiv : W k ∣ c.base - b.base := Int.two_pow_trailingZeros_dvd hnz
  have hndiv : ¬ W (k + 1) ∣ c.base - b.base := Int.two_pow_trailingZeros_add_one_not_dvd hnz
  have hL1_sib : ∀ x, L1.Contains x ↔ L.Contains x ∧ ¬ L0.Contains x := by
    intro x
    obtain ⟨u, hu⟩ := hdiv
    have uodd : u % 2 = 1 := by
      by_cases ev : u % 2 = 0
      · exfalso
        apply hndiv
        rw [show W (k + 1) = W k * 2 from Int.pow_succ ..]
        refine ⟨u / 2, ?_⟩
        have : 2 * (u / 2) = u := by omega
        grind
      · omega
    change W (k + 1) ∣ x - c.base ↔ W k ∣ x - b.base ∧ ¬ W (k + 1) ∣ x - b.base
    rw [show W (k + 1) = W k * 2 from Int.pow_succ ..]
    constructor
    · rintro ⟨q, hq⟩
      refine ⟨⟨u + 2 * q, by grind⟩, ?_⟩
      rintro ⟨s, hs⟩
      have e : W k * (2 * (s - q) - u) = 0 := by grind
      have z : 2 * (s - q) - u = 0 := by
        rcases Int.mul_eq_zero.mp e with h0 | h1
        · exact (pow_ne k h0).elim
        · exact h1
      omega
    · rintro ⟨⟨t, ht⟩, hn⟩
      have todd : t % 2 = 1 := by
        by_cases ev : t % 2 = 0
        · exfalso; apply hn; refine ⟨t / 2, ?_⟩
          have : 2 * (t / 2) = t := by omega
          rw [Int.mul_assoc, this]; exact ht
        · omega
      refine ⟨(t - u) / 2, ?_⟩
      have : 2 * ((t - u) / 2) = t - u := by omega
      grind
  refine ⟨hL_a, hb_L0, hc_L1, ?_, ?_⟩
  · intro x
    constructor
    · intro hx
      by_cases h0 : L0.Contains x
      · exact .inl h0
      · exact .inr ((hL1_sib x).mpr ⟨hx, h0⟩)
    · rintro (h0 | h1)
      · exact weaken (k := k) (Nat.le_succ k) h0
      · exact ((hL1_sib x).mp h1).1
  · intro x ⟨h0, h1⟩
    exact ((hL1_sib x).mp h1).2 h0

/-! ### Normalized holed cosets `Region` (A \ B) and their least arrival time -/

structure Region where
  outer : Coset
  hole : Option Coset
  deriving Repr, DecidableEq

def Region.Contains (r : Region) (x : Int) : Prop :=
  r.outer.Contains x ∧ match r.hole with
    | none => True
    | some h => ¬ h.Contains x

/-- Normalization forbids removing exactly half, so the enclosing coset has density above 1/2. -/
def Region.Valid (r : Region) : Prop :=
  match r.hole with
  | none => True
  | some h => r.outer.bits + 2 ≤ h.bits ∧ r.outer.Contains h.base

/-- Build a \ b as a normalized holed coset, given b ⊆ a. -/
def Region.diff (a b : Coset) : Option Region :=
  if b.bits ≤ a.bits then none
  else if b.bits = a.bits + 1 then some ⟨sibling b, none⟩
  else some ⟨a, some b⟩

theorem Region.diff_spec {a b : Coset} (hsub : sub b a = true) :
    match Region.diff a b with
    | none => ∀ x, ¬ (a.Contains x ∧ ¬ b.Contains x)
    | some r => r.Valid ∧ ∀ x, r.Contains x ↔ a.Contains x ∧ ¬ b.Contains x := by
  have hba : a.bits ≤ b.bits ∧ W a.bits ∣ b.base - a.base := of_decide_eq_true hsub
  unfold Region.diff
  by_cases le : b.bits ≤ a.bits
  · rw [ite_eq_left le]
    have eq : b.bits = a.bits := by omega
    intro x ⟨ha, hnb⟩
    apply hnb
    change W b.bits ∣ x - b.base
    rw [eq]
    have d := Int.dvd_sub ha hba.2
    simpa only [show x - a.base - (b.base - a.base) = x - b.base by omega] using d
  · rw [ite_eq_right le]
    by_cases h1 : b.bits = a.bits + 1
    · rw [ite_eq_left h1]
      refine ⟨trivial, fun x => ?_⟩
      simpa [Region.Contains] using sibling_spec h1 hba.2 x
    · rw [ite_eq_right h1]
      exact ⟨⟨show a.bits + 2 ≤ b.bits by omega, hba.2⟩, fun _ => Iff.rfl⟩

/-- The least arrival time, from bit operations in one step. -/
def Region.delay (r : Region) (start : Int) : Nat :=
  let t := r.outer.delay start
  match r.hole with
  | none => t
  | some h => if W h.bits ∣ (start + t) - h.base then t + 2 ^ r.outer.bits else t

theorem Region.delay_first {r : Region} (hv : r.Valid) (start : Int) :
    First (fun i => r.Contains (start + i)) (some (r.delay start)) := by
  let t := r.outer.delay start
  have ht := r.outer.delay_first start
  have htin : r.outer.Contains (start + t) := ht.sound t rfl
  have hpow : ((2 ^ r.outer.bits : Nat) : Int) = W r.outer.bits := by simp [W]
  cases hh : r.hole with
  | none =>
    simpa [Region.delay, Region.Contains, hh] using ht
  | some h =>
    rw [Region.Valid, hh] at hv
    simp only [Region.delay, hh, Region.Contains]
    change First (fun i => r.outer.Contains (start + i) ∧ ¬ h.Contains (start + i))
      (some (if W h.bits ∣ start + ↑t - h.base then t + 2 ^ r.outer.bits else t))
    split
    · next hit =>
      have hin_next : r.outer.Contains (start + (t + 2 ^ r.outer.bits)) := by
        have h1 : W r.outer.bits ∣ (start + ↑t - r.outer.base) + W r.outer.bits :=
          Int.dvd_add htin (Int.dvd_refl _)
        change W r.outer.bits ∣ start + ↑(t + 2 ^ r.outer.bits) - r.outer.base
        rw [Int.natCast_add, hpow]
        simpa only [show start + (↑t + W r.outer.bits) - r.outer.base =
          (start + ↑t - r.outer.base) + W r.outer.bits by omega] using h1
      have hout_next : ¬ h.Contains (start + (t + 2 ^ r.outer.bits)) := by
        intro bad
        have d := Int.dvd_sub bad hit
        have d' : W h.bits ∣ W r.outer.bits := by
          obtain ⟨q, hq⟩ := d
          exact ⟨q, by unfold W at *; omega⟩
        have := pow_dvd_pow_le d'
        omega
      constructor
      · intro i ei; cases ei; exact ⟨hin_next, hout_next⟩
      · intro i ⟨hi_out, hi_nh⟩
        refine ⟨_, rfl, ?_⟩
        obtain ⟨j, hj, hle⟩ := ht.least i hi_out
        cases hj
        have hne : i ≠ t := fun e => hi_nh (e ▸ hit)
        have hpos : (0 : Int) < (i : Int) - t := by omega
        have hd : W r.outer.bits ∣ (i : Int) - t := by
          have d := Int.dvd_sub hi_out htin
          simpa only [show start + ↑i - r.outer.base - (start + ↑t - r.outer.base) =
            ↑i - ↑t by omega] using d
        have hge : W r.outer.bits ≤ (i : Int) - t := Int.le_of_dvd hpos hd
        rw [← hpow] at hge
        omega
    · next miss =>
      constructor
      · intro i ei; cases ei; exact ⟨htin, miss⟩
      · intro i ⟨hi_out, _⟩
        obtain ⟨j, hj, hle⟩ := ht.least i hi_out
        cases hj
        exact ⟨t, rfl, hle⟩

/-! ### A four-point check: disjoint normalized regions fit in the hole -/

private theorem pair_avoid_ge1 {a b : Coset} (h : a.bits + 1 ≤ b.bits) (j : Int) :
    ¬ (b.Contains (a.base + j * W a.bits) ∧ b.Contains (a.base + (j + 1) * W a.bits)) := by
  rintro ⟨h0, h1⟩
  have d := Int.dvd_sub h1 h0
  have d' : W b.bits ∣ W a.bits := by
    simpa only [show a.base + (j + 1) * W a.bits - b.base - (a.base + j * W a.bits - b.base) =
      W a.bits by grind] using d
  have := pow_dvd_pow_le d'
  omega

private theorem quad_avoid_ge2 {a b : Coset} (h : a.bits + 2 ≤ b.bits)
    {j₁ j₂ : Int} (hlo : 1 ≤ j₂ - j₁) (hhi : j₂ - j₁ ≤ 3) :
    ¬ (b.Contains (a.base + j₁ * W a.bits) ∧ b.Contains (a.base + j₂ * W a.bits)) := by
  rintro ⟨h1, h2⟩
  have d := weaken h (Int.dvd_sub h2 h1)
  have e : W (a.bits + 2) = W a.bits * 4 := by
    simp only [W, Int.pow_add]
    rfl
  have d' : W a.bits * 4 ∣ W a.bits * (j₂ - j₁) := by
    rw [e] at d
    simpa only [show a.base + j₂ * W a.bits - b.base - (a.base + j₁ * W a.bits - b.base) =
      W a.bits * (j₂ - j₁) by grind] using d
  have h4 : (4 : Int) ∣ j₂ - j₁ := (Int.mul_dvd_mul_iff_left (pow_ne a.bits)).mp d'
  omega

/-- If normalized regions r₁ and r₂ are disjoint and r₁.outer ⊆ r₂.outer,
    then r₁.outer lies entirely in the hole of r₂. -/
theorem valid_disjoint_in_hole {r₁ r₂ : Region} (hv₁ : r₁.Valid)
    (hsub : sub r₁.outer r₂.outer = true)
    (hdisj : ∀ x, ¬ (r₁.Contains x ∧ r₂.Contains x)) :
    ∃ b₂, r₂.hole = some b₂ ∧ sub r₁.outer b₂ = true := by
  let x : Int → Int := fun j => r₁.outer.base + j * W r₁.outer.bits
  have hx₁ (j : Int) : r₁.outer.Contains (x j) := ⟨j, by unfold x; grind⟩
  have hx₂ (j : Int) : r₂.outer.Contains (x j) := (sub_iff ..).mp hsub _ (hx₁ j)
  have cleanPair : (∀ j : Int, (j = 0 ∨ j = 1) → r₁.Contains (x j)) ∨
                   (∀ j : Int, (j = 2 ∨ j = 3) → r₁.Contains (x j)) := by
    cases hh : r₁.hole with
    | none => exact .inl fun j _ => ⟨hx₁ j, by simp [hh]⟩
    | some b₁ =>
      rw [Region.Valid, hh] at hv₁
      by_cases h0 : b₁.Contains (x 0)
      · right; intro j hj; refine ⟨hx₁ j, ?_⟩; simp only [hh]
        rcases hj with rfl | rfl
        · exact fun h2 => quad_avoid_ge2 hv₁.1 (j₁ := 0) (j₂ := 2) (by omega) (by omega) ⟨h0, h2⟩
        · exact fun h3 => quad_avoid_ge2 hv₁.1 (j₁ := 0) (j₂ := 3) (by omega) (by omega) ⟨h0, h3⟩
      · by_cases h1 : b₁.Contains (x 1)
        · right; intro j hj; refine ⟨hx₁ j, ?_⟩; simp only [hh]
          rcases hj with rfl | rfl
          · exact fun h2 => quad_avoid_ge2 hv₁.1 (j₁ := 1) (j₂ := 2) (by omega) (by omega) ⟨h1, h2⟩
          · exact fun h3 => quad_avoid_ge2 hv₁.1 (j₁ := 1) (j₂ := 3) (by omega) (by omega) ⟨h1, h3⟩
        · left; intro j hj; refine ⟨hx₁ j, ?_⟩; simp only [hh]
          rcases hj with rfl | rfl <;> assumption
  cases hh₂ : r₂.hole with
  | none =>
    rcases cleanPair with h | h
    · exact (hdisj (x 0) ⟨h 0 (.inl rfl), hx₂ 0, by simp [hh₂]⟩).elim
    · exact (hdisj (x 2) ⟨h 2 (.inl rfl), hx₂ 2, by simp [hh₂]⟩).elim
  | some b₂ =>
    by_cases hin : sub r₁.outer b₂ = true
    · exact ⟨b₂, rfl, hin⟩
    · exfalso
      rcases laminar r₁.outer b₂ with hdj | hle | hge
      · rcases cleanPair with h | h
        · exact hdisj (x 0) ⟨h 0 (.inl rfl), hx₂ 0, by
            simp only [hh₂]; exact fun hb => (disjoint_iff ..).mp hdj (x 0) ⟨hx₁ 0, hb⟩⟩
        · exact hdisj (x 2) ⟨h 2 (.inl rfl), hx₂ 2, by
            simp only [hh₂]; exact fun hb => (disjoint_iff ..).mp hdj (x 2) ⟨hx₁ 2, hb⟩⟩
      · exact hin hle
      · have hba : r₁.outer.bits ≤ b₂.bits := (of_decide_eq_true hge).1
        have hlt : r₁.outer.bits + 1 ≤ b₂.bits := by
          by_cases eq : r₁.outer.bits = b₂.bits
          · exfalso; apply hin
            have hba2 : W r₁.outer.bits ∣ b₂.base - r₁.outer.base := (of_decide_eq_true hge).2
            rw [sub, decide_eq_true_eq]
            refine ⟨by omega, ?_⟩
            rw [← eq]
            simpa only [Int.neg_sub] using Int.dvd_neg.mpr hba2
          · omega
        rcases cleanPair with h | h
        · by_cases hb0 : b₂.Contains (x 0)
          · have hnb1 : ¬ b₂.Contains (x 1) := fun hb1 => pair_avoid_ge1 hlt 0 ⟨hb0, hb1⟩
            exact hdisj (x 1) ⟨h 1 (.inr rfl), hx₂ 1, by simpa [hh₂] using hnb1⟩
          · exact hdisj (x 0) ⟨h 0 (.inl rfl), hx₂ 0, by simpa [hh₂] using hb0⟩
        · by_cases hb2 : b₂.Contains (x 2)
          · have hnb3 : ¬ b₂.Contains (x 3) := fun hb3 => pair_avoid_ge1 hlt 2 ⟨hb2, hb3⟩
            exact hdisj (x 3) ⟨h 3 (.inr rfl), hx₂ 3, by simpa [hh₂] using hnb3⟩
          · exact hdisj (x 2) ⟨h 2 (.inl rfl), hx₂ 2, by simpa [hh₂] using hb2⟩

/-! ### Updating the cell partition: at most 3K − 1 regions and K + 1 truth patterns -/

structure Cell where
  region : Region
  mask : Nat
  deriving Repr, DecidableEq

def setBit (m a : Nat) : Nat := m ||| (2 ^ a)

private def optCell (m : Nat) : Option Region → List Cell
  | none => []
  | some r => [⟨r, m⟩]

/-- Split an existing cell u by one coset (a, c) and update the truth mask. -/
def cutCell (a : Nat) (c : Coset) (u : Cell) : List Cell :=
  let r := u.region
  let m := u.mask
  let m' := setBit m a
  if disjoint r.outer c then [u]
  else if sub r.outer c then [⟨r, m'⟩]
  else
    match r.hole with
    | none => optCell m (Region.diff r.outer c) ++ [⟨⟨c, none⟩, m'⟩]
    | some b =>
      if sub c b then [u]
      else if sub b c then
        optCell m (Region.diff r.outer c) ++ optCell m' (Region.diff c b)
      else
        let k := lcaBits b c
        let L : Coset := ⟨b.base, k⟩
        let L0 : Coset := ⟨b.base, k + 1⟩
        let L1 : Coset := ⟨c.base, k + 1⟩
        optCell m (Region.diff r.outer L) ++
        optCell m (Region.diff L0 b) ++
        optCell m (Region.diff L1 c) ++
        [⟨⟨c, none⟩, m'⟩]

def insertCoset (a : Nat) (c : Coset) (cells : List Cell) : List Cell :=
  cells.flatMap (cutCell a c)

def initCells : List Cell := [⟨⟨⟨0, 0⟩, none⟩, 0⟩]

def buildPartition (cs : List (Nat × Coset)) : List Cell :=
  cs.foldl (fun cells p => insertCoset p.1 p.2 cells) initCells

private theorem optCell_len (m : Nat) (o : Option Region) : (optCell m o).length ≤ 1 := by
  cases o <;> simp [optCell]

theorem cutCell_len_le (a : Nat) (c : Coset) (u : Cell) : (cutCell a c u).length ≤ 4 := by
  unfold cutCell
  dsimp only
  repeat' split
  all_goals
    simp only [List.length_append, List.length_cons, List.length_nil]
    grind [optCell_len]

/-- A cell that grows to length 2 or more always has c ⊂ r.outer and lies outside the hole. -/
theorem cutCell_splits_only {a : Nat} {c : Coset} {u : Cell} (h : 1 < (cutCell a c u).length) :
    sub c u.region.outer = true ∧ (∀ b, u.region.hole = some b → sub c b = false) := by
  unfold cutCell at h
  dsimp only at h
  split at h
  · simp at h
  · next ndj =>
    split at h
    · simp at h
    · next nsub =>
      have hcsub : sub c u.region.outer = true := by
        rcases laminar u.region.outer c with h1 | h2 | h3
        · exact (ndj h1).elim
        · exact (nsub h2).elim
        · exact h3
      refine ⟨hcsub, ?_⟩
      intro b hb
      rw [hb] at h
      dsimp only at h
      by_cases ncb : sub c b = true
      · rw [ite_eq_left ncb] at h; simp at h
      · exact Bool.eq_false_iff.mpr ncb

/-- In a disjoint list of normalized cells, at most one cell is split by a new coset c. -/
theorem at_most_one_split {cells : List Cell}
    (hval : ∀ u ∈ cells, u.region.Valid)
    (hdisj : ∀ i j (hi : i < cells.length) (hj : j < cells.length),
      i ≠ j → ∀ x, ¬ (cells[i].region.Contains x ∧ cells[j].region.Contains x))
    (a : Nat) (c : Coset) :
    ∀ i j (hi : i < cells.length) (hj : j < cells.length),
      1 < (cutCell a c cells[i]).length →
      1 < (cutCell a c cells[j]).length → i = j := by
  intro i j hi hj hsi hsj
  by_cases eq : i = j
  · exact eq
  · exfalso
    obtain ⟨hci, hni⟩ := cutCell_splits_only hsi
    obtain ⟨hcj, hnj⟩ := cutCell_splits_only hsj
    have hvi : cells[i].region.Valid := hval _ (List.getElem_mem hi)
    have hvj : cells[j].region.Valid := hval _ (List.getElem_mem hj)
    have hci_base : cells[i].region.outer.Contains c.base :=
      (sub_iff ..).mp hci c.base (by simp [Coset.Contains])
    have hcj_base : cells[j].region.outer.Contains c.base :=
      (sub_iff ..).mp hcj c.base (by simp [Coset.Contains])
    rcases laminar cells[i].region.outer cells[j].region.outer with hdj | hij | hji
    · exact (disjoint_iff ..).mp hdj c.base ⟨hci_base, hcj_base⟩
    · obtain ⟨b₂, hb₂, hsub₂⟩ :=
        valid_disjoint_in_hole hvi hij (hdisj i j hi hj eq)
      have hcb : sub c b₂ = true :=
        (sub_iff ..).mpr fun x hx => (sub_iff ..).mp hsub₂ x ((sub_iff ..).mp hci x hx)
      have := hnj b₂ hb₂
      rw [hcb] at this; contradiction
    · obtain ⟨b₁, hb₁, hsub₁⟩ :=
        valid_disjoint_in_hole hvj hji (hdisj j i hj hi (Ne.symm eq))
      have hcb : sub c b₁ = true :=
        (sub_iff ..).mpr fun x hx => (sub_iff ..).mp hsub₁ x ((sub_iff ..).mp hcj x hx)
      have := hni b₁ hb₁
      rw [hcb] at this; contradiction

private theorem flatMap_length_le_add {α β : Type} (f : α → List β) (xs : List α)
    (hmax : ∀ x ∈ xs, (f x).length ≤ 4)
    (huniq : ∀ i j (hi : i < xs.length) (hj : j < xs.length),
      1 < (f xs[i]).length → 1 < (f xs[j]).length → i = j) :
    (xs.flatMap f).length ≤ xs.length + 3 := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    rw [List.flatMap_cons, List.length_append, List.length_cons]
    by_cases hx : 1 < (f x).length
    · have hrest : ∀ y ∈ xs, (f y).length ≤ 1 := by
        intro y hy
        obtain ⟨j, hj, rfl⟩ := List.mem_iff_getElem.mp hy
        by_cases hy' : 1 < (f xs[j]).length
        · have e := huniq 0 (j + 1) (by simp) (by simp; omega) hx hy'
          omega
        · omega
      have hflat : (xs.flatMap f).length ≤ xs.length := by
        clear huniq hx hmax ih
        induction xs with
        | nil => simp
        | cons z zs ihz =>
          rw [List.flatMap_cons, List.length_append, List.length_cons]
          have h1 := hrest z (by simp)
          have h2 := ihz (fun w hw => hrest w (by simp [hw]))
          omega
      have hx4 := hmax x (by simp)
      omega
    · have ih' := ih (fun y hy => hmax y (by simp [hy])) (by
        intro i j hi hj h1 h2
        have e := huniq (i + 1) (j + 1) (by simp; omega) (by simp; omega) h1 h2
        omega)
      omega

/-! ### Preserving the partition invariant, and the final size bound -/

/-- The truth bitmask of all atoms at time x. -/
def maskAt (cs : List (Nat × Coset)) (x : Int) : Nat :=
  cs.foldl (fun m p => if decide (W p.2.bits ∣ x - p.2.base) then setBit m p.1 else m) 0

theorem maskAt_snoc (cs : List (Nat × Coset)) (a : Nat) (c : Coset) (x : Int) :
    maskAt (cs ++ [(a, c)]) x =
      if c.Contains x then setBit (maskAt cs x) a else maskAt cs x := by
  simp [maskAt, List.foldl_append, Coset.Contains]

/-- The specification that cells exactly partition the coset list cs. -/
structure IsPartition (cs : List (Nat × Coset)) (cells : List Cell) : Prop where
  valid : ∀ u ∈ cells, u.region.Valid
  cover : ∀ x : Int, ∃ u ∈ cells, u.region.Contains x
  disj : ∀ i j (hi : i < cells.length) (hj : j < cells.length),
    i ≠ j → ∀ x, ¬ (cells[i].region.Contains x ∧ cells[j].region.Contains x)
  exact : ∀ u ∈ cells, ∀ x, u.region.Contains x → u.mask = maskAt cs x

private theorem optCell_valid {a b : Coset} (hsub : sub b a = true) (m : Nat) :
    ∀ v ∈ optCell m (Region.diff a b),
      v.region.Valid ∧ v.mask = m ∧
      ∀ x, v.region.Contains x ↔ a.Contains x ∧ ¬ b.Contains x := by
  have hs := Region.diff_spec hsub
  cases he : Region.diff a b with
  | none => intro v hv; simp [optCell] at hv
  | some r =>
    rw [he] at hs
    intro v hv
    simp [optCell] at hv
    subst hv
    exact ⟨hs.1, rfl, hs.2⟩

private theorem optCell_cover {a b : Coset} (hsub : sub b a = true) (m : Nat)
    {x : Int} (ha : a.Contains x) (hnb : ¬ b.Contains x) :
    ∃ v ∈ optCell m (Region.diff a b), v.region.Contains x := by
  have hs := Region.diff_spec hsub
  cases he : Region.diff a b with
  | none => rw [he] at hs; exact (hs x ⟨ha, hnb⟩).elim
  | some r => rw [he] at hs; exact ⟨⟨r, m⟩, by simp [optCell], (hs.2 x).mpr ⟨ha, hnb⟩⟩

private theorem cutCell_spec (a : Nat) (c : Coset) (u : Cell) (hvu : u.region.Valid) :
    let out := cutCell a c u
    (∀ v ∈ out, v.region.Valid) ∧
    (∀ v ∈ out, ∀ x, v.region.Contains x →
      u.region.Contains x ∧ v.mask = (if c.Contains x then setBit u.mask a else u.mask)) ∧
    (∀ x, u.region.Contains x → ∃ v ∈ out, v.region.Contains x) ∧
    (∀ i j (hi : i < out.length) (hj : j < out.length),
      i ≠ j → ∀ x, ¬ (out[i].region.Contains x ∧ out[j].region.Contains x)) := by
  dsimp only
  unfold cutCell
  dsimp only
  split
  · next hdj =>
    refine ⟨by simpa using hvu, ?_, fun x hx => ⟨u, by simp, hx⟩,
      by intro i j hi hj hne; simp at hi hj; omega⟩
    intro v hv x hx
    simp at hv; subst hv
    have hnc : ¬ c.Contains x := fun hc => (disjoint_iff ..).mp hdj x ⟨hx.1, hc⟩
    simp [hnc, hx]
  · next hndj =>
    split
    · next hsub =>
      refine ⟨by simpa using hvu, ?_, fun x hx => ⟨⟨u.region, setBit u.mask a⟩, by simp, hx⟩,
        by intro i j hi hj hne; simp at hi hj; omega⟩
      intro v hv x hx
      simp at hv; subst hv
      have hc : c.Contains x := (sub_iff ..).mp hsub x hx.1
      simp [hc, hx]
    · next hnsub =>
      have hc_in_out : sub c u.region.outer = true := by
        rcases laminar u.region.outer c with h1 | h2 | h3
        · exact (hndj h1).elim
        · exact (hnsub h2).elim
        · exact h3
      cases hh : u.region.hole with
      | none =>
        dsimp only
        have hopt := optCell_valid hc_in_out u.mask
        refine ⟨?_, ?_, ?_, ?_⟩
        · intro v hv
          simp only [List.mem_append, List.mem_singleton] at hv
          rcases hv with h1 | rfl
          · exact (hopt v h1).1
          · trivial
        · intro v hv x hx
          simp only [List.mem_append, List.mem_singleton] at hv
          rcases hv with h1 | rfl
          · obtain ⟨_, hm, hiff⟩ := hopt v h1
            obtain ⟨ho, hnc⟩ := (hiff x).mp hx
            simp [Region.Contains, hh, ho, hnc, hm]
          · simp only [Region.Contains, hh, and_true] at hx ⊢
            exact ⟨(sub_iff ..).mp hc_in_out x hx, by simp [hx]⟩
        · intro x hx
          by_cases hc : c.Contains x
          · exact ⟨⟨⟨c, none⟩, setBit u.mask a⟩, by simp, ⟨hc, trivial⟩⟩
          · obtain ⟨v, hv, hxv⟩ := optCell_cover hc_in_out u.mask hx.1 hc
            exact ⟨v, List.mem_append_left _ hv, hxv⟩
        · intro i j hi hj hne x ⟨hxi, hxj⟩
          cases he : Region.diff u.region.outer c with
          | none => simp [optCell, he] at hi hj; omega
          | some r =>
            have hs := Region.diff_spec hc_in_out
            rw [he] at hs
            simp only [optCell, he, List.cons_append, List.nil_append, List.length_cons,
              List.length_nil] at hi hj hxi hxj
            have h01 : (i = 0 ∧ j = 1) ∨ (i = 1 ∧ j = 0) := by omega
            rcases h01 with ⟨rfl, rfl⟩ | ⟨rfl, rfl⟩
            · simp only [List.getElem_cons_zero, List.getElem_cons_succ] at hxi hxj
              exact ((hs.2 x).mp hxi).2 hxj.1
            · simp only [List.getElem_cons_zero, List.getElem_cons_succ] at hxi hxj
              exact ((hs.2 x).mp hxj).2 hxi.1
      | some b =>
        rw [Region.Valid, hh] at hvu
        dsimp only at hvu
        have hb_in_out : sub b u.region.outer = true :=
          decide_eq_true ⟨show u.region.outer.bits ≤ b.bits by omega, hvu.2⟩
        simp only [List.append_assoc]
        split
        · next hcb =>
          refine ⟨by simpa [Region.Valid, hh] using hvu, ?_, fun x hx => ⟨u, by simp, hx⟩,
            by intro i j hi hj hne; simp at hi hj; omega⟩
          intro v hv x hx
          simp at hv; subst hv
          have hnc : ¬ c.Contains x := fun hc => by
            have hb : b.Contains x := (sub_iff ..).mp hcb x hc
            rw [Region.Contains, hh] at hx
            exact hx.2 hb
          simp [hnc, hx]
        · next hncb =>
          split
          · next hbc =>
            have h1 := optCell_valid hc_in_out u.mask
            have h2 := optCell_valid hbc (setBit u.mask a)
            refine ⟨?_, ?_, ?_, ?_⟩
            · intro v hv
              rcases List.mem_append.mp hv with hv1 | hv2
              · exact (h1 v hv1).1
              · exact (h2 v hv2).1
            · intro v hv x hx
              rcases List.mem_append.mp hv with hv1 | hv2
              · obtain ⟨_, hm, hiff⟩ := h1 v hv1
                obtain ⟨ho, hnc⟩ := (hiff x).mp hx
                have hnb : ¬ b.Contains x := fun hb => hnc ((sub_iff ..).mp hbc x hb)
                simp [Region.Contains, hh, ho, hnb, hnc, hm]
              · obtain ⟨_, hm, hiff⟩ := h2 v hv2
                obtain ⟨hc, hnb⟩ := (hiff x).mp hx
                have ho : u.region.outer.Contains x := (sub_iff ..).mp hc_in_out x hc
                simp [Region.Contains, hh, ho, hnb, hc, hm]
            · intro x hx
              rw [Region.Contains, hh] at hx
              by_cases hc : c.Contains x
              · obtain ⟨v, hv, hxv⟩ := optCell_cover hbc (setBit u.mask a) hc hx.2
                exact ⟨v, List.mem_append_right _ hv, hxv⟩
              · obtain ⟨v, hv, hxv⟩ := optCell_cover hc_in_out u.mask hx.1 hc
                exact ⟨v, List.mem_append_left _ hv, hxv⟩
            · intro i j hi hj hne x ⟨hxi, hxj⟩
              let o1 := optCell u.mask (Region.diff u.region.outer c)
              let o2 := optCell (setBit u.mask a) (Region.diff c b)
              have hi' : i < (o1 ++ o2).length := hi
              have hj' : j < (o1 ++ o2).length := hj
              change ((o1 ++ o2)[i]'hi').region.Contains x at hxi
              change ((o1 ++ o2)[j]'hj').region.Contains x at hxj
              have lo1 : o1.length ≤ 1 := optCell_len ..
              have lo2 : o2.length ≤ 1 := optCell_len ..
              have hi1 (h : i < o1.length) : ¬ c.Contains x := by
                rw [List.getElem_append_left h] at hxi
                exact ((h1 _ (List.getElem_mem h)).2.2 x).mp hxi |>.2
              have hi2 (h : ¬ i < o1.length) : c.Contains x := by
                rw [List.getElem_append_right (by omega)] at hxi
                exact ((h2 _ (List.getElem_mem _)).2.2 x).mp hxi |>.1
              have hj1 (h : j < o1.length) : ¬ c.Contains x := by
                rw [List.getElem_append_left h] at hxj
                exact ((h1 _ (List.getElem_mem h)).2.2 x).mp hxj |>.2
              have hj2 (h : ¬ j < o1.length) : c.Contains x := by
                rw [List.getElem_append_right (by omega)] at hxj
                exact ((h2 _ (List.getElem_mem _)).2.2 x).mp hxj |>.1
              by_cases pi : i < o1.length <;> by_cases pj : j < o1.length
              · omega
              · exact hi1 pi (hj2 pj)
              · exact hj1 pj (hi2 pi)
              · rw [List.length_append] at hi' hj'; omega
          · next hnbc =>
            have hdisj_cb : disjoint c b = true := by
              rcases laminar c b with h1 | h2 | h3
              · exact h1
              · exact (hncb h2).elim
              · exact (hnbc h3).elim
            obtain ⟨hL_a, hb_L0, hc_L1, hL_cov, hL_disj⟩ := lca_spec hb_in_out hc_in_out hdisj_cb
            let k := lcaBits b c
            let L : Coset := ⟨b.base, k⟩
            let L0 : Coset := ⟨b.base, k + 1⟩
            let L1 : Coset := ⟨c.base, k + 1⟩
            have hv1 := optCell_valid hL_a u.mask
            have hv2 := optCell_valid hb_L0 u.mask
            have hv3 := optCell_valid hc_L1 u.mask
            have hL0_a : ∀ x, L0.Contains x → u.region.outer.Contains x :=
              fun x hx => (sub_iff ..).mp hL_a x ((hL_cov x).mpr (.inl hx))
            have hL1_a : ∀ x, L1.Contains x → u.region.outer.Contains x :=
              fun x hx => (sub_iff ..).mp hL_a x ((hL_cov x).mpr (.inr hx))
            refine ⟨?_, ?_, ?_, ?_⟩
            · intro v hv
              simp only [List.mem_append, List.mem_singleton] at hv
              rcases hv with h | h | h | rfl
              · exact (hv1 v h).1
              · exact (hv2 v h).1
              · exact (hv3 v h).1
              · trivial
            · intro v hv x hx
              simp only [List.mem_append, List.mem_singleton] at hv
              rcases hv with h | h | h | rfl
              · obtain ⟨_, hm, hiff⟩ := hv1 v h
                obtain ⟨ho, hnL⟩ := (hiff x).mp hx
                have hnb : ¬ b.Contains x := fun hb => hnL ((hL_cov x).mpr (.inl ((sub_iff ..).mp hb_L0 x hb)))
                have hnc : ¬ c.Contains x := fun hc => hnL ((hL_cov x).mpr (.inr ((sub_iff ..).mp hc_L1 x hc)))
                simp [Region.Contains, hh, ho, hnb, hnc, hm]
              · obtain ⟨_, hm, hiff⟩ := hv2 v h
                obtain ⟨h0, hnb⟩ := (hiff x).mp hx
                have hnc : ¬ c.Contains x := fun hc => hL_disj x ⟨h0, (sub_iff ..).mp hc_L1 x hc⟩
                simp [Region.Contains, hh, hL0_a x h0, hnb, hnc, hm]
              · obtain ⟨_, hm, hiff⟩ := hv3 v h
                obtain ⟨h1, hnc⟩ := (hiff x).mp hx
                have hnb : ¬ b.Contains x := fun hb => hL_disj x ⟨(sub_iff ..).mp hb_L0 x hb, h1⟩
                simp [Region.Contains, hh, hL1_a x h1, hnb, hnc, hm]
              · have hc : c.Contains x := hx.1
                have hnb : ¬ b.Contains x := fun hb => (disjoint_iff ..).mp hdisj_cb x ⟨hc, hb⟩
                simp [Region.Contains, hh, (sub_iff ..).mp hc_in_out x hc, hnb, hc]
            · intro x hx
              rw [Region.Contains, hh] at hx
              by_cases hL : L.Contains x
              · rcases (hL_cov x).mp hL with h0 | h1
                · obtain ⟨v, hv, hxv⟩ := optCell_cover hb_L0 u.mask h0 hx.2
                  exact ⟨v, by simp [hv], hxv⟩
                · by_cases hc : c.Contains x
                  · exact ⟨⟨⟨c, none⟩, setBit u.mask a⟩, by simp, ⟨hc, trivial⟩⟩
                  · obtain ⟨v, hv, hxv⟩ := optCell_cover hc_L1 u.mask h1 hc
                    exact ⟨v, by simp [hv], hxv⟩
              · obtain ⟨v, hv, hxv⟩ := optCell_cover hL_a u.mask hx.1 hL
                exact ⟨v, by simp [hv], hxv⟩
            · -- The four parts of the right-nested p1 ++ (p2 ++ (p3 ++ p4)) are pairwise disjoint
              intro i j hi hj hne x ⟨hxi, hxj⟩
              let p1 := optCell u.mask (Region.diff u.region.outer L)
              let p2 := optCell u.mask (Region.diff L0 b)
              let p3 := optCell u.mask (Region.diff L1 c)
              let p4 : List Cell := [⟨⟨c, none⟩, setBit u.mask a⟩]
              let all := p1 ++ (p2 ++ (p3 ++ p4))
              have hi' : i < all.length := hi
              have hj' : j < all.length := hj
              change (all[i]'hi').region.Contains x at hxi
              change (all[j]'hj').region.Contains x at hxj
              have lp1 : p1.length ≤ 1 := optCell_len ..
              have lp2 : p2.length ≤ 1 := optCell_len ..
              have lp3 : p3.length ≤ 1 := optCell_len ..
              have tag (idx : Nat) (hidx : idx < all.length)
                  (hx : (all[idx]'hidx).region.Contains x) :
                  (idx < p1.length ∧ ¬ L.Contains x) ∨
                  (p1.length ≤ idx ∧ idx < p1.length + p2.length ∧ L0.Contains x) ∨
                  (p1.length + p2.length ≤ idx ∧ idx < p1.length + p2.length + p3.length ∧
                    L1.Contains x ∧ ¬ c.Contains x) ∨
                  (idx = p1.length + p2.length + p3.length ∧ c.Contains x) := by
                have hlen : all.length = p1.length + (p2.length + (p3.length + 1)) := by
                  simp [all, p4]
                by_cases h1 : idx < p1.length
                · left
                  change (p1 ++ (p2 ++ (p3 ++ p4)))[idx].region.Contains x at hx
                  rw [List.getElem_append_left h1] at hx
                  exact ⟨h1, ((hv1 _ (List.getElem_mem h1)).2.2 x).mp hx |>.2⟩
                · by_cases h2 : idx < p1.length + p2.length
                  · right; left
                    change (p1 ++ (p2 ++ (p3 ++ p4)))[idx].region.Contains x at hx
                    rw [List.getElem_append_right (by omega),
                        List.getElem_append_left (by omega)] at hx
                    exact ⟨by omega, h2, ((hv2 _ (List.getElem_mem _)).2.2 x).mp hx |>.1⟩
                  · by_cases h3 : idx < p1.length + p2.length + p3.length
                    · right; right; left
                      change (p1 ++ (p2 ++ (p3 ++ p4)))[idx].region.Contains x at hx
                      rw [List.getElem_append_right (by omega),
                          List.getElem_append_right (by omega),
                          List.getElem_append_left (by omega)] at hx
                      exact ⟨by omega, h3, ((hv3 _ (List.getElem_mem _)).2.2 x).mp hx⟩
                    · right; right; right
                      have eq : idx = p1.length + p2.length + p3.length := by omega
                      change (p1 ++ (p2 ++ (p3 ++ p4)))[idx].region.Contains x at hx
                      rw [List.getElem_append_right (by omega),
                          List.getElem_append_right (by omega),
                          List.getElem_append_right (by omega)] at hx
                      have hz : idx - p1.length - p2.length - p3.length = 0 := by omega
                      simp only [p4, hz, List.getElem_cons_zero] at hx
                      exact ⟨eq, hx.1⟩
              rcases tag i hi' hxi with ⟨ti, hni⟩ | ⟨ti1, ti2, h0i⟩ | ⟨ti1, ti2, h1i, hnci⟩ | ⟨ti, hci⟩ <;>
              rcases tag j hj' hxj with ⟨tj, hnj⟩ | ⟨tj1, tj2, h0j⟩ | ⟨tj1, tj2, h1j, hncj⟩ | ⟨tj, hcj⟩
              · omega
              · exact hni ((hL_cov x).mpr (.inl h0j))
              · exact hni ((hL_cov x).mpr (.inr h1j))
              · exact hni ((hL_cov x).mpr (.inr ((sub_iff ..).mp hc_L1 x hcj)))
              · exact hnj ((hL_cov x).mpr (.inl h0i))
              · omega
              · exact hL_disj x ⟨h0i, h1j⟩
              · exact hL_disj x ⟨h0i, (sub_iff ..).mp hc_L1 x hcj⟩
              · exact hnj ((hL_cov x).mpr (.inr h1i))
              · exact hL_disj x ⟨h0j, h1i⟩
              · omega
              · exact hnci hcj
              · exact hnj ((hL_cov x).mpr (.inr ((sub_iff ..).mp hc_L1 x hci)))
              · exact hL_disj x ⟨h0j, (sub_iff ..).mp hc_L1 x hci⟩
              · exact hncj hci
              · omega

private theorem flatMap_getElem {α β : Type} (f : α → List β) (xs : List α)
    {k : Nat} (hk : k < (xs.flatMap f).length) :
    ∃ (i : Nat) (hi : i < xs.length) (r : Nat) (hr : r < (f xs[i]).length),
      (xs.flatMap f)[k] = (f xs[i])[r] ∧
      ∀ (k' : Nat) (hk' : k' < (xs.flatMap f).length),
        k' ≠ k → ∃ (i' : Nat) (hi' : i' < xs.length) (r' : Nat) (hr' : r' < (f xs[i']).length),
          (xs.flatMap f)[k'] = (f xs[i'])[r'] ∧ (i' ≠ i ∨ r' ≠ r) := by
  induction xs generalizing k with
  | nil => simp at hk
  | cons x xs ih =>
    have hlen : (List.flatMap f (x :: xs)).length = (f x).length + (xs.flatMap f).length := by
      simp
    have get (j : Nat) (hj : j < (List.flatMap f (x :: xs)).length) :
        (List.flatMap f (x :: xs))[j] = if h : j < (f x).length then (f x)[j]
          else (xs.flatMap f)[j - (f x).length]'(by omega) := by
      rw [List.getElem_of_eq (List.flatMap_cons ..) hj, List.getElem_append]
    by_cases h : k < (f x).length
    · refine ⟨0, by simp, k, h, by rw [get, dite_eq_left h]; rfl, ?_⟩
      intro k' hk' hne
      by_cases h' : k' < (f x).length
      · exact ⟨0, by simp, k', h', by rw [get, dite_eq_left h']; rfl, .inr hne⟩
      · have hk'' : k' - (f x).length < (xs.flatMap f).length := by omega
        obtain ⟨i', hi', r', hr', he', _⟩ := ih hk''
        refine ⟨i' + 1, by simp; omega, r', hr', ?_, .inl (by omega)⟩
        rw [get, dite_eq_right h', he']; rfl
    · have hk1 : k - (f x).length < (xs.flatMap f).length := by omega
      obtain ⟨i, hi, r, hr, he, hother⟩ := ih hk1
      refine ⟨i + 1, by simp; omega, r, hr, by rw [get, dite_eq_right h, he]; rfl, ?_⟩
      intro k' hk' hne
      by_cases h' : k' < (f x).length
      · exact ⟨0, by simp, k', h', by rw [get, dite_eq_left h']; rfl, .inl (by omega)⟩
      · have hk1' : k' - (f x).length < (xs.flatMap f).length := by omega
        obtain ⟨i', hi', r', hr', he', hdiff⟩ := hother (k' - (f x).length) hk1' (by omega)
        refine ⟨i' + 1, by simp; omega, r', hr', by rw [get, dite_eq_right h', he']; rfl, ?_⟩
        rcases hdiff with h1 | h2
        · exact .inl (by omega)
        · exact .inr h2

theorem insertCoset_partition {cs : List (Nat × Coset)} {cells : List Cell}
    (hp : IsPartition cs cells) (a : Nat) (c : Coset) :
    IsPartition (cs ++ [(a, c)]) (insertCoset a c cells) ∧
    (insertCoset a c cells).length ≤ cells.length + 3 := by
  refine ⟨⟨?_, ?_, ?_, ?_⟩, ?_⟩
  · intro v hv
    obtain ⟨u, hu, hvu⟩ := List.mem_flatMap.mp hv
    exact (cutCell_spec a c u (hp.valid u hu)).1 v hvu
  · intro x
    obtain ⟨u, hu, hxu⟩ := hp.cover x
    obtain ⟨v, hvu, hxv⟩ := (cutCell_spec a c u (hp.valid u hu)).2.2.1 x hxu
    exact ⟨v, List.mem_flatMap.mpr ⟨u, hu, hvu⟩, hxv⟩
  · intro k₁ k₂ hk₁ hk₂ hne x ⟨hx₁, hx₂⟩
    obtain ⟨i, hi, r, hr, he₁, hother⟩ := flatMap_getElem (cutCell a c) cells hk₁
    obtain ⟨i', hi', r', hr', he₂, hdiff⟩ := hother k₂ hk₂ (Ne.symm hne)
    change ((List.flatMap (cutCell a c) cells)[k₁]'hk₁).region.Contains x at hx₁
    change ((List.flatMap (cutCell a c) cells)[k₂]'hk₂).region.Contains x at hx₂
    rw [he₁] at hx₁
    rw [he₂] at hx₂
    by_cases e : i' = i
    · subst e
      have hrne : r' ≠ r := hdiff.resolve_left (fun h => h rfl)
      exact (cutCell_spec a c cells[i'] (hp.valid _ (List.getElem_mem hi'))).2.2.2
        r r' hr hr' (Ne.symm hrne) x ⟨hx₁, hx₂⟩
    · have hxu₁ := ((cutCell_spec a c cells[i] (hp.valid _ (List.getElem_mem hi))).2.1 _ (List.getElem_mem hr) x hx₁).1
      have hxu₂ := ((cutCell_spec a c cells[i'] (hp.valid _ (List.getElem_mem hi'))).2.1 _ (List.getElem_mem hr') x hx₂).1
      exact hp.disj i i' hi hi' (Ne.symm e) x ⟨hxu₁, hxu₂⟩
  · intro v hv x hx
    obtain ⟨u, hu, hvu⟩ := List.mem_flatMap.mp hv
    obtain ⟨hxu, hvm⟩ := (cutCell_spec a c u (hp.valid u hu)).2.1 v hvu x hx
    rw [hvm, hp.exact u hu x hxu, maskAt_snoc]
  · exact flatMap_length_le_add (cutCell a c) cells
      (fun u _ => cutCell_len_le a c u)
      (at_most_one_split hp.valid hp.disj a c)

theorem initCells_partition : IsPartition [] initCells := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · intro u hu; simp [initCells] at hu; subst hu; trivial
  · intro x; exact ⟨⟨⟨⟨0, 0⟩, none⟩, 0⟩, by simp [initCells], ⟨by simp [Coset.Contains, W], trivial⟩⟩
  · intro i j hi hj hne; simp [initCells] at hi hj; omega
  · intro u hu x _; simp [initCells] at hu; subst hu; rfl

private theorem fold_partition (acc rest : List (Nat × Coset)) (cells : List Cell)
    (hp : IsPartition acc cells) :
    let out := rest.foldl (fun z p => insertCoset p.1 p.2 z) cells
    IsPartition (acc ++ rest) out ∧ out.length ≤ cells.length + 3 * rest.length := by
  induction rest generalizing acc cells with
  | nil => simpa using hp
  | cons p rest ih =>
    rw [List.foldl_cons]
    have hstep := insertCoset_partition hp p.1 p.2
    have hnext := ih (acc ++ [p]) (insertCoset p.1 p.2 cells) hstep.1
    refine ⟨by simpa [List.append_assoc] using hnext.1, ?_⟩
    simp only [List.length_cons]
    omega

private theorem first_insert_len (a : Nat) (c : Coset) :
    (insertCoset a c initCells).length ≤ 2 := by
  simp only [insertCoset, initCells, List.flatMap_cons, List.flatMap_nil, List.append_nil]
  unfold cutCell; dsimp only
  split
  · simp
  · split
    · simp
    · have := optCell_len 0 (Region.diff ⟨0, 0⟩ c)
      simp; omega

theorem buildPartition_spec (cs : List (Nat × Coset)) :
    IsPartition cs (buildPartition cs) ∧
    (buildPartition cs).length ≤ (if cs.length = 0 then 1 else 3 * cs.length - 1) := by
  cases cs with
  | nil =>
    exact ⟨initCells_partition, by simp [buildPartition, initCells]⟩
  | cons p rest =>
    rw [buildPartition, List.foldl_cons]
    have h1 := insertCoset_partition initCells_partition p.1 p.2
    have hlen1 := first_insert_len p.1 p.2
    have hrest := fold_partition [p] rest (insertCoset p.1 p.2 initCells) (by simpa using h1.1)
    refine ⟨by simpa using hrest.1, ?_⟩
    simp only [List.length_cons, Nat.add_one_ne_zero, ite_false]
    omega

/-! ### At most K + 1 truth patterns, and folding -/

/-- The ancestor mask, determined by inclusion d ⊆ c alone. -/
def ancMask (cs : List (Nat × Coset)) (d : Coset) : Nat :=
  cs.foldl (fun m p => if sub d p.2 then setBit m p.1 else m) 0

private def maxBits? : List (Nat × Coset) → Option (Nat × Coset)
  | [] => none
  | p :: ps =>
    match maxBits? ps with
    | none => some p
    | some q => if q.2.bits ≤ p.2.bits then some p else some q

private theorem maxBits?_spec (xs : List (Nat × Coset)) :
    match maxBits? xs with
    | none => xs = []
    | some p => p ∈ xs ∧ ∀ q ∈ xs, q.2.bits ≤ p.2.bits := by
  induction xs with
  | nil => rfl
  | cons p ps ih =>
    cases h : maxBits? ps with
    | none =>
      rw [h] at ih; subst ih
      simp [maxBits?]
    | some q =>
      rw [h] at ih
      have unfold_cons : maxBits? (p :: ps) = if q.2.bits ≤ p.2.bits then some p else some q := by
        simp only [maxBits?, h]
      rw [unfold_cons]
      by_cases hle : q.2.bits ≤ p.2.bits
      · rw [ite_eq_left hle]
        refine ⟨by simp, fun r hr => ?_⟩
        rcases List.mem_cons.mp hr with rfl | hr'
        · exact Nat.le_refl _
        · exact Nat.le_trans (ih.2 r hr') hle
      · rw [ite_eq_right hle]
        refine ⟨List.mem_cons_of_mem _ ih.1, fun r hr => ?_⟩
        rcases List.mem_cons.mp hr with rfl | hr'
        · omega
        · exact ih.2 r hr'

private theorem foldl_congr_pred {α β : Type} (xs : List α) (f g : α → Bool)
    (step : β → α → β) (init : β) (h : ∀ x ∈ xs, f x = g x) :
    xs.foldl (fun m x => if f x then step m x else m) init =
    xs.foldl (fun m x => if g x then step m x else m) init := by
  induction xs generalizing init with
  | nil => rfl
  | cons x xs ih =>
    simp only [List.foldl_cons, h x (by simp)]
    exact ih _ (fun y hy => h y (by simp [hy]))

/-- The truth mask at any time x is 0 or the ancestor mask of some c* ∈ cs. -/
theorem maskAt_mem_anc (cs : List (Nat × Coset)) (x : Int) :
    maskAt cs x ∈ 0 :: cs.map (fun p => ancMask cs p.2) := by
  let hits := cs.filter (fun p => decide (W p.2.bits ∣ x - p.2.base))
  have hspec := maxBits?_spec hits
  cases hm : maxBits? hits with
  | none =>
    rw [hm] at hspec
    have hnone : ∀ p ∈ cs, decide (W p.2.bits ∣ x - p.2.base) = false := by
      intro p hp
      rw [decide_eq_false_iff_not]
      intro hd
      have hmem : p ∈ hits := List.mem_filter.mpr ⟨hp, decide_eq_true hd⟩
      rw [hspec] at hmem; simp at hmem
    have hz : maskAt cs x = 0 := by
      unfold maskAt
      have : ∀ (ys : List (Nat × Coset)),
          (∀ p ∈ ys, decide (W p.2.bits ∣ x - p.2.base) = false) →
          ys.foldl (fun m p => if decide (W p.2.bits ∣ x - p.2.base) then setBit m p.1 else m) 0 = 0 := by
        intro ys hys
        induction ys with
        | nil => rfl
        | cons y ys ih =>
          rw [List.foldl_cons, hys y (by simp)]
          exact ih (fun z hz => hys z (by simp [hz]))
      exact this cs hnone
    rw [hz]; simp
  | some p =>
    rw [hm] at hspec
    obtain ⟨hp_cs, hp_hit⟩ := List.mem_filter.mp hspec.1
    have hp_in : p.2.Contains x := of_decide_eq_true hp_hit
    have heq : maskAt cs x = ancMask cs p.2 := by
      unfold maskAt ancMask
      refine foldl_congr_pred cs (fun q => decide (W q.2.bits ∣ x - q.2.base))
        (fun q => sub p.2 q.2) (fun m q => setBit m q.1) 0 ?_
      intro q hq
      rw [Bool.eq_iff_iff, decide_eq_true_eq, sub_iff]
      constructor
      · intro hqx
        have hq_hit : q ∈ hits := List.mem_filter.mpr ⟨hq, decide_eq_true hqx⟩
        have hle : q.2.bits ≤ p.2.bits := hspec.2 q hq_hit
        rcases laminar p.2 q.2 with hdj | hsub | hsup
        · exact ((disjoint_iff ..).mp hdj x ⟨hp_in, hqx⟩).elim
        · exact (sub_iff ..).mp hsub
        · have hqp : p.2.bits ≤ q.2.bits := (of_decide_eq_true hsup).1
          have hbe : p.2.bits = q.2.bits := by omega
          have hbd : W p.2.bits ∣ q.2.base - p.2.base := (of_decide_eq_true hsup).2
          intro y hy
          change W q.2.bits ∣ y - q.2.base
          rw [← hbe]
          have d := Int.dvd_sub hy hbd
          simpa only [show y - p.2.base - (q.2.base - p.2.base) = y - q.2.base by omega] using d
      · intro hsub
        exact hsub x hp_in
    rw [heq]
    exact List.mem_cons_of_mem _ (List.mem_map.mpr ⟨p, hp_cs, rfl⟩)

private theorem nodup_length_le {xs sup : List Nat} (hnd : xs.Nodup)
    (hsub : ∀ a ∈ xs, a ∈ sup) : xs.length ≤ sup.length := by
  induction xs generalizing sup with
  | nil => simp
  | cons a xs ih =>
    obtain ⟨hna, hnd'⟩ := List.nodup_cons.mp hnd
    have ha : a ∈ sup := hsub a (by simp)
    have hsub' : ∀ b ∈ xs, b ∈ sup.erase a := by
      intro b hb
      have hne : b ≠ a := fun e => hna (e ▸ hb)
      exact (List.mem_erase_of_ne hne).mpr (hsub b (by simp [hb]))
    have hlen := ih hnd' hsub'
    have herase : (sup.erase a).length + 1 = sup.length := by
      have := List.length_erase_of_mem ha
      have hpos : 0 < sup.length := List.length_pos_of_mem ha
      omega
    simp only [List.length_cons]
    omega

/-- Evaluate the guard on every cell and return the least arrival time where it holds. -/
def firstMatch (cells : List Cell) (guard : Nat → Bool) (start : Int) : Option Nat :=
  select (fun u => if guard u.mask then some (u.region.delay start) else none) cells

/-- After construction, fold regions with the same truth pattern by least arrival time (at most K + 1 entries). -/
private def upsertMin (m d : Nat) : List (Nat × Nat) → List (Nat × Nat)
  | [] => [(m, d)]
  | (m', d') :: rest => if m = m' then (m', min d d') :: rest else (m', d') :: upsertMin m d rest

def collapse (cells : List Cell) (start : Int) : List (Nat × Nat) :=
  cells.foldl (fun acc u => upsertMin u.mask (u.region.delay start) acc) []

def firstMatchCollapsed (collapsed : List (Nat × Nat)) (guard : Nat → Bool) : Option Nat :=
  select (fun p => if guard p.1 then some p.2 else none) collapsed

private theorem earlier_comm (a b : Option Nat) : earlier a b = earlier b a := by
  cases a <;> cases b <;> simp [earlier, Nat.min_comm]

private theorem earlier_assoc (a b c : Option Nat) :
    earlier (earlier a b) c = earlier a (earlier b c) := by
  cases a <;> cases b <;> cases c <;> simp [earlier, Nat.min_assoc]

private theorem upsertMin_eval (m d : Nat) (acc : List (Nat × Nat)) (guard : Nat → Bool) :
    firstMatchCollapsed (upsertMin m d acc) guard =
      earlier (if guard m then some d else none) (firstMatchCollapsed acc guard) := by
  induction acc with
  | nil => simp [upsertMin, firstMatchCollapsed, select, earlier]
  | cons p rest ih =>
    rcases p with ⟨m', d'⟩
    rw [upsertMin]
    split
    · next eq =>
      subst eq
      simp only [firstMatchCollapsed, select]
      by_cases hg : guard m = true
      · simp only [hg, ite_true]
        rw [← earlier_assoc]; rfl
      · simp only [Bool.eq_false_iff.mpr hg, Bool.false_eq_true, ite_false, earlier]
    · show earlier (if guard m' then some d' else none) (firstMatchCollapsed (upsertMin m d rest) guard) =
        earlier (if guard m then some d else none)
          (earlier (if guard m' then some d' else none) (firstMatchCollapsed rest guard))
      rw [ih, ← earlier_assoc, earlier_comm (if guard m' then some d' else none), earlier_assoc]

private theorem upsertMin_keys (m d : Nat) (acc : List (Nat × Nat)) :
    (∀ k, k ∈ (upsertMin m d acc).map Prod.fst ↔ k = m ∨ k ∈ acc.map Prod.fst) ∧
    ((acc.map Prod.fst).Nodup → ((upsertMin m d acc).map Prod.fst).Nodup) := by
  induction acc with
  | nil => simp [upsertMin]
  | cons p rest ih =>
    rcases p with ⟨m', d'⟩
    rw [upsertMin]
    split
    · next eq =>
      subst eq
      refine ⟨fun k => by simp <;> grind, fun hnd => by simpa using hnd⟩
    · next hne =>
      refine ⟨fun k => ?_, fun hnd => ?_⟩
      · simp only [List.map_cons, List.mem_cons, ih.1]
        grind
      · simp only [List.map_cons, List.nodup_cons] at hnd ⊢
        refine ⟨?_, ih.2 hnd.2⟩
        rw [ih.1]
        rintro (rfl | hmem)
        · exact hne rfl
        · exact hnd.1 hmem

/-- Guard evaluation after folding agrees exactly with evaluation over all cells. -/
theorem firstMatchCollapsed_eq (cells : List Cell) (guard : Nat → Bool) (start : Int) :
    firstMatchCollapsed (collapse cells start) guard = firstMatch cells guard start := by
  suffices ∀ (xs : List Cell) (acc : List (Nat × Nat)),
      firstMatchCollapsed (xs.foldl (fun a u => upsertMin u.mask (u.region.delay start) a) acc) guard =
        earlier (firstMatchCollapsed acc guard) (firstMatch xs guard start) by
    simpa [collapse, firstMatchCollapsed, select, earlier] using this cells []
  intro xs
  induction xs with
  | nil =>
    intro acc
    show firstMatchCollapsed acc guard = earlier (firstMatchCollapsed acc guard) none
    cases firstMatchCollapsed acc guard <;> rfl
  | cons u xs ih =>
    intro acc
    rw [List.foldl_cons, ih, upsertMin_eval]
    simp only [firstMatch, select]
    rw [earlier_comm (if guard u.mask then some (u.region.delay start) else none), earlier_assoc]

/-- After folding, the number of entries (distinct truth patterns) is at most K + 1, unconditionally. -/
theorem collapse_length_le (cs : List (Nat × Coset)) (start : Int) :
    (collapse (buildPartition cs) start).length ≤ cs.length + 1 := by
  have hkeys : ∀ (xs : List Cell) (acc : List (Nat × Nat)),
      (acc.map Prod.fst).Nodup →
      let out := xs.foldl (fun a u => upsertMin u.mask (u.region.delay start) a) acc
      (out.map Prod.fst).Nodup ∧
      ∀ k ∈ out.map Prod.fst, k ∈ acc.map Prod.fst ∨ k ∈ xs.map Cell.mask := by
    intro xs
    induction xs with
    | nil => intro acc hnd; exact ⟨hnd, fun k hk => .inl hk⟩
    | cons u xs ih =>
      intro acc hnd
      have hu := upsertMin_keys u.mask (u.region.delay start) acc
      have hnext := ih (upsertMin u.mask (u.region.delay start) acc) (hu.2 hnd)
      refine ⟨hnext.1, fun k hk => ?_⟩
      rcases hnext.2 k hk with h1 | h2
      · rcases (hu.1 k).mp h1 with rfl | hacc
        · exact .inr (by simp)
        · exact .inl hacc
      · exact .inr (by simp [h2])
  have hres := hkeys (buildPartition cs) [] (by simp)
  have hp := (buildPartition_spec cs).1
  let sup := 0 :: cs.map (fun p => ancMask cs p.2)
  have hsup_len : sup.length = cs.length + 1 := by simp [sup]
  rw [← List.length_map Prod.fst, ← hsup_len]
  apply nodup_length_le hres.1
  intro m hm
  rcases hres.2 m hm with hnil | hmem
  · simp at hnil
  · obtain ⟨u, hu, rfl⟩ := List.mem_map.mp hmem
    have hvu : u.region.Valid := hp.valid u hu
    let t := u.region.delay 0
    have hhit : u.region.Contains (0 + t) := (Region.delay_first hvu 0).sound t rfl
    rw [hp.exact u hu (0 + t) hhit]
    exact maskAt_mem_anc cs (0 + t)

/-! ### Direct search of compound guards, and the link to `Compact.index` and `Execution.Batch` -/

theorem firstMatch_correct (cs : List (Nat × Coset)) (guard : Nat → Bool) (start : Int) :
    First (fun i => guard (maskAt cs (start + i)) = true)
          (firstMatch (buildPartition cs) guard start) := by
  have hp := (buildPartition_spec cs).1
  let F : Cell → Nat → Prop := fun u i => guard u.mask = true ∧ u.region.Contains (start + i)
  have hsel : First (fun i => ∃ u ∈ buildPartition cs, F u i)
      (firstMatch (buildPartition cs) guard start) := by
    apply First.select_ok
    intro u hu
    by_cases hg : guard u.mask = true
    · simp only [hg, ite_true]
      exact (Region.delay_first (hp.valid u hu) start).congr (fun i => by simp [F, hg])
    · simp only [Bool.eq_false_iff.mpr hg, Bool.false_eq_true, ite_false]
      constructor
      · intro i hi; contradiction
      · intro i hi; exact (hg hi.1).elim
  apply hsel.congr
  intro i
  constructor
  · rintro ⟨u, hu, hg, hxin⟩
    rwa [← hp.exact u hu (start + i) hxin]
  · intro hg
    obtain ⟨u, hu, hxin⟩ := hp.cover (start + i)
    refine ⟨u, hu, ?_, hxin⟩
    rwa [hp.exact u hu (start + i) hxin]

/-- Collect the compacted coset lists from atoms [(w₀, p₀), (w₁, p₁), ...]. -/
def collectAtoms (atoms : List (Nat × Poly)) : List (Nat × Coset) :=
  (atoms.zipIdx 0).flatMap fun ((w, p), idx) =>
    (Compact.classes (Compact.index w p)).map (fun c => (idx, c))

/-- By `Compact.leaves_bound`, the total number of cosets K over all atoms is at most the sum of effective degrees. -/
theorem collectAtoms_length_le (atoms : List (Nat × Poly)) :
    (collectAtoms atoms).length ≤ (atoms.map (fun ap => Compact.degreeLimit ap.2)).sum := by
  unfold collectAtoms
  suffices ∀ (k : Nat) (xs : List (Nat × Poly)),
      ((xs.zipIdx k).flatMap fun ((w, p), idx) =>
        (Compact.classes (Compact.index w p)).map (fun c => (idx, c))).length ≤
      (xs.map (fun ap => Compact.degreeLimit ap.2)).sum from this 0 atoms
  intro k xs
  induction xs generalizing k with
  | nil => simp
  | cons ap xs ih =>
    rw [List.zipIdx_cons, List.flatMap_cons, List.length_append, List.length_map,
        List.map_cons, List.sum_cons]
    have h1 := Compact.leaves_bound ap.1 ap.2
    have h2 := ih (k + 1)
    omega

/-- The truth bitmask at time x for a list of atoms (specification). -/
def atomMask (atoms : List (Nat × Poly)) (x : Int) : Nat :=
  (atoms.zipIdx 0).foldl
    (fun m ((w, p), idx) => if decide (W w ∣ eval p x) then setBit m idx else m) 0

private theorem setBit_idem (m a : Nat) : setBit (setBit m a) a = setBit m a := by
  unfold setBit
  apply Nat.eq_of_testBit_eq
  intro k
  simp [Nat.testBit_or]

private theorem foldl_same_atom (cs : List Coset) (idx : Nat) (x : Int) (init : Nat) :
    (cs.map (fun c => (idx, c))).foldl
      (fun m p => if decide (W p.2.bits ∣ x - p.2.base) then setBit m p.1 else m) init =
    if ∃ c ∈ cs, c.Contains x then setBit init idx else init := by
  induction cs generalizing init with
  | nil => simp
  | cons c cs ih =>
    rw [List.map_cons, List.foldl_cons, ih]
    by_cases hc : c.Contains x
    · have hc' : decide (W c.bits ∣ x - c.base) = true := decide_eq_true hc
      simp only [hc', ite_true, List.mem_cons, exists_eq_or_imp, hc, true_or]
      split
      · exact setBit_idem init idx
      · rfl
    · have hc' : decide (W c.bits ∣ x - c.base) = false := decide_eq_false hc
      simp only [hc', Bool.false_eq_true, ite_false, List.mem_cons, exists_eq_or_imp, hc, false_or]

theorem maskAt_collectAtoms (atoms : List (Nat × Poly)) (x : Int) :
    maskAt (collectAtoms atoms) x = atomMask atoms x := by
  unfold maskAt collectAtoms atomMask
  suffices ∀ (k : Nat) (xs : List (Nat × Poly)) (init : Nat),
      ((xs.zipIdx k).flatMap fun ((w, p), idx) =>
        (Compact.classes (Compact.index w p)).map (fun c => (idx, c))).foldl
          (fun m p => if decide (W p.2.bits ∣ x - p.2.base) then setBit m p.1 else m) init =
      (xs.zipIdx k).foldl
        (fun m ((w, p), idx) => if decide (W w ∣ eval p x) then setBit m idx else m) init from
    this 0 atoms 0
  intro k xs
  induction xs generalizing k with
  | nil => intro init; rfl
  | cons ap xs ih =>
    intro init
    rw [List.zipIdx_cons, List.flatMap_cons, List.foldl_append, List.foldl_cons,
        foldl_same_atom]
    have hiff : (∃ c ∈ Compact.classes (Compact.index ap.1 ap.2), c.Contains x) ↔
        W ap.1 ∣ eval ap.2 x := by
      rw [Compact.index_eq, Tree.classes_correct, build_correct, and_iff_right (Nat.le_refl _)]
    have hdec : (if ∃ c ∈ Compact.classes (Compact.index ap.1 ap.2), c.Contains x
        then setBit init k else init) =
        (if decide (W ap.1 ∣ eval ap.2 x) then setBit init k else init) := by
      by_cases h : W ap.1 ∣ eval ap.2 x
      · simp [h, hiff.mpr h]
      · simp [h, mt hiff.mp h]
    rw [hdec]
    exact ih (k + 1) _

/-- Main theorem: direct search, including folded evaluation, is correct and linearly bounded for any atoms and compound guard. -/
theorem guard_first_spec (atoms : List (Nat × Poly)) (guard : Nat → Bool) (start : Int) :
    let cs := collectAtoms atoms
    let cells := buildPartition cs
    let table := collapse cells start
    First (fun i => guard (atomMask atoms (start + i)) = true) (firstMatchCollapsed table guard) ∧
    cells.length ≤ 1 + 3 * (atoms.map (fun ap => Compact.degreeLimit ap.2)).sum ∧
    table.length ≤ (atoms.map (fun ap => Compact.degreeLimit ap.2)).sum + 1 := by
  dsimp only
  have hK := collectAtoms_length_le atoms
  have hpart := buildPartition_spec (collectAtoms atoms)
  have hcol := collapse_length_le (collectAtoms atoms) start
  refine ⟨?_, ?_, Nat.le_trans hcol (Nat.succ_le_succ hK)⟩
  · rw [firstMatchCollapsed_eq]
    exact (firstMatch_correct (collectAtoms atoms) guard start).congr
      (fun i => by rw [maskAt_collectAtoms])
  · have hlen := hpart.2
    split at hlen <;> omega

/-- A safe interval length that can be passed directly to the `choose` of `Execution.Batch`, without the binary search `probe`. -/
def safeLength (atoms : List (Nat × Poly)) (guard : Nat → Bool) (start : Int) (B : Nat) : Nat :=
  let table := collapse (buildPartition (collectAtoms atoms)) start
  (clip B (firstMatchCollapsed table guard)).getD B

theorem guard_safe_length (atoms : List (Nat × Poly)) (guard : Nat → Bool) (start : Int) (B : Nat) :
    let k := safeLength atoms guard start B
    k ≤ B ∧ Execution.NoEvent (fun i => guard (atomMask atoms (start + i)) = true) k := by
  have hfirst := (guard_first_spec atoms guard start).1
  exact (hfirst.bounded B).quiet

end CosetDiff

/-! ### Linear transitions: finite Cayley–Hamilton checks and the link to `Admitted` -/
namespace LinearBridge

/-- The k-th iterate of the transition operator A. -/
def iterate {V : Type u} (A : V → V) : Nat → V → V
  | 0, v => v
  | k + 1, v => A (iterate A k v)

/-- Given an annihilating polynomial A^n = Σ_{j<n} c_j A^j of degree n (Cayley–Hamilton),
    observational non-interference H(A^k B u) ≡ 0 (mod 2^w) extends from the finite check k < n to all k ≥ 0. -/
theorem observability_finite {V U : Type u} (w n : Nat)
    (A : V → V) (B : U → V) (H : V → Int) (coeff : Nat → Int)
    (hCH : ∀ (v : V) (k : Nat),
      W w ∣ H (iterate A (k + n) v) -
            ((List.range n).map fun j => coeff j * H (iterate A (k + j) v)).sum)
    (hinit : ∀ k, k < n → ∀ u, W w ∣ H (iterate A k (B u))) :
    ∀ k u, W w ∣ H (iterate A k (B u)) := by
  have sum_dvd (xs : List Int) (h : ∀ z ∈ xs, W w ∣ z) : W w ∣ xs.sum := by
    induction xs with
    | nil => simp
    | cons x xs ih =>
      rw [List.sum_cons]
      exact Int.dvd_add (h x (by simp)) (ih fun y hy => h y (by simp [hy]))
  intro k
  induction k using Nat.strongRecOn with
  | ind k ih =>
    intro u
    by_cases lt : k < n
    · exact hinit k lt u
    · let m := k - n
      have hkm : m + n = k := by omega
      rw [← hkm]
      have hstep := hCH (B u) m
      apply (shadow hstep).mpr
      apply sum_dvd
      intro z hz
      obtain ⟨j, hj, rfl⟩ := List.mem_map.mp hz
      have hjlt : j < n := List.mem_range.mp hj
      exact Int.dvd_mul_of_dvd_right (ih (m + j) (by omega) u)

/-- If, for each phase of period s, the d-th power of the difference operator N = A^s - I
    vanishes mod 2^w under the observation H, then `Admitted w d s` from Appendix A holds as is. -/
theorem unipotent_admitted {V : Type u} (w d s : Nat)
    (subV : V → V → V) (A : V → V) (H : V → Int) (x₀ : V)
    (hHsub : ∀ x y, H (subV x y) = H x - H y)
    (hAsub : ∀ x y, A (subV x y) = subV (A x) (A y))
    (hvanish : ∀ r, r < s → ∀ j,
      W w ∣ H (iterate (fun v => subV (iterate A s v) v) d (iterate A (j * s + r) x₀))) :
    Admitted w d s (fun t => H (iterate A t x₀)) := by
  have iter_add (a b : Nat) (v : V) :
      iterate A (a + b) v = iterate A a (iterate A b v) := by
    induction a with
    | zero => simp [iterate]
    | succ a ih => simp [Nat.succ_add, iterate, ih]
  have iter_sub (k : Nat) (x y : V) :
      iterate A k (subV x y) = subV (iterate A k x) (iterate A k y) := by
    induction k with
    | zero => rfl
    | succ k ih => simp [iterate, ih, hAsub]
  let N : V → V := fun v => subV (iterate A s v) v
  have commN (k : Nat) (v : V) : iterate A k (N v) = N (iterate A k v) := by
    simp only [N, iter_sub, ← iter_add, Nat.add_comm k s]
  have iterN_comm (k : Nat) (u : V) : iterate N k (N u) = N (iterate N k u) := by
    induction k with
    | zero => rfl
    | succ k ihk => simp [iterate, ihk]
  have diff_eq (r : Nat) : ∀ m v j,
      diff m (fun t => H (iterate A (t * s + r) v)) j =
      H (iterate N m (iterate A (j * s + r) v)) := by
    intro m
    induction m with
    | zero => intro v j; rfl
    | succ m ih =>
      intro v j
      have hdelta : delta (fun t => H (iterate A (t * s + r) v)) =
          (fun t => H (iterate A (t * s + r) (N v))) := by
        funext t
        rw [delta, Nat.succ_mul, show t * s + s + r = s + (t * s + r) by omega,
            iter_add, commN, ← hHsub]
      rw [diff, hdelta, ih (N v) j, commN, iterN_comm m]
      rfl
  intro r hr j
  change W w ∣ diff d (fun t => H (iterate A (t * s + r) x₀)) j
  rw [diff_eq r d x₀ j]
  exact hvanish r hr j

end LinearBridge
end PolynomialRoots

