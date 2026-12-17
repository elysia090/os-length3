import DyadicRoots.Observation

/-! ## One observation wheel for shifted and sparse guards

The coordinates are observations of the same certified trace entry.
A resumed partial lap keeps the same wheel and the next paid position.
-/
namespace SharedObservationWheel
open SodsObservationWindow
universe u v

inductive Read (C : Type u) (r : Nat) where
  | shift (offset : Fin (r+1))
  | sparse (terms : List (Fin (r+1) × C))

def Read.eval [Zero V] [Add V] [HMul C V V] (pick : Fin (r+1) → V) : Read C r → V
  | .shift i => pick i
  | .sparse terms => terms.foldr (fun (i,c) rest => c * pick i + rest) 0

structure Guard (C : Type u) (V : Type v) (r : Nat) where
  pos : Nat
  read : Read C r
  fires : V → Bool

def Guard.matches (g : Guard C V r) (f : Guard C V r → V) (lo hi : Nat) : Bool :=
  decide (lo ≤ g.pos ∧ g.pos < hi) && g.fires (f g)

def firstPos (f : Guard C V r → V) (lo hi : Nat) : List (Guard C V r) → Option Nat
  | [] => none
  | g :: rest =>
    if g.matches f lo hi then some g.pos else firstPos f lo hi rest

theorem firstPos_event (f : Guard C V r → V) (lo hi : Nat)
    (gs : List (Guard C V r)) (p : Nat) (found : firstPos f lo hi gs = some p) :
    ∃ g, g ∈ gs ∧ g.pos = p ∧ g.matches f lo hi = true := by
  induction gs with
  | nil => simp [firstPos] at found
  | cons g gs ih =>
    simp only [firstPos] at found
    by_cases yes : g.matches f lo hi = true
    · simp only [yes,↓reduceIte,Option.some.injEq] at found
      exact ⟨g,List.mem_cons_self ..,found,yes⟩
    · simp only [yes] at found
      obtain ⟨h,inRest,pos,hit⟩ := ih found
      exact ⟨h,List.mem_cons_of_mem _ inRest,pos,hit⟩

theorem firstPos_is_earliest (f : Guard C V r → V) (lo hi : Nat)
    (gs : List (Guard C V r))
    (ordered : gs.Pairwise (fun a b => a.pos < b.pos)) (p : Nat)
    (found : firstPos f lo hi gs = some p)
    (q : Guard C V r) (inGs : q ∈ gs) (eligible : q.matches f lo hi = true) :
    p ≤ q.pos := by
  induction gs with
  | nil => simp at inGs
  | cons g gs ih =>
    have law := List.pairwise_cons.mp ordered
    simp only [firstPos] at found
    by_cases yes : g.matches f lo hi = true
    · simp only [yes,↓reduceIte,Option.some.injEq] at found
      rcases List.mem_cons.mp inGs with here | rest
      · subst q; omega
      · have earlier := law.1 q rest
        omega
    · simp only [yes] at found
      rcases List.mem_cons.mp inGs with here | rest
      · subst q; exact (yes eligible).elim
      · exact ih law.2 found rest

structure Cursor (V : Type v) (r : Nat) where
  lap : Nat
  pos : Nat
  wheel : Window V r

structure Receipt (V : Type v) (r : Nat) where
  hit : Bool
  cursor : Cursor V r

def Receipt.view (x : Receipt V r) : Bool × Nat × Nat :=
  (x.hit, x.cursor.lap, x.cursor.pos)

def wheelRead [Zero V] [Add V] [HMul C V V]
    (s : Cursor V r) (g : Guard C V r) : V :=
  g.read.eval (fun i => s.wheel.read i.val)

def truthRead [Zero V] [Add V] [HMul C V V]
    (obs : Nat → V) (lap : Nat) (g : Guard C V r) : V :=
  g.read.eval (fun i => obs (lap+i.val))

theorem reads_exact [Zero V] [Add V] [HMul C V V] (s : Cursor V r)
    (obs : Nat → V) (ok : s.wheel.Matches obs s.lap) :
    (wheelRead s : Guard C V r → V) = truthRead obs s.lap := by
  funext g
  exact congrArg (fun p => g.read.eval p) (funext (fun i => ok i.val i.isLt))

/-- lapCap is the trace length (positions are zero-based). With whole
    complete laps remaining, tailCap is the exclusive paid position in
    the final lap. There is no advance after a guard hit or partial cut. -/
