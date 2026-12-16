import Std.Tactic

/-! A second structurally cheap family: relational image of set bits under
OR. It includes discarding, moving, fanout and OR merges. It does not
introduce true constants, negate bits, or allow cancellation at a merge. -/
namespace Sods.BitImage

abbrev Graph (w : Nat) := Vector (List (Fin w)) w
abbrev Bits (w : Nat) := Vector Bool w
abbrev Matrix (w : Nat) := Vector (Vector Bool w) w
abbrev Life (w : Nat) := Vector (Option Nat) w

variable {w : Nat}

def edge (m : Matrix w) (i j : Fin w) : Bool := (m.get i).get j
def packed (f : Fin w → Fin w → Bool) : Matrix w :=
  Vector.ofFn fun i => Vector.ofFn (f i)

@[simp] theorem edge_packed (f : Fin w → Fin w → Bool) (i j : Fin w) :
    edge (packed f) i j = f i j := by simp [edge,packed,Vector.get]

def materialize (graph : Graph w) : Matrix w :=
  packed fun i j => (graph.get i).contains j

def apply (m : Matrix w) (x : Bits w) : Bits w :=
  Vector.ofFn fun j => (List.finRange w).any fun i => x.get i && edge m i j

def after (later earlier : Matrix w) : Matrix w :=
  packed fun i j => (List.finRange w).any fun k => edge earlier i k && edge later k j

theorem apply_bit (m : Matrix w) (x : Bits w) (j : Fin w) :
    (apply m x).get j = true ↔ ∃ i, x.get i = true ∧ edge m i j = true := by
  simp [apply,Vector.get,List.mem_finRange]

theorem apply_after (later earlier : Matrix w) (x : Bits w) :
    apply (after later earlier) x = apply later (apply earlier x) := by
  apply Vector.ext
  intro j hj
  have equal : (apply (after later earlier) x).get ⟨j,hj⟩ = true ↔
      (apply later (apply earlier x)).get ⟨j,hj⟩ = true := by
    simp only [apply_bit,after,edge_packed,List.any_eq_true,List.mem_finRange, true_and,Bool.and_eq_true]
    constructor
    · rintro ⟨i,active,k,e₁,e₂⟩
      exact ⟨k,⟨i,active,e₁⟩,e₂⟩
    · rintro ⟨k,⟨i,active,e₁⟩,e₂⟩
      exact ⟨i,active,k,e₁,e₂⟩
  exact Bool.eq_iff_iff.mpr equal

def iter {X : Type} (f : X → X) : Nat → X → X
  | 0,x => x
  | n+1,x => f (iter f n x)

theorem iter_add {X : Type} (f : X → X) (a b : Nat) (x : X) :
    iter f (a+b) x = iter f b (iter f a x) := by
  induction b with
  | zero => rfl
  | succ b ih => rw [Nat.add_succ,iter,ih,iter]

private theorem iter_blocks {X : Type} (f : X → X) (width count : Nat) (x : X) :
    iter (iter f width) count x = iter f (count*width) x := by
  induction count with
  | zero => simp [iter]
  | succ n ih => rw [iter,ih,Nat.succ_mul,iter_add]

/-- Standard indexed materialization: the list contains actual Boolean
matrices, not closures that call the prior function twice on reuse. -/
def doubling : Matrix w → Nat → List (Matrix w)
  | _,0 => []
  | m,b+1 => m :: doubling (after m m) b

def useTable : List (Matrix w) → Nat → Bits w → Option (Bits w)
  | _,0,x => some x
  | [],_+1,_ => none
  | m::rest,n+1,x =>
    useTable rest ((n+1)/2) (if (n+1)%2 = 0 then x else apply m x)

theorem useTable_admits (table : List (Matrix w)) (k : Nat) (x : Bits w) :
    (useTable table k x).isSome ↔ k < 2^table.length := by
  induction table generalizing k x with
  | nil => cases k <;> simp [useTable]
  | cons m rest ih =>
    cases k with
    | zero => simp [useTable,Nat.two_pow_pos]
    | succ k =>
      rw [useTable,ih,List.length_cons,Nat.pow_succ]
      omega

