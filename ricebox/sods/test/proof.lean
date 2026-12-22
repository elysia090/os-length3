import DyadicRoots

/-! Lean 4.37.0 で実行する独立検査。表現の違う直接計算と照合する。 -/

open Dyadic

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

#print axioms build_correct
#print axioms solve_correct
#print axioms Machine.runFast_eq
#print axioms exec_eq
#print axioms cover_iff
#print axioms Prefix.join
#print axioms Cut.before_assoc
#print axioms Projection.quotient_all_cuts
#print axioms Orbit.Words.first_correct
#print axioms Budget.charged_nodes_upper
#print axioms Orbit.CH.cayley_hamilton
#print axioms Orbit.observed_degree
#print axioms Orbit.lift_degree_cap
#print axioms Orbit.testPhase_iff
#print axioms Orbit.prepared_degree
#print axioms Factor.schedule_bound
#print axioms Factor.factor_ok
#print axioms DyadicFloorSum.exact
#print axioms SodsMovingWord.Comparison.count_exact
#print axioms QuietPrefix.equalFuture
#print axioms QuietPrefix.equalPhases
#print axioms QuietPrefix.borrow
#print axioms QuietPrefix.visits_le
#print axioms QuietPrefix.quietOrder
#print axioms BitCost.total_little_o_linear

private def expect [BEq α] [Repr α] (name : String) (got expected : α) : IO Unit := do
  unless got == expected do
    throw (IO.userError s!"{name} は {repr got}、期待値は {repr expected}")
private def testPoly (a b c d : Int) : IO Unit := do
  let p := [a, b, c, d]
  let f := fun x : Int => a + b*x + c*x*x + d*x*x*x
  let t := build 6 p
  let period := List.range 64
  for k in [:7] do
    let m : Int := 2^k
    let zero := fun x => f x % m == 0
    let cs := t.classes k
    for i in [:128] do
      let x := (i : Int) - 64
      let hit := zero x
      expect s!"query {p} k={k} x={x}" (t.query k x) hit
      let hits := cs.filter (fun u => (x-u.base) % 2^u.bits == (0 : Int))
      expect s!"classes {p} k={k} x={x}" hits.length hit.toNat
    for want in [true, false] do
      let first := period.find? (fun j : Nat => zero j == want)
      expect s!"seek {p} k={k}" (t.seek want k) first
    for start in [(-11 : Int), 0, 19] do
      let first := period.find? (fun j : Nat => zero (start+j))
      expect s!"nextRoot {p} k={k}" (nextRoot cs start) first
    if 0 < k then
      for seed in [(0 : Int), 1] do
        if f seed % 2 == 0 && (b+3*d*seed*seed) % 2 == 1 then
          let r := Hensel.root p seed k
          let target := period.find? (fun i : Nat => (i : Int) % 2 == seed && zero i)
          expect s!"Hensel {p} k={k}" (some r.base.toNat) target
  let seq := fun j : Nat => f j % 64
  for s in [1, 3, 4] do
    for B in [0, 1, 5, 17, 65] do
      for want in [true, false] do
        let ref := (List.range B).find? (fun j => (seq j == 0) == want)
        expect s!"search {p} s={s} B={B}" (search 6 want 4 s B seq) ref

private def testBuild : IO Unit := do
  for p in [[25,-10,1], [-1,3],[-27,27,-9,1], [65561,-10,1], [0,0,0,0,0,0,1],
      [0,2^24,2^24], [-1,0,1], [3,7,2,4,2], [0,2,3,4,5,12,24]] do
    let t := build 64 p
    for k in [:65] do
      for j in [:24] do
        let x := ((j : Int)-13)*2^(j%21) + 5
        let hit := eval p x % 2^k == 0
        expect "wide query" (t.query k x) hit
        let cs := (t.classes k).filter fun c => (x-c.base) % 2^c.bits == 0
        expect "wide classes" cs.length hit.toNat
  for k in [1,2,3,4,6,8] do
    let p := (List.range 200).map fun j => ((j*13+j*j+5)%17 : Nat) - (8 : Int)
    let t := build k p
    expect "input degree cap" (decide ((shorten k p).length ≤ 2*k)) true
    for j in [:512] do
      let x := (j : Int)-240
      expect "large input" (t.query k x) (eval p x % 2^k == 0)
  let s := build 64 [25,-10,1]
  expect "square size" (s.nodes,s.height) (2,1)
  expect "simple size" (build 64 [-1,3]).nodes 2
  expect "content" (build 128 [0,0,2^64]).nodes 2
  expect "invalid jump" (checked 64 [25,-10,1] ⟨0,2,32,by decide,by decide⟩) none
  expect "partial jump" (match build 64 [65561,-10,1] with
    | .jump _ j _ => j.depth
    | _ => 0) 8
  IO.println "OK  wide roots, partial jumps, 200 coefficients, size and depth"