def interpret [Zero V] [Add V] [HMul C V V] (c : Nat → C)
    (gs : List (Guard C V r)) (lapCap tailCap : Nat) : Nat → Cursor V r → Receipt V r
  | 0, s =>
    match firstPos (wheelRead s) s.pos tailCap gs with
    | some p => ⟨true, {s with pos := p}⟩
    | none => ⟨false, {s with pos := tailCap}⟩
  | whole+1, s =>
    match firstPos (wheelRead s) s.pos lapCap gs with
    | some p => ⟨true, {s with pos := p}⟩
    | none => interpret c gs lapCap tailCap whole ⟨s.lap+1,0,advance c s.wheel⟩

def specification [Zero V] [Add V] [HMul C V V] (obs : Nat → V)
    (gs : List (Guard C V r)) (lapCap tailCap : Nat) : Nat → Nat → Nat → Bool × Nat × Nat
  | 0, k, whereAt =>
    match firstPos (truthRead obs k) whereAt tailCap gs with
    | some p => (true,k,p)
    | none => (false,k,tailCap)
  | whole+1, k, whereAt =>
    match firstPos (truthRead obs k) whereAt lapCap gs with
    | some p => (true,k,p)
    | none => specification obs gs lapCap tailCap whole (k+1) 0

/-- The tested guard values are exact from any starting position, and
    the returned wheel is already suitable for the next funded grant. -/
theorem exact_budget_trace_and_resume [Zero V] [Add V] [HMul C V V]
    {c : Nat → C} {obs : Nat → V} (gs : List (Guard C V r)) (lapCap tailCap : Nat)
    (law : ∀ k, obs (k+(r+1)) = SodsObservationWindow.sum (fun i => c i * obs (k+i)) (r+1))
    (whole : Nat) (s : Cursor V r) (atWheel : s.wheel.Matches obs s.lap) :
    let out := interpret c gs lapCap tailCap whole s
    out.view = specification obs gs lapCap tailCap whole s.lap s.pos ∧
    out.cursor.wheel.Matches obs out.cursor.lap := by
  induction whole generalizing s with
  | zero =>
    simp only [interpret,specification,reads_exact s obs atWheel]
    split <;> exact ⟨rfl,atWheel⟩
  | succ whole ih =>
    simp only [interpret,specification,reads_exact s obs atWheel]
    split
    · exact ⟨rfl,atWheel⟩
    · exact ih ⟨s.lap+1,0,advance c s.wheel⟩ (advance_matches law atWheel)

private abbrev W := BitVec 1
private def rotation (s : W × W × W) : W × W × W := (s.2.1,s.2.2,s.1)
private def delta (s : W × W × W) : W × W × W :=
  let t := rotation s
  (t.1-s.1, t.2.1-s.2.1, t.2.2-s.2.2)

private def trajectory : Nat → W × W × W
  | 0 => (1,1,0)
  | k+1 => rotation (trajectory k)

private def seedObs (k : Nat) : W := (trajectory k).1
private def coefficients (i : Nat) : W := if i=0 then 1 else 0
private def guarding : List (Guard W W 2) :=
  [⟨0,.shift ⟨0,by decide⟩,fun x => x != 1⟩,
   ⟨1,.shift ⟨1,by decide⟩,fun x => x != 1⟩,
   ⟨2,.sparse [(⟨2,by decide⟩,1)],fun x => x != 0⟩]
private def starting : Cursor W 2 := ⟨0,0,Window.seed 2 seedObs⟩

private theorem periodThree (k : Nat) : trajectory (k+3) = trajectory k := by
  rw [show k+3 = (k+1)+1+1 by omega]
  simp only [trajectory]
  rcases trajectory k with ⟨a,b,c⟩
  rfl

theorem rotation_wheel_is_a_recurrence (k : Nat) :
    seedObs (k+3) = SodsObservationWindow.sum (fun i => coefficients i * seedObs (k+i)) 3 := by
  unfold seedObs
  rw [periodThree]
  simp [SodsObservationWindow.sum,coefficients]

