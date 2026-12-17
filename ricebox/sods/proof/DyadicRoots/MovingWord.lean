import DyadicRoots.FloorSum
import DyadicRoots.WeightedPaid

namespace OrderedWordFloor

/-- For positive modulus, one comparison equals a signed difference of floors. -/
theorem indicator_eq_floors (x y m : Int) (hm : 0 < m) :
    (if x % m < y % m then 1 else 0 : Int) =
      x / m - y / m - (x - y) / m := by
  have hm0 : m ≠ 0 := by omega
  have hx0 := Int.emod_nonneg x hm0
  have hy0 := Int.emod_nonneg y hm0
  have hx1 := Int.emod_lt_of_pos x hm
  have hy1 := Int.emod_lt_of_pos y hm
  have split : x - y = (x % m - y % m) + (x / m - y / m) * m := by
    rw [Int.sub_mul]
    have hx := Int.emod_add_ediv_mul x m
    have hy := Int.emod_add_ediv_mul y m
    omega
  have qsplit : (x - y) / m = (x % m - y % m) / m + (x / m - y / m) := by
    rw [split, Int.add_mul_ediv_right _ _ hm0]
  rw [qsplit]
  split
  · rename_i h
    have hneg : (x % m - y % m) / m = -1 :=
      Int.ediv_eq_neg_one_of_neg_of_le (by omega) (by omega)
    rw [hneg]
    omega
  · rename_i h
    have hzero : (x % m - y % m) / m = 0 :=
      Int.ediv_eq_zero_of_lt (by omega) (by omega)
    rw [hzero]
    omega

def prefixSum (f : Nat → Int) : Nat → Int
  | 0 => 0
  | n+1 => prefixSum f n + f n

/-- The identity may be summed over any finite prefix, not only affine words. -/
theorem prefix_eq_floors (x y : Nat → Int) (m : Int) (hm : 0 < m) (n : Nat) :
    prefixSum (fun k => if x k % m < y k % m then 1 else 0) n =
      prefixSum (fun k => x k / m) n - prefixSum (fun k => y k / m) n -
        prefixSum (fun k => (x k - y k) / m) n := by
  induction n with
  | zero => simp [prefixSum]
  | succ n ih =>
    simp only [prefixSum]
    rw [ih, indicator_eq_floors _ _ _ hm]
    omega

end OrderedWordFloor

/-! # First events and finite prefix counts for moving words

The intercept and slope of each observed word may vary independently.
An order comparison is reduced to integer floors, then summed without
enumerating wrapping ranks. Signed order is the same after sign bias;
a weak order uses a reversed strict order with opposite polarity.
-/

namespace SodsMovingWord

structure Word where
  seed : Nat
  slope : Nat
  deriving DecidableEq

def Word.lift (x : Word) (k : Nat) : Nat := x.slope*k+x.seed

def Word.value (x : Word) (m k : Nat) : Nat := x.lift k % m

def Word.normalize (x : Word) (m bias : Nat) : Word :=
  ⟨(x.seed+bias)%m, x.slope%m⟩

theorem normalized_value (x : Word) (m bias k : Nat) :
    (x.normalize m bias).value m k = (x.value m k+bias)%m := by
  unfold Word.normalize Word.value Word.lift
  rw [Nat.add_mod_mod, Nat.mod_add_mod]
  rw [← Nat.mod_add_mod ((x.slope % m)*k) m (x.seed+bias)]
  rw [Nat.mod_mul_mod, Nat.mod_add_mod, Nat.add_assoc]

def signedDecode (half word : Nat) : Int :=
  if word < half then word else (word : Int) - (2*half : Nat)

theorem signed_bias {half word : Nat} (inside : word < 2*half) :
    (((word+half) % (2*half) : Nat) : Int) = signedDecode half word + (half : Int) := by
  by_cases low : word < half
  · have fits : word+half < 2*half := by omega
    simp [signedDecode, low, Nat.mod_eq_of_lt fits]
  · have carry : 2*half ≤ word+half := by omega
    have fits : word+half-2*half < 2*half := by omega
    rw [Nat.mod_eq_sub_mod carry, Nat.mod_eq_of_lt fits, signedDecode, if_neg low, Int.ofNat_sub carry]
    simp [Int.natCast_add] <;> omega