theorem doubling_exact (m : Matrix w) (b k : Nat) (x : Bits w) (inside : k < 2^b) :
    useTable (doubling m b) k x = some (iter (apply m) k x) := by
  induction b generalizing m k x with
  | zero =>
    have h : k = 0 := by simp at inside; omega
    simp [h,useTable,iter]
  | succ b ih =>
    cases k with
    | zero => rfl
    | succ n =>
      have smaller : (n+1)/2 < 2^b := by rw [Nat.pow_succ] at inside; omega
      have pair : apply (after m m) = iter (apply m) 2 := funext (fun s => apply_after m m s)
      rw [doubling,useTable,ih _ _ _ smaller,pair,iter_blocks]
      by_cases h : (n+1)%2 = 0
      · rw [if_pos h,show (n+1)/2*2 = n+1 by omega]
      · rw [if_neg h,show apply m x = iter (apply m) 1 x by rfl,←iter_add,
            show 1+(n+1)/2*2 = n+1 by omega]

/-- none means infinite, not unknown. Every claimed lifetime is checked
against all immediate successors before it can have this meaning. -/
def longest (life : Life w) : List (Fin w) → Option Nat
  | [] => some 0
  | i::xs =>
    match life.get i,longest life xs with
    | some a,some b => some (max a b)
    | _,_ => none

def checkLife (graph : Graph w) (life : Life w) : Bool :=
  (List.finRange w).all fun i =>
    life.get i == (longest life (graph.get i)).map (·+1)

theorem checked_entry (graph : Graph w) (life : Life w)
    (h : checkLife graph life = true) (i : Fin w) :
    life.get i = (longest life (graph.get i)).map (·+1) := by
  unfold checkLife at h
  exact beq_iff_eq.mp ((List.all_eq_true.mp h) i (List.mem_finRange i))

def alive (k : Nat) : Option Nat → Prop
  | none => True
  | some life => k < life

theorem longest_exact (life : Life w) (xs : List (Fin w)) (k : Nat) :
    alive k (longest life xs) ↔ ∃ i ∈ xs, alive k (life.get i) := by
  induction xs with
  | nil => simp [longest,alive]
  | cons i xs ih =>
    have el : (∃ j ∈ i::xs, alive k (life.get j)) ↔
        alive k (life.get i) ∨ ∃ j ∈ xs, alive k (life.get j) := by
      constructor
      · rintro ⟨j,mem,ok⟩
        rcases List.mem_cons.mp mem with rfl | m
        · exact Or.inl ok
        · exact Or.inr ⟨j,m,ok⟩
      · rintro (head | ⟨j,mem,ok⟩)
        · exact ⟨i,List.mem_cons_self,head⟩
        · exact ⟨j,List.mem_cons_of_mem i mem,ok⟩
    rw [el,← ih]
    cases h : life.get i <;> cases t : longest life xs <;>
      simp [longest,h,t,alive] <;> omega

private theorem alive_succ (k : Nat) (n : Option Nat) :
    alive (k+1) (n.map (·+1)) ↔ alive k n := by
  cases n <;> simp [alive]

def follows (graph : Graph w) : Nat → Fin w → Prop
  | 0,_ => True
  | k+1,i => ∃ j ∈ graph.get i, follows graph k j

/-- Every output of a checked life table is exact. Thus a missing finite
death certificate cannot be replaced by a guessed infinite value. -/
theorem life_exact (graph : Graph w) (life : Life w)
    (checked : checkLife graph life = true) (k : Nat) (i : Fin w) :
    follows graph k i ↔ alive k (life.get i) := by
  induction k generalizing i with
  | zero =>
    rw [checked_entry graph life checked i]
    cases h : longest life (graph.get i) <;> simp [follows,alive]
  | succ k ih =>
    rw [checked_entry graph life checked i,alive_succ,longest_exact]
    simp [follows,ih]

def hasBit (x : Bits w) : Prop := ∃ i : Fin w, x.get i = true

/-- Fold the active bits only. Its maximum finite lifetime is an exact
first event, not a threshold based on the number of guest steps. -/
def firstZero (life : Life w) (initial : Bits w) : Option Nat :=
  longest life ((List.finRange w).filter fun i => initial.get i)