-- h D^(n*w) at (0,1,0) is nonzero at n=3,w=1. Three phase-shifts
-- of a minimal order-three observation now use the same three slots.
-- The first grant funds lap 1, position 0, but not position 1.
-- The next grant reuses the wheel and detects the first changed edge.
example :
    (delta (delta (delta (0,1,0)))).1 ≠ 0 ∧
    (interpret coefficients guarding 3 1 1 starting).view = (false,1,1) ∧
    (interpret coefficients guarding 3 1 1 starting).cursor.wheel.head.val = 1 ∧
    (interpret coefficients guarding 3 2 0 (interpret coefficients guarding 3 1 1 starting).cursor).view =
      (true,1,1) ∧
    (interpret coefficients guarding 3 0 2 starting).view = (true,1,1) := by
  decide

#print axioms SharedObservationWheel.firstPos_is_earliest
#print axioms SharedObservationWheel.exact_budget_trace_and_resume
end SharedObservationWheel



/-! ## Ordered events from one matching value

The entries below share one predicate and lie in a full-lap budget.
A table storing the chosen prefix maximum by shift implements predecessor.
-/
namespace ShiftEventIndex

structure Entry where
  shift : Nat
  pos : Nat
deriving DecidableEq, Repr

structure Event where
  lap : Nat
  pos : Nat
deriving DecidableEq, Repr

def Event.noLater (x y : Event) : Prop :=
  x.lap < y.lap ∨ x.lap = y.lap ∧ x.pos ≤ y.pos

def Event.earlier (x y : Event) : Prop :=
  x.lap < y.lap ∨ x.lap = y.lap ∧ x.pos < y.pos

private instance (x y : Event) : Decidable (x.noLater y) := by
  unfold Event.noLater; infer_instance

private instance (x y : Event) : Decidable (x.earlier y) := by
  unfold Event.earlier; infer_instance

def eventAt (t : Nat) (g : Entry) : Event := ⟨t-g.shift,g.pos⟩

def prefer (a b : Entry) : Prop :=
  b.shift < a.shift ∨ a.shift = b.shift ∧ a.pos ≤ b.pos

private instance (a b : Entry) : Decidable (prefer a b) := by
  unfold prefer
  infer_instance

private theorem prefer_refl (a : Entry) : prefer a a := by
  unfold prefer; omega

private theorem prefer_trans {a b c : Entry} (ab : prefer a b) (bc : prefer b c) : prefer a c := by
  unfold prefer at *; omega

private theorem reverse_preference {a b : Entry} (skip : ¬ prefer a b) : prefer b a := by
  unfold prefer at *; omega

theorem preference_is_exactly_earlier (t : Nat) (a b : Entry)
    (aa : a.shift ≤ t) (bb : b.shift ≤ t) :
    prefer a b ↔ (eventAt t a).noLater (eventAt t b) := by
  simp only [prefer,Event.noLater,eventAt]
  omega

/-- Reference lookup used to specify a precomputed predecessor table.
    This definition enumerates the list; only the table lookup is O(1). -/
def predecessor (t : Nat) : List Entry → Option Entry
  | [] => none
  | g :: rest =>
    if g.shift ≤ t then
      match predecessor t rest with
      | none => some g
      | some other => if prefer g other then some g else some other
    else predecessor t rest

def Valid (t : Nat) (gs : List Entry) : Option Entry → Prop
  | none => ∀ g, g ∈ gs → t < g.shift
  | some choice => choice ∈ gs ∧ choice.shift ≤ t ∧
      ∀ g, g ∈ gs → g.shift ≤ t → prefer choice g

theorem predecessor_valid (t : Nat) (gs : List Entry) :
    Valid t gs (predecessor t gs) := by
  induction gs with
  | nil => simp [predecessor,Valid]
  | cons g gs ih =>
    by_cases pay : g.shift ≤ t
    · simp only [predecessor,if_pos pay]
      cases found : predecessor t gs with
      | none =>
        rw [found] at ih
        refine ⟨List.mem_cons_self ..,pay,?_⟩
        intro a belongs allowed
        rcases List.mem_cons.mp belongs with here | later
        · subst a; exact prefer_refl _
        · have tooFar := ih a later; omega
      | some other =>
        rw [found] at ih
        obtain ⟨member,ok,win⟩ := ih
        by_cases ordered : prefer g other
        · simp only [if_pos ordered,Valid]
          refine ⟨List.mem_cons_self ..,pay,?_⟩
          intro a belongs allowed
          rcases List.mem_cons.mp belongs with here | later
          · subst a; exact prefer_refl _
          · exact prefer_trans ordered (win a later allowed)
        · simp only [if_neg ordered,Valid]
          refine ⟨List.mem_cons_of_mem _ member,ok,?_⟩
          intro a belongs allowed
          rcases List.mem_cons.mp belongs with here | later
          · subst a; exact reverse_preference ordered
          · exact win a later allowed
    · simp only [predecessor,if_neg pay]
      cases found : predecessor t gs with
      | none =>
        rw [found] at ih
        intro a belongs
        rcases List.mem_cons.mp belongs with here | later
        · subst a; omega
        · exact ih a later
      | some other =>
        rw [found] at ih
        obtain ⟨member,ok,win⟩ := ih
        refine ⟨List.mem_cons_of_mem _ member,ok,?_⟩
        intro a belongs allowed
        rcases List.mem_cons.mp belongs with here | later
        · subst a; omega
        · exact win a later allowed