/-- The usual machine sign-bit XOR is exactly the modular bias. -/
theorem bias_xor (bits x : Nat) (inside : x < 2*2^bits) :
    x ^^^ (2^bits) = (x+2^bits) % (2*2^bits) := by
  let half := 2^bits
  change x ^^^ half = (x+half) % (2*half)
  change x < 2*half at inside
  have positive : 0 < half := Nat.two_pow_pos _
  have low : (x ^^^ half)%half = x%half := by
    dsimp [half]
    rw [Nat.xor_mod_two_pow, Nat.mod_self, Nat.xor_zero]
  have high : (x ^^^ half)/half = (x/half) ^^^ 1 := by
    dsimp [half]
    rw [Nat.xor_div_two_pow, Nat.div_self positive]
  have splitWord := Nat.mod_add_div (x ^^^ half) half
  rw [low, high] at splitWord
  by_cases lower : x < half
  · rw [Nat.mod_eq_of_lt (by omega : x+half < 2*half)]
    simp only [Nat.div_eq_of_lt lower, Nat.mod_eq_of_lt lower, Nat.zero_xor, Nat.mul_one] at splitWord
    exact splitWord.symm
  · have above : half ≤ x := by omega
    have rem : x-half < half := by omega
    have divOne : x/half = 1 := by
      rw [Nat.div_eq_sub_div positive above, Nat.div_eq_of_lt rem]
    have remainder : x%half = x-half := by
      rw [Nat.mod_eq_sub_mod above, Nat.mod_eq_of_lt rem]
    simp only [divOne, Nat.xor_self, Nat.mul_zero, Nat.add_zero, remainder] at splitWord
    rw [Nat.mod_eq_sub_mod (by omega : 2*half ≤ x+half),
      Nat.mod_eq_of_lt (by omega : x+half-2*half < 2*half)]
    omega

theorem Word.normalized_signed_bits (x : Word) (bits k : Nat) :
    (x.normalize (2*2^bits) (2^bits)).value (2*2^bits) k =
      x.value (2*2^bits) k ^^^ (2^bits) := by
  rw [normalized_value]
  exact (bias_xor bits _ (Nat.mod_lt _ (by have h := Nat.two_pow_pos bits; omega))).symm

structure Comparison where
  signed : Bool
  reverse : Bool
  wantLess : Bool
  deriving DecidableEq

inductive Relation where
  | lt | le | gt | ge
  deriving DecidableEq

def Comparison.forOrder (signed : Bool) : Relation → Comparison
  | .lt => ⟨signed, false, true⟩
  | .le => ⟨signed, true, false⟩
  | .gt => ⟨signed, true, true⟩
  | .ge => ⟨signed, false, false⟩

def score (signed : Bool) (half : Nat) (x : Word) (k : Nat) : Int :=
  let word := x.value (2*half) k
  if signed then signedDecode half word else word

def Relation.test (rel : Relation) (x y : Int) : Bool :=
  match rel with
  | .lt => decide (x < y)
  | .le => decide (x ≤ y)
  | .gt => decide (y < x)
  | .ge => decide (y ≤ x)

def Comparison.orient (cmp : Comparison) (half : Nat) (x y : Word) : Word × Word :=
  let bias := if cmp.signed then half else 0
  let x := x.normalize (2*half) bias
  let y := y.normalize (2*half) bias
  if cmp.reverse then (y,x) else (x,y)

def Comparison.holds (cmp : Comparison) (half : Nat) (x y : Word) (k : Nat) : Bool :=
  let (x,y) := cmp.orient half x y
  decide (x.value (2*half) k < y.value (2*half) k) == cmp.wantLess

private theorem normalized_score (positive : 0 < half) (x : Word) (signed : Bool) (k : Nat) :
    (((x.normalize (2*half) (if signed then half else 0)).value (2*half) k : Nat) : Int) =
      score signed half x k + (if signed then (half : Int) else 0) := by
  rw [normalized_value]
  cases signed
  · simp [score, Word.value]
  · exact signed_bias (Nat.mod_lt _ (by omega))

