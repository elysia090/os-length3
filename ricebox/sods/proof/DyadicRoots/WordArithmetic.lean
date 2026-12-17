import DyadicRoots.MovingWord

/-!
# Fixed-width arithmetic of funded ordered observations

The ordered clock's implementation has two numerical domains: u128 for
Euclidean floor sums, and u64 for counts and funded rank probes. Bounds
below follow the arithmetic order of those operations. They don't assume
that the intercept entering the transposed problem is reduced modulo its
*new* modulus. The exact original sum pays for every quotient product and
accumulator addition instead.
-/

namespace SodsWordArithmetic

private abbrev b32 : Nat := 2^32
private abbrev b64 : Nat := 2^64
private abbrev b65 : Nat := 2^65
private abbrev b97 : Nat := 2^97
private abbrev b128 : Nat := 2^128

open DyadicFloorSum

-- Each initial term of the floor sum is < 2(k+1).
theorem initial_floor_bound (n m a b : Nat) (positive : 0 < m)
    (slope : a < 2*m) (seed : b < 2*m) :
    spec n m a b ≤ n*(n+1) := by
  induction n with
  | zero => simp [spec]
  | succ n ih =>
    have product : a*n ≤ (2*m)*n := Nat.mul_le_mul_right n (Nat.le_of_lt slope)
    have span : (2*m)*n+2*m = (2*(n+1))*m := by
      rw [← Nat.mul_succ, Nat.mul_comm (2*m) (n+1)]
      ac_rfl
    have quotient : (a*n+b)/m < 2*(n+1) :=
      (Nat.div_lt_iff_lt_mul positive).2 (by omega)
    have triangular : n*(n+1)+2*(n+1) = (n+1)*(n+1+1) := by
      rw [← Nat.add_mul, Nat.mul_comm (n+2)]
    simp only [spec]
    omega

private theorem funded_square {n : Nat} (h : n ≤ b32) : n*(n-1) ≤ b64 := by
  have v := Nat.mul_le_mul h (show n-1 ≤ b32 by omega)
  exact Nat.le_trans v (by decide : b32*b32 ≤ b64)

private theorem funded_sum {n m a b : Nat} (nBound : n ≤ b32) (positive : 0 < m)
    (slope : a < 2*m) (seed : b < 2*m) : spec n m a b ≤ b65 := by
  have v := Nat.mul_le_mul nBound (show n+1 ≤ b32+1 by omega)
  exact Nat.le_trans (initial_floor_bound n m a b positive slope seed)
    (Nat.le_trans v (by decide : b32*(b32+1) ≤ b65))

structure FloorState where
  n : Nat
  m : Nat
  a : Nat
  b : Nat
  acc : Nat

namespace FloorState

-- Match the order of the two products, their sum, and then sum +=.
def firstProduct (v : FloorState) : Nat := triangle v.n * (v.a/v.m)
def secondProduct (v : FloorState) : Nat := v.n * (v.b/v.m)
def stripPaid (v : FloorState) : Nat := v.firstProduct+v.secondProduct
def accumulated (v : FloorState) : Nat := v.acc+v.stripPaid

def topProduct (v : FloorState) : Nat := (v.a%v.m)*v.n
def top (v : FloorState) : Nat := v.topProduct+(v.b%v.m)

def next (v : FloorState) : FloorState :=
  ⟨v.top/v.m, v.a%v.m, v.m, v.top%v.m, v.accumulated⟩

/-- The raw, not yet quotient-stripped loop entry. After transposition
the intercept need not be less than twice the current modulus. -/
structure Inv (v : FloorState) (total : Nat) : Prop where
  nPos : 0 < v.n
  nBound : v.n ≤ b32
  mPos : 0 < v.m
  mBound : v.m ≤ b64
  aBound : v.a < b65
  bBound : v.b < b65
  totalBound : total ≤ b65
  balance : v.acc + spec v.n v.m v.a v.b = total

theorem init {n m a b : Nat} (nPos : 0 < n) (nBound : n ≤ b32)
    (mPos : 0 < m) (mBound : m ≤ b64) (aBound : a < 2*m) (bBound : b < 2*m) :
    (FloorState.mk n m a b 0).Inv (spec n m a b) := by
  have two : 2*b64 = b65 := by decide
  exact ⟨nPos,nBound,mPos,mBound,show a < b65 by omega,show b < b65 by omega,
    funded_sum nBound mPos aBound bBound,Nat.zero_add _⟩

private theorem accumulated_bound {v : FloorState} {total : Nat} (h : v.Inv total) :
    v.accumulated ≤ total := by
  have quotients := strip v.n v.m v.a v.b h.mPos
  have balance := h.balance
  simp only [accumulated, stripPaid, firstProduct, secondProduct]
  omega

private theorem top_bound {v : FloorState} {total : Nat} (h : v.Inv total) :
    v.top < b97 := by
  have rmA : v.a%v.m ≤ b64 := Nat.le_trans (Nat.le_of_lt (Nat.mod_lt _ h.mPos)) h.mBound
  have rmB : v.b%v.m ≤ b64 := Nat.le_trans (Nat.le_of_lt (Nat.mod_lt _ h.mPos)) h.mBound
  have product := Nat.mul_le_mul rmA h.nBound
  have sum := Nat.add_le_add product rmB
  exact Nat.lt_of_le_of_lt sum (by decide : b64*b32+b64 < b97)