/-- Flattening a predicate class into buckets takes one min-pos update
    per original guard. A stream advances eligibility by ONE bucket;
    it does not scan the original guard list again. -/
def BucketCorrect (gs : List Entry) (t : Nat) : Option Entry → Prop
  | none => ∀ g, g ∈ gs → g.shift ≠ t
  | some next => next ∈ gs ∧ next.shift = t ∧
    ∀ g, g ∈ gs → g.shift = t → next.pos ≤ g.pos

def sweepUpdate (prev newBucket : Option Entry) : Option Entry :=
  match newBucket with
  | some g => some g
  | none => prev

theorem advance_one_bucket (gs : List Entry) (t : Nat) (previous newBucket : Option Entry)
    (prevValid : Valid t gs previous) (bucketValid : BucketCorrect gs (t+1) newBucket) :
    Valid (t+1) gs (sweepUpdate previous newBucket) := by
  cases newBucket with
  | some picked =>
    obtain ⟨seen,offset,minPos⟩ := bucketValid
    refine ⟨seen,by omega,fun g gIn eligible => ?_⟩
    by_cases same : g.shift=t+1
    · exact Or.inr ⟨offset.trans same.symm, minPos g gIn same⟩
    · exact Or.inl (by omega)
  | none =>
    cases previous with
    | none =>
      intro g gIn
      have later := prevValid g gIn
      have notThis := bucketValid g gIn
      omega
    | some picked =>
      obtain ⟨seen,whenValid,wins⟩ := prevValid
      refine ⟨seen,by omega,fun g gIn eligible => ?_⟩
      have notThis := bucketValid g gIn
      exact wins g gIn (by omega)

/-- For one matching value and a uniform full-lap budget, clipping the
    selected predecessor cannot discard a funded alternative: it wins
    even before the upper budget cut. -/
theorem one_candidate_covers_each_matching_value
    (t B : Nat) (gs : List Entry) (someGuard : Entry)
    (seen : someGuard ∈ gs) (lower : someGuard.shift ≤ t)
    (upper : (eventAt t someGuard).lap < B) :
    ∃ choice, predecessor t gs = some choice ∧ choice ∈ gs ∧ choice.shift ≤ t ∧
      (eventAt t choice).lap < B ∧ (eventAt t choice).noLater (eventAt t someGuard) := by
  have cost := predecessor_valid t gs
  cases found : predecessor t gs with
  | none =>
    rw [found] at cost
    have impossible := cost someGuard seen
    omega
  | some choice =>
    rw [found] at cost
    obtain ⟨seen',lo,law⟩ := cost
    have earlier := (preference_is_exactly_earlier t choice someGuard lo lower).mp (law someGuard seen lower)
    have funded : (eventAt t choice).lap < B := by
      unfold Event.noLater at earlier
      omega
    exact ⟨choice,rfl,seen',lo,funded,earlier⟩

/-- Stop only when the next possible observation index is STRICTLY past
    best.lap + maxShift; equality can give the same lap and an earlier pos. -/
theorem later_observations_cannot_win (next maxShift t : Nat) (best : Event)
    (g : Entry) (further : next ≤ t) (maximal : g.shift ≤ maxShift)
    (safe : best.lap + maxShift < next) :
    best.lap < (eventAt t g).lap := by
  change best.lap < t-g.shift
  omega

-- A tie can create an earlier in-lap result even at the cutoff index.
example : (eventAt 2 ⟨2,1⟩).earlier (eventAt 0 ⟨0,8⟩) ∧
    (eventAt 2 ⟨2,1⟩).lap = 0 ∧ 2 = (eventAt 0 ⟨0,8⟩).lap + 2 := by
  decide