theorem exists_iter_bit (graph : Graph w) (k : Nat) (x : Bits w) :
    hasBit (iter (apply (materialize graph)) k x) ↔
      ∃ i, x.get i = true ∧ follows graph k i := by
  induction k generalizing x with
  | zero => simp [hasBit,iter,follows]
  | succ k ih =>
    have arranged : iter (apply (materialize graph)) (k+1) x =
        iter (apply (materialize graph)) k (apply (materialize graph) x) := by
      rw [Nat.add_comm k 1,iter_add]
      rfl
    rw [arranged,ih]
    change (∃ j, (apply (materialize graph) x).get j = true ∧ follows graph k j) ↔
      (∃ i, x.get i = true ∧ ∃ j ∈ graph.get i, follows graph k j)
    simp only [apply_bit,materialize,edge_packed,List.contains_iff_mem]
    constructor
    · rintro ⟨j,⟨i,active,toJ⟩,tail⟩
      exact ⟨i,active,j,toJ,tail⟩
    · rintro ⟨i,active,j,toJ,tail⟩
      exact ⟨j,⟨i,active,toJ⟩,tail⟩

theorem firstZero_exact (graph : Graph w) (life : Life w) (checked : checkLife graph life = true)
    (initial : Bits w) (k : Nat) :
    hasBit (iter (apply (materialize graph)) k initial) ↔ alive k (firstZero life initial) := by
  rw [exists_iter_bit]
  unfold firstZero
  rw [longest_exact]
  simp [List.mem_filter,List.mem_finRange,life_exact graph life checked]

theorem finite_at_first (graph : Graph w) (life : Life w)
    (checked : checkLife graph life = true) (initial : Bits w) (t : Nat)
    (finite : firstZero life initial = some t) :
    ¬ hasBit (iter (apply (materialize graph)) t initial) ∧
      ∀ k < t, hasBit (iter (apply (materialize graph)) k initial) := by
  refine ⟨?_,?_⟩
  · intro occupied
    exact (Nat.lt_irrefl t) (by simpa [finite,alive] using (firstZero_exact graph life checked initial t).mp occupied)
  · intro k earlier
    exact (firstZero_exact graph life checked initial k).mpr (by simpa [finite,alive] using earlier)

theorem infinite_never_empty (graph : Graph w) (life : Life w)
    (checked : checkLife graph life = true) (initial : Bits w)
    (none : firstZero life initial = none) (k : Nat) :
    hasBit (iter (apply (materialize graph)) k initial) :=
  (firstZero_exact graph life checked initial k).mpr (by simp [none,alive])

/-- Accepted life plus table are all a new producer needs for this closed
window. Raw limits still control available power bits. No state-specific
test is used to justify an arbitrary cut. -/
structure Checked (graph : Graph w) where
  life : Life w
  lifeOK : checkLife graph life = true
  bits : Nat
  table : List (Matrix w)
  tableOK : table = doubling (materialize graph) bits

def verify (graph : Graph w) (life : Life w) (bits : Nat) (table : List (Matrix w)) :
    Option (Checked graph) :=
  if L : checkLife graph life = true then
    if P : table = doubling (materialize graph) bits then some ⟨life,L,bits,table,P⟩ else none
  else none

/-- Create the proposed life labels without visiting guest time: degree
counts, reverse edges, and a sink queue. Nodes in the surviving directed
subgraph have an infinite continuation. The caller still checks the
result, and time/allocator behavior of Lean itself is not a kernel claim. -/
def discover (graph : Graph w) : Life w := Id.run do
  let mut parents : Vector (List (Fin w)) w := Vector.replicate w []
  let mut outstanding : Vector Nat w := Vector.replicate w 0
  let mut best : Vector Nat w := Vector.replicate w 0
  let mut life : Life w := Vector.replicate w none
  let mut queue : Array (Fin w) := #[]
  for i in List.finRange w do
    let neighbors := graph.get i
    outstanding := outstanding.set i.val neighbors.length i.isLt
    if neighbors.isEmpty then queue := queue.push i
    for j in neighbors do
      parents := parents.set j.val (i :: parents.get j) j.isLt
  for index in [:w] do
    let some i := queue[index]? | break
    let death := best.get i+1
    life := life.set i.val (some death) i.isLt
    for pred in parents.get i do
      best := best.set pred.val (max (best.get pred) death) pred.isLt
      let remains := outstanding.get pred-1
      outstanding := outstanding.set pred.val remains pred.isLt
      if remains = 0 then queue := queue.push pred
  return life