private def testGuards : IO Unit := do
  let gs : List (Guard 7) := (List.range 72).map fun i =>
    ⟨((i*19+5)%47 : Nat) - (27 : Int), ⟨(i*5)%7,by omega⟩⟩
  for n in [0,1,3,32,75] do
    let cs := (List.range n).map fun i =>
      Coset.mk (((i*i+31)%53 : Nat)-(23 : Int)) (if n = 32 then 9 else i%13)
    for z in [0,1,2,7,42,72] do
      let rows := gs.take z
      for B in [0,1,6,7,8,13,40,100] do
        let ref := (List.range B).find? fun i => rows.any fun g =>
          (i%7 == g.pos.val) && cs.any fun c => (g.shift + (i/7 : Nat) - c.base) % 2^c.bits == 0
        expect "indexed" (GuardIndex.indexed cs rows B) ref
        expect "automatic" (firstShifted cs rows B) ref
        expect "direct" (directShifted cs rows B) ref
  for x in [:64] do
    let cs : List Coset := [⟨x,6⟩]
    let two : List (Guard 7) := [⟨-31,5⟩,⟨-31,1⟩,⟨4,6⟩,⟨4,6⟩,⟨22,4⟩]
    let d := directShifted cs two 500
    expect "wrap around" (GuardIndex.indexed cs two 500) d
    expect "last unfunded" (GuardIndex.indexed cs two (d.getD 0)) none
    expect "last funded" (GuardIndex.indexed cs two (d.getD 0+1)) d
  expect "empty period" (firstShifted (span := 0) [⟨0,0⟩] [] 400) none
  IO.println "OK  signed shifts, ties, cyclic wrap, partial budgets and empty guards"

private def testDivision : IO Unit := do
  expect "empty" (Monic.parse []) none
  expect "nonmonic" (Monic.parse [1,2]) none
  for lower in [[],[0],[1,1],[-1,0],[1,2,-3],[4,0,0,-1]] do
    let q := Monic.mk lower
    expect "monic parser" (Monic.parse q.coefficients) (some q)
    for n in [:16] do
      let p := (List.range n).map fun i => ((i*37+n)%23 : Nat) - (11:Int)
      let (u,v) := q.divMod p
      expect "quotient length" u.length (n-q.degree)
      expect "remainder length" v.length (min q.degree n)
      for j in [:11] do
        let x := (j : Int)-5
        let y := eval q.coefficients x
        expect "division" (eval p x) (y*eval u x+eval v x)
      let expanded := ((p.zipIdx).reverse).foldl (fun t a => push (-↑a.2) 1 a.1 t) []
      let (u₁,v₁) := q.divMod expanded
      let v₂ := (q.divMod u₁).2
      for m in [(0:Int), 1,2,16,65536] do
        let (hi,lo) := q.squarePass m (fun i => i) p
        expect "single sweep" lo (q.remainder m (fun i => i) p)
        for i in [:q.degree] do
          expect "lower digit" (lo[i]?.getD 0) (v₁[i]?.getD 0 % m)
          expect "upper digit" (hi[i]?.getD 0) (v₂[i]?.getD 0 % m)
  IO.println "OK  integer division and two remainders, 480 falling-basis sweeps"