-- A lower partial-lap cut invalidates an earlier key while a later key
-- is still funded. This is why a uniform-budget lookup cannot implement
-- a lower lexicographic mask by itself.
example :
    predecessor 1 [⟨1,0⟩,⟨0,1⟩] = some ⟨1,0⟩ ∧
    (eventAt 1 ⟨1,0⟩).earlier ⟨0,1⟩ ∧
    (⟨0,1⟩ : Event).noLater (eventAt 1 ⟨0,1⟩) := by
  decide

#print axioms ShiftEventIndex.preference_is_exactly_earlier
#print axioms ShiftEventIndex.advance_one_bucket
#print axioms ShiftEventIndex.one_candidate_covers_each_matching_value
#print axioms ShiftEventIndex.later_observations_cannot_win
end ShiftEventIndex



/-! # Earliest shifted guard of one congruence class. -/
namespace CyclicGuardPredecessor

structure Entry where
  shift : Nat
  pos : Nat
deriving DecidableEq, Repr

structure Event where
  lap : Nat
  pos : Nat
deriving DecidableEq, Repr

def Event.noLater (x y : Event) : Prop :=
  x.lap < y.lap ∨ x.lap = y.lap ∧ x.pos ≤ y.pos

def delay (a m e : Nat) : Nat := (a + m - e % m) % m

private theorem delay_before {a m e : Nat} (within : a < m) (left : e % m ≤ a) :
    delay a m e = a - e % m := by
  unfold delay
  rw [show a + m - e % m = a - e % m + m by omega,
    Nat.add_mod_right, Nat.mod_eq_of_lt (by omega : a - e % m < m)]

private theorem delay_wrap {a m e : Nat} (mPos : 0 < m) (right : a < e % m) :
    delay a m e = a + m - e % m := by
  have rbound := Nat.mod_lt e mPos
  unfold delay
  exact Nat.mod_eq_of_lt (by omega)

theorem event_iff_delay_mod {a m e k : Nat} (mPos : 0 < m) (within : a < m) :
    (k+e) % m = a ↔ k % m = delay a m e := by
  have qbound := Nat.mod_lt k mPos
  have rbound := Nat.mod_lt e mPos
  rw [Nat.add_mod]
  by_cases left : e % m ≤ a
  · rw [delay_before within left]
    by_cases small : k % m + e % m < m
    · rw [Nat.mod_eq_of_lt small]; omega
    · rw [Nat.mod_eq_sub_mod (by omega : m ≤ k % m + e % m),
        Nat.mod_eq_of_lt (by omega : k % m + e % m - m < m)]
      omega
  · rw [delay_wrap mPos (by omega)]
    by_cases small : k % m + e % m < m
    · rw [Nat.mod_eq_of_lt small]; omega
    · rw [Nat.mod_eq_sub_mod (by omega : m ≤ k % m + e % m),
        Nat.mod_eq_of_lt (by omega : k % m + e % m - m < m)]
      omega

theorem delay_is_earliest {a m e : Nat} (mPos : 0 < m) (within : a < m) :
    (delay a m e + e) % m = a ∧
      ∀ k, (k+e) % m = a → delay a m e ≤ k := by
  constructor
  · exact (event_iff_delay_mod mPos within).mpr (Nat.mod_eq_of_lt (Nat.mod_lt _ mPos))
  · intro k hit
    exact ((event_iff_delay_mod mPos within).mp hit) ▸ Nat.mod_le k m

theorem rebase_root_at_full_lap {a m origin relative : Nat}
    (mPos : 0 < m) (within : a < m) :
    (origin+relative) % m = a ↔ relative % m = delay a m origin := by
  rw [Nat.add_comm]
  exact event_iff_delay_mod mPos within

theorem translate_all_shifts {a m base e : Nat} (mPos : 0 < m) (within : a < m)
    (le : base ≤ e) : delay a m e = delay (delay a m base) m (e-base) := by
  have smaller : delay a m base < m := Nat.mod_lt _ mPos
  have eq : ∀ k, (k+e) % m = a ↔ (k+(e-base)) % m = delay a m base := by
    intro k
    rw [show k+e = k+(e-base)+base by omega]
    exact event_iff_delay_mod mPos within
  have orig := delay_is_earliest (e := e) mPos within
  have relative := delay_is_earliest (e := e-base) mPos smaller
  exact Nat.le_antisymm (orig.2 _ ((eq _).mpr relative.1)) (relative.2 _ ((eq _).mp orig.1))