theorem holds_order {half : Nat} (positive : 0 < half) (signed : Bool) (rel : Relation)
    (x y : Word) (k : Nat) :
    (Comparison.forOrder signed rel).holds half x y k =
      rel.test (score signed half x k) (score signed half y k) := by
  let m := 2*half
  let a := x.normalize m (if signed then half else 0)
  let b := y.normalize m (if signed then half else 0)
  have ax := normalized_score positive x signed k
  have by' := normalized_score positive y signed k
  change (a.value m k : Int) = _ at ax
  change (b.value m k : Int) = _ at by'
  have ab : a.value m k < b.value m k ↔ score signed half x k < score signed half y k := by omega
  have ba : b.value m k < a.value m k ↔ score signed half y k < score signed half x k := by omega
  cases rel with
  | lt =>
    change (decide (a.value m k < b.value m k) == true) = decide _
    simp [ab]
  | le =>
    change (decide (b.value m k < a.value m k) == false) = decide _
    by_cases le : score signed half x k ≤ score signed half y k
    · have nlt : ¬ b.value m k < a.value m k := fun h => by have opp := ba.mp h; omega
      simp [le, nlt]
    · have lt : b.value m k < a.value m k := ba.mpr (by omega)
      simp [le, lt]
  | gt =>
    change (decide (b.value m k < a.value m k) == true) = decide _
    simp [ba]
  | ge =>
    change (decide (a.value m k < b.value m k) == false) = decide _
    by_cases le : score signed half y k ≤ score signed half x k
    · have nlt : ¬ a.value m k < b.value m k := fun h => by have opp := ab.mp h; omega
      simp [le, nlt]
    · have lt : a.value m k < b.value m k := ab.mpr (by omega)
      simp [le, lt]

def tally (hit : Nat → Bool) : Nat → Nat
  | 0 => 0
  | n+1 => tally hit n + (hit n).toNat

theorem tally_complement (hit : Nat → Bool) (n : Nat) :
    tally (fun j => !hit j) n + tally hit n = n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [tally]
    cases hit n <;> simp <;> omega

def liftDiff (m : Nat) (x y : Word) : Word :=
  ⟨x.seed+m-y.seed, x.slope+m-y.slope⟩

theorem indicator_balance {m : Nat} (positive : 0 < m) (x y : Word)
    (seed : y.seed < m) (slope : y.slope < m) (k : Nat) :
    (decide (x.value m k < y.value m k)).toNat +
      (y.lift k)/m + ((liftDiff m x y).lift k)/m = (x.lift k)/m + k+1 := by
  have seedOK : y.seed ≤ x.seed+m := by omega
  have slopeOK : y.slope ≤ x.slope+m := by omega
  have diff : ((liftDiff m x y).lift k : Int) =
      (x.lift k : Int) - (y.lift k : Int) + ((k : Int)+1)*(m : Int) := by
    simp only [liftDiff, Word.lift, Int.natCast_add, Int.natCast_mul,
      Int.ofNat_sub seedOK, Int.ofNat_sub slopeOK, Int.sub_mul, Int.add_mul, Int.one_mul]
    rw [Int.mul_comm (k : Int) (m : Int)]
    omega
  have qdiff : ((liftDiff m x y).lift k : Int) / (m : Int) =
      ((x.lift k : Int) - (y.lift k : Int)) / (m : Int) + (k : Int)+1 := by
    rw [diff, Int.add_mul_ediv_right _ _ (by omega : (m : Int) ≠ 0)]
    omega
  have identity := OrderedWordFloor.indicator_eq_floors (x.lift k : Int) (y.lift k : Int)
    (m : Int) (by omega)
  rw [← Int.natCast_emod, ← Int.natCast_emod] at identity
  change (if (x.value m k : Int) < (y.value m k : Int) then 1 else 0 : Int) = _ at identity
  rw [← Int.natCast_ediv] at qdiff
  rw [← Int.natCast_ediv, ← Int.natCast_ediv] at identity
  by_cases less : x.value m k < y.value m k
  · have castLess : (x.value m k : Int) < (y.value m k : Int) := by omega
    simp only [less, castLess, decide_true, Bool.toNat_true, if_true] at identity ⊢
    omega
  · have castLess : ¬ (x.value m k : Int) < (y.value m k : Int) := by omega
    simp only [less, castLess, decide_false, Bool.toNat_false, if_false] at identity ⊢
    omega