private theorem next_count_bound {v : FloorState} {total : Nat} (h : v.Inv total) :
    v.top/v.m ≤ v.n := by
  have a := Nat.mul_le_mul_right v.n (Nat.le_of_lt (Nat.mod_lt v.a h.mPos))
  have b := Nat.mod_lt v.b h.mPos
  have span : v.m*v.n+v.m = (v.n+1)*v.m := by
    rw [Nat.add_mul, Nat.one_mul, Nat.mul_comm v.n v.m]
  have q : v.top/v.m < v.n+1 := (Nat.div_lt_iff_lt_mul h.mPos).2 (by
    unfold top topProduct
    omega)
  omega

theorem next_inv {v : FloorState} {total : Nat} (h : v.Inv total) (more : v.m ≤ v.top) :
    v.next.Inv total := by
  have nextMod := Nat.mod_lt v.a h.mPos
  have nextRem := Nat.mod_lt v.top h.mPos
  have nextPos : 0 < v.a%v.m := by
    by_cases hz : v.a%v.m = 0
    · have rb := Nat.mod_lt v.b h.mPos
      simp [top, topProduct, hz] at more
      omega
    · omega
  have nextNPos : 0 < v.top/v.m := Nat.div_pos more h.mPos
  have medium : b64 < b65 := by decide
  refine ⟨nextNPos,Nat.le_trans (next_count_bound h) h.nBound,nextPos,
    Nat.le_trans (Nat.le_of_lt nextMod) h.mBound,Nat.lt_of_le_of_lt h.mBound medium,
    Nat.lt_trans nextRem (Nat.lt_of_le_of_lt h.mBound medium),h.totalBound,?_⟩
  have quotients := strip v.n v.m v.a v.b h.mPos
  have transposed := transpose v.n v.m (v.a%v.m) (v.b%v.m) h.mPos nextMod (Nat.mod_lt _ h.mPos)
  change v.accumulated + spec (v.top/v.m) (v.a%v.m) v.m (v.top%v.m) = total
  have atTop : spec v.n v.m (v.a%v.m) (v.b%v.m) =
      spec (v.top/v.m) (v.a%v.m) v.m (v.top%v.m) := transposed
  rw [← atTop]
  have balance := h.balance
  simp only [accumulated, stripPaid, firstProduct, secondProduct]
  omega

/-- The separate operands and results appearing in a u128 floor iteration.
The only subtraction is n-1 (positive n). All division/modulo operations
have positive denominators, and the quotient after transposition is at
most the old funded rank. -/
def machineValues (v : FloorState) : List Nat :=
  [v.n, v.m, v.a, v.b, v.acc,
   v.n-1, v.n*(v.n-1), triangle v.n, v.a/v.m, v.b/v.m,
   v.firstProduct, v.secondProduct, v.stripPaid, v.accumulated,
   v.a%v.m, v.b%v.m, v.topProduct, v.top, v.top/v.m, v.top%v.m]

theorem machine_safe {v : FloorState} {total : Nat} (h : v.Inv total) :
    1 ≤ v.n ∧ 0 < v.m ∧ ∀ x, x ∈ v.machineValues → x < b128 := by
  refine ⟨h.nPos,h.mPos,?_⟩
  have n := h.nBound
  have m := h.mBound
  have a := h.aBound
  have b := h.bBound
  have totalBound := h.totalBound
  have acc := accumulated_bound h
  have top := top_bound h
  have nextN := next_count_bound h
  have root := funded_square h.nBound
  have tri : triangle v.n ≤ v.n*(v.n-1) := Nat.div_le_self _ _
  have quotA : v.a/v.m ≤ v.a := Nat.div_le_self _ _
  have quotB : v.b/v.m ≤ v.b := Nat.div_le_self _ _
  have remA := Nat.mod_lt v.a h.mPos
  have remB := Nat.mod_lt v.b h.mPos
  have remT := Nat.mod_lt v.top h.mPos
  have topPR : v.topProduct ≤ v.top := Nat.le_add_right _ _
  have accEq : v.acc+v.firstProduct+v.secondProduct = v.accumulated := by
    simp [accumulated, stripPaid, Nat.add_assoc]
  have parts : v.firstProduct+v.secondProduct = v.stripPaid := rfl
  have small32 : b32 < b128 := by decide
  have small64 : b64 < b128 := by decide
  have small65 : b65 < b128 := by decide
  have small97 : b97 < b128 := by decide
  intro x hx
  simp only [machineValues, List.mem_cons, List.mem_nil_iff, or_false] at hx
  omega

/-- The normalized tail is empty at a terminal iteration of the Euclidean
clock. The accumulator then equals the original executable sum. -/
theorem terminal {v : FloorState} {total : Nat} (h : v.Inv total) (stop : v.top < v.m) :
    v.accumulated = total := by
  have out := DyadicFloorSum.exact v.n v.m v.a v.b h.mPos
  rw [euclid] at out
  have branch : (v.a%v.m)*v.n+v.b%v.m < v.m := stop
  simp only [if_pos h.mPos, if_pos branch] at out
  exact (congrArg (v.acc+·) out).trans h.balance