def stripCommonShift (base : Nat) (g : Entry) : Entry :=
  ⟨g.shift-base,g.pos⟩

theorem shifted_residue_zero_always_available {base : Nat} {gs : List Entry}
    (minPresent : ∃ g ∈ gs, g.shift = base) (a m : Nat) :
    ∃ g ∈ gs.map (stripCommonShift base), g.shift % m = 0 ∧ g.shift % m ≤ delay a m base := by
  obtain ⟨g,gIn,eq⟩ := minPresent
  refine ⟨stripCommonShift base g,List.mem_map.mpr ⟨g,gIn,rfl⟩,?_⟩
  simp [stripCommonShift,eq]

def rootEvent (a m : Nat) (g : Entry) : Event :=
  ⟨delay a m g.shift,g.pos⟩

/-- A predecessor is maximal at or below the root residue. If that set
    is empty, the largest occupied residue supplies the wrapped answer. -/
structure Predecessor (a m : Nat) (gs : List Entry) (choice : Entry) : Prop where
  belongs : choice ∈ gs
  preferUnwrapped : ∀ g ∈ gs, g.shift % m ≤ a → choice.shift % m ≤ a
  largestOnSide : ∀ g ∈ gs, (g.shift % m ≤ a ↔ choice.shift % m ≤ a) →
    g.shift % m ≤ choice.shift % m
  earliestTie : ∀ g ∈ gs, g.shift % m = choice.shift % m → choice.pos ≤ g.pos

theorem predecessor_from_max_below {a m : Nat} {gs : List Entry} {choice : Entry}
    (belongs : choice ∈ gs) (below : choice.shift % m ≤ a)
    (maxBelow : ∀ g ∈ gs, g.shift % m ≤ a → g.shift % m ≤ choice.shift % m)
    (tie : ∀ g ∈ gs, g.shift % m = choice.shift % m → choice.pos ≤ g.pos) :
    Predecessor a m gs choice :=
  ⟨belongs,fun _ _ _ => below,fun g gIn same => maxBelow g gIn (same.mpr below),tie⟩

theorem predecessor_from_wrapped_max {a m : Nat} {gs : List Entry} {choice : Entry}
    (belongs : choice ∈ gs) (emptyBelow : ∀ g ∈ gs, a < g.shift % m)
    (globalMax : ∀ g ∈ gs, g.shift % m ≤ choice.shift % m)
    (tie : ∀ g ∈ gs, g.shift % m = choice.shift % m → choice.pos ≤ g.pos) :
    Predecessor a m gs choice :=
  ⟨belongs,fun g gIn bad => False.elim (Nat.not_le_of_lt (emptyBelow g gIn) bad),
    fun g gIn _ => globalMax g gIn,tie⟩

private theorem predecessor_orders_delays {a m : Nat} {gs : List Entry} {choice : Entry}
    (mPos : 0 < m) (within : a < m)
    (ok : Predecessor a m gs choice) {g : Entry} (gIn : g ∈ gs) :
    delay a m choice.shift ≤ delay a m g.shift ∧
    (delay a m choice.shift = delay a m g.shift → g.shift % m = choice.shift % m) := by
  have gBound := Nat.mod_lt g.shift mPos
  have cBound := Nat.mod_lt choice.shift mPos
  by_cases cLeft : choice.shift % m ≤ a
  · rw [delay_before within cLeft]
    by_cases gLeft : g.shift % m ≤ a
    · rw [delay_before within gLeft]
      have largest := ok.largestOnSide g gIn ⟨fun _ => cLeft,fun _ => gLeft⟩
      omega
    · rw [delay_wrap mPos (by omega)]
      omega
  · have gRight : ¬ g.shift % m ≤ a := fun faulty => cLeft (ok.preferUnwrapped g gIn faulty)
    rw [delay_wrap mPos (by omega),delay_wrap mPos (by omega : a < g.shift % m)]
    have largest := ok.largestOnSide g gIn ⟨fun yes => (gRight yes).elim,fun yes => (cLeft yes).elim⟩
    omega