theorem less_balance {m : Nat} (positive : 0 < m) (x y : Word)
    (seed : y.seed < m) (slope : y.slope < m) (n : Nat) :
    tally (fun k => decide (x.value m k < y.value m k)) n +
      DyadicFloorSum.spec n m y.slope y.seed + DyadicFloorSum.spec n m (liftDiff m x y).slope (liftDiff m x y).seed =
      DyadicFloorSum.spec n m x.slope x.seed + DyadicFloorSum.triangle n+n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    have point := indicator_balance positive x y seed slope n
    simp only [Word.lift] at point
    simp only [tally, DyadicFloorSum.spec, DyadicFloorSum.triangle_succ]
    omega

/-- Nonnegative form of the three-floor-sums identity used by the ordered
clock. Cancellation is justified by less_balance, not by truncated
subtraction as a specification. -/
def referenceLess (m : Nat) (x y : Word) (n : Nat) : Nat :=
  let d := liftDiff m x y
  (DyadicFloorSum.spec n m x.slope x.seed + DyadicFloorSum.triangle n+n) -
    (DyadicFloorSum.spec n m y.slope y.seed + DyadicFloorSum.spec n m d.slope d.seed)

theorem referenceLess_exact {m : Nat} (positive : 0 < m) (x y : Word)
    (seed : y.seed < m) (slope : y.slope < m) (n : Nat) :
    referenceLess m x y n = tally (fun k => decide (x.value m k < y.value m k)) n := by
  have exact := less_balance positive x y seed slope n
  unfold referenceLess
  dsimp only
  omega

theorem orient_bound (cmp : Comparison) (positive : 0 < half) (x y : Word) :
    (cmp.orient half x y).2.seed < 2*half ∧ (cmp.orient half x y).2.slope < 2*half := by
  have m : 0 < 2*half := by omega
  cases reverse : cmp.reverse <;>
    simp [Comparison.orient, reverse, Word.normalize, Nat.mod_lt _ m]

def Comparison.reference (cmp : Comparison) (half : Nat) (x y : Word) (n : Nat) : Nat :=
  let (a,b) := cmp.orient half x y
  let less := referenceLess (2*half) a b n
  if cmp.wantLess then less else n-less

theorem comparison_reference_exact {half : Nat} (positive : 0 < half) (cmp : Comparison)
    (x y : Word) (n : Nat) :
    cmp.reference half x y n = tally (cmp.holds half x y) n := by
  let a := (cmp.orient half x y).1
  let b := (cmp.orient half x y).2
  let ltWord := fun k => decide (a.value (2*half) k < b.value (2*half) k)
  have bounds := orient_bound cmp positive x y
  have count := referenceLess_exact (by omega : 0 < 2*half) a b bounds.1 bounds.2 n
  change (if cmp.wantLess then referenceLess (2*half) a b n else n-referenceLess (2*half) a b n) =
    tally (fun k => ltWord k == cmp.wantLess) n
  change referenceLess (2*half) a b n = tally ltWord n at count
  rw [count]
  cases desired : cmp.wantLess with
  | false =>
    have flip : (fun k => ltWord k == false) = (fun k => !ltWord k) := by
      funext k
      cases ltWord k <;> rfl
    simp only [Bool.false_eq_true, if_false, flip]
    have both := tally_complement ltWord n
    omega
  | true => simp

/-- Executable count: the three sums use Euclidean transposition, not
the recursive definition of the finite prefix. -/
def fastLess (m : Nat) (x y : Word) (n : Nat) : Nat :=
  let d := liftDiff m x y
  (DyadicFloorSum.euclid n m x.slope x.seed + DyadicFloorSum.triangle n+n) -
    (DyadicFloorSum.euclid n m y.slope y.seed + DyadicFloorSum.euclid n m d.slope d.seed)

theorem fastLess_eq_reference {m : Nat} (positive : 0 < m) (x y : Word) (n : Nat) :
    fastLess m x y n = referenceLess m x y n := by
  simp only [fastLess, referenceLess, DyadicFloorSum.exact _ _ _ _ positive]