/-- Only iterations reachable by the actual continue test are included;
in particular no state with n=0 or modulus=0 is reachable. -/
inductive Reaches (root : FloorState) : FloorState → Prop where
  | start : Reaches root root
  | advance {v : FloorState} : Reaches root v → v.m ≤ v.top → Reaches root v.next

theorem reaches_inv {root v : FloorState} {total : Nat} (h : root.Inv total)
    (reachable : Reaches root v) : v.Inv total := by
  induction reachable with
  | start => exact h
  | advance _ more ih => exact next_inv ih more

theorem every_reached_floor_step {n m a b : Nat}
    (nPos : 0 < n) (nBound : n ≤ b32) (mPos : 0 < m) (mBound : m ≤ b64)
    (aBound : a < 2*m) (bBound : b < 2*m)
    {v : FloorState} (reachable : Reaches ⟨n,m,a,b,0⟩ v) :
    (1 ≤ v.n ∧ 0 < v.m ∧ ∀ x, x ∈ v.machineValues → x < b128) ∧
      (v.top < v.m → v.accumulated = euclid n m a b) := by
  have h := reaches_inv (init nPos nBound mPos mBound aBound bBound) reachable
  exact ⟨machine_safe h, fun stop => (terminal h stop).trans (DyadicFloorSum.exact n m a b mPos).symm⟩

end FloorState

open SodsMovingWord (Word Comparison tally liftDiff fastLess)

/-- The three floor sums taking the actual left-associated Rust grouping.
A zero count returns before forming n-1 or calling the floor loop. -/
def leftLess (m : Nat) (x y : Word) (n : Nat) : Nat :=
  if n = 0 then 0 else
    let d := liftDiff m x y
    let fx := euclid n m x.slope x.seed
    let fy := euclid n m y.slope y.seed
    let fd := euclid n m d.slope d.seed
    fx + triangle n + n - fy - fd

private theorem euclid_zero (m a b : Nat) : euclid 0 m a b = 0 := by
  rw [euclid]
  by_cases hm : 0 < m
  · simp [hm, triangle, Nat.mod_lt b hm]
  · simp [hm]

theorem leftLess_eq (m : Nat) (x y : Word) (n : Nat) :
    leftLess m x y n = fastLess m x y n := by
  by_cases hn : n = 0
  · subst n
    simp [leftLess, fastLess, euclid_zero, triangle]
  · simp [leftLess, hn, fastLess, Nat.sub_sub]

private theorem tally_bound (p : Nat → Bool) (n : Nat) : tally p n ≤ n := by
  induction n with
  | zero => simp [tally]
  | succ n ih =>
    simp only [tally]
    cases p n <;> simp <;> omega

structure LessInput (m : Nat) (x y : Word) (n : Nat) : Prop where
  modulusPositive : 0 < m
  modulusBound : m ≤ b64
  countBound : n ≤ b32
  xSeed : x.seed < m
  xSlope : x.slope < m
  ySeed : y.seed < m
  ySlope : y.slope < m

theorem difference_bounds {m : Nat} {x y : Word} {n : Nat} (h : LessInput m x y n) :
    y.seed ≤ x.seed+m ∧ y.slope ≤ x.slope+m ∧
      x.seed+m < b65 ∧ x.slope+m < b65 ∧
      (liftDiff m x y).seed < 2*m ∧ (liftDiff m x y).slope < 2*m := by
  have x0 := h.xSeed
  have x1 := h.xSlope
  have y0 := h.ySeed
  have y1 := h.ySlope
  have m := h.modulusBound
  have two : 2*b64 = b65 := by decide
  change y.seed ≤ x.seed+_ ∧ y.slope ≤ x.slope+_ ∧
    x.seed+_ < b65 ∧ x.slope+_ < b65 ∧ x.seed+_-y.seed < 2*_ ∧ x.slope+_-y.slope < 2*_
  omega

theorem count_floor_inputs {m0 : Nat} {x y : Word} {n : Nat} (h : LessInput m0 x y n)
    (nonempty : 0 < n) :
    let d := liftDiff m0 x y
    (FloorState.mk n m0 x.slope x.seed 0).Inv (spec n m0 x.slope x.seed) ∧
    (FloorState.mk n m0 y.slope y.seed 0).Inv (spec n m0 y.slope y.seed) ∧
    (FloorState.mk n m0 d.slope d.seed 0).Inv (spec n m0 d.slope d.seed) := by
  have m := h.modulusPositive
  have make (a b : Nat) (aBound : a < 2*m0) (bBound : b < 2*m0) :=
    FloorState.init nonempty h.countBound m h.modulusBound aBound bBound
  have d := difference_bounds h
  have ax := h.xSlope
  have bx := h.xSeed
  have ay := h.ySlope
  have byy := h.ySeed
  exact ⟨make x.slope x.seed (by omega) (by omega),make y.slope y.seed (by omega) (by omega),
    make _ _ d.2.2.2.2.2 d.2.2.2.2.1⟩

