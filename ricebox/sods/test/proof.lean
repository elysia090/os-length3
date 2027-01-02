import Execution

/-! An independent check run with Lean 4.37.0. It compares against direct computations with a different representation. -/


/- One permission slot between revocations. A key identifies a whole
   authorized page. A change of authority starts a fresh interval. -/
namespace PageGrant
variable {K : Type} [DecidableEq K]
def fills (old : Option K) : List K → Nat
  | [] => 0
  | k :: ks => (if old = some k then 0 else 1) + fills (some k) ks
/-- A nonempty run of live accesses needs at most one acquisition. -/
theorem run (old : Option K) (k : K) (n : Nat) (ks : List K) :
    fills old (List.replicate (n+1) k ++ ks) =
    (if old = some k then 0 else 1) + fills (some k) ks := by
  induction n generalizing old with
  | zero => simp [fills]
  | succ n ih =>
    rw [List.replicate_succ, List.cons_append, fills, ih]
    simp
/-- A sequence of finite runs can have any order and lengths. -/
theorem by_runs (old : Option K) (segments : List (K × Nat)) :
    fills old (segments.flatMap fun p => List.replicate (p.2+1) p.1) ≤ segments.length := by
  induction segments generalizing old with
  | nil => simp [fills]
  | cons p ps ih =>
    simp only [List.flatMap_cons, List.length_cons, run]
    have := ih (some p.1)
    split <;> omega

/-- A function boundary can split a run at any position. Passing the
    last authority through the cut leaves the number of fills unchanged. -/
def afterKeys (old : Option K) (xs : List K) : Option K :=
  xs.foldl (fun _ k => some k) old

theorem cut (old : Option K) (xs ys : List K) :
    fills old (xs ++ ys) = fills old xs + fills (afterKeys old xs) ys := by
  induction xs generalizing old with
  | nil => simp [afterKeys, fills]
  | cons x xs ih =>
    simp only [List.cons_append, fills, ih, afterKeys, List.foldl_cons, Nat.add_assoc]

/-- Interleaving unrelated streams costs one acquisition per nonempty
    run in each projected stream. A revocation starts another list. -/
theorem streams (groups : List (List (K × Nat))) :
    (groups.map fun gs => fills none (gs.flatMap fun p => List.replicate (p.2+1) p.1)).sum
      ≤ (groups.map List.length).sum := by
  induction groups with
  | nil => simp
  | cons gs rest ih =>
    simp only [List.map_cons, List.sum_cons]
    exact Nat.add_le_add (by_runs none gs) ih

/- K ranges over the pages used during one live interval. The permission
   is part of the key and the slot. Interleavings and cuts are arbitrary. -/
variable {I : Type} [DecidableEq I]

def install (slot : K → I) (bank : I → Option K) (x : K) (i : I) : Option K :=
  if i = slot x then some x else bank i

def probes (slot : K → I) (bank : I → Option K) : List K → Nat
  | [] => 0
  | x :: xs =>
    (if bank (slot x) = some x then 0 else 1) + probes slot (install slot bank x) xs

def compulsory (seen : List K) : List K → Nat
  | [] => 0
  | x :: xs => (if x ∈ seen then 0 else 1) + compulsory (x :: seen) xs

theorem lower (slot : K → I) (xs : List K) (seen : List K) (bank : I → Option K)
    (live : ∀ k, bank (slot k) = some k → k ∈ seen) :
    compulsory seen xs ≤ probes slot bank xs := by
  induction xs generalizing seen bank with
  | nil => simp [compulsory, probes]
  | cons x xs ih =>
    rw [compulsory, probes]
    apply Nat.add_le_add
    · by_cases h : bank (slot x) = some x
      · simp [h, live x h]
      · simp [h]; split <;> omega
    · apply ih
      intro k hk
      by_cases he : slot k = slot x
      · have e : x = k := by simpa [install, he] using hk
        simp [e]
      · exact List.mem_cons_of_mem _ (live k (by simpa [install, he] using hk))

theorem optimal (slot : K → I) (sep : ∀ x y, slot x = slot y → x = y)
    (xs : List K) (seen : List K) (bank : I → Option K)
    (live : ∀ k, bank (slot k) = some k ↔ k ∈ seen) :
    probes slot bank xs = compulsory seen xs := by
  induction xs generalizing seen bank with
  | nil => simp [compulsory, probes]
  | cons x xs ih =>
    simp only [compulsory, probes, live x]
    congr 1
    apply ih
    intro k
    by_cases eq : k = x
    · simp [eq, install]
    · have ne : slot k ≠ slot x := fun h => eq (sep k x h)
      simp [install, ne, live, eq]

theorem from_empty (slot : K → I) (sep : ∀ x y, slot x = slot y → x = y) (xs : List K) :
    probes slot (fun _ => none) xs = compulsory [] xs :=
  optimal slot sep xs [] _ (by simp)