def Comparison.count (cmp : Comparison) (half : Nat) (x y : Word) (n : Nat) : Nat :=
  let (a,b) := cmp.orient half x y
  let less := fastLess (2*half) a b n
  if cmp.wantLess then less else n-less

theorem Comparison.count_exact {half : Nat} (positive : 0 < half) (cmp : Comparison)
    (x y : Word) (n : Nat) : cmp.count half x y n = tally (cmp.holds half x y) n := by
  have m : 0 < 2*half := by omega
  calc
    _ = cmp.reference half x y n := by
      simp only [count, reference, fastLess_eq_reference m]
    _ = _ := comparison_reference_exact positive cmp x y n

theorem tally_empty {hit : Nat → Bool} {n : Nat} (empty : tally hit n = 0) (j : Nat)
    (earlier : j < n) : hit j = false := by
  induction n with
  | zero => omega
  | succ n ih =>
    rw [tally] at empty
    by_cases old : j < n
    · exact ih (by omega) old
    · have equal : j = n := by omega
      subst j
      cases event : hit n with
      | false => rfl
      | true => simp [event] at empty

/-- The first matching attempt is the length of the longest empty prefix. -/
def firstFromCount (count : Nat → Nat) (horizon : Nat) : Option Nat :=
  let empty := SodsOrderedCut.affordable count horizon 0
  if empty < horizon then some empty else none

theorem firstFromCount_exact {cost : Nat → Nat} {event : Nat → Bool} {horizon : Nat}
    (counts : ∀ n, n ≤ horizon → cost n = tally event n) :
    SodsOrderedCut.First (fun k => event k = true) horizon (firstFromCount cost horizon) := by
  let k := SodsOrderedCut.affordable cost horizon 0
  have zero : cost 0 = 0 := counts 0 (Nat.zero_le _)
  have bounds := SodsOrderedCut.affordable_brackets zero horizon 0
  change k ≤ horizon ∧ cost k ≤ 0 ∧ (k = horizon ∨ 0 < cost (k+1)) at bounds
  have empty : tally event k = 0 := by
    have eq := counts k bounds.1
    have funded := bounds.2.1
    omega
  change SodsOrderedCut.First (fun j => event j = true) horizon (if k < horizon then some k else none)
  by_cases next : k < horizon
  · rw [if_pos next]
    have after : 0 < cost (k+1) := by
      cases bounds.2.2 with
      | inl equal => omega
      | inr funded => exact funded
    have count := counts (k+1) (Nat.succ_le_of_lt next)
    change cost (k+1) = tally event k + (event k).toNat at count
    have fires : event k = true := by
      cases happens : event k with
      | false => simp [happens, empty] at count; omega
      | true => rfl
    refine ⟨next, fires, ?_⟩
    intro j earlier h
    change event j = true at h
    rw [tally_empty empty j earlier] at h
    contradiction
  · rw [if_neg next]
    have equal : k = horizon := by have within := bounds.1; omega
    intro j earlier h
    change event j = true at h
    have quiet := tally_empty empty j (by omega)
    rw [quiet] at h
    contradiction

def Comparison.first (cmp : Comparison) (half : Nat) (x y : Word) (horizon : Nat) : Option Nat :=
  firstFromCount (cmp.count half x y) horizon

theorem Comparison.first_exact {half : Nat} (positive : 0 < half) (cmp : Comparison)
    (x y : Word) (horizon : Nat) :
    SodsOrderedCut.First (fun k => cmp.holds half x y k = true) horizon (cmp.first half x y horizon) :=
  firstFromCount_exact (fun n _ => cmp.count_exact positive x y n)

end SodsMovingWord

/-! ## Use the count on the actual paid horizon

The extractor must relate its comparison operands to the nominal orbit
on the funded region. That relation is not an assumption about the
count algorithm. At a one-lap transient the live entry choice is kept
separately; no tail sample replaces rank zero.
-/

namespace SodsMovingWord

open SodsWeightedPaid

universe u v w
variable {S : Type u} {E : Type v} {W : Type w}