def prepare (graph : Graph w) (bits : Nat) : Option (Checked graph) :=
  verify graph (discover graph) bits (doubling (materialize graph) bits)

def cutRank (death : Option Nat) (fuel : Nat) : Nat :=
  death.elim fuel (Nat.min fuel)

def run {graph : Graph w} (checked : Checked graph) (fuel : Nat) (initial : Bits w) :
    Option (Nat × Bits w) := do
  let rank := cutRank (firstZero checked.life initial) fuel
  let result ← useTable checked.table rank initial
  return (rank,result)

theorem run_exact {graph : Graph w} (checked : Checked graph) (fuel : Nat) (initial : Bits w)
    (available : cutRank (firstZero checked.life initial) fuel < 2^checked.bits) :
    let rank := cutRank (firstZero checked.life initial) fuel
    run checked fuel initial = some (rank,iter (apply (materialize graph)) rank initial) ∧
      (∀ earlier < rank, hasBit (iter (apply (materialize graph)) earlier initial)) ∧
      (¬ hasBit (iter (apply (materialize graph)) rank initial) ↔
        ∃ t ≤ fuel, firstZero checked.life initial = some t) := by
  dsimp only
  let rank := cutRank (firstZero checked.life initial) fuel
  have bound : rank < 2^checked.bits := available
  have out : run checked fuel initial = some (rank,iter (apply (materialize graph)) rank initial) := by
    unfold run
    change (do
      let result ← useTable checked.table rank initial
      pure (rank,result)) = _
    rw [checked.tableOK,doubling_exact _ _ _ _ bound]
    rfl
  refine ⟨out,?_,?_⟩
  · intro visit before
    apply (firstZero_exact graph checked.life checked.lifeOK initial visit).mpr
    cases time : firstZero checked.life initial with
    | none => simp [alive]
    | some t =>
      have leT : rank ≤ t := by
        unfold rank
        rw [time]
        exact Nat.min_le_right _ _
      have early : visit < t := Nat.lt_of_lt_of_le before leT
      simpa [time,alive] using early
  · rw [firstZero_exact graph checked.life checked.lifeOK]
    cases time : firstZero checked.life initial with
    | none => simp [alive]
    | some t =>
      change (¬ min fuel t < t) ↔ ∃ k, k ≤ fuel ∧ some t = some k
      simp only [Option.some.injEq]
      constructor
      · intro seen
        exact ⟨t,by omega,rfl⟩
      · rintro ⟨k,h,rfl⟩
        omega

/-- A two-input obstruction to representing logical right shift on the
ancient low-parity Word-affine phase. Both inputs, 0 and 2, are even;
the two required results are 0 and 1. -/
theorem no_affine_shift_even (w a b : Nat) (wide : 2 ≤ w) :
    ¬ ((a*0+b) % 2^w = 0 ∧ (a*2+b) % 2^w = 1) := by
  rintro ⟨zero,one⟩
  have evenPower : 2 ∣ 2^w := Nat.pow_dvd_pow 2 (by omega : 1 ≤ w)
  have z := congrArg (· % 2) zero
  have u := congrArg (· % 2) one
  dsimp only at z u
  rw [Nat.mod_mod_of_dvd _ evenPower] at z u
  simp at z
  rw [Nat.add_mod,Nat.mul_mod,z] at u
  simp at u

/-- Connect the witness to actual logical right shift of a fixed word,
not to a graph picked to resemble a particular test trace. -/
def shiftGraph (w : Nat) : Graph w :=
  Vector.ofFn fun i => if h : i.val = 0 then [] else [⟨i.val-1,by omega⟩]