/-- Separate addition bounds and both no-borrow conditions. A bound just
on the final cancellation would not justify this Rust expression. -/
theorem leftLess_grouping {m : Nat} {x y : Word} {n : Nat} (h : LessInput m x y n) :
    let d := liftDiff m x y
    let fx := euclid n m x.slope x.seed
    let fy := euclid n m y.slope y.seed
    let fd := euclid n m d.slope d.seed
    let sum1 := fx + triangle n
    let sum2 := sum1 + n
    n*(n-1) ≤ b64 ∧ fx ≤ b65 ∧ fy ≤ b65 ∧ fd ≤ b65 ∧
      sum1 < b128 ∧ sum2 < b128 ∧
      fy ≤ sum2 ∧ fd ≤ sum2-fy ∧
      sum2-fy-fd = tally (fun k => decide (x.value m k < y.value m k)) n := by
  dsimp only
  have mPos := h.modulusPositive
  simp only [DyadicFloorSum.exact _ _ _ _ mPos]
  have ax := h.xSlope
  have bx := h.xSeed
  have ay := h.ySlope
  have byy := h.ySeed
  have m0 := h.modulusPositive
  have d := difference_bounds h
  have aa := funded_sum h.countBound m0 (show x.slope < 2*m by omega) (show x.seed < 2*m by omega)
  have bb := funded_sum h.countBound m0 (show y.slope < 2*m by omega) (show y.seed < 2*m by omega)
  have dd := funded_sum h.countBound m0 d.2.2.2.2.2 d.2.2.2.2.1
  have exact := SodsMovingWord.less_balance m0 x y byy ay n
  have prod := funded_square h.countBound
  have triangleBound : triangle n ≤ n*(n-1) := Nat.div_le_self _ _
  have countBound := h.countBound
  have capacity : b65+b64+b32 < b128 := by decide
  omega

theorem count_narrow_and_complement {m : Nat} {x y : Word} {n : Nat}
    (h : LessInput m x y n) (strict : Bool) :
    leftLess m x y n ≤ n ∧ leftLess m x y n < b64 ∧
      (if strict then leftLess m x y n else n-leftLess m x y n) < b64 ∧
      (BitVec.ofNat 64 (leftLess m x y n)).toNat = leftLess m x y n := by
  have exact := SodsMovingWord.fastLess_eq_reference h.modulusPositive x y n
  have spec := SodsMovingWord.referenceLess_exact h.modulusPositive x y h.ySeed h.ySlope n
  have fit : leftLess m x y n ≤ n := by
    rw [leftLess_eq, exact, spec]
    apply tally_bound
  have bound := h.countBound
  have size : b32 < b64 := by decide
  have wide : leftLess m x y n < b64 := by omega
  refine ⟨fit,wide,?_,Nat.mod_eq_of_lt wide⟩
  cases strict <;> simp only [Bool.false_eq_true, if_false, if_true] <;> omega

theorem comparison_machine_count {half : Nat} (positive : 0 < half) (width : 2*half ≤ b64)
    (cmp : Comparison) (x y : Word) (n : Nat) (bound : n ≤ b32) :
    let a := (cmp.orient half x y).1
    let b := (cmp.orient half x y).2
    let less := leftLess (2*half) a b n
    LessInput (2*half) a b n ∧ less ≤ n ∧
      (if cmp.wantLess then less else n-less) = tally (cmp.holds half x y) n := by
  dsimp only
  have m : 0 < 2*half := by omega
  have right := SodsMovingWord.orient_bound cmp positive x y
  have left : (cmp.orient half x y).1.seed < 2*half ∧ (cmp.orient half x y).1.slope < 2*half := by
    cases rev : cmp.reverse <;> simp [Comparison.orient, rev, Word.normalize, Nat.mod_lt _ m]
  have h : LessInput (2*half) (cmp.orient half x y).1 (cmp.orient half x y).2 n :=
    ⟨m,width,bound,left.1,left.2,right.1,right.2⟩
  refine ⟨h,(count_narrow_and_complement h cmp.wantLess).1,?_⟩
  simpa only [leftLess_eq, Comparison.count] using cmp.count_exact positive x y n

/-- The unsigned Rust has_match comparison is exact in either orientation.
No signed intermediate is cast or compared here. -/
theorem has_match_iff {n less : Nat} (valid : less ≤ n) (strict : Bool) :
    (if strict then less ≠ 0 else less < n) ↔
      0 < (if strict then less else n-less) := by
  cases strict <;> simp only [Bool.false_eq_true, if_false, if_true] <;> omega

/-- All arithmetic in the lower-midpoint rank probe and returned hi-1.
Each funded window can include at most 2^32 ranks. -/
theorem first_probe (lo hi : Nat) (alive : 1 ≤ lo) (separated : 1 < hi-lo) (funded : hi ≤ b32) :
    let middle := lo+(hi-lo)/2
    lo ≤ hi ∧ hi-lo < b64 ∧ lo < middle ∧ middle < hi ∧ middle < b64 := by
  have size : b32 < b64 := by decide
  omega

theorem first_rank (hi n : Nat) (positive : 0 < hi) (inside : hi ≤ n) (funded : n ≤ b32) :
    1 ≤ hi ∧ hi-1 < n ∧ hi-1 < b64 := by
  have size : b32 < b64 := by decide
  omega

