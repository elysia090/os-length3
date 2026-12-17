import DyadicRoots.DyadicAlgebra

/-! # Executable monic division and one falling Horner sweep

Coefficients are stored from the constant term upwards. A monic divisor
stores only its lower coefficients, with its leading one represented by
the type. No coefficient division is involved. The scan adds one source
coefficient after multiplication by \(X-i\); a bounded remainder has
at most one new leading term to cancel.
-/
namespace PolyDivHorner

abbrev Poly := List Int

def eval : Poly → Int → Int
  | [], _ => 0
  | a :: p, x => a + x * eval p x

def polyAdd : Poly → Poly → Poly
  | [], q => q
  | a :: p, [] => a :: p
  | a :: p, b :: q => (a + b) :: polyAdd p q

def polyScale (a : Int) (p : Poly) : Poly := p.map (a * ·)

def polyMul : Poly → Poly → Poly
  | [], _ => []
  | a :: p, q => polyAdd (polyScale a q) (0 :: polyMul p q)

private theorem length_add (p q : Poly) :
    (polyAdd p q).length = max p.length q.length := by
  induction p generalizing q with
  | nil => simp [polyAdd]
  | cons a p ih =>
    cases q with
    | nil => simp [polyAdd]
    | cons b q =>
      simp only [polyAdd, List.length_cons, ih]
      omega

private theorem length_scale (a : Int) (p : Poly) :
    (polyScale a p).length = p.length := by simp [polyScale]

theorem eval_add (p q : Poly) (x : Int) :
    eval (polyAdd p q) x = eval p x + eval q x := by
  induction p generalizing q with
  | nil => simp [polyAdd, eval]
  | cons a p ih =>
    cases q with
    | nil => simp [polyAdd, eval]
    | cons b q =>
      simp only [polyAdd, eval, ih, Int.mul_add]
      omega

theorem eval_scale (a : Int) (p : Poly) (x : Int) :
    eval (polyScale a p) x = a * eval p x := by
  induction p with
  | nil => simp [polyScale, eval]
  | cons b p ih =>
    simp only [polyScale, List.map_cons, eval, Int.mul_add]
    change a*b + x*eval (polyScale a p) x = a*b + a*(x*eval p x)
    rw [ih, ← Int.mul_assoc, Int.mul_comm x a, Int.mul_assoc]

theorem eval_mul (p q : Poly) (x : Int) :
    eval (polyMul p q) x = eval p x * eval q x := by
  induction p with
  | nil => simp [polyMul, eval]
  | cons a p ih =>
    simp only [polyMul, eval_add, eval_scale, eval, Int.zero_add,
      Int.add_mul, ih, Int.mul_assoc]