def ofWord (x : BitVec w) : Bits w := Vector.ofFn fun i => x.getLsbD i.val

@[simp] theorem ofWord_get (x : BitVec w) (i : Fin w) :
    (ofWord x).get i = x.getLsbD i.val := by simp [ofWord,Vector.get]

theorem shift_edge (i j : Fin w) :
    j ∈ (shiftGraph w).get i ↔ i.val = j.val+1 := by
  by_cases zero : i.val = 0
  · simp [shiftGraph,Vector.get,zero]
  · simp [shiftGraph,Vector.get,zero]
    constructor
    · intro same
      have value := congrArg Fin.val same
      simp only at value
      omega
    · intro same
      apply Fin.ext
      simp only
      omega

theorem shift_once (x : BitVec w) :
    apply (materialize (shiftGraph w)) (ofWord x) = ofWord (x >>> 1) := by
  apply Vector.ext
  intro k hk
  apply Bool.eq_iff_iff.mpr
  change (apply (materialize (shiftGraph w)) (ofWord x)).get ⟨k,hk⟩ = true ↔
    (ofWord (x >>> 1)).get ⟨k,hk⟩ = true
  rw [apply_bit]
  simp only [materialize,edge_packed,List.contains_iff_mem,shift_edge,ofWord_get,BitVec.getLsbD_ushiftRight]
  constructor
  · rintro ⟨i,set,position⟩
    simpa only [position,Nat.add_comm k 1] using set
  · intro set
    by_cases fits : k+1 < w
    · exact ⟨⟨k+1,fits⟩,by simpa only [Nat.add_comm k 1] using set,rfl⟩
    · have clear := BitVec.getLsbD_of_ge x (1+k) (by omega)
      rw [clear] at set
      contradiction

theorem shift_every_cut (x : BitVec w) (n : Nat) :
    iter (apply (materialize (shiftGraph w))) n (ofWord x) = ofWord (x >>> n) := by
  induction n with
  | zero => simp [iter]
  | succ n ih =>
    rw [iter,ih,shift_once]
    apply Vector.ext
    intro k hk
    simp [ofWord,BitVec.getLsbD_ushiftRight,Nat.add_assoc,Nat.add_comm 1]

private def diamond : Graph 4 := Vector.ofFn fun i =>
  match i.val with | 0 => [1,2] | 1 | 2 => [3] | _ => []
private def cycle : Graph 3 := Vector.ofFn fun i =>
  match i.val with | 0 => [1,2] | 1 => [1] | _ => []
private def seed (w : Nat) : Bits w := Vector.ofFn fun i => i.val == 0

/-- Both middle nodes reach bit 3. The merge must keep one bit, not
cancel it, or count two outputs. -/
example : (prepare diamond 4 >>= fun c => run c 2 (seed 4)).map
    (fun (rank,x) => (rank,x.toList)) = some (2,[false,false,false,true]) := by decide +kernel
example : (prepare diamond 2 >>= fun c => run c (2^64-1) (seed 4)).map
    (fun (rank,x) => (rank,x.toList)) = some (3,[false,false,false,false]) := by decide +kernel
example : (prepare cycle 3 >>= fun c => run c 7 (seed 3)).map
    (fun (rank,x) => (rank,x.toList)) = some (7,[false,true,false]) := by decide +kernel

-- A candidate throwing away the merge or the reachable cycle is rejected.
example : checkLife diamond (Vector.replicate 4 (some 1)) = false := by decide
example : checkLife cycle (Vector.replicate 3 none) = false := by decide

end Sods.BitImage

#print axioms Sods.BitImage.apply_after
#print axioms Sods.BitImage.useTable_admits
#print axioms Sods.BitImage.doubling_exact
#print axioms Sods.BitImage.life_exact
#print axioms Sods.BitImage.finite_at_first
#print axioms Sods.BitImage.infinite_never_empty
#print axioms Sods.BitImage.run_exact
#print axioms Sods.BitImage.no_affine_shift_even

#print axioms Sods.BitImage.shift_once
#print axioms Sods.BitImage.shift_every_cut