theorem predecessor_finds_first_event {a m : Nat} {gs : List Entry} {choice : Entry}
    (mPos : 0 < m) (within : a < m) (ok : Predecessor a m gs choice) :
    ((rootEvent a m choice).lap + choice.shift) % m = a ∧
    ∀ g ∈ gs, ∀ k, (k + g.shift) % m = a →
      (rootEvent a m choice).noLater ⟨k,g.pos⟩ := by
  refine ⟨(delay_is_earliest mPos within).1,?_⟩
  intro g gIn k hits
  have minChoice := predecessor_orders_delays mPos within ok gIn
  have minGuard : delay a m g.shift ≤ k := (delay_is_earliest mPos within).2 k hits
  change delay a m choice.shift < k ∨ delay a m choice.shift = k ∧ choice.pos ≤ g.pos
  by_cases strictly : delay a m choice.shift < k
  · exact Or.inl strictly
  · have tied : delay a m choice.shift = delay a m g.shift := by omega
    exact Or.inr ⟨by omega,ok.earliestTie g gIn (minChoice.2 tied)⟩

theorem clip_after_predecessor {a m b : Nat} {gs : List Entry} {choice : Entry}
    (mPos : 0 < m) (within : a < m) (ok : Predecessor a m gs choice) :
    (rootEvent a m choice).lap < b ↔ ∃ g ∈ gs, ∃ k, k < b ∧ (k + g.shift) % m = a := by
  have min := predecessor_finds_first_event mPos within ok
  refine ⟨fun paid => ⟨choice,ok.belongs,(rootEvent a m choice).lap,paid,min.1⟩,?_⟩
  intro found
  obtain ⟨g,gIn,k,kb,hit⟩ := found
  have order := min.2 g gIn k hit
  change (rootEvent a m choice).lap < k ∨
    (rootEvent a m choice).lap = k ∧ choice.pos ≤ g.pos at order
  omega

/-- If all shifts are less than this modulus, the raw shift table is
    already the residue table; no construction at this width is needed. -/
theorem reuse_raw_offset_when_large (m e max : Nat) (bounded : e ≤ max) (larger : max < m) :
    e % m = e := Nat.mod_eq_of_lt (by omega)

theorem residue_fold_iff {e m r : Nat} (mPos : 0 < m) (rBound : r < m) :
    e % m = r ↔ e % (2*m) = r ∨ e % (2*m) = r+m := by
  have qBound := Nat.mod_lt e (by omega : 0 < 2*m)
  have nested : (e % (2*m)) % m = e % m := by
    rw [Nat.mul_comm 2 m, Nat.mod_mul_right_mod]
  rw [← nested]
  by_cases below : e % (2*m) < m
  · rw [Nat.mod_eq_of_lt below]; omega
  · rw [Nat.mod_eq_sub_mod (by omega : m ≤ e % (2*m)),
      Nat.mod_eq_of_lt (by omega : e % (2*m) - m < m)]
    omega

def slotSpec (gs : List Entry) (m residue : Nat) : Option Nat → Prop
  | none => ∀ g ∈ gs, g.shift % m ≠ residue
  | some pos => (∃ g ∈ gs, g.shift % m = residue ∧ g.pos = pos) ∧
      ∀ g ∈ gs, g.shift % m = residue → pos ≤ g.pos

def minOccupied : Option Nat → Option Nat → Option Nat
  | none, b => b
  | a, none => a
  | some a, some b => some (min a b)