private def testNewton : IO Unit := do
  for w in [:7] do
    for n in [:12] do
      let f := fun j : Nat => (j:Int)^2-4*j+7 + (2:Int)^w * (j%3 : Nat)
      let cs := coeffs n f
      let compacted := compactCoeffs w n f
      expect "short differences" compacted (compact w cs)
      for want in [true,false] do
        expect "compact solve" (solve w want cs) (solve w want compacted)
  expect "constant differences" (compactCoeffs 64 4096 (fun _ => 13)) [13]
  expect "nonzero position" (solve 64 false (List.replicate 256 0 ++ [1])) (some 256)
  IO.println "OK  truncated differences and first nonzero coefficient"

namespace Counter
open Orbit Words
def column (i : Fin 2) : Words 64 2 := ofFn fun j => if j = 0 ∨ i = 1 then 1 else 0
def start (delay : Nat) : Words 64 2 := ofFn fun i => if i = 0 then -(BitVec.ofNat 64 delay) else 1
def stop (x : Words 64 2) : Tick (Words 64 2) Nat Unit := .stopped x () true false [7]
def result (B k : Nat) :=
  let c := runUntil column (start k) 0 B true stop
  (get 0 c.state,c.stop,c.paid,c.retired,c.effects)

end Counter
private def testWords : IO Unit := do
  let one := fun n => Orbit.Words.ofFn (w := 4) (r := 1) (fun _ => BitVec.ofNat 4 n)
  for a in [:8] do
    for b in [:8] do
      for h in [:8] do
        let u := fun _ : Fin 1 => one a
        let v := one b
        let z := one h
        for B in [0,1,7,33] do
          for want in [true,false] do
            let mut x := h
            let mut expected := none
            for j in [:B] do
              if (x == 0) == want then
                expected := some j
                break
              x := (a*x+b)%16
            expect s!"affine {a} {b} {h} {B} {want}"
              (Orbit.Words.firstAffine u v z 0 B want) expected
  -- 1,3,7,15,15,… は有限差分の判定を通らず、周期検出で終わる。
  expect "cycle" (Orbit.Words.firstAffine (fun _ => one 2) (one 1) (one 1) 0 (10^12) true) none
  let t := 10^12
  expect "paid boundary" (Counter.result t t) (0, none, t, t, [])
  expect "hit and return" (Counter.result (t+1) t) (0, some (), t+1, t, [7])
  for i in [:50] do
    let a := Counter.column
    let h := Counter.start (i%19)
    let j := Orbit.Words.jump a i h
    expect "binary power" (Orbit.Words.get 0 j) ((i:Int)-i%19)
    let c := run (Orbit.Words.tick a 0 true Counter.stop) i h
    expect "interpreter" (Counter.result i (i%19))
      (Orbit.Words.get 0 c.state,c.stop,c.paid,c.retired,c.effects)
  IO.println "OK  4096 affine searches, rejected orbit, jump and resume at 10^12"

/-! 最大長は三次までの平行移動を手で展開し、全中心で直接比較する。 -/
private def bruteDepth (n : Nat) (a b c d : Int) : Nat := Id.run do
  let mut best := 0
  for m in [1,2,3] do
    for k in [1:n/m+1] do
      for y in [:2^k] do
        let x := (y:Int)
        let cs := [a+b*x+c*x*x+d*x*x*x, b+2*c*x+3*d*x*x,c+3*d*x,d]
        if cs[m]! % 2 == 1 && (cs.drop (m+1)).all (· % 2 == 0) &&
            (List.range m).all (fun i => cs[i]! % 2^((m-i)*k) == 0) then
          best := max best k
  return best
private def testJumps : IO Unit := do
  let vals : List Int := [-2,-1,0,1,2]
  for a in vals do
    for b in vals do
      for c in vals do
        for d in vals do
          let p := [a,b,c,d]
          let depth := bruteDepth 6 a b c d
          match propose 6 p with
          | none => expect "no jump" depth 0
          | some j =>
            expect "deepest" j.depth depth
            expect "inner" (checked 6 p j).isSome true
            expect "other seed" (longest 6 j.mult p (-17)).2 depth
          let q := foldCubic 6 p
          for x in [(-13:Int),-1,0,1,2,5,19] do
            expect "cubic order" (valuation 6 (eval p x)) (valuation 6 (eval q x))
  let p := [25,-10,1]
  expect "seed at wrong parity" (longest 64 2 p 0).2 32
  expect "empty width" (propose 0 p).isNone true
  expect "cubic size" (foldCubic 64 [1,3,5,2]).length 3
  let a : Cubic.Four := ⟨1,1,2,4⟩
  expect "cubic certificate" (Cubic.certify 64 1 a [⟨0,1,4,8⟩]) true
  expect "bad column" (Cubic.certify 64 1 a [⟨0,1,2,8⟩]) false
  expect "population" (Budget.popcount 117) 5
  let full := [8,4,2,1,1,2,1,1,4,2,1,1,2,1,1]
  expect "tree budget" (full.length + Budget.work 8 full) 26
  IO.println "OK  625 exhaustive jump maxima, reverse cubics and degree charges"