end PageGrant

-- A return of the entire observed future extends a proved quiet prefix
-- only after every rank of one period has been covered.
theorem quiet_cycle (event : Nat → Prop) (lo a p : Nat) (hp : 0 < p)
    (quiet : ∀ i, lo ≤ i → i < a + p → ¬ event i)
    (start : lo ≤ a) (cycle : ∀ i, a ≤ i → (event (i+p) ↔ event i)) :
    ∀ i, lo ≤ i → ¬ event i := by
  intro i
  induction i using Nat.strongRecOn with
  | ind i ih =>
    intro e
    by_cases h : i < a+p
    · exact quiet i e h
    · have r := cycle (i-p) (by omega)
      rw [Nat.sub_add_cancel (by omega : p ≤ i)] at r
      exact mt r.mp (ih (i-p) (by omega) (by omega))

-- A page-limited transfer leaves the next full lap
-- funded. Cost is recovered from the same lap length.
theorem interior_budget (credit cost n t : Nat) (pos : 0 < cost)
    (fits : n ≤ credit / cost) (strict : t < n) :
    t * cost + cost ≤ credit ∧ (credit - t * cost) / cost ≥ n - t := by
  have bound := (Nat.le_div_iff_mul_le pos).mp fits
  constructor
  · have := Nat.mul_le_mul_right cost strict
    rw [Nat.succ_mul] at this
    exact Nat.le_trans this bound
  · apply (Nat.le_div_iff_mul_le pos).mpr
    rw [Nat.sub_mul]
    omega

#print axioms PageGrant.lower
#print axioms PageGrant.from_empty
#print axioms quiet_cycle
#print axioms interior_budget

-- An unused slot stores a page that cannot choose it. Even subtraction
-- wrapping at 2^64 cannot pass the one-sided unsigned byte-range test.
theorem empty_slot_misses (v w : Nat) (word : v < 2^64)
    (positive : 0 < w) (fits : w ≤ 4096) :
    4096 - w < (v + 2^64 - (if v / 4096 % 256 = 0 then 4096 else 0)) % 2^64 := by
  split <;> omega

#print axioms empty_slot_misses

-- A full grant includes the last taken or terminating edge. Any residue
-- names a strict prefix of the next lap, never a second final branch.
theorem grant_split (left width : Nat) (h : 0 < width) :
    left / width * width + left % width = left ∧ left % width < width := by
  exact ⟨by rw [Nat.mul_comm, Nat.div_add_mod], Nat.mod_lt left h⟩

#print axioms grant_split

-- Inverting a strictly positive price yields a unique rank. The residue
-- can be decoded with the length of this arm, including a short last lap.
theorem paid_residue (C : Nat → Nat) (mono : ∀ i j, i ≤ j → C i ≤ C j) (q b : Nat)
    (lo : C q ≤ b) (hi : b < C (q+1)) :
    C q + (b - C q) = b ∧ b - C q < C (q+1) - C q ∧
    ∀ j, C j ≤ b ↔ j ≤ q := by
  refine ⟨by omega, by omega, ?_⟩
  intro j
  constructor
  · intro h
    by_cases hj : j ≤ q
    · exact hj
    · have : C (q+1) ≤ C j := mono (q+1) j (by omega)
      omega
  · intro h
    exact Nat.le_trans (mono j q h) lo

theorem arm_ordinal (fork join length paid : Nat)
    (order : fork + 1 < join) (inTape : join < length)
    (funded : 0 < paid) (fits : paid ≤ length - (join - fork - 1)) :
    let stop := if paid ≤ fork + 1 then paid else paid + (join - fork - 1)
    stop ≤ length ∧ (stop ≤ fork+1 ∨ join < stop) ∧
      stop - (if join < stop then join - fork - 1 else 0) = paid := by
  dsimp
  split <;> split <;> omega

#print axioms paid_residue
#print axioms arm_ordinal

-- The same reservation covers successive, unequal paths, even when
-- they visit different heads. Each paid path leaves the others funded.
theorem reserve_paths (costs : List Nat) (g H : Nat)
    (small : ∀ n ∈ costs, n ≤ H) (funded : costs.length * H ≤ g) :
    costs.sum ≤ g := by
  induction costs generalizing g with
  | nil => simp
  | cons n tail ih =>
    rw [List.length_cons, Nat.succ_mul] at funded
    have price := small n (by simp)
    have rest := ih (g-n) (fun k hk => small k (by simp [hk])) (by omega)
    rw [List.sum_cons]
    omega

-- R is the local at the end of a path. A return consumes one reference
-- span and rebases the offset. All arithmetic here wraps like Wasm i32.
theorem reserve_return (R t stride p q : BitVec 32) :
    (R + (stride + q - p)) + (t - 1) * stride - q =
      R + t * stride - p := by
  grind