private theorem eval_snoc (p : Poly) (a x : Int) :
    eval (p ++ [a]) x = eval p x + x^p.length*a := by
  induction p with
  | nil => simp [eval]
  | cons b p ih =>
    simp only [List.cons_append, List.length_cons, eval, ih, Int.mul_add,
      Int.pow_succ', Int.mul_assoc]
    omega

private theorem add_append (p q z : Poly) (small : p.length ≤ q.length) :
    polyAdd p (q ++ z) = polyAdd p q ++ z := by
  induction p generalizing q with
  | nil => simp [polyAdd]
  | cons a p ih =>
    cases q with
    | nil =>
      simp only [List.length_nil, List.length_cons] at small
      omega
    | cons b q =>
      simp only [List.cons_append, polyAdd]
      rw [ih q (by simp only [List.length_cons] at small; omega)]

private def splitLast : Poly → Poly × Int
  | [] => ([], 0)
  | [a] => ([], a)
  | a :: b :: tail =>
    let (p, c) := splitLast (b :: tail)
    (a :: p, c)

private theorem splitLast_spec (p : Poly) (positive : p ≠ []) :
    p = (splitLast p).1 ++ [(splitLast p).2] := by
  induction p with
  | nil => exact (positive rfl).elim
  | cons a p ih =>
    cases p with
    | nil => rfl
    | cons b p =>
      simp only [splitLast, List.cons_append]
      exact congrArg (List.cons a) (ih (by simp))

private theorem splitLast_snoc (p : Poly) (a : Int) :
    splitLast (p ++ [a]) = (p,a) := by
  induction p with
  | nil => rfl
  | cons b p ih =>
    cases p with
    | nil => rfl
    | cons c p =>
      change (b :: (splitLast ((c :: p) ++ [a])).1,
        (splitLast ((c :: p) ++ [a])).2) = (b :: c :: p, a)
      rw [ih]

structure Monic where
  lower : Poly

def Monic.degree (q : Monic) : Nat := q.lower.length

def Monic.coefficients (q : Monic) : Poly := q.lower ++ [1]

def Monic.at (q : Monic) (x : Int) : Int := eval q.coefficients x

/-- Only a nonempty coefficient list ending in one can enter. The
constant divisor one is valid; it always has zero remainder. -/
def monic? (p : Poly) : Option Monic :=
  if p = [] then none
  else if (splitLast p).2 = 1 then some ⟨(splitLast p).1⟩
  else none

theorem monic_exact {p : Poly} {q : Monic} :
    monic? p = some q ↔ p = q.coefficients := by
  constructor
  · intro ok
    by_cases hp : p = []
    · simp [monic?, hp] at ok
    · by_cases ha : (splitLast p).2 = 1
      · have hq : (⟨(splitLast p).1⟩ : Monic) = q := by
          simpa [monic?, hp, ha] using ok
        rw [← hq]
        calc
          p = (splitLast p).1 ++ [(splitLast p).2] := splitLast_spec p hp
          _ = _ := by simp [Monic.coefficients, ha]
      · simp [monic?, hp, ha] at ok
  · intro hp
    rw [hp]
    cases q with
    | mk lower =>
      have hn : lower ++ [1] ≠ [] := by simp
      simp [monic?, Monic.coefficients, hn, splitLast_snoc]

theorem monic_length (q : Monic) : q.coefficients.length = q.degree + 1 := by
  simp [Monic.coefficients, Monic.degree]

/-- (X-root) * p + a, used when no leading term can yet appear. -/
private def affine (root a : Int) (p : Poly) : Poly :=
  polyAdd (a :: p) (polyScale (-root) p)

private theorem affine_length (root a : Int) (p : Poly) :
    (affine root a p).length = p.length+1 := by
  simp only [affine, length_add, length_scale, List.length_cons]
  rw [Nat.max_eq_left (by omega)]

private theorem eval_affine (root a : Int) (p : Poly) (x : Int) :
    eval (affine root a p) x = a+(x-root)*eval p x := by
  simp only [affine, eval_add, eval_scale, eval, Int.sub_mul, Int.neg_mul]
  omega

/-- One quotient digit and the next remainder. A filled remainder has
length at most the divisor degree. In the filled case the leading
coefficient of (X-root)*r+a is the last coefficient of r. -/
def step (q : Monic) (root a : Int) (r : Poly) : Int × Poly :=
  if r.length < q.degree then (0, affine root a r)
  else
    if r = [] then (a, [])
    else
      let (p, c) := splitLast r
      (c, polyAdd (polyAdd (a :: p) (polyScale (-root) r)) (polyScale (-c) q.lower))

theorem step_short_digit (q : Monic) (root a : Int) (r : Poly)
    (small : r.length < q.degree) : (step q root a r).1 = 0 := by
  simp [step, small]

theorem step_length (q : Monic) (root a : Int) (r : Poly)
    (fit : r.length ≤ q.degree) :
    (step q root a r).2.length = min q.degree (r.length+1) := by
  by_cases short : r.length < q.degree
  · simp only [step, short, if_pos, affine_length]
    rw [Nat.min_eq_right (by omega)]
  · have full : r.length = q.degree := by omega
    by_cases empty : r = []
    · rw [empty]
      simp only [step, List.length_nil, if_true]
      have zero : q.degree = 0 := by simpa [empty] using full.symm
      simp [zero]
    · have decomp := congrArg List.length (splitLast_spec r empty)
      simp only [List.length_append, List.length_cons, List.length_nil, Nat.zero_add] at decomp
      simp only [step, short, empty, if_false, length_add, length_scale, List.length_cons]
      change max (max ((splitLast r).1.length+1) r.length) q.degree =
        min q.degree (r.length+1)
      rw [← decomp, full]
      simp

/-- Exact integer division identity for one affine Horner step. -/
theorem step_exact (q : Monic) (root a : Int) (r : Poly)
    (fit : r.length ≤ q.degree) (x : Int) :
    a+(x-root)*eval r x = q.at x*(step q root a r).1 + eval (step q root a r).2 x := by
  by_cases short : r.length < q.degree
  · simp [step, short, eval_affine]
  · have full : r.length = q.degree := by omega
    by_cases empty : r = []
    · have hn : q.lower = [] :=
        List.eq_nil_of_length_eq_zero (by simpa [Monic.degree,empty] using full.symm)
      simp [step, empty, Monic.degree, Monic.at, Monic.coefficients, hn, eval]
    · have sr := splitLast_spec r empty
      have len := congrArg List.length sr
      simp only [List.length_append, List.length_cons, List.length_nil, Nat.zero_add] at len
      let p := (splitLast r).1
      let c := (splitLast r).2
      have hp : a :: r = (a :: p) ++ [c] := congrArg (List.cons a) sr
      have hlen : (a :: p).length = q.lower.length := by
        change p.length+1 = q.degree
        exact len.symm.trans full
      have hx : a+x*eval r x = eval (a :: p) x + x^q.lower.length*c := by
        change eval (a :: r) x = _
        rw [hp, eval_snoc, hlen]
      have qx : q.at x = eval q.lower x + x^q.lower.length := by
        simp [Monic.at, Monic.coefficients, eval_snoc]
      simp only [step, short, empty, if_false]
      change a+(x-root)*eval r x =
        q.at x*c + eval (polyAdd (polyAdd (a :: p) (polyScale (-root) r))
          (polyScale (-c) q.lower)) x
      rw [qx, Int.add_mul, eval_add, eval_add, eval_scale, eval_scale,
        Int.sub_mul, Int.neg_mul, Int.neg_mul, Int.mul_comm (eval q.lower x) c]
      omega



/-! ## Source scan and exact division -/

/-- The unbounded denotation of the source coefficients. Choosing root
i gives the falling factorial basis; choosing zero gives monomials. -/
def evalAt (root : Nat → Int) : Poly → Nat → Int → Int
  | [], _, _ => 0
  | a :: p, i, x => a+(x-root i)*evalAt root p (i+1) x

def evalFalling (p : Poly) (x : Int) : Int :=
  evalAt (fun i => (i:Int)) p 0 x

private theorem evalAt_zero (p : Poly) (i : Nat) (x : Int) :
    evalAt (fun _ => 0) p i x = eval p x := by
  induction p generalizing i with
  | nil => rfl
  | cons a p ih => simp [evalAt, eval, ih]

/-- Index and reverse the coefficient stream once. Positions come from
the input traversal, not repeated length computations on its suffix. -/
def operands (p : Poly) (i : Nat) : List (Int × Nat) := (p.zipIdx i).reverse

theorem operands_length (p : Poly) (i : Nat) :
    (operands p i).length = p.length := by simp [operands]

private theorem operands_cons (a : Int) (p : Poly) (i : Nat) :
    operands (a :: p) i = operands p (i+1) ++ [(a,i)] := by
  simp [operands, List.zipIdx_cons]

/-- Remainder-only production scan. This state carries no quotient. -/
def remainder (q : Monic) (root : Nat → Int) (p : Poly) (i : Nat) : Poly :=
  (operands p i).foldl (fun r t => (step q (root t.2) t.1 r).2) []

/-- The additional state needed when the caller really wants a quotient;
it is not used by the large remainder-only sweep. -/
private def collect (q : Monic) (root : Nat → Int) (s : Poly × Poly)
    (t : Int × Nat) : Poly × Poly :=
  let next := step q (root t.2) t.1 s.2
  (if s.2.length < q.degree then [] else next.1 :: s.1, next.2)

def divideAt (q : Monic) (root : Nat → Int) (p : Poly) (i : Nat) : Poly × Poly :=
  (operands p i).foldl (collect q root) ([],[])

private theorem divide_cons (q : Monic) (root : Nat → Int) (a : Int) (p : Poly) (i : Nat) :
    divideAt q root (a :: p) i =
      collect q root (divideAt q root p (i+1)) (a,i) := by
  simp [divideAt, operands_cons, List.foldl_append]

theorem remainder_eq (q : Monic) (root : Nat → Int) (p : Poly) (i : Nat) :
    remainder q root p i = (divideAt q root p i).2 := by
  induction p generalizing i with
  | nil => rfl
  | cons a p ih =>
    rw [divide_cons]
    unfold remainder
    rw [operands_cons, List.foldl_append]
    change (step q (root i) a (remainder q root p (i+1))).2 =
      (step q (root i) a (divideAt q root p (i+1)).2).2
    rw [ih]

/-- Both output lengths and the exact division identity are obtained
from the actual fold. A dropped quotient digit is zero; this discharges
the link between the padded state and ordinary polynomial division. -/
theorem divideAt_spec (q : Monic) (root : Nat → Int) (p : Poly) (i : Nat) :
    let out := divideAt q root p i
    out.2.length = min q.degree p.length ∧
    out.1.length = p.length-q.degree ∧
    ∀ x, evalAt root p i x = q.at x*evalAt root out.1 i x + eval out.2 x := by
  induction p generalizing i with
  | nil => simp [divideAt, operands, evalAt, eval]
  | cons a p ih =>
    let s := divideAt q root p (i+1)
    let r := (step q (root i) a s.2).2
    let c := (step q (root i) a s.2).1
    have hs := ih (i+1)
    change s.2.length = min q.degree p.length ∧ s.1.length = p.length-q.degree ∧
      (∀ x, evalAt root p (i+1) x = q.at x*evalAt root s.1 (i+1) x + eval s.2 x) at hs
    have fit : s.2.length ≤ q.degree := by rw [hs.1]; omega
    have atMost := step_length q (root i) a s.2 fit
    have newLen : r.length = min q.degree (p.length+1) := by
      change (step q (root i) a s.2).2.length = _
      rw [atMost, hs.1]
      omega
    dsimp only
    rw [divide_cons]
    change (collect q root s (a,i)).2.length = min q.degree (p.length+1) ∧
      (collect q root s (a,i)).1.length = p.length+1-q.degree ∧
      ∀ x, evalAt root (a :: p) i x =
        q.at x*evalAt root (collect q root s (a,i)).1 i x + eval r x
    refine ⟨newLen, ?_, ?_⟩
    · by_cases short : s.2.length < q.degree
      · have shortP : p.length < q.degree := by rw [hs.1] at short; omega
        simp only [collect, short, if_true, List.length_nil]
        omega
      · have fullP : q.degree ≤ p.length := by rw [hs.1] at short; omega
        simp only [collect, short, if_false, List.length_cons, hs.2.1]
        omega
    · intro x
      have out : evalAt root (collect q root s (a,i)).1 i x =
          c + (x-root i)*evalAt root s.1 (i+1) x := by
        by_cases short : s.2.length < q.degree
        · have shortP : p.length < q.degree := by rw [hs.1] at short; omega
          have empty : s.1 = [] :=
            List.eq_nil_of_length_eq_zero (by rw [hs.2.1]; omega)
          have z : c = 0 := step_short_digit q (root i) a s.2 short
          simp [collect, short, empty, z, evalAt]
        · simp only [collect, short, if_false, evalAt]
          rfl
      have qStep : a+(x-root i)*eval s.2 x = q.at x*c + eval r x :=
        step_exact q (root i) a s.2 fit x
      calc
        evalAt root (a :: p) i x =
            a+(x-root i)*(q.at x*evalAt root s.1 (i+1) x + eval s.2 x) := by
          rw [evalAt, hs.2.2]
        _ = q.at x*((x-root i)*evalAt root s.1 (i+1) x) +
            (a+(x-root i)*eval s.2 x) := by
          rw [Int.mul_add, ← Int.mul_assoc, Int.mul_comm (x-root i) (q.at x), Int.mul_assoc]
          omega
        _ = _ := by rw [qStep, out, Int.mul_add]; omega

def divModMonic (p : Poly) (q : Monic) : Poly × Poly :=
  divideAt q (fun _ => 0) p 0

theorem divModMonic_exact (p : Poly) (q : Monic) :
    let (u,r) := divModMonic p q
    r.length < q.coefficients.length ∧ u.length = p.length-q.degree ∧
    ∀ x, eval p x = q.at x*eval u x + eval r x := by
  change (divModMonic p q).2.length < q.coefficients.length ∧
    (divModMonic p q).1.length = p.length-q.degree ∧
    ∀ x, eval p x = q.at x*eval (divModMonic p q).1 x + eval (divModMonic p q).2 x
  have hs := divideAt_spec q (fun _ => 0) p 0
  dsimp only at hs
  refine ⟨?_,hs.2.1,?_⟩
  · rw [divModMonic, hs.1, monic_length]
    omega
  · intro x
    simpa only [evalAt_zero] using hs.2.2 x

def hornerFallingMod (p : Poly) (m : Monic) : Poly :=
  remainder m (fun i => (i:Int)) p 0

theorem hornerFallingMod_exact (p : Poly) (m : Monic) :
    (hornerFallingMod p m).length = min m.degree p.length ∧
    ∃ s : Poly, s.length = p.length-m.degree ∧
      ∀ x, evalFalling p x = m.at x*evalFalling s x + eval (hornerFallingMod p m) x := by
  let out := divideAt m (fun i => (i:Int)) p 0
  have hs := divideAt_spec m (fun i => (i:Int)) p 0
  dsimp only at hs
  have eq : hornerFallingMod p m = out.2 :=
    remainder_eq m (fun i => (i:Int)) p 0
  rw [eq]
  exact ⟨hs.1,⟨out.1,hs.2.1,hs.2.2⟩⟩

/-! ## Construct Q² and use the one-sweep quotient shadow -/

/-- Multiplication of two monic polynomials; the leading one is not
materialized in the accumulated product. -/
private def productLower (q : Monic) : Poly → Poly
  | [] => q.lower
  | a :: p => polyAdd (polyScale a q.coefficients) (0 :: productLower q p)

private theorem product_length (q : Monic) (p : Poly) :
    (productLower q p).length = q.degree + p.length := by
  induction p with
  | nil => rfl
  | cons a p ih =>
    simp only [productLower, length_add, length_scale, List.length_cons, monic_length, ih]
    rw [Nat.max_eq_right (by omega)]
    omega

private theorem product_value (q : Monic) (p : Poly) (x : Int) :
    eval (productLower q p ++ [1]) x = q.at x * eval (p ++ [1]) x := by
  induction p with
  | nil => simp [productLower, Monic.at, Monic.coefficients, eval]
  | cons a p ih =>
    have fit : (polyScale a q.coefficients).length ≤ (0 :: productLower q p).length := by
      simp only [length_scale, monic_length, List.length_cons, product_length]
      omega
    simp only [productLower, List.cons_append]
    rw [← add_append (polyScale a q.coefficients) (0 :: productLower q p) [1] fit]
    simp only [eval_add, eval_scale, List.cons_append, eval, Int.zero_add, ih]
    change a*q.at x + x*(q.at x*eval (p ++ [1]) x) =
      q.at x*(a+x*eval (p ++ [1]) x)
    rw [Int.mul_add, Int.mul_comm (q.at x) a, ← Int.mul_assoc, Int.mul_comm x (q.at x),
      Int.mul_assoc]

def Monic.square (q : Monic) : Monic := ⟨productLower q q.lower⟩

theorem square_degree (q : Monic) : q.square.degree = 2*q.degree := by
  change (productLower q q.lower).length = _
  rw [product_length]
  change q.degree+q.degree = _
  omega

theorem square_value (q : Monic) (x : Int) : q.square.at x = q.at x*q.at x :=
  product_value q q.lower x

structure SquarePass where
  remSquare : Poly
  quotientShadow : Poly
  rem : Poly

/-- One source-polynomial remainder sweep modulo Q², then a separate
small division by Q. Only the small quotient is materialized. -/
def squarePass (coeffs : Poly) (q : Monic) : SquarePass :=
  let t := hornerFallingMod coeffs q.square
  let (u,r) := divModMonic t q
  ⟨t,u,r⟩

theorem square_pass_exact (coeffs : Poly) (q : Monic) :
    let out := squarePass coeffs q
    out.remSquare.length ≤ 2*q.degree ∧ out.quotientShadow.length ≤ q.degree ∧
    out.rem.length < q.coefficients.length ∧
    ∃ s : Poly,
      ∀ x, evalFalling coeffs x = q.at x*(q.at x*evalFalling s x+eval out.quotientShadow x)+
        eval out.rem x := by
  let t := hornerFallingMod coeffs q.square
  let uv := divModMonic t q
  have big := hornerFallingMod_exact coeffs q.square
  have small := divModMonic_exact t q
  change uv.2.length < q.coefficients.length ∧ uv.1.length = t.length-q.degree ∧
    (∀ x, eval t x = q.at x*eval uv.1 x + eval uv.2 x) at small
  have tb : t.length ≤ 2*q.degree := by
    have bound := big.1
    rw [square_degree] at bound
    change t.length = min (2*q.degree) coeffs.length at bound
    change t.length ≤ _
    omega
  have ub : uv.1.length ≤ q.degree := by rw [small.2.1]; omega
  change t.length ≤ 2*q.degree ∧ uv.1.length ≤ q.degree ∧
    uv.2.length < q.coefficients.length ∧ _
  refine ⟨tb,ub,small.1,?_⟩
  cases big.2 with
  | intro s rest =>
    refine ⟨s,?_⟩
    intro x
    change evalFalling coeffs x = q.at x*(q.at x*evalFalling s x+eval uv.1 x)+eval uv.2 x
    rw [rest.2 x, square_value, small.2.2 x, Int.mul_add]
    rw [Int.mul_assoc]
    omega



/-! ## Coefficient equality, including padded zero coefficients

Pointwise equality is first established over the integers, not just at
the word values of a finite ring. The integer argument below recovers
every coefficient. It avoids inferring polynomial equality from finite
samples: testing at a positive integer larger than the absolute value of
the constant term forces the latter to vanish, then induction applies.
-/

def coefficient : Poly → Nat → Int
  | [], _ => 0
  | a :: _, 0 => a
  | _ :: p, i+1 => coefficient p i

def CoeffEq (p q : Poly) : Prop := ∀ i, coefficient p i = coefficient q i

private theorem coefficient_add (p q : Poly) (i : Nat) :
    coefficient (polyAdd p q) i = coefficient p i + coefficient q i := by
  induction p generalizing q i with
  | nil => simp [polyAdd, coefficient]
  | cons a p ih =>
    cases q with
    | nil => simp [polyAdd, coefficient]
    | cons b q =>
      cases i with
      | zero => rfl
      | succ i => exact ih q i

private theorem coefficient_scale (a : Int) (p : Poly) (i : Nat) :
    coefficient (polyScale a p) i = a*coefficient p i := by
  induction p generalizing i with
  | nil => simp [polyScale, coefficient]
  | cons b p ih =>
    cases i with
    | zero => rfl
    | succ i => exact ih i

private theorem zero_constant (p : Poly) (a : Int)
    (vanish : ∀ x, 0 < x → eval (a :: p) x = 0) : a = 0 := by
  by_cases za : a = 0
  · exact za
  · let n := a.natAbs+1
    let x : Int := (n:Int)
    have positive : 0 < x := by dsimp [x,n]; omega
    have h := vanish x positive
    change a+x*eval p x = 0 at h
    have d : x ∣ a := by
      refine ⟨-eval p x,?_⟩
      rw [Int.mul_neg]
      omega
    have absD := Int.natAbs_dvd_natAbs.mpr d
    have impossible := Nat.le_of_dvd (Int.natAbs_pos.mpr za) absD
    change a.natAbs+1 ≤ a.natAbs at impossible
    omega

private theorem coefficients_vanish (p : Poly)
    (vanish : ∀ x, 0 < x → eval p x = 0) : ∀ i, coefficient p i = 0 := by
  induction p with
  | nil => intro _; rfl
  | cons a p ih =>
    have za := zero_constant p a vanish
    have tail : ∀ x, 0 < x → eval p x = 0 := by
      intro x positive
      have h := vanish x positive
      have mul : x*eval p x = 0 := by simpa only [eval, za, Int.zero_add] using h
      cases Int.mul_eq_zero.mp mul with
      | inl zero => omega
      | inr zero => exact zero
    intro i
    cases i with
    | zero => exact za
    | succ i => exact ih tail i

theorem coefficients_of_integer_values (p q : Poly)
    (same : ∀ x, eval p x = eval q x) : CoeffEq p q := by
  have zero : ∀ x, 0 < x → eval (polyAdd p (polyScale (-1) q)) x = 0 := by
    intro x _
    rw [eval_add, eval_scale, same]
    omega
  intro i
  have h := coefficients_vanish _ zero i
  rw [coefficient_add, coefficient_scale] at h
  omega

/-- A specification conversion, not a part of the remainder-only sweep. -/
def expand (root : Nat → Int) : Poly → Nat → Poly
  | [], _ => []
  | a :: p, i => affine (root i) a (expand root p (i+1))

def expandFalling (p : Poly) : Poly := expand (fun i => (i:Int)) p 0

private theorem expand_eval (root : Nat → Int) (p : Poly) (i : Nat) (x : Int) :
    eval (expand root p i) x = evalAt root p i x := by
  induction p generalizing i with
  | nil => rfl
  | cons a p ih => rw [expand, eval_affine, ih, evalAt]

theorem expandFalling_eval (p : Poly) (x : Int) :
    eval (expandFalling p) x = evalFalling p x :=
  expand_eval (fun i => (i:Int)) p 0 x

theorem divModMonic_coefficients (p : Poly) (q : Monic) :
    let out := divModMonic p q
    CoeffEq p (polyAdd (polyMul q.coefficients out.1) out.2) := by
  dsimp only
  apply coefficients_of_integer_values
  intro x
  rw [eval_add, eval_mul]
  exact (divModMonic_exact p q).2.2 x

theorem hornerFallingMod_coefficients (p : Poly) (m : Monic) :
    ∃ s : Poly, CoeffEq (expandFalling p)
      (polyAdd (polyMul m.coefficients s) (hornerFallingMod p m)) := by
  cases (hornerFallingMod_exact p m).2 with
  | intro s info =>
    refine ⟨expandFalling s, coefficients_of_integer_values _ _ ?_⟩
    intro x
    rw [eval_add, eval_mul, expandFalling_eval, expandFalling_eval]
    exact info.2 x

theorem square_pass_coefficients (p : Poly) (q : Monic) :
    let out := squarePass p q
    ∃ s : Poly, CoeffEq (expandFalling p)
      (polyAdd (polyMul q.coefficients
        (polyAdd (polyMul q.coefficients s) out.quotientShadow)) out.rem) := by
  dsimp only
  cases (square_pass_exact p q).2.2.2 with
  | intro s exact_ =>
    refine ⟨expandFalling s, coefficients_of_integer_values _ _ ?_⟩
    intro x
    simp only [eval_add, eval_mul, expandFalling_eval]
    exact exact_ x

/-! ## One arithmetic step per source term

Counting is a proof harness. The executable remainder-only result keeps
only the current remainder, and the quotient is not recovered from the
input polynomial. Indexing and reversing the source list are separate
linear traversals and do not perform polynomial reductions.
-/

private def counted (q : Monic) (root : Nat → Int) (ts : List (Int × Nat))
    (s : Nat × Poly) : Nat × Poly :=
  ts.foldl (fun h t => (h.1+1, (step q (root t.2) t.1 h.2).2)) s

private theorem counted_fold (q : Monic) (root : Nat → Int) (ts : List (Int × Nat))
    (s : Nat × Poly) :
    (counted q root ts s).1 = s.1+ts.length ∧
    (counted q root ts s).2 =
      ts.foldl (fun r t => (step q (root t.2) t.1 r).2) s.2 := by
  induction ts generalizing s with
  | nil => simp [counted]
  | cons t ts ih =>
    have use := ih (s.1+1, (step q (root t.2) t.1 s.2).2)
    simp only [counted, List.foldl_cons, List.length_cons] at use ⊢
    exact ⟨use.1.trans (by omega),use.2⟩

theorem hornerFallingMod_source_steps (p : Poly) (m : Monic) :
    let done := counted m (fun i => (i:Int)) (operands p 0) (0, [])
    done.1 = p.length ∧ done.2 = hornerFallingMod p m := by
  have h := counted_fold m (fun i => (i:Int)) (operands p 0) (0, [])
  simp only [Nat.zero_add, operands_length] at h
  exact h

example : (monic? ([] : Poly)).isNone = true := by decide
example : (monic? [3,2]).isNone = true := by decide
example : divModMonic [2,1,3,4] ⟨[1,0]⟩ = ([3,4],[-1,-3]) := by decide
example : divModMonic [-2,3] ⟨[]⟩ = ([-2,3],[]) := by decide
example : (squarePass [1,2,3,4] ⟨[-1]⟩).remSquare = [2,1] := by decide
example : (squarePass [1,2,3,4] ⟨[-1]⟩).quotientShadow = [1] := by decide
example : (squarePass [1,2,3,4] ⟨[-1]⟩).rem = [3] := by decide



theorem square_coefficients (q : Monic) :
    CoeffEq q.square.coefficients (polyMul q.coefficients q.coefficients) := by
  apply coefficients_of_integer_values
  intro x
  rw [eval_mul]
  exact square_value q x

/-- The public list boundary rejects the zero polynomial, a non-monic
list, and a constant modulus. The internal identities also cover one. -/
def squarePass? (p q : Poly) : Option SquarePass :=
  match monic? q with
  | none => none
  | some m => if 0 < m.degree then some (squarePass p m) else none

theorem squarePass_gate {p q : Poly} {out : SquarePass} :
    squarePass? p q = some out ↔
      ∃ m : Monic, q = m.coefficients ∧ 0 < m.degree ∧ out = squarePass p m := by
  constructor
  · intro h
    cases hm : monic? q with
    | none => simp [squarePass?, hm] at h
    | some q' =>
      by_cases pos : 0 < q'.degree
      · have pass : squarePass p q' = out := by simpa [squarePass?, hm, pos] using h
        exact ⟨q', monic_exact.mp hm, pos, pass.symm⟩
      · simp [squarePass?, hm, pos] at h
  · intro h
    cases h with
    | intro m proof =>
      simp [squarePass?, monic_exact.mpr proof.1, proof.2.1, proof.2.2]

example : (squarePass? [1,2,3,4] ([] : Poly)).isNone = true := by decide
example : (squarePass? [1,2,3,4] [1]).isNone = true := by decide
example : (squarePass? [1,2,3,4] [-1,1]).isSome = true := by decide

/-! ## Feed the quotient actually computed into the lift invariant -/

/-- This is the DyadicReview.square_pass input derived from the
executable scan and division, with zero coefficient error over the
integers. The full quotient is only a proof witness. Its congruence to
the small quotient holds at every precision. Coefficient equality,
not merely finite-ring agreement, is proved immediately above. -/
theorem square_pass_for_review (p : Poly) (q : Monic) (n : Nat) :
    let out := squarePass p q
    ∃ s : Poly, ∀ x,
      evalFalling p x = q.at x*(q.at x*eval s x+eval out.quotientShadow x)+eval out.rem x ∧
      DyadicReview.At (q.at x) n (q.at x*eval s x+eval out.quotientShadow x)
        (eval out.quotientShadow x) := by
  let t := hornerFallingMod p q.square
  let uv := divModMonic t q
  have big := hornerFallingMod_exact p q.square
  have small := divModMonic_exact t q
  change ∃ s : Poly, ∀ x,
    evalFalling p x = q.at x*(q.at x*eval s x+eval uv.1 x)+eval uv.2 x ∧
    DyadicReview.At (q.at x) n (q.at x*eval s x+eval uv.1 x) (eval uv.1 x)
  cases big.2 with
  | intro s sCorrect =>
    refine ⟨expandFalling s, ?_⟩
    intro x
    have high : evalFalling p x = q.at x*q.at x*eval (expandFalling s) x+
          eval t x+DyadicReview.scale n*0 := by
      simpa only [Int.mul_zero, Int.add_zero, expandFalling_eval, square_value] using sCorrect.2 x
    have joined := DyadicReview.square_pass (R := Int) n high (small.2.2 x)
    exact ⟨by simpa only [Int.mul_zero, Int.add_zero] using joined.1, joined.2⟩

#print axioms monic_exact
#print axioms step_exact
#print axioms divModMonic_exact
#print axioms divModMonic_coefficients
#print axioms hornerFallingMod_exact
#print axioms hornerFallingMod_coefficients
#print axioms hornerFallingMod_source_steps
#print axioms square_pass_coefficients
#print axioms square_pass_for_review

end PolyDivHorner




/-! # Width-normalized execution for the same polynomial scan

Each source coefficient is consumed by the same fold as in the integer
specification. After every affine step, every stored coefficient is
reduced. Equality of list shapes preserves the decision whether the
remainder can have a leading term, even when that coefficient reduces
to zero. The implicit leading one of a monic divisor is never trimmed.
-/
namespace PolyDivHorner

inductive Congruent (b : Int) : Poly → Poly → Prop
  | nil : Congruent b [] []
  | cons {a c : Int} {p q : Poly} : a % b = c % b → Congruent b p q →
      Congruent b (a :: p) (c :: q)

theorem Congruent.length_eq {b : Int} {p q : Poly} (h : Congruent b p q) :
    p.length = q.length := by
  induction h with
  | nil => rfl
  | cons _ _ ih => simp only [List.length_cons, ih]

theorem Congruent.coefficients {b : Int} {p q : Poly} (h : Congruent b p q) :
    ∀ i, coefficient p i % b = coefficient q i % b := by
  induction h with
  | nil => intro _; rfl
  | cons head _ rest =>
    intro i
    cases i with
    | zero => exact head
    | succ i => exact rest i

private theorem Congruent.refl (b : Int) (p : Poly) : Congruent b p p := by
  induction p with
  | nil => exact .nil
  | cons _ _ ih => exact .cons rfl ih

private theorem Congruent.trans {b : Int} {p q r : Poly}
    (h₁ : Congruent b p q) (h₂ : Congruent b q r) : Congruent b p r := by
  induction h₁ generalizing r with
  | nil =>
    cases h₂
    exact .nil
  | cons a _ ih =>
    cases h₂ with
    | cons a' rest => exact .cons (a.trans a') (ih rest)