structure Tail (law : Law S) (s : S) (horizon : Nat) where
  half : Nat
  positive : 0 < half
  comparison : Comparison
  lhs : Word
  rhs : Word
  origin : Nat
  origin_bound : origin ≤ 1
  observes : ∀ j, origin+j < horizon →
    law.chooseShort (law.orbit s (origin+j)) = comparison.holds half lhs rhs j

private theorem tally_congr (a b : Nat → Bool) (n : Nat)
    (agrees : ∀ j, j < n → a j = b j) : tally a n = tally b n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [tally, ih (fun j within => agrees j (by omega)), agrees n (by omega)]

private theorem hits_append (law : Law S) (s : S) (origin n : Nat) :
    law.hits s (origin+n) = law.hits s origin +
      tally (fun j => law.chooseShort (law.orbit s (origin+j))) n := by
  induction n with
  | zero => simp [tally]
  | succ n ih =>
    change law.hits s (origin+n) + (if law.chooseShort (law.orbit s (origin+n)) then 1 else 0) =
      law.hits s origin + (tally (fun j => law.chooseShort (law.orbit s (origin+j))) n +
        (law.chooseShort (law.orbit s (origin+n))).toNat)
    rw [ih, Nat.add_assoc]
    cases law.chooseShort (law.orbit s (origin+n)) <;> rfl

namespace Tail

variable {law : Law S} {s : S} {horizon : Nat}

def initialCount (tail : Tail law s horizon) (n : Nat) : Nat :=
  if 0 < tail.origin ∧ 0 < n then (law.chooseShort s).toNat else 0

def count (tail : Tail law s horizon) (n : Nat) : Nat :=
  tail.initialCount n + tail.comparison.count tail.half tail.lhs tail.rhs (n-tail.origin)

theorem count_exact (tail : Tail law s horizon) {n : Nat} (within : n ≤ horizon) :
    tail.count n = law.hits s n := by
  by_cases hasTail : tail.origin ≤ n
  · have initial : tail.initialCount n = law.hits s tail.origin := by
      have bound := tail.origin_bound
      have start : tail.origin = 0 ∨ tail.origin = 1 := by omega
      cases start with
      | inl atZero => simp [initialCount, atZero, Law.hits]
      | inr atOne =>
        have paid : 0 < n := by omega
        cases choice : law.chooseShort s <;> simp [initialCount, atOne, paid, Law.hits, Law.orbit, iterate, choice]
    have tailExact : tally (tail.comparison.holds tail.half tail.lhs tail.rhs) (n-tail.origin) =
        tally (fun j => law.chooseShort (law.orbit s (tail.origin+j))) (n-tail.origin) := by
      apply tally_congr
      exact fun j before => (tail.observes j (by omega)).symm
    have append := hits_append law s tail.origin (n-tail.origin)
    rw [Nat.add_sub_of_le hasTail] at append
    unfold count
    rw [initial, tail.comparison.count_exact tail.positive, tailExact, ← append]
  · have bound := tail.origin_bound
    have nonePaid : n = 0 := by omega
    subst n
    simp [count, initialCount, Law.hits, tail.comparison.count_exact tail.positive, tally]

theorem count_is_tally (tail : Tail law s horizon) {n : Nat} (within : n ≤ horizon) :
    tail.count n = tally (fun j => law.chooseShort (law.orbit s j)) n := by
  rw [tail.count_exact within]
  simpa [Law.hits] using hits_append law s 0 n

def first (tail : Tail law s horizon) (funded : Nat) : Option Nat :=
  firstFromCount tail.count (min funded horizon)

theorem first_exact (tail : Tail law s horizon) (funded : Nat) :
    SodsOrderedCut.First (fun j => law.chooseShort (law.orbit s j) = true)
      (min funded horizon) (tail.first funded) :=
  firstFromCount_exact fun _ inside => tail.count_is_tally (Nat.le_trans inside (Nat.min_le_right _ _))

/-- Only the count is supplied here. The nominal state query and correction
are still required to implement their explicit exact equations. -/
def paidQueries (tail : Tail law s horizon) (base : Nat → S) (adjust : Nat → S → S)
    (baseOK : ∀ n, n ≤ horizon → base n = law.orbit s n)
    (adjustOK : ∀ k x, adjust k x = law.shift k x) : Queries law s horizon where
  count := tail.count
  nominal := base
  correctState := adjust
  count_exact _ inside := tail.count_exact inside
  nominal_exact := baseOK
  correct_exact := adjustOK