open Orbit in
private def testRows : IO Unit := do
  let pair := fun a b : Nat => Words.ofFn (w:=4) (r:=2)
    fun i => BitVec.ofNat 4 (if i.val = 0 then a else b)
  let es := (List.range 137).map fun i =>
    let y := if i<32 then pair (i%2*8) 0 else if i<70 then pair (4*i) (8*i)
      else if i<127 then pair (6*i) (2*i) else pair (3*i) (i*i+1)
    (3*i+2,y)
  let t := Rows.build Words.coordinates es
  let small := Words.prepare es
  let unsorted := Words.compileRows es.reverse
  let kept := Rows.ladder Words.coordinates es
  expect "ladder size" (decide (kept.length ≤ 8)) true
  expect "storage" (decide (Rows.stored t ≤ es.length)) true
  for i in [:256] do
    let x := pair (i/16) (i%16)
    let actual := Rows.query 4 (Words.dot x) t
    let found := (es.find? fun e =>
      ((i/16)*((Words.get 0 e.2).toNat) + (i%16)*((Words.get 1 e.2).toNat))%16 != 0).map Prod.fst
    expect "block" actual.1 found
    expect "unsorted" (Words.firstRow unsorted x 500) found
    expect "probe bound" (decide (actual.2 ≤ 2*(Rows.height 2 es.length+1))) true
    for B in [0,2,6,98,201,381,500] do
      expect "packed" (Words.firstRow small x B) (found.filter (· < B))
  let z := Words.ofFn (w:=5) (r:=0) fun _ => 0
  expect "no coordinates" (Words.firstRow (Words.prepare [(4,z)]) z 6) none
  let y := Words.ofFn (w:=0) (r:=2) fun _ => 0
  expect "zero bits" (Words.firstRow (Words.prepare [(4,y)]) y 6) none
  expect "strict tie" (zeroBudget 20 5 (some (7,5))) 7
  expect "earlier slot" (zeroBudget 20 4 (some (7,5))) 8
  IO.println "OK  137 ordered rows, 256 states and 1792 budgeted queries"

open Orbit.Dispatch in
private def testDispatch : IO Unit := do
  for code in [:6561] do
    let es : List (Edit 3) := (List.range 4).map fun j =>
      let v := code / 9^j % 9
      ⟨if v<3 then .post else if v<6 then .remove else .visit, ⟨v%3,by omega⟩⟩
    let mut live : List Nat := []
    let mut marks : List Nat := []
    let mut real := 0
    let mut stale := 0
    let mut fresh := 0
    for e in es do
      let i := e.index.val
      match e.op with
      | .post =>
        if !marks.contains i then
          marks := i :: marks
          fresh := fresh+1
        if !live.contains i then live := i :: live
      | .remove => live := live.erase i
      | .visit =>
        if live.contains i then real := real+1
        else if marks.contains i then
          marks := marks.erase i
          stale := stale+1
    let got := Dyadic.Orbit.Dispatch.run {} es
    expect "dispatch cost" (got.real,got.stale,got.fresh) (real,stale,fresh)
    for j in [:4] do
      expect "mark" (got.state.marks.testBit j) (marks.contains j)
      expect "snapshot" (got.state.live.testBit j) (live.contains j)
      expect "skip" (next got.state j 3)
        (((List.range 3).find? fun i => j ≤ i && marks.contains i).getD 3)
  IO.println "OK  6561 posting, deletion and lookup histories"