theorem first_rebase (lo hi offset : Nat) (ordered : lo ≤ hi) (width : hi < b32)
    (hit : offset < hi-lo+1) :
    hi-lo+1 ≤ b32 ∧ lo+offset ≤ hi ∧ lo+offset < b64 := by
  have size : b32 < b64 := by decide
  omega

private theorem exact_encode (w : Nat) {x : Nat} (fit : x < 2^w) :
    (BitVec.ofNat w x).toNat = x := Nat.mod_eq_of_lt fit

private theorem add_matches {x y : BitVec w} {a b : Nat}
    (hx : x.toNat = a) (hy : y.toNat = b) (fit : a+b < 2^w) :
    (x+y).toNat = a+b := by
  exact (BitVec.toNat_add_of_lt (by simpa only [hx,hy] using fit)).trans (by rw [hx,hy])

private theorem mul_matches {x y : BitVec w} {a b : Nat}
    (hx : x.toNat = a) (hy : y.toNat = b) (fit : a*b < 2^w) :
    (x*y).toNat = a*b := by
  exact (BitVec.toNat_mul_of_lt (by simpa only [hx,hy] using fit)).trans (by rw [hx,hy])

private theorem sub_matches {x y : BitVec w} {a b : Nat}
    (hx : x.toNat = a) (hy : y.toNat = b) (noBorrow : b ≤ a) :
    (x-y).toNat = a-b := by
  have le : y ≤ x := BitVec.le_def.mpr (by simpa only [hx,hy] using noBorrow)
  exact (BitVec.toNat_sub_of_le le).trans (by rw [hx,hy])

private theorem div_matches {x y : BitVec w} {a b : Nat} (hx : x.toNat = a) (hy : y.toNat = b) :
    (x/y).toNat = a/b := by rw [BitVec.toNat_udiv, hx, hy]

private theorem mod_matches {x y : BitVec w} {a b : Nat} (hx : x.toNat = a) (hy : y.toNat = b) :
    (x%y).toNat = a%b := by rw [BitVec.toNat_umod, hx, hy]

namespace FloorState

structure WideRound where
  acc : BitVec 128
  top : BitVec 128
  continues : Bool
  nextN : BitVec 128
  nextM : BitVec 128
  nextA : BitVec 128
  nextB : BitVec 128

/-- One arithmetic round interpreted with actual 128-bit modular unsigned
operations. The four next fields are used only if continues is true. -/
def round128 (v : FloorState) : WideRound :=
  let n := BitVec.ofNat 128 v.n
  let m := BitVec.ofNat 128 v.m
  let a := BitVec.ofNat 128 v.a
  let b := BitVec.ofNat 128 v.b
  let acc := BitVec.ofNat 128 v.acc + (n*(n-1)/2*(a/m) + n*(b/m))
  let a0 := a%m
  let top := a0*n+b%m
  ⟨acc,top,decide (m ≤ top),top/m,a0,m,top%m⟩

theorem round128_exact {v : FloorState} {total : Nat} (h : v.Inv total) :
    let r := v.round128
    r.acc.toNat = v.accumulated ∧ r.top.toNat = v.top ∧ r.continues = decide (v.m ≤ v.top) ∧
    r.nextN.toNat = v.next.n ∧ r.nextM.toNat = v.next.m ∧
    r.nextA.toNat = v.next.a ∧ r.nextB.toNat = v.next.b := by
  dsimp only
  let N := BitVec.ofNat 128 v.n
  let M := BitVec.ofNat 128 v.m
  let A := BitVec.ofNat 128 v.a
  let B := BitVec.ofNat 128 v.b
  let Sum := BitVec.ofNat 128 v.acc
  have fits := (machine_safe h).2.2
  have n : N.toNat = v.n := exact_encode 128 (fits _ (by simp [machineValues]))
  have m : M.toNat = v.m := exact_encode 128 (fits _ (by simp [machineValues]))
  have a : A.toNat = v.a := exact_encode 128 (fits _ (by simp [machineValues]))
  have b : B.toNat = v.b := exact_encode 128 (fits _ (by simp [machineValues]))
  have acc : Sum.toNat = v.acc := exact_encode 128 (fits _ (by simp [machineValues]))
  have nm := sub_matches n (show (1 : BitVec 128).toNat = 1 by decide) h.nPos
  have raw := mul_matches n nm (fits _ (by simp [machineValues]))
  have tri := div_matches raw (show (2 : BitVec 128).toNat = 2 by decide)
  have qa := div_matches a m
  have qb := div_matches b m
  have pa := mul_matches tri qa (fits v.firstProduct (by simp [machineValues]))
  have pb := mul_matches n qb (fits v.secondProduct (by simp [machineValues]))
  have strips := add_matches pa pb (fits v.stripPaid (by simp [machineValues]))
  have updated := add_matches acc strips (fits v.accumulated (by simp [machineValues]))
  have ra := mod_matches a m
  have rb := mod_matches b m
  have topProduct := mul_matches ra n (fits v.topProduct (by simp [machineValues]))
  have top := add_matches topProduct rb (fits v.top (by simp [machineValues]))
  refine ⟨updated,top,?_,div_matches top m,ra,m,mod_matches top m⟩
  change decide (M ≤ A%M*N+B%M) = decide (v.m ≤ v.top)
  simp only [BitVec.le_def, m, top]
  rfl