theorem fold_slots {gs : List Entry} {m r : Nat} (mPos : 0 < m) (rBound : r < m)
    (left right : Option Nat) (l : slotSpec gs (2*m) r left) (h : slotSpec gs (2*m) (r+m) right) :
    slotSpec gs m r (minOccupied left right) := by
  cases left with
  | none =>
    cases right with
    | none =>
      intro g mem matchR
      rcases (residue_fold_iff mPos rBound).mp matchR with isL | isR
      · exact l g mem isL
      · exact h g mem isR
    | some b =>
      obtain ⟨⟨g,mem,hr,hp⟩,low⟩ := h
      refine ⟨⟨g,mem,(residue_fold_iff mPos rBound).mpr (Or.inr hr),hp⟩,?_⟩
      intro g mem matchR
      rcases (residue_fold_iff mPos rBound).mp matchR with isL | isR
      · exact (l g mem isL).elim
      · exact low g mem isR
  | some a =>
    cases right with
    | none =>
      obtain ⟨⟨g,mem,hr,hp⟩,low⟩ := l
      refine ⟨⟨g,mem,(residue_fold_iff mPos rBound).mpr (Or.inl hr),hp⟩,?_⟩
      intro g mem matchR
      rcases (residue_fold_iff mPos rBound).mp matchR with isL | isR
      · exact low g mem isL
      · exact (h g mem isR).elim
    | some b =>
      change ((∃ g ∈ gs, g.shift % m = r ∧ g.pos = min a b) ∧
        ∀ g ∈ gs, g.shift % m = r → min a b ≤ g.pos)
      obtain ⟨leftEx,leftLow⟩ := l
      obtain ⟨rightEx,rightLow⟩ := h
      constructor
      · by_cases first : a ≤ b
        · obtain ⟨g,mem,hr,hp⟩ := leftEx
          exact ⟨g,mem,(residue_fold_iff mPos rBound).mpr (Or.inl hr),hp.trans (Nat.min_eq_left first).symm⟩
        · obtain ⟨g,mem,hr,hp⟩ := rightEx
          exact ⟨g,mem,(residue_fold_iff mPos rBound).mpr (Or.inr hr),
            hp.trans (Nat.min_eq_right (by omega : b ≤ a)).symm⟩
      · intro g mem matchR
        rcases (residue_fold_iff mPos rBound).mp matchR with isL | isR
        · exact Nat.le_trans (Nat.min_le_left a b) (leftLow g mem isL)
        · exact Nat.le_trans (Nat.min_le_right a b) (rightLow g mem isR)

/-- Two reads and one optional minimum per residue. -/
def foldTable (m : Nat) (p : Vector (Option Nat) (2*m)) : Vector (Option Nat) m :=
  Vector.ofFn (fun r => minOccupied (p[r.val]'(by have := r.isLt; omega))
    (p[r.val+m]'(by have := r.isLt; omega)))

theorem fold_table_sound {gs : List Entry} {m : Nat} (mPos : 0 < m)
    (p : Vector (Option Nat) (2*m))
    (every : ∀ i (hi : i < 2*m), slotSpec gs (2*m) i (p[i]'hi)) :
    ∀ r (hr : r < m), slotSpec gs m r ((foldTable m p)[r]'hr) := by
  intro r hr
  simp only [foldTable,Vector.getElem_ofFn]
  exact fold_slots mPos hr _ _ (every r (by omega)) (every (r+m) (by omega))

def tableSlots : Nat → Nat
  | 0 => 1
  | k+1 => tableSlots k + 2 ^ (k+1)

theorem geometric_table_count (k : Nat) : tableSlots k + 1 = 2 ^ (k+1) := by
  induction k with
  | zero => decide
  | succ k ih =>
    unfold tableSlots
    rw [Nat.pow_succ 2 (k+1)]
    omega

/-- A dyadic top size rounded up from E+1 needs fewer than 4(E+1)
    cells across all dyadic levels. Guard insertion remains separate. -/
theorem dense_tables_linear_in_max_shift {k e : Nat}
    (rounded : 2 ^ k < 2*(e+1)) : tableSlots k < 4*(e+1) := by
  have total := geometric_table_count k
  rw [Nat.pow_succ] at total
  omega

-- Wrapped predecessor; same-residue ties use the in-lap position.
example : rootEvent 0 8 ⟨15,1⟩ = ⟨1,1⟩ ∧ rootEvent 0 8 ⟨2,4⟩ = ⟨6,4⟩ ∧
    rootEvent 2 8 ⟨10,7⟩ = ⟨0,7⟩ ∧ rootEvent 2 8 ⟨2,2⟩ = ⟨0,2⟩ := by decide

-- An earlier partially paid lap cannot be treated as a full lap.
example : rootEvent 1 2 ⟨1,0⟩ = ⟨0,0⟩ ∧ rootEvent 1 2 ⟨0,1⟩ = ⟨1,1⟩ := by
  decide

#print axioms CyclicGuardPredecessor.delay_is_earliest
#print axioms CyclicGuardPredecessor.translate_all_shifts
#print axioms CyclicGuardPredecessor.shifted_residue_zero_always_available
#print axioms CyclicGuardPredecessor.predecessor_finds_first_event
#print axioms CyclicGuardPredecessor.clip_after_predecessor
#print axioms CyclicGuardPredecessor.fold_table_sound
#print axioms CyclicGuardPredecessor.dense_tables_linear_in_max_shift
end CyclicGuardPredecessor