open Orbit in
private def testRecurrence : IO Unit := do
  let a : CH.Matrix Int := fun i j => (2*i+j+1 : Nat)
  expect "characteristic 2" ((List.range 2).map (CH.recurrence a 2)) [2,5]
  let d : CH.Matrix Int := fun i j => if i=j then (i+1:Nat) else 0
  expect "characteristic 3" ((List.range 3).map (CH.recurrence d 3)) [6,-11,6]
  for delay in [0,1,123,10^12] do
    let x := Counter.start delay
    for B in [0,delay,delay+1,delay+3] do
      let a := Words.first Counter.column x 0 B true false
      expect "single stride" a (if delay<B then some delay else none)
  IO.println "OK  characteristic recurrences, single stride and large boundaries"

open Orbit.PairRows in
private def testPairs : IO Unit := do
  let rows : List Row := [⟨1,0,0⟩,⟨3,4,8⟩,⟨4,-2,12⟩,⟨9,1,-1⟩,⟨15,0,2⟩,⟨17,2,0⟩]
  for w in [:6] do
    for j in [:7] do
      let es := rows.drop j
      let tab := compile w es
      expect "linear space" (decide (tab.boundary.size = w+1 ∧ tab.demand.size ≤ w)) true
      for i in [:32] do
        for k in [:32] do
          let x := (i:Int)-13
          let y := (k:Int)-17
          expect "two coordinates" (tab.query x y) (direct w x y es)
  IO.println "OK  43008 two-coordinate lookups, signed inputs and zero width"

open Machine in
private def program (k : Nat) : Program 64 1 Bool Nat Unit :=
  let x : Expr 1 := .reg 0
  fun pc => ⟨x - Expr.lit k,
    .call (fun y => if pc then .stopped (pc,y) () false false [2,3] else .next (true,0) true [1]),
    .goto pc (fun _ => x + 1)⟩

open Machine in
private def testMachine : IO Unit := do
  let k := 10^12
  let z : Program 0 0 Unit Nat Unit := fun pc => always (.goto pc Expr.reg)
  expect "zero width and registers" (runFast z k ((),0)).paid k
  let count : Program 8 1 Unit Nat Unit := fun pc =>
    ifEq (.reg 0) 5 (halt pc ()) (.goto pc fun _ => .reg 0 + 1)
  let r := runFast count 50 ((),Orbit.Words.ofFn fun _ => 250)
  expect "wraparound" (r.stop,r.paid,r.retired) (some (),12,11)
  let sq : Program 4 1 Unit Nat Unit := fun pc => always (.goto pc fun _ => Expr.reg 0 * Expr.reg 0)
  let u := runFast sq k ((),Orbit.Words.ofFn fun _ => 3)
  expect "nonlinear cycle" (u.paid,u.state.2.atIndex 0) (k,1)
  let c := runFast (program k) (2*k+2) (false,0)
  expect "two loops" (c.state.1,Orbit.Words.get 0 c.state.2,c.stop,c.paid,c.retired,c.effects)
    (true,(k:Int),some (),2*k+1,2*k+1,[1,2,3])
  let x : Expr 2 := .reg 0
  let y : Expr 2 := .reg 1
  for rhs in [x+3*y-1,x*y+1,2*y,x+1] do
    for g in [x-y-3,x*y,0,x+x+3*y-4] do
      let p : Program 4 2 Bool Nat Unit := fun pc =>
        ⟨g,.goto pc (fun i => if i=0 then y else x+1),
          .goto true (fun i => if i=0 then rhs else x)⟩
      for B in [0,1,2,4,9,25,80] do
        for i in [:8] do
          let z := (i%2==0,Orbit.Words.ofFn fun j : Fin 2 => BitVec.ofNat 4 (i+j.val))
          expect "compiled branch" (runFast p B z) (run (step p) B z)
  for k in [:5] do
    for B in [:14] do
      expect "exit boundary" (runFast (program k) B (false,0)) (run (step (program k)) B (false,0))
  IO.println "OK  966 program cuts, two 10^12-step loops, unpaid halt and ordered effects"