end FloorState

/-- The three nonnegative wide sums cancel in exactly the same order as
the fixed-width operations, not just after an unbounded subtraction. -/
theorem count128_exact {m : Nat} {x y : Word} {n : Nat} (h : LessInput m x y n)
    (nonempty : 0 < n) :
    let d := liftDiff m x y
    let fx := BitVec.ofNat 128 (euclid n m x.slope x.seed)
    let fy := BitVec.ofNat 128 (euclid n m y.slope y.seed)
    let fd := BitVec.ofNat 128 (euclid n m d.slope d.seed)
    let k := BitVec.ofNat 128 n
    let value := fx+k*(k-1)/2+k-fy-fd
    value.toNat = tally (fun j => decide (x.value m j < y.value m j)) n ∧
      (BitVec.ofNat 64 value.toNat).toNat = value.toNat := by
  dsimp only
  let d := liftDiff m x y
  let X := euclid n m x.slope x.seed
  let Y := euclid n m y.slope y.seed
  let D := euclid n m d.slope d.seed
  let k := BitVec.ofNat 128 n
  have groups := leftLess_grouping h
  dsimp only at groups
  have small32 : b32 < b128 := by decide
  have small64 : b64 < b128 := by decide
  have small65 : b65 < b128 := by decide
  have kN : k.toNat = n := exact_encode 128 (Nat.lt_of_le_of_lt h.countBound small32)
  have k1 := sub_matches kN (show (1 : BitVec 128).toNat = 1 by decide) nonempty
  have raw := mul_matches kN k1 (Nat.lt_of_le_of_lt groups.1 small64)
  have tri := div_matches raw (show (2 : BitVec 128).toNat = 2 by decide)
  have ex : (BitVec.ofNat 128 X).toNat = X :=
    exact_encode 128 (Nat.lt_of_le_of_lt groups.2.1 small65)
  have ey : (BitVec.ofNat 128 Y).toNat = Y :=
    exact_encode 128 (Nat.lt_of_le_of_lt groups.2.2.1 small65)
  have ed : (BitVec.ofNat 128 D).toNat = D :=
    exact_encode 128 (Nat.lt_of_le_of_lt groups.2.2.2.1 small65)
  have sum1 := add_matches ex tri groups.2.2.2.2.1
  have sum2 := add_matches sum1 kN groups.2.2.2.2.2.1
  have minusY := sub_matches sum2 ey groups.2.2.2.2.2.2.1
  have minusD := sub_matches minusY ed groups.2.2.2.2.2.2.2.1
  have tally := minusD.trans groups.2.2.2.2.2.2.2.2
  constructor
  · exact tally
  · rw [tally]
    exact exact_encode 64 (Nat.lt_of_le_of_lt
      (Nat.le_trans (tally_bound _ n) h.countBound) (by decide : b32 < b64))


/-- The final u64 count, including the complement used for weak order.
The u128 narrowing is exact, and the u64 complement cannot borrow. -/
theorem comparison_count64 {half : Nat} (positive : 0 < half) (width : 2*half ≤ b64)
    (cmp : Comparison) (x y : Word) (n : Nat) (funded : n ≤ b32) :
    let a := (cmp.orient half x y).1
    let b := (cmp.orient half x y).2
    let less := leftLess (2*half) a b n
    let value := if cmp.wantLess then BitVec.ofNat 64 less
                  else BitVec.ofNat 64 n - BitVec.ofNat 64 less
    value.toNat = tally (cmp.holds half x y) n := by
  dsimp only
  let less := leftLess (2*half) (cmp.orient half x y).1 (cmp.orient half x y).2 n
  have exact := comparison_machine_count positive width cmp x y n funded
  have rank : n < b64 := Nat.lt_of_le_of_lt funded (by decide : b32 < b64)
  have num : less ≤ n := exact.2.1
  have narrowed := exact_encode 64 (Nat.lt_of_le_of_lt num rank)
  cases predicate : cmp.wantLess with
  | true =>
    simp only [predicate, if_true] at exact ⊢
    exact narrowed.trans exact.2.2
  | false =>
    simp only [predicate, Bool.false_eq_true, if_false] at exact ⊢
    exact (sub_matches (exact_encode 64 rank) narrowed num).trans exact.2.2

/-! ## Funded weight arithmetic

The successful verifier supplies the positive short length L-gap. The
entry grant is u32, but an *unfunded probe* can still produce L*n wider
than the grant. Both products are checked against u64 separately; the
output narrowing is justified only at the maximal affordable rank or
below it. The count here is the already proved moving-word count.
-/

namespace FundedWeight

open SodsMovingWord (Tail)
open SodsWeightedPaid (Law)

/-- At successful verification both indices are in the witnessed trace
and the short branch skips at least one tick. The two u32 subtractions
and join's conversion from a bounded trace index are exact. -/
theorem fork_join (long fork join : Nat) (maximum : long ≤ 24)
    (ahead : fork+1 < join) (inside : join < long) :
    fork < b32 ∧ fork+1 < b32 ∧ join < b32 ∧
      fork ≤ join ∧ 1 ≤ join-fork ∧ 0 < join-fork-1 ∧ join-fork-1 < long := by
  have word : 24 < b32 := by decide
  omega