private theorem residue_add {b x x' y y' : Int} (hx : x%b = x'%b) (hy : y%b = y'%b) :
    (x+y)%b = (x'+y')%b := by
  rw [Int.add_emod x y, Int.add_emod x' y', hx, hy]

private theorem residue_mul {b x x' y y' : Int} (hx : x%b = x'%b) (hy : y%b = y'%b) :
    x*y%b = x'*y'%b := by
  rw [Int.mul_emod x y, Int.mul_emod x' y', hx, hy]

private theorem residue_neg {b x x' : Int} (h : x%b = x'%b) : (-x)%b = (-x')%b := by
  have use := residue_mul (x := -1) (x' := -1) rfl h
  simpa using use

private theorem congr_add {b : Int} {p p' q q' : Poly}
    (hp : Congruent b p p') (hq : Congruent b q q') :
    Congruent b (polyAdd p q) (polyAdd p' q') := by
  induction hp generalizing q q' with
  | nil => exact hq
  | cons head outer ih =>
    cases hq with
    | nil => exact .cons head outer
    | cons top tail => exact .cons (residue_add head top) (ih tail)

private theorem congr_scale {b a a' : Int} {p p' : Poly}
    (ha : a%b = a'%b) (hp : Congruent b p p') :
    Congruent b (polyScale a p) (polyScale a' p') := by
  induction hp with
  | nil => exact .nil
  | cons head _ ih => exact .cons (residue_mul ha head) ih

private theorem congr_append {b : Int} {p p' q q' : Poly}
    (hp : Congruent b p p') (hq : Congruent b q q') :
    Congruent b (p ++ q) (p' ++ q') := by
  induction hp with
  | nil => exact hq
  | cons top _ ih => exact .cons top ih

private theorem congr_splitLast {b : Int} {p p' : Poly}
    (hp : Congruent b p p') :
    Congruent b (splitLast p).1 (splitLast p').1 ∧
      (splitLast p).2 % b = (splitLast p').2 % b := by
  induction hp with
  | nil => exact ⟨.nil,rfl⟩
  | cons top tail ih =>
    cases tail with
    | nil => exact ⟨.nil,top⟩
    | cons _ _ => exact ⟨.cons top ih.1, ih.2⟩

def reduce (b : Int) (p : Poly) : Poly := p.map (· % b)

theorem reduce_congruent (b : Int) (p : Poly) : Congruent b (reduce b p) p := by
  induction p with
  | nil => exact .nil
  | cons a p ih => exact .cons (Int.emod_emod a b) ih

def Reduced (b : Int) (p : Poly) : Prop := ∀ a ∈ p, 0 ≤ a ∧ a < b

theorem reduce_bounded {b : Int} (pos : 0 < b) (p : Poly) : Reduced b (reduce b p) := by
  intro a h
  unfold reduce at h
  cases List.mem_map.mp h with
  | intro c hc =>
    rw [← hc.2]
    exact ⟨Int.emod_nonneg c (by omega), Int.emod_lt_of_pos c pos⟩

def Monic.reduce (b : Int) (q : Monic) : Monic := ⟨PolyDivHorner.reduce b q.lower⟩

/-- Leading-digit cancellation commutes with coefficient reduction,
because it tests the length of the remainder, not its leading value. -/
theorem step_congruent {b root root' a a' : Int} {q q' : Monic} {r r' : Poly}
    (hq : Congruent b q.lower q'.lower) (hr : Congruent b r r')
    (hroot : root%b = root'%b) (ha : a%b = a'%b) :
    (step q root a r).1%b = (step q' root' a' r').1%b ∧
      Congruent b (step q root a r).2 (step q' root' a' r').2 := by
  have lens : q.degree = q'.degree := hq.length_eq
  have rlen := hr.length_eq
  by_cases short : r.length < q.degree
  · have short' : r'.length < q'.degree := by rwa [← lens, ← rlen]
    simp only [step, short, short', if_true, affine]
    exact ⟨trivial, congr_add (.cons ha hr) (congr_scale (residue_neg hroot) hr)⟩
  · have short' : ¬r'.length < q'.degree := by rwa [← lens, ← rlen]
    by_cases empty : r = []
    · have empty' : r' = [] := List.eq_nil_of_length_eq_zero (by simpa [empty] using rlen.symm)
      have u : step q root a r = (a,[]) := by rw [step, if_neg short, if_pos empty]
      have v : step q' root' a' r' = (a',[]) := by rw [step, if_neg short', if_pos empty']
      rw [u,v]
      exact ⟨ha,.nil⟩
    · have empty' : r' ≠ [] := by
        intro h
        exact empty (List.eq_nil_of_length_eq_zero (by simpa [h] using rlen))
      have split := congr_splitLast hr
      simp only [step, short, short', empty, empty', if_false]
      exact ⟨split.2, congr_add (congr_add (.cons ha split.1)
        (congr_scale (residue_neg hroot) hr)) (congr_scale (residue_neg split.2) hq)⟩

/-- One arithmetic step with immediate coefficient normalization. The
root and source coefficient are clipped before using them. -/
def stepResidue (b : Int) (q : Monic) (root a : Int) (r : Poly) : Int × Poly :=
  let t := step q (root%b) (a%b) r
  (t.1%b, reduce b t.2)

private theorem stepResidue_rel {b root root' a a' : Int} {q q' : Monic} {r r' : Poly}
    (hq : Congruent b q.lower q'.lower) (hr : Congruent b r r')
    (hroot : root%b = root'%b) (ha : a%b = a'%b) :
    (stepResidue b q root a r).1%b = (step q' root' a' r').1%b ∧
      Congruent b (stepResidue b q root a r).2 (step q' root' a' r').2 := by
  have h := step_congruent hq hr ((Int.emod_emod root b).trans hroot) ((Int.emod_emod a b).trans ha)
  exact ⟨(Int.emod_emod _ _).trans h.1, (reduce_congruent b _).trans h.2⟩

theorem stepResidue_refines {b root a : Int} {q q' : Monic} {r r' : Poly}
    (hq : Congruent b q.lower q'.lower) (hr : Congruent b r r') :
    (stepResidue b q root a r).1%b = (step q' root a r').1%b ∧
      Congruent b (stepResidue b q root a r).2 (step q' root a r').2 :=
  stepResidue_rel hq hr rfl rfl

def remainderResidue (b : Int) (q : Monic) (root : Nat → Int) (p : Poly) (i : Nat) : Poly :=
  (operands p i).foldl (fun r t => (stepResidue b q (root t.2) t.1 r).2) []

private theorem residue_remainder_fold {b : Int} {q q' : Monic}
    (hq : Congruent b q.lower q'.lower) (root : Nat → Int) (ts : List (Int × Nat))
    {r r' : Poly} (hr : Congruent b r r') :
    Congruent b
      (ts.foldl (fun s t => (stepResidue b q (root t.2) t.1 s).2) r)
      (ts.foldl (fun s t => (step q' (root t.2) t.1 s).2) r') := by
  induction ts generalizing r r' with
  | nil => exact hr
  | cons t ts ih => exact ih (stepResidue_refines (root := root t.2) (a := t.1) hq hr).2

private theorem residue_remainder_bounded_fold {b : Int} (positive : 0 < b)
    (q : Monic) (root : Nat → Int) (ts : List (Int × Nat))
    {r : Poly} (hr : Reduced b r) :
    Reduced b (ts.foldl (fun s t => (stepResidue b q (root t.2) t.1 s).2) r) := by
  induction ts generalizing r with
  | nil => exact hr
  | cons t ts ih => exact ih (reduce_bounded positive _)

theorem remainderResidue_refines {b : Int} {q q' : Monic}
    (hq : Congruent b q.lower q'.lower) (root : Nat → Int) (p : Poly) (i : Nat) :
    Congruent b (remainderResidue b q root p i) (remainder q' root p i) :=
  residue_remainder_fold hq root _ .nil

theorem remainderResidue_bounded {b : Int} (positive : 0 < b)
    (q : Monic) (root : Nat → Int) (p : Poly) (i : Nat) :
    Reduced b (remainderResidue b q root p i) :=
  residue_remainder_bounded_fold positive q root _ (by simp [Reduced])

private def collectResidue (b : Int) (q : Monic) (root : Nat → Int) (s : Poly × Poly)
    (t : Int × Nat) : Poly × Poly :=
  let next := stepResidue b q (root t.2) t.1 s.2
  (if s.2.length < q.degree then [] else next.1 :: s.1, next.2)

def divideResidueAt (b : Int) (q : Monic) (root : Nat → Int) (p : Poly) (i : Nat) :
    Poly × Poly :=
  (operands p i).foldl (collectResidue b q root) ([],[])


private theorem collectResidue_refines {b a a' : Int} {q q' : Monic} {s s' : Poly × Poly}
    (hq : Congruent b q.lower q'.lower) (hu : Congruent b s.1 s'.1)
    (hr : Congruent b s.2 s'.2) (root : Nat → Int) (i : Nat) (ha : a%b = a'%b) :
    Congruent b (collectResidue b q root s (a,i)).1 (collect q' root s' (a',i)).1 ∧
      Congruent b (collectResidue b q root s (a,i)).2 (collect q' root s' (a',i)).2 := by
  have next := stepResidue_rel (root := root i) (root' := root i) hq hr rfl ha
  refine ⟨?_,next.2⟩
  have qlen : q.degree = q'.degree := hq.length_eq
  have rlen := hr.length_eq
  by_cases short : s.2.length < q.degree
  · have short' : s'.2.length < q'.degree := by rwa [← qlen, ← rlen]
    simp only [collectResidue, collect, short, short', if_true]
    exact .nil
  · have short' : ¬s'.2.length < q'.degree := by rwa [← qlen, ← rlen]
    simp only [collectResidue, collect, short, short', if_false]
    exact .cons next.1 hu

private theorem divideResidue_cons (b : Int) (q : Monic) (root : Nat → Int)
    (a : Int) (p : Poly) (i : Nat) :
    divideResidueAt b q root (a :: p) i =
      collectResidue b q root (divideResidueAt b q root p (i+1)) (a,i) := by
  simp [divideResidueAt, operands_cons, List.foldl_append]

theorem divideResidueAt_refines {b : Int} {q q' : Monic}
    (hq : Congruent b q.lower q'.lower) (root : Nat → Int) {p p' : Poly}
    (hp : Congruent b p p') (i : Nat) :
    let lhs := divideResidueAt b q root p i
    let rhs := divideAt q' root p' i
    Congruent b lhs.1 rhs.1 ∧ Congruent b lhs.2 rhs.2 := by
  induction hp generalizing i with
  | nil => exact ⟨.nil,.nil⟩
  | cons ha _ ih =>
    dsimp only
    rw [divideResidue_cons, divide_cons]
    exact collectResidue_refines hq (ih (i+1)).1 (ih (i+1)).2 root i ha

private theorem residue_divide_bounded_fold {b : Int} (positive : 0 < b)
    (q : Monic) (root : Nat → Int) (ts : List (Int × Nat)) {s : Poly × Poly}
    (hu : Reduced b s.1) (hr : Reduced b s.2) :
    let out := ts.foldl (collectResidue b q root) s
    Reduced b out.1 ∧ Reduced b out.2 := by
  induction ts generalizing s with
  | nil => exact ⟨hu,hr⟩
  | cons t ts ih =>
    apply ih
    · by_cases short : s.2.length < q.degree
      · simp [collectResidue, short, Reduced]
      · simp only [collectResidue, short, if_false]
        intro a hx
        cases List.mem_cons.mp hx with
        | inl h =>
          rw [h]
          exact ⟨Int.emod_nonneg _ (by omega), Int.emod_lt_of_pos _ positive⟩
        | inr h => exact hu a h
    · exact reduce_bounded positive _

theorem divideResidueAt_bounded {b : Int} (positive : 0 < b)
    (q : Monic) (root : Nat → Int) (p : Poly) (i : Nat) :
    let out := divideResidueAt b q root p i
    Reduced b out.1 ∧ Reduced b out.2 :=
  residue_divide_bounded_fold positive q root _ (by simp [Reduced]) (by simp [Reduced])

/-- The small monic square is constructed by another length-preserving
coefficient fold. Every stored partial product is clipped as well. -/
private def productLowerResidue (b : Int) (q : Monic) : Poly → Poly
  | [] => reduce b q.lower
  | a :: p => reduce b (polyAdd (polyScale (a%b) q.coefficients)
      (0 :: productLowerResidue b q p))

private theorem productLowerResidue_refines {b : Int} {q q' : Monic} {p p' : Poly}
    (hq : Congruent b q.lower q'.lower) (hp : Congruent b p p') :
    Congruent b (productLowerResidue b q p) (productLower q' p') := by
  induction hp with
  | nil => exact (reduce_congruent b _).trans hq
  | cons head _ ih =>
    have full : Congruent b q.coefficients q'.coefficients :=
      congr_append hq (.cons rfl .nil)
    exact (reduce_congruent b _).trans (congr_add
      (congr_scale ((Int.emod_emod _ _).trans head) full) (.cons rfl ih))

/-- The same one-sweep plan over representatives in [0, 2^w).
Only one remainder-only fold reads the high-degree source polynomial.
Afterward the quotient is computed from the small remainder only. -/
def squarePassResidue (w : Nat) (p : Poly) (q : Monic) : SquarePass :=
  let b := (2:Int)^w
  let q' := q.reduce b
  let m : Monic := ⟨productLowerResidue b q' q'.lower⟩
  let t := remainderResidue b m (fun i => (i:Int)) p 0
  let (u,r) := divideResidueAt b q' (fun _ => 0) t 0
  ⟨t,u,r⟩

theorem squarePassResidue_refines (w : Nat) (p : Poly) (q : Monic) :
    let b := (2:Int)^w
    let actual := squarePassResidue w p q
    let reference := squarePass p q
    Congruent b actual.remSquare reference.remSquare ∧
    Congruent b actual.quotientShadow reference.quotientShadow ∧
    Congruent b actual.rem reference.rem := by
  let b := (2:Int)^w
  let q' := q.reduce b
  have qRel : Congruent b q'.lower q.lower := reduce_congruent b _
  let m : Monic := ⟨productLowerResidue b q' q'.lower⟩
  have mRel : Congruent b m.lower q.square.lower := productLowerResidue_refines qRel qRel
  have tRel := remainderResidue_refines mRel (fun i => (i:Int)) p 0
  have uvRel := divideResidueAt_refines qRel (fun _ => 0) tRel 0
  exact ⟨tRel,uvRel⟩

theorem squarePassResidue_bounded (w : Nat) (p : Poly) (q : Monic) :
    let b := (2:Int)^w
    let actual := squarePassResidue w p q
    Reduced b actual.remSquare ∧ Reduced b actual.quotientShadow ∧ Reduced b actual.rem := by
  let b := (2:Int)^w
  let q' := q.reduce b
  let m : Monic := ⟨productLowerResidue b q' q'.lower⟩
  let t := remainderResidue b m (fun i => (i:Int)) p 0
  have pos : 0 < b := Int.pow_pos (by decide)
  exact ⟨remainderResidue_bounded pos m (fun i => (i:Int)) p 0,
    divideResidueAt_bounded pos q' (fun _ => 0) t 0⟩

theorem squarePassResidue_coefficients (w : Nat) (p : Poly) (q : Monic) (i : Nat) :
    let b := (2:Int)^w
    let actual := squarePassResidue w p q
    let reference := squarePass p q
    coefficient actual.remSquare i % b = coefficient reference.remSquare i % b ∧
    coefficient actual.quotientShadow i % b = coefficient reference.quotientShadow i % b ∧
    coefficient actual.rem i % b = coefficient reference.rem i % b := by
  have h := squarePassResidue_refines w p q
  exact ⟨h.1.coefficients i,h.2.1.coefficients i,h.2.2.coefficients i⟩

/-- As with the integer scan, count on a proof-only shadow of the same
fold. No pass reconstructs a quotient for the source-polynomial scan. -/
private def countedResidue (b : Int) (q : Monic) (root : Nat → Int) (ts : List (Int × Nat))
    (s : Nat × Poly) : Nat × Poly :=
  ts.foldl (fun h t => (h.1+1, (stepResidue b q (root t.2) t.1 h.2).2)) s

private theorem countedResidue_fold (b : Int) (q : Monic) (root : Nat → Int)
    (ts : List (Int × Nat)) (s : Nat × Poly) :
    (countedResidue b q root ts s).1 = s.1+ts.length ∧
    (countedResidue b q root ts s).2 =
      ts.foldl (fun r t => (stepResidue b q (root t.2) t.1 r).2) s.2 := by
  induction ts generalizing s with
  | nil => simp [countedResidue]
  | cons t ts ih =>
    have use := ih (s.1+1, (stepResidue b q (root t.2) t.1 s.2).2)
    simp only [countedResidue, List.foldl_cons, List.length_cons] at use ⊢
    exact ⟨use.1.trans (by omega),use.2⟩

theorem squarePassResidue_source_steps (w : Nat) (p : Poly) (q : Monic) :
    let b := (2:Int)^w
    let q' := q.reduce b
    let m : Monic := ⟨productLowerResidue b q' q'.lower⟩
    let scan := countedResidue b m (fun i => (i:Int)) (operands p 0) (0,[])
    scan.1 = p.length ∧ scan.2 = (squarePassResidue w p q).remSquare := by
  have h := countedResidue_fold ((2:Int)^w)
    ⟨productLowerResidue ((2:Int)^w) (q.reduce ((2:Int)^w))
      (q.reduce ((2:Int)^w)).lower⟩ (fun i => (i:Int)) (operands p 0) (0, [])
  simp only [Nat.zero_add, operands_length] at h
  exact h

example : (squarePassResidue 1 [1,2,3,4] ⟨[-1]⟩).remSquare = [0,1] := by decide
example : (squarePassResidue 1 [1,2,3,4] ⟨[-1]⟩).quotientShadow = [1] := by decide
example : (squarePassResidue 1 [1,2,3,4] ⟨[-1]⟩).rem = [1] := by decide
example : (squarePassResidue 3 [-2,1] ⟨[9]⟩).rem = [5] := by decide
example : (squarePassResidue 0 [-2,1] ⟨[9]⟩).rem = [0] := by decide

#print axioms stepResidue_refines
#print axioms squarePassResidue_coefficients
#print axioms squarePassResidue_bounded
#print axioms squarePassResidue_source_steps

end PolyDivHorner