private def testSteps : IO Unit := do
  let toggle : Nat → Tick Nat Nat Unit := fun i => .next ((i+1)%3) (i==2) []
  let n := 10^12
  expect "arbitrary silent cycle" (exec toggle n 0) ⟨1,none,n,n/3,[]⟩
  for period in [:8] do
    for stop in [:8] do
      let f : Nat → Tick Nat Nat Nat := fun i =>
        if i=stop then .stopped (i+1) stop (stop%2==0) false [i,stop]
        else .next ((i+1)%(period+1)) (i%2==1) (if i=3 then [i,8] else [])
      for b in [:24] do
        expect "cycle, output or halt" (exec f b 0) (run f b 0)
  let grow : List Nat → Tick (List Nat) Nat Unit := fun xs => .next (7::xs) false []
  expect "unbounded stack" (exec grow 5000 []).state.length 5000
  IO.println "OK  1536 arbitrary cuts, 10^12 steps in a period of 3, mixed retirements and unbounded stack"

open Machine in
private def testCost : IO Unit := do
  expect "short final round" (Factor.schedule 1 17) [2,4,8,16,17]
  for mask in [1:256] do
    let p := (List.range 8).map fun i => (if mask.testBit i then 1 else 0) + 2*(i+mask+1 : Int)^3
    let a := p.zipIdx.reverse.foldl (fun t z => push (-↑z.2) 1 z.1 t) []
    let mult := fun e => ((affine e 1 a).takeWhile fun v => v%2 == 0).length
    for n in [1,2,3,5,8,9,16,33,65] do
      let q := (Factor.lift p n).1
      expect "minimal factor" q.degree (mult 0 + mult 1)
      expect "no fallback" (Factor.valid n p q) true
  -- x_k=(5^k-1)/4、y_k=2^k。比較式は x だけを読む。
  let k := 10^12+7
  let target : Nat := 146892525924706659999543394379591744587
  let orbit := fun (w target budget : Nat) =>
    let p : Program w 2 Unit Nat Unit := fun pc =>
      ifEq (.reg 0) (.lit target) (halt pc ())
        (.goto pc fun i => if i=0 then 5 * Expr.reg 0 + 1 else 2 * Expr.reg 1)
    runFast p budget ((),Orbit.Words.ofFn fun i => if i=0 then 0 else 1)
  for B in [k-1,k,k+1] do
    let z := orbit 128 target B
    expect "hidden state" (z.retired,z.paid,z.stop,z.state.2.atIndex 1)
      (min k B,B,if B>k then some () else none,0)
    if B≥k then expect "exponential orbit" (z.state.2.atIndex 0).toNat target
  for w in [64,128,256,512,1024] do
    let k := 2^(w-1)+7
    let z := orbit w (2^(w-1)+19531) (k+1)
    expect "growing width" (z.retired,z.paid,z.stop) (k,k+1,some ())
    -- 位相 7 の係数を閉じた式から独立に計算する。
    let cs := compact w ((List.range (w/2)).map fun i =>
      if i=0 then -(2^(w-1)) else 5^7 * (5^8-1)^i / 4)
    let (n,p) := Factor.prepare w cs
    let q := (Factor.lift p n).1
    let xs := Factor.schedule 1 n
    expect "compressed degree" (cs.length-1,n,q.degree,Factor.valid n p q) ((w+1)/5,w-3,1,true)
    IO.println s!"w={w} d={cs.length-1} q={q.degree} n={n} lifts={xs.length} bits={xs.sum}"
  IO.println "OK  2295 minimal lifts and three cuts with hidden state at 10^12+7"

def main : IO Unit := do
  testCost
  testSteps
  let values : List Int := [-2, -1, 0, 1, 2]
  for a in values do
    for b in values do
      for c in values do
        for d in values do
          testPoly a b c d
  IO.println "OK  625 polynomials, 560000 point tests, 18750 phase searches"
  let t := build 64 [25, -10, 1]
  expect "64-bit square" (t.classes 64) [⟨5, 32⟩]
  expect "large budget" (search 64 true 3 4 (10^12) (fun k => ((k:Int)-5)^2)) (some 5)
  testMachine
  testBuild
  testGuards
  testDivision
  testNewton
  testWords
  testJumps
  testRows
  testDispatch
  testRecurrence
  testPairs