theorem rank_window (long gap budget : Nat) (positive : gap < long) :
    0 < long-gap ∧ budget/long ≤ budget/(long-gap) ∧ budget/(long-gap) ≤ budget := by
  have short : 0 < long-gap := by omega
  exact ⟨short,Nat.div_le_div_left (Nat.sub_le _ _) short,Nat.div_le_self _ _⟩

theorem upper_probe (lo hi : Nat) (ordered : lo < hi) (funded : hi < b32) :
    let d := hi-lo
    let half := (d+1)/2
    let probe := lo+half
    d/2+(if d%2 = 0 then 0 else 1) = half ∧
      d+1 ≤ b32 ∧ lo < probe ∧ probe ≤ hi ∧
      1 ≤ probe ∧ lo ≤ probe-1 ∧ probe-1 < hi ∧ probe < b64 := by
  dsimp only
  have upto : b32 < b64 := by decide
  by_cases even : (hi-lo)%2 = 0
  · simp only [if_pos even]
    omega
  · simp only [if_neg even]
    omega

/-- Direct repr of the Rust evaluated grouping, even for an unfunded
probe. The original word budget bounds the *rank*, not necessarily L*n. -/
def paid64 (long gap n count : Nat) : BitVec 64 :=
  BitVec.ofNat 64 long * BitVec.ofNat 64 n - BitVec.ofNat 64 gap * BitVec.ofNat 64 count

theorem paid64_exact {long gap budget n count : Nat}
    (lengthWord : long < b32) (positive : gap < long)
    (grant : budget < b32) (inside : n ≤ budget/(long-gap)) (selected : count ≤ n) :
    n < b32 ∧ count < b32 ∧ long*n < b64 ∧ gap*count < b64 ∧
      gap*count ≤ long*n ∧ (paid64 long gap n count).toNat = long*n-gap*count := by
  have nk : n < b32 := Nat.lt_of_le_of_lt (Nat.le_trans inside (rank_window long gap budget positive).2.2) grant
  have ck : count < b32 := Nat.lt_of_le_of_lt selected nk
  have longProduct := Nat.mul_le_mul (show long ≤ b32-1 by omega) (show n ≤ b32-1 by omega)
  have cutProduct := Nat.mul_le_mul (show gap ≤ b32-1 by omega) (show count ≤ b32-1 by omega)
  have square : (b32-1)*(b32-1) < b64 := by decide
  have fullBound := Nat.lt_of_le_of_lt longProduct square
  have cutBound := Nat.lt_of_le_of_lt cutProduct square
  have compare : gap*count ≤ long*n := Nat.mul_le_mul (Nat.le_of_lt positive) selected
  have wider : b32 < b64 := by decide
  have width (a : Nat) (ha : a < b32) : (BitVec.ofNat 64 a).toNat = a :=
    exact_encode 64 (Nat.lt_trans ha wider)
  have lhs := mul_matches (width long lengthWord) (width n nk) fullBound
  have rhs := mul_matches (width gap (by omega)) (width count ck) cutBound
  exact ⟨nk,ck,fullBound,cutBound,compare,sub_matches lhs rhs compare⟩

/-- The peeled count is at most one, and only exists at origin=1 with a
nonempty prefix. Neither origin+1 nor the addition of the tail count
wraps, and no unfunded slope is needed to show these arithmetic bounds. -/
theorem tail_count_words {S : Type u} {law : Law S} {s : S} {horizon : Nat}
    (tail : Tail law s horizon) {n : Nat} (funded : n ≤ horizon) (bound : n < b32) :
    tail.origin+1 < b64 ∧ n-tail.origin < b32 ∧
      tail.count n ≤ n ∧ (BitVec.ofNat 64 (tail.count n)).toNat = tail.count n := by
  have origin := tail.origin_bound
  have size : b32 < b64 := by decide
  have size2 : 2 < b64 := by decide
  have count : tail.count n ≤ n := by rw [tail.count_exact funded]; exact law.hits_le s n
  have countWide : tail.count n < b64 := by omega
  exact ⟨by omega,by omega,count,exact_encode 64 countWide⟩

theorem tail_count_add64 {S : Type u} {law : Law S} {s : S} {horizon : Nat}
    (tail : Tail law s horizon) {n : Nat} (funded : n ≤ horizon) (bound : n < b32) :
    let rankZero := tail.initialCount n
    let rest := tail.comparison.count tail.half tail.lhs tail.rhs (n-tail.origin)
    (BitVec.ofNat 64 rankZero + BitVec.ofNat 64 rest).toNat = law.hits s n := by
  dsimp only
  have h := tail_count_words tail funded bound
  have totalFit : tail.count n < b64 :=
    Nat.lt_of_le_of_lt h.2.2.1 (Nat.lt_trans bound (by decide : b32 < b64))
  change tail.initialCount n +
    tail.comparison.count tail.half tail.lhs tail.rhs (n-tail.origin) < b64 at totalFit
  have firstFit := Nat.lt_of_le_of_lt (Nat.le_add_right _ _) totalFit
  have tailFit := Nat.lt_of_le_of_lt (Nat.le_add_left _ _) totalFit
  exact (add_matches (exact_encode 64 firstFit) (exact_encode 64 tailFit) totalFit).trans
    (tail.count_exact funded)