theorem resume_exact {step : S → SodsPaidPrefix.Tick S E W}
    (tail : Tail law s horizon) (cert : Certificate law step)
    (base : Nat → S) (adjust : Nat → S → S)
    (baseOK : ∀ n, n ≤ horizon → base n = law.orbit s n)
    (adjustOK : ∀ k x, adjust k x = law.shift k x)
    (quiet : ∀ j, j < horizon → cert.quiet (law.orbit s j)) (fuel : Nat) :
    Queries.execute step (tail.paidQueries base adjust baseOK adjustOK) fuel =
      SodsPaidPrefix.run step fuel s :=
  Queries.execute_exact cert _ quiet fuel

theorem resume_at_departure {step : S → SodsPaidPrefix.Tick S E W}
    (cert : Certificate law step) {cap : Nat} {departure : Option Nat}
    (first : SodsOrderedCut.First (fun j => ¬ cert.quiet (law.orbit s j)) cap departure)
    (tail : Tail law s (departure.getD cap)) (base : Nat → S) (adjust : Nat → S → S)
    (baseOK : ∀ n, n ≤ departure.getD cap → base n = law.orbit s n)
    (adjustOK : ∀ k x, adjust k x = law.shift k x) (fuel : Nat) :
    Queries.execute step (tail.paidQueries base adjust baseOK adjustOK) fuel =
      SodsPaidPrefix.run step fuel s :=
  Queries.execute_at_departure cert cap first _ fuel

end Tail

-- Four-bit words: unsigned 14,15,0 against 2,4,6 first hit at rank 2.
-- Signed 7 then -8 against 0 first hit at rank 1, never inside rank 0.
#guard (Comparison.forOrder false .lt).count 8 ⟨14,1⟩ ⟨2,2⟩ 3 == 1
#guard (Comparison.forOrder false .lt).first 8 ⟨14,1⟩ ⟨2,2⟩ 3 == some 2
#guard (Comparison.forOrder true .lt).first 8 ⟨7,1⟩ ⟨0,0⟩ 2 == some 1
#guard (Comparison.forOrder true .lt).first 8 ⟨7,1⟩ ⟨0,0⟩ 1 == none
#guard (Comparison.forOrder false .le).count 8 ⟨15,3⟩ ⟨15,3⟩ 17 == 17

-- A live entry hit stays visible even if the affine tail never matches.
private def transientLaw : Law Nat where
  transfer := Nat.succ
  adjust := id
  chooseShort n := n == 0
  long := 2
  gap := 1
  positive := by decide
  commutes _ := rfl
  choiceInvariant _ := rfl

private theorem transient_orbit (n : Nat) : transientLaw.orbit 0 n = n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    change (transientLaw.orbit 0 n).succ = n.succ
    rw [ih]

private def transientTail : Tail transientLaw 0 5 where
  half := 8
  positive := by decide
  comparison := Comparison.forOrder false .lt
  lhs := ⟨1,0⟩
  rhs := ⟨0,0⟩
  origin := 1
  origin_bound := Nat.le_refl _
  observes j _ := by
    rw [transient_orbit]
    have nonzero : (1+j : Nat) ≠ 0 := by omega
    simp [transientLaw, Comparison.holds, Comparison.forOrder, Comparison.orient,
      Word.normalize, Word.value, Word.lift]

#guard transientTail.count 0 == 0
#guard transientTail.count 5 == 1
#guard transientTail.first 0 == none
#guard transientTail.first 5 == some 0

#print axioms OrderedWordFloor.indicator_eq_floors
#print axioms OrderedWordFloor.prefix_eq_floors
#print axioms holds_order
#print axioms Word.normalized_signed_bits
#print axioms Comparison.count_exact
#print axioms Comparison.first_exact
#print axioms Tail.count_exact
#print axioms Tail.first_exact
#print axioms Tail.resume_exact
#print axioms Tail.resume_at_departure

end SodsMovingWord