theorem reserve_reset (g t stride p : BitVec 32) :
    g - t * stride + p + t * stride - p = g := by
  grind

#print axioms reserve_paths
#print axioms reserve_return
#print axioms reserve_reset

-- A successful transfer may consume many paths. Keep the largest
-- future count certified by both the earlier bound and the new balance.
theorem reserve_keep (g h t : Nat) (pos : 0 < h) (live : 0 < t) :
    let k := min t (1 + g / h)
    0 < k ∧ k ≤ t ∧ (k - 1) * h ≤ g ∧
    ∀ n, n ≤ t → (n - 1) * h ≤ g → n ≤ k := by
  dsimp
  generalize eq : g / h = q
  refine ⟨by omega, Nat.min_le_left _ _, ?_, ?_⟩
  · apply (Nat.le_div_iff_mul_le pos).mp
    rw [eq]
    omega
  · intro n old paid
    have ok := (Nat.le_div_iff_mul_le pos).mpr paid
    rw [eq] at ok
    omega

#print axioms reserve_keep



#print axioms PageGrant.by_runs
#print axioms PageGrant.cut
#print axioms PageGrant.streams

-- Two stable bases indexed separately or sharing one entry.
example : PageGrant.fills none [1, 2, 1, 2, 1, 2] = 6 := by decide
example : PageGrant.fills none [1, 1, 1] + PageGrant.fills none [2, 2, 2] = 2 := by decide

-- The execution model and its root, phase and partition engines.
#print axioms Execution.runBatched_eq
#print axioms Execution.prepared_eq
#print axioms Execution.review_count
#print axioms Execution.review_wait
#print axioms Execution.look_wait
#print axioms Execution.look_debt
#print axioms Execution.tree_eq
#print axioms Execution.tree_attempts
#print axioms Execution.walk_moved
#print axioms Execution.generation_keeps_walk
#print axioms Execution.cells_frame
#print axioms Execution.cells_run
#print axioms Execution.slice_run
#print axioms Execution.composed_run
#print axioms Execution.control_run
#print axioms Execution.held_run
#print axioms Execution.claimed_run
#print axioms Execution.rewritten_run
#print axioms Execution.kept_part
#print axioms Execution.symbolic_run
#print axioms Execution.affine_run
#print axioms Execution.counted_run
#print axioms Execution.justified_run
#print axioms Execution.meet_run
#print axioms Execution.Machine.held_load
#print axioms Execution.Machine.held_after_store
#print axioms Execution.Machine.held_after_other
#print axioms Execution.Machine.held_copy
#print axioms Execution.truth_of_result
#print axioms Execution.early_choice
#print axioms Execution.choose_product
#print axioms Execution.tower_run
#print axioms Execution.related_run
#print axioms Execution.housed_write
#print axioms Execution.choose_halves
#print axioms Execution.choose_add
#print axioms Execution.toggled_below
#print axioms Execution.toggled_run
#print axioms Execution.triangle_add
#print axioms Execution.low_bits_add
#print axioms Execution.top_byte_add
#print axioms Execution.top_byte_tests

-- Three laps of a counter in cell 0 leave cell 1 alone; two laps composed
-- three times are six laps.
example : (Execution.laps (fun m : Execution.Machine Nat Nat Nat =>
    ⟨m.regs + 1, fun a => if a = 0 then m.mem 0 + 3 else m.mem a⟩) 3 ⟨0, fun a => a⟩).mem 1 = 1 := by decide
example : Execution.laps (Execution.laps (· + 5) 2) 3 0 = Execution.laps (· + 5) 6 0 := by decide
-- A tower of four floors after five laps: 1 + 5*2 + 10*3 + 10*4.
example : Execution.laps (fun (y : Nat → Int) k => y k + y (k+1)) 5
    (fun k => if k < 4 then k + 1 else 0) 0 = 81 := by decide
#print axioms Execution.target_correct
#print axioms Execution.Formula.execute_eq
#print axioms PolynomialRoots.first_root
#print axioms PolynomialRoots.height_bound
#print axioms PolynomialRoots.Compact.leaves_bound
#print axioms PolynomialRoots.Compact.storage_linear
#print axioms PolynomialRoots.Compact.height_linear
#print axioms PolynomialRoots.Compact.degree_work
#print axioms PolynomialRoots.Budget.charged_nodes_upper
#print axioms BitCost.total_little_o_linear
#print axioms PolynomialRoots.CosetDiff.insertCoset_partition
#print axioms PolynomialRoots.CosetDiff.firstMatchCollapsed_eq
#print axioms PolynomialRoots.CosetDiff.collapse_length_le
#print axioms PolynomialRoots.LinearBridge.observability_finite
#print axioms PolynomialRoots.LinearBridge.unipotent_admitted