theorem tail_paid64 {S : Type u} {law : Law S} {s : S} {horizon : Nat}
    (tail : Tail law s horizon) {budget n : Nat} (lengthWord : law.long < b32)
    (grant : budget < b32) (arithmetic : n ≤ budget/(law.long-law.gap)) (semantic : n ≤ horizon) :
    law.long*n < b64 ∧ law.gap*tail.count n < b64 ∧
      (paid64 law.long law.gap n (tail.count n)).toNat = law.paid s n := by
  have chosen : tail.count n ≤ n := by rw [tail.count_exact semantic]; exact law.hits_le s n
  have h := paid64_exact lengthWord law.positive grant arithmetic chosen
  refine ⟨h.2.2.1,h.2.2.2.1,?_⟩
  simpa only [Law.paid, tail.count_exact semantic] using h.2.2.2.2.2

theorem terminal_keep (complete rank : Nat) (nonempty : 0 < complete)
    (event : rank ≤ complete-1) (funded : complete < b32) :
    1 ≤ complete ∧ rank+1 ≤ complete ∧ (rank+1)-1 = rank ∧ rank+1 < b32 := by omega

/-- Narrow after selecting a funded prefix, not while probing. The
terminal arm is retained and only keep.saturating_sub(1) is skipped. -/
theorem cut_casts {S : Type u} {law : Law S} {s : S} {horizon : Nat}
    (tail : Tail law s horizon) {budget complete keep : Nat} (terminal : Bool)
    (lengthWord : law.long < b32) (grant : budget < b32) (completeAtMost : complete ≤ horizon)
    (searchWindow : complete ≤ budget/(law.long-law.gap))
    (completeFunded : law.paid s complete ≤ budget) (keepBound : keep ≤ complete) :
    let skipped := keep-1
    let skippedPaid := (paid64 law.long law.gap skipped (tail.count skipped)).toNat
    let paid := if terminal then (paid64 law.long law.gap keep (tail.count keep)).toNat else budget
    skippedPaid ≤ paid ∧ paid ≤ budget ∧
      (BitVec.ofNat 32 skippedPaid).toNat = skippedPaid ∧ (BitVec.ofNat 32 paid).toNat = paid := by
  dsimp only
  have kInside := Nat.le_trans keepBound completeAtMost
  have kProbe := Nat.le_trans keepBound searchWindow
  have skippedRank : keep-1 ≤ keep := Nat.sub_le _ _
  rw [(tail_paid64 tail lengthWord grant (Nat.le_trans skippedRank kProbe) (Nat.le_trans skippedRank kInside)).2.2,
    (tail_paid64 tail lengthWord grant kProbe kInside).2.2]
  have sc := law.paid_mono s skippedRank
  have kc := law.paid_mono s keepBound
  have skippedWord : law.paid s (keep-1) < b32 := by omega
  have keepWord : law.paid s keep < b32 := by omega
  cases terminal with
  | false =>
    simp only [Bool.false_eq_true, if_false]
    exact ⟨by omega,Nat.le_refl _,exact_encode 32 skippedWord,exact_encode 32 grant⟩
  | true =>
    simp only [if_true]
    exact ⟨sc,by omega,exact_encode 32 skippedWord,exact_encode 32 keepWord⟩

/-- All additions and intervening subtraction when applying a validated
plan fit the grant. The published debit is old+paid, not old+skipped+paid. -/
theorem patch_debit (budget old skipped paid : Nat) (grant : budget < b32)
    (before : old ≤ budget) (short : skipped ≤ paid) (whole : paid ≤ budget-old) :
    old+skipped < b32 ∧ paid-skipped < b32 ∧
      (old+skipped)+(paid-skipped) = old+paid ∧ old+paid ≤ budget := by omega

end FundedWeight

/-! ### Hand-checkable boundary values

With n = 2^32 and a = b = M-1, M = 2^64, the first transposed
quotient is n: (M-1)n+(M-1) lies in [Mn,M(n+1)). Two words
starting at M-1 and 1 with strides 1 and 2 compare false then true
across wrap. A full u32 grant with every short choice costs exactly
the grant when L=24 and gap=23, although both raw products exceed u32.
-/
#guard (FloorState.round128 ⟨b32,b64,b64-1,b64-1,0⟩).nextN.toNat == b32
#guard leftLess b64 ⟨b64-1,1⟩ ⟨1,2⟩ 2 == 1
#guard (FundedWeight.paid64 24 23 (b32-1) (b32-1)).toNat == b32-1

end SodsWordArithmetic

#print axioms SodsWordArithmetic.FloorState.every_reached_floor_step
#print axioms SodsWordArithmetic.FloorState.round128_exact
#print axioms SodsWordArithmetic.count128_exact
#print axioms SodsWordArithmetic.comparison_count64
#print axioms SodsWordArithmetic.FundedWeight.tail_count_add64
#print axioms SodsWordArithmetic.FundedWeight.tail_paid64
#print axioms SodsWordArithmetic.FundedWeight.cut_casts
