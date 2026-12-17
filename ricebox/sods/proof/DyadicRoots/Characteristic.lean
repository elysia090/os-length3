import Init

namespace CayleyHamilton

open Lean.Grind

abbrev Matrix (R : Type u) := Nat → Nat → R
abbrev Vector (R : Type u) := Nat → R

section Ring
variable {R : Type u} [CommRing R]

/-- Sum over the indices 0 through n-1. -/
def sum (f : Nat → R) : Nat → R
  | 0 => 0
  | n+1 => sum f n + f n

theorem sum_ext {f g : Nat → R} (n : Nat) (eq : ∀ i, i<n → f i=g i) :
    sum f n=sum g n := by
  induction n with
  | zero => rfl
  | succ n ih => rw [sum,sum,ih (fun i hi => eq i (by omega)),eq n (by omega)]

theorem sum_zero (n : Nat) :
    sum (fun _ => (0:R)) n=0 := by
  induction n with
  | zero => rfl
  | succ n ih => rw [sum,ih,Semiring.add_zero]

theorem sum_add (f g : Nat → R) (n : Nat) :
    sum (fun i => f i+g i) n=sum f n+sum g n := by
  induction n with
  | zero => change (0:R)=0+0; grind
  | succ n ih =>
    simp only [sum,ih]
    grind

theorem sum_mul_left (a : R) (f : Nat → R) (n : Nat) :
    sum (fun i => a*f i) n=a*sum f n := by
  induction n with
  | zero => change (0:R)=a*0; grind
  | succ n ih =>
    simp only [sum,ih]
    grind

theorem sum_neg (f : Nat → R) (n : Nat) :
    sum (fun i => -f i) n= -sum f n := by
  simpa only [Ring.neg_mul,Semiring.one_mul] using sum_mul_left (-1:R) f n

theorem sum_single (f : Nat → R) (n j : Nat) (hj : j<n) :
    sum (fun i => if i=j then f i else 0) n=f j := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases eq : n=j
    · simp only [sum,eq,if_true]
      have z : sum (fun i => if i=j then f i else 0) j=0 := by
        calc
          sum (fun i => if i=j then f i else 0) j = sum (fun _ => (0:R)) j := by
            apply sum_ext
            intro i hi
            simp [show i≠j by omega]
          _ = 0 := sum_zero j
      rw [z]
      grind
    · simp only [sum,if_neg eq,Semiring.add_zero]
      exact ih (by omega)

theorem sum_head (f : Nat → R) (n : Nat) :
    sum f (n+1)=f 0+sum (fun i => f (i+1)) n := by
  induction n with
  | zero => simp only [sum]; grind
  | succ n ih =>
    change sum f (n+1)+f (n+1)=f 0+(sum (fun i => f (i+1)) n+f (n+1))
    rw [ih,Semiring.add_assoc]

theorem sum_swap_order (f : Nat → Nat → R) (m n : Nat) :
    sum (fun i => sum (f i) n) m=sum (fun j => sum (fun i => f i j) m) n := by
  induction m with
  | zero =>
      change (0:R)=sum (fun _ => (0:R)) n
      rw [sum_zero]
  | succ m ih =>
    change sum (fun i => sum (f i) n) m+sum (f m) n =
      sum (fun j => sum (fun i => f i j) m+f m j) n
    rw [sum_add,ih]

/-- Entries outside the stated dimensions are never examined. -/
def act (n : Nat) (A : Matrix R) (v : Vector R) : Vector R :=
  fun i => sum (fun j => A i j*v j) n

def orbit (n : Nat) (A : Matrix R) (v : Vector R) : Nat → Vector R
  | 0 => v
  | k+1 => act n A (orbit n A v k)

end Ring
end CayleyHamilton

namespace CayleyHamilton

open Lean.Grind

section Laplace
variable {R : Type u} [CommRing R]

private def sign (i : Nat) : R := (-1:R)^i

private theorem sign_succ (i : Nat) : sign (R := R) (i+1) = -sign i := by
  unfold sign
  rw [Semiring.pow_succ,Ring.mul_neg,Semiring.mul_one]

private def skip (a j : Nat) : Nat := if j<a then j else j+1

private theorem skip_ne (a j : Nat) : skip a j≠a := by
  unfold skip
  split <;> omega

private theorem skip_lt {a j n : Nat} (hj : j<n) : skip a j<n+1 := by
  unfold skip
  split <;> omega

private def minor (A : Matrix R) (c : Nat) : Matrix R :=
  fun i j => A (i+1) (skip c j)

/-- Determinant by expansion across the first row. -/
def determinant : Nat → Matrix R → R
  | 0, _ => 1
  | n+1, A => sum (fun c => sign c*A 0 c*determinant n (minor A c)) (n+1)

private theorem det_ext (n : Nat) {A B : Matrix R}
    (eq : ∀ i j, i<n → j<n → A i j=B i j) :
    determinant n A=determinant n B := by
  induction n generalizing A B with
  | zero => rfl
  | succ n ih =>
    unfold determinant
    apply sum_ext
    intro j hj
    rw [eq 0 j (by omega) hj]
    congr 1
    apply ih
    intro i k hi hk
    exact eq (i+1) _ (by omega) (skip_lt (a := j) hk)

private def swap (a j : Nat) : Nat := if j=a then a+1 else if j=a+1 then a else j

private theorem swap_self (a : Nat) : swap a a=a+1 := by simp [swap]
private theorem swap_next (a : Nat) : swap a (a+1)=a := by
  simp [swap]

private theorem swap_other {a j : Nat} (h : j≠a) (h' : j≠a+1) : swap a j=j := by
  simp [swap,h,h']

private theorem sum_swap (f : Nat → R) (a n : Nat) (inside : a+1<n) :
    sum (fun i => f (swap a i)) n=sum f n := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases top : n=a+1
    · subst n
      simp only [sum,swap_self,swap_next]
      have common : sum (fun i => f (swap a i)) a=sum f a := by
        apply sum_ext
        intro i hi
        rw [swap_other (by omega) (by omega)]
      rw [common]
      grind
    · have other : n≠a := by omega
      simp only [sum,swap_other other top,ih (by omega)]

private theorem skip_swap_self (a j : Nat) : swap a (skip a j)=skip (a+1) j := by
  unfold skip swap
  repeat' first | split | omega

private theorem skip_swap_next (a j : Nat) : swap a (skip (a+1) j)=skip a j := by
  unfold skip swap
  repeat' first | split | omega

private theorem skip_swap_before {a c j : Nat} (h : c<a) :
    swap a (skip c j)=skip c (swap (a-1) j) := by
  unfold skip swap
  repeat' first | split | omega

private theorem skip_swap_after {a c j : Nat} (h : a+1<c) :
    swap a (skip c j)=skip c (swap a j) := by
  unfold skip swap
  repeat' first | split | omega

/-- Swapping adjacent columns negates the determinant, in every characteristic. -/
private theorem det_swap (n : Nat) {A : Matrix R} {a : Nat} (ha : a+1<n) :
    determinant n (fun i j => A i (swap a j))= -determinant n A := by
  induction n generalizing A a with
  | zero => omega
  | succ n ih =>
    let term := fun j => sign j*A 0 j*determinant n (minor A j)
    unfold determinant
    rw [← sum_neg]
    calc
      sum _ (n+1) = sum (fun j => -term (swap a j)) (n+1) := by
        apply sum_ext
        intro j hj
        by_cases first : j=a
        · subst j
          have eq : minor (fun i j => A i (swap a j)) a=minor A (a+1) := by
            funext i j
            exact congrArg (A (i+1)) (skip_swap_self a j)
          simp only [term,swap_self,eq,sign_succ]
          grind
        by_cases next : j=a+1
        · subst j
          have eq : minor (fun i j => A i (swap a j)) (a+1)=minor A a := by
            funext i j
            exact congrArg (A (i+1)) (skip_swap_next a j)
          simp only [term,swap_next,eq,sign_succ]
          grind
        by_cases before : j<a
        · have eq : minor (fun i j => A i (swap a j)) j =
              (fun i k => minor A j i (swap (a-1) k)) := by
            funext i k
            exact congrArg (A (i+1)) (skip_swap_before before)
          simp only [term,swap_other first next,eq,ih (by omega : (a-1)+1<n)]
          grind
        · have after : a+1<j := by omega
          have eq : minor (fun i j => A i (swap a j)) j =
              (fun i k => minor A j i (swap a k)) := by
            funext i k
            exact congrArg (A (i+1)) (skip_swap_after after)
          simp only [term,swap_other first next,eq,ih (show a+1<n by omega)]
          grind
      _ = sum (fun j => -term j) (n+1) := sum_swap (fun j => -term j) a (n+1) ha

private theorem sum_pair_zero (f : Nat → R) {a n : Nat} (inside : a+1<n)
    (cancel : f (a+1)= -f a) (other : ∀ j, j<n → j≠a → j≠a+1 → f j=0) :
    sum f n=0 := by
  calc
    sum f n = sum (fun j => (if j=a then f j else 0)+(if j=a+1 then f j else 0)) n := by
      apply sum_ext
      intro j hj
      by_cases first : j=a
      · subst j
        simp only [if_true, if_neg (show a≠a+1 by omega),Semiring.add_zero]
      by_cases next : j=a+1
      · simp only [if_neg first,if_pos next]
        grind
      · simp [first,next,other j hj first next,Semiring.add_zero]
    _ = 0 := by
      rw [sum_add,sum_single f n a (by omega),sum_single f n (a+1) inside,cancel]
      grind

omit [CommRing R] in
private theorem minor_equal_at_adjacent {A : Matrix R} {a : Nat}
    (same : ∀ i, A i a=A i (a+1)) : minor A a=minor A (a+1) := by
  funext i j
  by_cases atA : j=a
  · subst j
    simpa only [minor,skip,if_neg (show ¬a<a by omega),if_pos (show a<a+1 by omega)] using
      (same (i+1)).symm
  · have eq : skip a j=skip (a+1) j := by
      unfold skip
      split <;> split <;> omega
    exact congrArg (A (i+1)) eq

/-- Equal adjacent columns give zero by an exact pairing, not by cancelling 2. -/
private theorem det_equal_adjacent (n : Nat) {A : Matrix R} {a : Nat} (inside : a+1<n)
    (same : ∀ i, A i a=A i (a+1)) : determinant n A=0 := by
  induction n generalizing A a with
  | zero => omega
  | succ n ih =>
    unfold determinant
    apply sum_pair_zero _ inside
    · rw [sign_succ,← same 0,← minor_equal_at_adjacent same]
      grind
    intro j hj first next
    by_cases before : j<a
    · have eq : ∀ i, minor A j i (a-1)=minor A j i ((a-1)+1) := by
        intro i
        have idx : skip j (a-1)=a := by unfold skip; split <;> omega
        have idx' : skip j ((a-1)+1)=a+1 := by unfold skip; split <;> omega
        change A (i+1) (skip j (a-1))=A (i+1) (skip j ((a-1)+1))
        rw [idx,idx',same]
      rw [ih (by omega) eq,Semiring.mul_zero]
    · have after : a+1<j := by omega
      have eq : ∀ i, minor A j i a=minor A j i (a+1) := by
        intro i
        simpa only [minor,skip,if_pos (show a<j by omega),if_pos after] using same (i+1)
      rw [ih (by omega) eq,Semiring.mul_zero]

theorem det_repeated_column (n : Nat) {A : Matrix R} {a b : Nat} (ab : a<b)
    (bn : b<n) (same : ∀ i, A i a=A i b) : determinant n A=0 := by
  induction b generalizing A a with
  | zero => omega
  | succ b ih =>
    by_cases adj : a=b
    · subst a
      exact det_equal_adjacent n bn same
    have sep : a<b := by omega
    let A' := fun i j => A i (swap b j)
    have eq : ∀ i, A' i a=A' i b := by
      intro i
      simpa only [A',swap_other adj (show a≠b+1 by omega),swap_self] using same i
    have z : determinant n A'=0 := ih sep (by omega) eq
    have neg : determinant n A'= -determinant n A := det_swap n bn
    grind

private def replaceColumn (A : Matrix R) (j : Nat) (x : Vector R) : Matrix R :=
  fun i k => if k=j then x i else A i k

omit [CommRing R] in
private theorem minor_same_column (A : Matrix R) (j : Nat) (x : Vector R) :
    minor (replaceColumn A j x) j=minor A j := by
  funext i k
  simp only [minor,replaceColumn,if_neg (skip_ne j k)]

private def columnAfter (c j : Nat) := if c<j then j-1 else j

private theorem skip_eq_after {c j k : Nat} (ne : c≠j) :
    skip c k=j ↔ k=columnAfter c j := by
  unfold skip columnAfter
  split <;> split <;> omega

private theorem columnAfter_lt {c j n : Nat} (hc : c<n+1) (hj : j<n+1) (ne : c≠j) :
    columnAfter c j<n := by
  unfold columnAfter
  split <;> omega

omit [CommRing R] in
private theorem minor_other_column {A : Matrix R} {c j : Nat} (ne : c≠j) (x : Vector R) :
    minor (replaceColumn A j x) c =
       replaceColumn (minor A c) (columnAfter c j) (fun i => x (i+1)) := by
  funext i k
  simp only [minor,replaceColumn,skip_eq_after ne]

private theorem det_column_linear (n : Nat) {A : Matrix R} {j : Nat} (hj : j<n)
    (a b : R) (x y : Vector R) :
    determinant n (replaceColumn A j (fun i => a*x i+b*y i)) =
      a*determinant n (replaceColumn A j x)+b*determinant n (replaceColumn A j y) := by
  induction n generalizing A j x y with
  | zero => omega
  | succ n ih =>
    unfold determinant
    rw [← sum_mul_left,← sum_mul_left,← sum_add]
    apply sum_ext
    intro c hc
    by_cases eq : c=j
    · subst c
      simp only [minor_same_column,replaceColumn,if_true]
      grind
    · simp only [minor_other_column eq,replaceColumn,if_neg eq]
      rw [ih (columnAfter_lt hc hj eq) (fun i => x (i+1)) (fun i => y (i+1))]
      grind

private theorem det_column_zero (n : Nat) {A : Matrix R} {j : Nat} (hj : j<n) :
    determinant n (replaceColumn A j (fun _ => 0))=0 := by
  simpa only [Semiring.zero_mul,Semiring.add_zero] using
    det_column_linear n (A := A) hj (0:R) 0 (fun _ => 0) (fun _ => 0)

private theorem det_column_sum (n : Nat) {A : Matrix R} {j : Nat} (hj : j<n)
    (c : Nat → R) (v : Nat → Vector R) (m : Nat) :
    determinant n (replaceColumn A j (fun i => sum (fun t => c t*v t i) m)) =
      sum (fun t => c t*determinant n (replaceColumn A j (v t))) m := by
  induction m with
  | zero => exact det_column_zero n hj
  | succ m ih =>
    simp only [sum]
    simpa only [Semiring.one_mul,ih] using det_column_linear n (A := A) hj (1:R) (c m)
      (fun i => sum (fun t => c t*v t i) m) (v m)

private def unitVector (j : Nat) : Vector R := fun i => if i=j then 1 else 0

private theorem column_in_units (x : Vector R) (n i : Nat) (hi : i<n) :
    sum (fun j => x j*unitVector j i) n=x i := by
  rw [← sum_single x n i hi]
  apply sum_ext
  intro j _
  by_cases same : j=i
  · subst j
    simp [unitVector,Semiring.mul_one]
  · simp [unitVector,same,Ne.symm same,Semiring.mul_zero]

/-- Cofactors obtained by unit-column replacement. -/
def adjugate (n : Nat) (A : Matrix R) : Matrix R :=
  fun i j => determinant n (replaceColumn A i (unitVector j))

private theorem replace_repeated (n : Nat) {A : Matrix R} {i j : Nat} (hi : i<n) (hj : j<n)
    (ne : i≠j) : determinant n (replaceColumn A i (fun k => A k j))=0 := by
  have eq : ∀ k, replaceColumn A i (fun z => A z j) k i =
      replaceColumn A i (fun z => A z j) k j := by
    intro k
    simp only [replaceColumn,if_true,if_neg (Ne.symm ne)]
  by_cases before : i<j
  · exact det_repeated_column n before hj eq
  · exact det_repeated_column n (show j<i by omega) hi (fun k => (eq k).symm)

omit [CommRing R] in
private theorem replace_same (A : Matrix R) (i : Nat) :
    replaceColumn A i (fun k => A k i)=A := by
  funext r c
  by_cases same : c=i
  · subst c; simp [replaceColumn]
  · simp [replaceColumn,same]

/-- The left adjugate identity, with no inverse and no cancellation by an integer. -/
theorem adjugate_mul (n : Nat) {A : Matrix R} {i j : Nat} (hi : i<n) (hj : j<n) :
    sum (fun k => adjugate n A i k*A k j) n =
      if i=j then determinant n A else 0 := by
  calc
    sum (fun k => adjugate n A i k*A k j) n =
        sum (fun k => A k j*determinant n (replaceColumn A i (unitVector k))) n := by
      apply sum_ext
      intro k _
      exact CommSemiring.mul_comm _ _
    _ = determinant n (replaceColumn A i (fun r => sum (fun k => A k j*unitVector k r) n)) :=
      (det_column_sum n hi (fun k => A k j) unitVector n).symm
    _ = determinant n (replaceColumn A i (fun r => A r j)) := by
      apply det_ext n
      intro r c hr _
      by_cases same : c=i
      · simp only [replaceColumn,if_pos same,column_in_units _ n r hr]
      · simp only [replaceColumn,if_neg same]
    _ = if i=j then determinant n A else 0 := by
      by_cases same : i=j
      · subst j
        rw [replace_same,if_pos rfl]
      · rw [replace_repeated n hi hj same,if_neg same]

end Laplace
end CayleyHamilton





namespace CayleyHamilton
open Lean.Grind

section PowerSeries
variable {R : Type u} [CommRing R]

/-- Reversal of a prefix of length n+1. -/
theorem sum_reverse (f : Nat → R) (n : Nat) :
    sum (fun j => f (n-j)) (n+1)=sum f (n+1) := by
  induction n with
  | zero => rfl
  | succ n ih =>
    rw [sum_head]
    have tail : sum (fun j => f (n+1-(j+1))) (n+1) =
        sum (fun j => f (n-j)) (n+1) := by
      apply sum_ext
      intro j _
      rw [show n+1-(j+1)=n-j by omega]
    rw [tail,ih]
    change f (n+1)+sum f (n+1)=sum f (n+1)+f (n+1)
    exact Semiring.add_comm _ _

/-- A coefficient stream. All convolutions use a finite prefix, even for
infinite streams. Only finite-degree streams are used by the determinant. -/
structure Series (R : Type u) where
  coeff : Nat → R

namespace Series

omit [CommRing R] in
theorem ext {p q : Series R} (eq : ∀ i, p.coeff i=q.coeff i) : p=q := by
  cases p with
  | mk f =>
    cases q with
    | mk g => exact congrArg Series.mk (funext eq)

def constant (a : R) : Series R := ⟨fun j => if j=0 then a else 0⟩
def add (p q : Series R) : Series R := ⟨fun j => p.coeff j+q.coeff j⟩
def neg (p : Series R) : Series R := ⟨fun j => -p.coeff j⟩
def sub (p q : Series R) : Series R := add p (neg q)
def smul (a : R) (p : Series R) : Series R := ⟨fun j => a*p.coeff j⟩
def mul (p q : Series R) : Series R :=
  ⟨fun k => sum (fun j => p.coeff j*q.coeff (k-j)) (k+1)⟩
def shift (p : Series R) : Series R := ⟨fun j => if j=0 then 0 else p.coeff (j-1)⟩
private def tail (p : Series R) : Series R := ⟨fun j => p.coeff (j+1)⟩
def X : Series R := shift (constant 1)

private def powers (p : Series R) : Nat → Series R
  | 0 => constant 1
  | n+1 => mul (powers p n) p

private theorem mul_comm (p q : Series R) : mul p q=mul q p := by
  apply ext
  intro n
  change sum (fun j => p.coeff j*q.coeff (n-j)) (n+1) =
    sum (fun j => q.coeff j*p.coeff (n-j)) (n+1)
  rw [← sum_reverse (fun j => q.coeff j*p.coeff (n-j)) n]
  apply sum_ext
  intro j hj
  rw [show n-(n-j)=j by omega]
  exact CommSemiring.mul_comm _ _

private theorem mul_constant (a : R) (p : Series R) : mul (constant a) p=smul a p := by
  apply ext
  intro n
  change sum (fun j => (if j=0 then a else 0)*p.coeff (n-j)) (n+1)=a*p.coeff n
  calc
    _ = sum (fun j => if j=0 then a*p.coeff (n-j) else 0) (n+1) := by
      apply sum_ext
      intro j _
      by_cases jz : j=0 <;> simp only [jz,if_true,if_false,Semiring.zero_mul]
    _ = _ := by rw [sum_single (fun j => a*p.coeff (n-j)) (n+1) 0 (by omega),Nat.sub_zero]

private theorem mul_add (p q r : Series R) : mul (add p q) r=add (mul p r) (mul q r) := by
  apply ext
  intro n
  change sum (fun j => (p.coeff j+q.coeff j)*r.coeff (n-j)) (n+1) =
    sum (fun j => p.coeff j*r.coeff (n-j)) (n+1)+sum (fun j => q.coeff j*r.coeff (n-j)) (n+1)
  simp only [Semiring.right_distrib,sum_add]

private theorem mul_scale (a : R) (p q : Series R) : mul (smul a p) q=smul a (mul p q) := by
  apply ext
  intro n
  change sum (fun j => (a*p.coeff j)*q.coeff (n-j)) (n+1) =
    a*sum (fun j => p.coeff j*q.coeff (n-j)) (n+1)
  simp only [Semiring.mul_assoc,sum_mul_left]

private theorem mul_shift (p q : Series R) : mul (shift p) q=shift (mul p q) := by
  apply ext
  intro n
  cases n with
  | zero =>
    change (0:R)+0*q.coeff (0-0)=0
    grind
  | succ n =>
    change sum (fun j => (if j=0 then 0 else p.coeff (j-1))*q.coeff ((n+1)-j)) (n+1+1) =
      (if n+1=0 then 0 else sum (fun j => p.coeff j*q.coeff ((n+1-1)-j)) (n+1-1+1))
    rw [sum_head]
    simp only [if_true,if_neg (show n+1≠0 by omega), Semiring.zero_mul, Nat.add_sub_cancel]
    have h : ∀ j, (n+1)-(j+1)=n-j := by intro j; omega
    simp only [h]
    grind

private theorem head_decompose (p q : Series R) :
    mul p q=add (smul (p.coeff 0) q) (shift (mul (tail p) q)) := by
  apply ext
  intro n
  cases n with
  | zero =>
    change (0:R)+p.coeff 0*q.coeff 0=p.coeff 0*q.coeff 0+0
    grind
  | succ n =>
    change sum (fun j => p.coeff j*q.coeff (n+1-j)) (n+1+1) =
      p.coeff 0*q.coeff (n+1)+
        (if n+1=0 then 0 else sum (fun j => p.coeff (j+1)*q.coeff ((n+1-1)-j)) (n+1-1+1))
    rw [sum_head]
    simp only [if_neg (show n+1≠0 by omega),Nat.sub_zero,Nat.add_sub_cancel]
    have h : ∀ j, (n+1)-(j+1)=n-j := by intro j; omega
    simp only [h]

private theorem assoc (p q r : Series R) : mul (mul p q) r=mul p (mul q r) := by
  apply ext
  intro n
  induction n generalizing p q r with
  | zero =>
    change (0:R)+((0:R)+p.coeff 0*q.coeff 0)*r.coeff 0 =
      (0:R)+p.coeff 0*((0:R)+q.coeff 0*r.coeff 0)
    grind
  | succ n ih =>
    have law : mul (mul p q) r =
        add (smul (p.coeff 0) (mul q r)) (shift (mul (mul (tail p) q) r)) := by
      rw [head_decompose p q,mul_add,mul_scale,mul_shift]
    rw [law,head_decompose p (mul q r)]
    change p.coeff 0*(mul q r).coeff (n+1) + (mul (mul (tail p) q) r).coeff n =
      p.coeff 0*(mul q r).coeff (n+1) + (mul (tail p) (mul q r)).coeff n
    rw [ih]

attribute [local instance] Ring.intCast

instance : CommRing (Series R) where
  add := add
  mul := mul
  neg := neg
  sub := sub
  natCast := ⟨fun n => constant (OfNat.ofNat n)⟩
  ofNat := fun n => ⟨constant (OfNat.ofNat n)⟩
  intCast := ⟨fun i => constant (Int.cast i)⟩
  nsmul := ⟨fun n p => smul (OfNat.ofNat n) p⟩
  zsmul := ⟨fun i p => smul (Int.cast i) p⟩
  npow := ⟨powers⟩
  add_zero := by
    intro p
    apply ext
    intro i
    change p.coeff i + (if i=0 then 0 else 0)=p.coeff i
    simp only [ite_self,Semiring.add_zero]
  add_comm := by intro p q; apply ext; intro i; exact Semiring.add_comm (p.coeff i) _
  add_assoc := by intro p q r; apply ext; intro i; exact Semiring.add_assoc (p.coeff i) _ _
  mul_comm := mul_comm
  mul_assoc := assoc
  mul_one := by
    intro p
    change mul p (constant 1)=p
    rw [mul_comm,mul_constant]
    apply ext
    intro i
    exact Semiring.one_mul (p.coeff i)
  one_mul := by
    intro p
    change mul (constant 1) p=p
    rw [mul_constant]
    apply ext
    intro i
    exact Semiring.one_mul (p.coeff i)
  right_distrib := mul_add
  left_distrib := by
    intro p q r
    change mul p (add q r)=add (mul p q) (mul p r)
    rw [mul_comm p (add q r),mul_add,mul_comm q p,mul_comm r p]
  zero_mul := by
    intro p
    change mul (constant 0) p=constant 0
    rw [mul_constant]
    apply ext
    intro i
    change (0:R)*p.coeff i=(if i=0 then 0 else 0)
    simp only [ite_self,Semiring.zero_mul]
  mul_zero := by
    intro p
    change mul p (constant 0)=constant 0
    rw [mul_comm,mul_constant]
    apply ext
    intro i
    change (0:R)*p.coeff i=(if i=0 then 0 else 0)
    simp only [ite_self,Semiring.zero_mul]
  pow_zero := by intros; rfl
  pow_succ := by intros; rfl
  ofNat_succ := by
    intro n
    apply ext
    intro i
    change (if i=0 then OfNat.ofNat (n+1) else (0:R)) =
      (if i=0 then OfNat.ofNat n else 0)+(if i=0 then 1 else 0)
    by_cases iz : i=0
    · simp only [iz,if_true]
      exact Semiring.ofNat_succ n
    · simp only [iz,if_false,Semiring.add_zero]
  nsmul_eq_natCast_mul := by
    intro n p
    exact (mul_constant (OfNat.ofNat n) p).symm
  neg_add_cancel := by
    intro p
    apply ext
    intro i
    change -p.coeff i+p.coeff i=(if i=0 then 0 else 0)
    rw [ite_self,Ring.neg_add_cancel]
  sub_eq_add_neg := by intros; rfl
  neg_zsmul := by
    intro i p
    apply ext
    intro j
    change Int.cast (R := R) (-i)*p.coeff j= -(Int.cast (R := R) i*p.coeff j)
    rw [Ring.intCast_neg,Ring.neg_mul]
  zsmul_natCast_eq_nsmul := by
    intro n p
    apply ext
    intro i
    change Int.cast (R := R) (n:Int)*p.coeff i=OfNat.ofNat n*p.coeff i
    exact congrArg (fun z : R => z*p.coeff i) (Ring.intCast_ofNat (α := R) n)
  intCast_ofNat := by
    intro n
    change constant (Int.cast (R := R) (OfNat.ofNat (α := Int) n))=constant (OfNat.ofNat n)
    rw [Ring.intCast_ofNat]
  intCast_neg := by
    intro n
    apply ext
    intro i
    change (if i=0 then Int.cast (R := R) (-n) else 0)= -(if i=0 then Int.cast (R := R) n else 0)
    by_cases iz : i=0
    · simp only [iz,if_true,Ring.intCast_neg]
    · simp only [iz,if_false]
      grind

end Series
end PowerSeries
end CayleyHamilton

namespace CayleyHamilton

open Lean.Grind

section Degree
variable {R : Type u} [CommRing R]

namespace Series

def Bounded (p : Series R) (d : Nat) : Prop := ∀ i, d<i → p.coeff i=0

theorem coeff_add (p q : Series R) (k : Nat) :
    (p+q).coeff k=p.coeff k+q.coeff k := rfl
theorem coeff_neg (p : Series R) (k : Nat) :
    (-p).coeff k= -p.coeff k := rfl
theorem coeff_sub (p q : Series R) (k : Nat) :
    (p-q).coeff k=p.coeff k-q.coeff k := by
  exact (Ring.sub_eq_add_neg (p.coeff k) (q.coeff k)).symm
theorem coeff_zero (k : Nat) : (0:Series R).coeff k=0 := by
  change (if k=0 then (0:R) else 0)=0
  rw [ite_self]

theorem const_bounded (a : R) : Bounded (constant a) 0 := by
  intro k hk
  simp [constant, show k≠0 by omega]

theorem const_zero (a : R) : (constant a).coeff 0=a := rfl

theorem constant_neg (a : R) : -(constant a)=constant (-a) := by
  apply ext
  intro i
  change -(if i=0 then a else 0)=(if i=0 then -a else 0)
  by_cases iz : i=0
  · simp only [iz,if_true]
  · simp only [iz,if_false]; grind

theorem bounded_increase {p : Series R} {d e : Nat} (bd : Bounded p d) (de : d≤e) :
    Bounded p e := fun i hi => bd i (by omega)

theorem bounded_sub {p q : Series R} {d : Nat} (bp : Bounded p d) (bq : Bounded q d) :
    Bounded (p-q) d := by
  intro k hk
  rw [coeff_sub,bp k hk,bq k hk]
  grind

theorem bounded_shift {p : Series R} {d : Nat} (bp : Bounded p d) :
    Bounded (shift p) (d+1) := by
  intro k hk
  have kz : k≠0 := by omega
  change (if k=0 then 0 else p.coeff (k-1))=0
  rw [if_neg kz,bp _ (by omega)]

theorem coeff_mul (p q : Series R) (k : Nat) :
    (p*q).coeff k = sum (fun j => p.coeff j*q.coeff (k-j)) (k+1) := rfl

theorem bounded_mul {p q : Series R} {d e : Nat} (bp : Bounded p d) (bq : Bounded q e) :
    Bounded (p*q) (d+e) := by
  intro k hk
  rw [coeff_mul,← sum_zero (R := R) (k+1)]
  apply sum_ext
  intro j hj
  by_cases big : d<j
  · rw [bp j big,Semiring.zero_mul]
  · rw [bq _ (by omega),Semiring.mul_zero]

theorem coeff_mul_top {p q : Series R} {d e : Nat} (bp : Bounded p d) (bq : Bounded q e) :
    (p*q).coeff (d+e)=p.coeff d*q.coeff e := by
  rw [coeff_mul]
  let f := fun j => p.coeff j*q.coeff (d+e-j)
  calc
    sum f (d+e+1)=sum (fun j => if j=d then f j else 0) (d+e+1) := by
      apply sum_ext
      intro j hj
      by_cases eq : j=d
      · simp only [if_pos eq]
      · simp only [if_neg eq]
        by_cases big : d<j
        · simp only [f,bp _ big,Semiring.zero_mul]
        · have high : e<d+e-j := by omega
          simp only [f,bq _ high,Semiring.mul_zero]
    _ = p.coeff d*q.coeff e := by
      rw [sum_single f _ d (by omega)]
      change p.coeff d*q.coeff (d+e-d)=p.coeff d*q.coeff e
      rw [show d+e-d=e by omega]

theorem coeff_sum (f : Nat → Series R) (n k : Nat) :
    (sum f n).coeff k=sum (fun j => (f j).coeff k) n := by
  induction n with
  | zero => exact coeff_zero k
  | succ n ih => rw [sum,sum,coeff_add,ih]

theorem bounded_sum {f : Nat → Series R} {n d : Nat}
    (bf : ∀ j, j<n → Bounded (f j) d) : Bounded (sum f n) d := by
  intro k hk
  rw [coeff_sum,← sum_zero (R := R) n]
  apply sum_ext
  intro j hj
  exact bf j hj k hk

theorem coeff_mul_const_shift (p : Series R) (a b : R) (k : Nat) :
    (p*(shift (constant b)-constant a)).coeff k =
       (if k=0 then 0 else b*p.coeff (k-1))-a*p.coeff k := by
  have push : p*shift (constant b)=shift (smul b p) := by
    change mul p (shift (constant b))=shift (smul b p)
    rw [mul_comm,mul_shift,mul_constant]
  have fix : p*constant a=smul a p := by
    change mul p (constant a)=smul a p
    rw [mul_comm,mul_constant]
  have distr : p*(shift (constant b)-constant a)=p*shift (constant b)-p*constant a := by grind
  rw [distr,push,fix,coeff_sub]
  rfl

end Series

private theorem sign_constant (k : Nat) :
    sign (R := Series R) k = Series.constant (sign (R := R) k) := by
  induction k with
  | zero =>
    unfold sign
    rw [Semiring.pow_zero,Semiring.pow_zero]
    rfl
  | succ k ih => rw [sign_succ,sign_succ,ih,Series.constant_neg]

private theorem sign_as_degree_zero (k : Nat) : Series.Bounded (sign (R := Series R) k) 0 := by
  rw [sign_constant]
  exact Series.const_bounded _

private theorem sign_zero (R : Type u) [CommRing R] : sign (R := R) 0 = 1 := by
  unfold sign
  rw [Semiring.pow_zero]

/-- If each entry has degree at most one, the determinant has degree at
most n and its degree-n coefficient is the determinant of the linear coefficients. -/
theorem det_linear_degree (n : Nat) (A : Matrix (Series R))
    (linear : ∀ i j, Series.Bounded (A i j) 1) :
    Series.Bounded (determinant n A) n ∧
       (determinant n A).coeff n=determinant n (fun i j => (A i j).coeff 1) := by
  induction n generalizing A with
  | zero =>
    constructor
    · exact Series.const_bounded (1:R)
    · rfl
  | succ n ih =>
    let L := fun i j => (A i j).coeff 1
    have minorDeg (j : Nat) := ih (minor A j) (fun i k => linear (i+1) (skip j k))
    have headDeg (j : Nat) : Series.Bounded (sign j*A 0 j) 1 :=
      Series.bounded_mul (sign_as_degree_zero j) (linear 0 j)
    have headVal (j : Nat) : (sign j*A 0 j).coeff 1=(sign (R := R) j)*L 0 j := by
      rw [Series.coeff_mul_top (sign_as_degree_zero j) (linear 0 j),sign_constant,Series.const_zero]
    constructor
    · unfold determinant
      apply Series.bounded_sum
      intro j _
      simpa only [Nat.one_add] using Series.bounded_mul (headDeg j) (minorDeg j).1
    · unfold determinant
      rw [Series.coeff_sum]
      apply sum_ext
      intro j _
      have top := Series.coeff_mul_top (headDeg j) (minorDeg j).1
      simp only [Nat.one_add] at top
      rw [top,headVal,(minorDeg j).2]
      rfl

/-- The diagonal scalar matrix with diagonal 1. -/
def identity (R : Type u) [CommRing R] : Matrix R :=
  fun i j => if i=j then 1 else 0

private theorem minor_identity (R : Type u) [CommRing R] :
    minor (identity R) 0=identity R := by
  funext i j
  change (if i+1=skip 0 j then (1:R) else 0)=(if i=j then 1 else 0)
  simp [skip]

theorem det_identity (n : Nat) : determinant n (identity R)=1 := by
  induction n with
  | zero => rfl
  | succ n ih =>
    unfold determinant
    let f : Nat → R := fun j => sign j*identity R 0 j*determinant n (minor (identity R) j)
    calc
      sum f (n+1)=sum (fun j => if j=0 then f j else 0) (n+1) := by
        apply sum_ext
        intro j _
        by_cases jz : j=0
        · simp only [if_pos jz]
        · simp only [if_neg jz, f,identity,if_neg (Ne.symm jz),
            Semiring.mul_zero,Semiring.zero_mul]
      _ = f 0 := sum_single f (n+1) 0 (by omega)
      _ = 1 := by simp only [f,sign_zero,identity,if_true,Semiring.one_mul,minor_identity,ih]

/-- The entries of XI-A over the series ring. -/
def shiftedMatrix (A : Matrix R) : Matrix (Series R) :=
  fun i j => Series.shift (Series.constant (identity R i j))-Series.constant (A i j)

private theorem shiftedMatrix_degree (A : Matrix R) (i j : Nat) :
    Series.Bounded (shiftedMatrix A i j) 1 :=
  Series.bounded_sub (Series.bounded_shift (Series.const_bounded _))
    (Series.bounded_increase (Series.const_bounded _) (by decide))

private theorem shiftedMatrix_linear (A : Matrix R) : (fun i j => (shiftedMatrix A i j).coeff 1)=identity R := by
  funext i j
  change (shiftedMatrix A i j).coeff 1=identity R i j
  rw [shiftedMatrix,Series.coeff_sub]
  change identity R i j-0=identity R i j
  grind

/-- The characteristic polynomial represented by its coefficients. -/
def characteristic (n : Nat) (A : Matrix R) : Series R := determinant n (shiftedMatrix A)

theorem characteristic_degree (n : Nat) (A : Matrix R) :
    Series.Bounded (characteristic n A) n ∧ (characteristic n A).coeff n=1 := by
  have hd := det_linear_degree n (shiftedMatrix A) (shiftedMatrix_degree A)
  change Series.Bounded (determinant n (shiftedMatrix A)) n ∧
    (determinant n (shiftedMatrix A)).coeff n=1
  rw [shiftedMatrix_linear,det_identity] at hd
  exact hd

private theorem unit_is_constant (j i : Nat) :
    unitVector (R := Series R) j i=Series.constant (unitVector (R := R) j i) := by
  by_cases eq : i=j <;> simp only [unitVector,eq,if_true,if_false] <;> rfl

private theorem shiftedAdjugate_degree (n : Nat) (A : Matrix R) (i j : Nat)
    (positive : 0<n) (hi : i<n) :
    Series.Bounded (adjugate n (shiftedMatrix A) i j) (n-1) := by
  unfold adjugate
  let B := replaceColumn (shiftedMatrix A) i (unitVector j)
  have lin (r c : Nat) : Series.Bounded (B r c) 1 := by
    by_cases eq : c=i
    · simp only [B,replaceColumn,if_pos eq,unit_is_constant]
      exact Series.bounded_increase (Series.const_bounded _) (by decide)
    · simpa only [B,replaceColumn,if_neg eq] using shiftedMatrix_degree A r c
  have hd := det_linear_degree n B lin
  have H : (fun r c => (B r c).coeff 1) = replaceColumn (identity R) i (fun _ => 0) := by
    funext r c
    by_cases eq : c=i
    · simp only [B,replaceColumn,if_pos eq,unit_is_constant]
      rfl
    · simp only [B,replaceColumn,if_neg eq]
      exact congrFun (congrFun (shiftedMatrix_linear A) r) c
  rw [H,det_column_zero n hi] at hd
  intro k hk
  by_cases eq : k=n
  · subst k; exact hd.2
  · exact hd.1 _ (by omega)

end Degree
end CayleyHamilton





namespace SodsRightSubstitution
variable {R : Type u} [Lean.Grind.CommRing R]
def sum (f : Nat → R) : Nat → R
  | 0 => 0
  | n+1 => sum f n + f n
def shift (f : Nat → R) : Nat → R
  | 0 => 0
  | n+1 => f n
theorem sum_shift_sub (f : Nat → R) : ∀ n, sum (fun k => shift f k - f k) (n+1) = -f n
  | 0 => by
    change 0 + (0 - f 0) = -f 0
    grind
  | n+1 => by
    change sum (fun k => shift f k - f k) (n+1) + (f n - f (n+1)) = -f (n+1)
    rw [sum_shift_sub f n]
    grind
abbrev Vector (R : Type u) := Nat → R
abbrev Operator (R : Type u) := Vector R → Vector R
def orbit (A : Operator R) (v : Vector R) : Nat → Vector R
  | 0 => v
  | k+1 => A (orbit A v k)
def evalRight (P : Nat → Operator R) (A : Operator R) (v : Vector R)
    (cutoff i : Nat) : R := sum (fun k => P k (orbit A v k) i) cutoff
def factorRight (P : Nat → Operator R) (A : Operator R) : Nat → Operator R
  | 0 => fun v i => 0 - P 0 (A v) i
  | k+1 => fun v i => P k v i - P (k+1) (A v) i
theorem factorRight_at_orbit (P : Nat → Operator R) (A : Operator R) (v : Vector R) (i k : Nat) :
    factorRight P A k (orbit A v k) i =
      shift (fun j => P j (orbit A v (j+1)) i) k - P k (orbit A v (k+1)) i := by
  cases k <;> rfl

theorem sum_congr_lt (f g : Nat → R) (n : Nat) (h : ∀ k, k < n → f k = g k) :
    sum f n = sum g n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    change sum f n + f n = sum g n + g n
    rw [ih (fun k hk => h k (by omega)), h n (by omega)]

theorem sum_monic_last (c f : Nat → R) (n : Nat) (hc : c n = 1) :
    sum (fun k => c k * f k) (n+1) = sum (fun k => c k * f k) n + f n := by
  change sum (fun k => c k * f k) n + c n * f n = _
  rw [hc]
  grind

theorem extract_monic_lt (P : Nat → Operator R) (A : Operator R) (v : Vector R)
    (c : Nat → R) (n i : Nat) (h0 : ∀ x, P n x i = 0)
    (hfactor : ∀ k, k ≤ n → ∀ x, factorRight P A k x i = c k * x i)
    (hmonic : c n = 1) :
    sum (fun k => c k * orbit A v k i) n + orbit A v n i = 0 := by
  rw [← sum_monic_last c (fun k => orbit A v k i) n hmonic]
  let f := fun k => P k (orbit A v (k+1)) i
  calc
    _ = sum (fun k => factorRight P A k (orbit A v k) i) (n+1) :=
      sum_congr_lt _ _ _ (fun k hk => (hfactor k (by omega) (orbit A v k)).symm)
    _ = sum (fun k => shift f k - f k) (n+1) :=
      sum_congr_lt _ _ _ (fun k _ => factorRight_at_orbit P A v i k)
    _ = -f n := sum_shift_sub f n
    _ = 0 := by
      change -(P n (orbit A v (n+1)) i) = 0
      rw [h0]
      grind
end SodsRightSubstitution

namespace CayleyHamilton

open Lean.Grind

section CharacteristicAction
variable {R : Type u} [CommRing R]

private theorem sum_sub (f g : Nat → R) (n : Nat) :
    sum (fun j => f j-g j) n=sum f n-sum g n := by
  simp only [Ring.sub_eq_add_neg,sum_add,sum_neg]

private theorem sum_mul_right (a : R) (f : Nat → R) (n : Nat) :
    sum (fun j => f j*a) n=sum f n*a := by
  rw [CommSemiring.mul_comm (sum f n),← sum_mul_left]
  apply sum_ext
  intro j _
  exact CommSemiring.mul_comm _ _

private theorem sum_id_left (f : Nat → R) {n j : Nat} (hj : j<n) :
    sum (fun k => identity R k j*f k) n=f j := by
  calc
    _ = sum (fun k => if k=j then f k else 0) n := by
      apply sum_ext
      intro k _
      by_cases eq : k=j <;> simp only [identity,eq,if_true,if_false,Semiring.one_mul,Semiring.zero_mul]
    _ = _ := sum_single f n j hj

private theorem sum_id_right (f : Nat → R) {n i : Nat} (hi : i<n) :
    sum (fun j => identity R i j*f j) n=f i := by
  calc
    _ = sum (fun j => identity R j i*f j) n := by
      apply sum_ext
      intro j _
      by_cases eq : j=i
      · subst j; rfl
      · simp only [identity, if_neg eq, if_neg (Ne.symm eq)]
    _ = _ := sum_id_left f hi

private def adjCoeff (n : Nat) (A : Matrix R) (k : Nat) : Matrix R :=
  fun i j => (adjugate n (shiftedMatrix A) i j).coeff k

private theorem adj_coeff_product (n : Nat) (A : Matrix R) {i j : Nat}
    (hi : i<n) (hj : j<n) (k : Nat) :
    (if k=0 then 0 else adjCoeff n A (k-1) i j) -
      sum (fun t => adjCoeff n A k i t*A t j) n =
        identity R i j*(characteristic n A).coeff k := by
  have h := congrArg (fun p : Series R => p.coeff k) (adjugate_mul n
    (A := shiftedMatrix A) hi hj)
  change (sum (fun t => adjugate n (shiftedMatrix A) i t*shiftedMatrix A t j) n).coeff k =
    (if i=j then characteristic n A else 0).coeff k at h
  rw [Series.coeff_sum] at h
  have diag : (if i=j then characteristic n A else 0).coeff k =
      identity R i j*(characteristic n A).coeff k := by
    by_cases eq : i=j
    · simp only [identity,if_pos eq,Semiring.one_mul]
    · simp only [identity,if_neg eq,Series.coeff_zero,Semiring.zero_mul]
  calc
    _ = sum (fun t => (if k=0 then 0 else identity R t j*adjCoeff n A (k-1) i t) -
          A t j*adjCoeff n A k i t) n := by
      rw [sum_sub]
      have f : sum (fun t => if k=0 then 0 else identity R t j*adjCoeff n A (k-1) i t) n =
          if k=0 then 0 else adjCoeff n A (k-1) i j := by
        by_cases eq : k=0
        · simp only [if_pos eq,sum_zero]
        · simp only [if_neg eq,sum_id_left _ hj]
      have g : sum (fun t => A t j*adjCoeff n A k i t) n =
          sum (fun t => adjCoeff n A k i t*A t j) n := by
        apply sum_ext
        intro t _
        exact CommSemiring.mul_comm _ _
      rw [f,g]
    _ = sum (fun t => (adjugate n (shiftedMatrix A) i t*shiftedMatrix A t j).coeff k) n := by
      apply sum_ext
      intro t _
      exact (Series.coeff_mul_const_shift _ (A t j) (identity R t j) k).symm
    _ = _ := h.trans diag

private theorem act_comp (n : Nat) (A B : Matrix R) (v : Vector R) (i : Nat) :
    act n A (act n B v) i =
      sum (fun j => sum (fun t => A i t*B t j) n*v j) n := by
  unfold act
  calc
    _ = sum (fun t => sum (fun j => (A i t*B t j)*v j) n) n := by
      apply sum_ext
      intro t _
      rw [← sum_mul_left]
      apply sum_ext
      intro j _
      exact (Semiring.mul_assoc _ _ _).symm
    _ = sum (fun j => sum (fun t => (A i t*B t j)*v j) n) n := sum_swap_order _ n n
    _ = _ := by
      apply sum_ext
      intro j _
      exact sum_mul_right _ _ _

private theorem coeff_right_action (n : Nat) (A : Matrix R) {i : Nat} (hi : i<n)
    (k : Nat) (x : Vector R) :
    SodsRightSubstitution.factorRight (fun t => act n (adjCoeff n A t)) (act n A) k x i =
      (characteristic n A).coeff k*x i := by
  let E : Nat → R := fun j => if k=0 then 0 else adjCoeff n A (k-1) i j
  have state : SodsRightSubstitution.factorRight (fun t => act n (adjCoeff n A t)) (act n A) k x i =
        sum (fun j => E j*x j) n-act n (adjCoeff n A k) (act n A x) i := by
    cases k with
    | zero =>
      change 0-act n (adjCoeff n A 0) (act n A x) i =
        sum (fun j => (0:R)*x j) n-act n (adjCoeff n A 0) (act n A x) i
      rw [show (fun j => (0:R)*x j)=(fun _ => 0) from funext (fun j => Semiring.zero_mul (x j)),sum_zero]
    | succ k =>
      rfl
  rw [state,act_comp,← sum_sub]
  calc
    _ = sum (fun j => (E j-sum (fun t => adjCoeff n A k i t*A t j) n)*x j) n := by
      apply sum_ext
      intro j _
      grind
    _ = sum (fun j => identity R i j*((characteristic n A).coeff k*x j)) n := by
      apply sum_ext
      intro j hj
      rw [show E j-sum (fun t => adjCoeff n A k i t*A t j) n =
          identity R i j*(characteristic n A).coeff k from adj_coeff_product n A hi hj k,
        Semiring.mul_assoc]
    _ = _ := sum_id_right _ hi

private theorem adj_top_zero (n : Nat) (A : Matrix R) {i : Nat} (hi : i<n) (v : Vector R) :
    act n (adjCoeff n A n) v i=0 := by
  unfold act
  calc
    _ = sum (fun _ => (0:R)) n := by
      apply sum_ext
      intro j _
      change (adjugate n (shiftedMatrix A) i j).coeff n*v j=0
      rw [shiftedAdjugate_degree n A i j (by omega) hi n (by omega),Semiring.zero_mul]
    _ = _ := sum_zero n

private theorem orbit_shift (n : Nat) (A : Matrix R) (v : Vector R) (k j : Nat) :
    orbit n A (orbit n A v k) j=orbit n A v (k+j) := by
  induction j with
  | zero => simp only [Nat.add_zero]; rfl
  | succ j ih =>
    change act n A (orbit n A (orbit n A v k) j)=act n A (orbit n A v (k+j))
    rw [ih]

private theorem right_orbit (n : Nat) (A : Matrix R) (v : Vector R) (k : Nat) :
    SodsRightSubstitution.orbit (act n A) v k=orbit n A v k := by
  induction k with
  | zero => rfl
  | succ k ih =>
    change act n A (SodsRightSubstitution.orbit (act n A) v k)=act n A (orbit n A v k)
    rw [ih]

private theorem right_sum (f : Nat → R) (n : Nat) : SodsRightSubstitution.sum f n=sum f n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    change SodsRightSubstitution.sum f n+f n=sum f n+f n
    rw [ih]

/-- Cayley-Hamilton itself, evaluated on a vector after any number of laps.
Only the special product with XI-A is substituted. -/
theorem characteristic_recurrence (n : Nat) (A : Matrix R) (v : Vector R) (k i : Nat)
    (hi : i<n) :
    orbit n A v (k+n) i =
      sum (fun j => -(characteristic n A).coeff j*orbit n A v (k+j) i) n := by
  let c := fun j => (characteristic n A).coeff j
  have h := SodsRightSubstitution.extract_monic_lt (fun t => act n (adjCoeff n A t))
    (act n A) (orbit n A v k) c n i (adj_top_zero n A hi)
    (fun t _ x => coeff_right_action n A hi t x) (characteristic_degree n A).2
  simp only [right_sum,right_orbit,orbit_shift] at h
  have negsum : sum (fun j => -c j*orbit n A v (k+j) i) n =
      -(sum (fun j => c j*orbit n A v (k+j) i) n) := by
    simp only [Ring.neg_mul,sum_neg]
  change orbit n A v (k+n) i=sum (fun j => -c j*orbit n A v (k+j) i) n
  rw [negsum]
  grind

/-- Recurrence of order n for every row of every orbit, over a commutative ring. -/
theorem cayley_hamilton (n : Nat) (A : Matrix R) :
    ∃ c : Nat → R, ∀ (v : Vector R) (k i : Nat), i<n →
      orbit n A v (k+n) i=sum (fun j => c j*orbit n A v (k+j) i) n :=
  ⟨fun j => -(characteristic n A).coeff j,characteristic_recurrence n A⟩

/-- The characteristic recurrence is preserved by contraction with any fixed row. -/
theorem observed_recurrence (n : Nat) (A : Matrix R) (h v : Vector R) :
    ∃ c : Nat → R, ∀ k,
      sum (fun j => h j*orbit n A v (k+n) j) n =
        sum (fun l => c l*sum (fun j => h j*orbit n A v (k+l) j) n) n := by
  refine ⟨fun j => -(characteristic n A).coeff j,?_⟩
  intro k
  let c := fun j => -(characteristic n A).coeff j
  calc
    _ = sum (fun j => sum (fun l => c l*(h j*orbit n A v (k+l) j)) n) n := by
      apply sum_ext
      intro j hj
      rw [characteristic_recurrence n A v k j hj,← sum_mul_left]
      apply sum_ext
      intro l _
      change h j*(c l*orbit n A v (k+l) j)=c l*(h j*orbit n A v (k+l) j)
      grind
    _ = sum (fun l => sum (fun j => c l*(h j*orbit n A v (k+l) j)) n) n :=
      sum_swap_order _ n n
    _ = _ := by
      apply sum_ext
      intro l _
      exact sum_mul_left _ _ _

#print axioms adjugate_mul
#print axioms characteristic_recurrence
#print axioms cayley_hamilton
#print axioms observed_recurrence

end CharacteristicAction
end CayleyHamilton





namespace CayleyHamilton
open Lean.Grind

section Consequences
variable {R : Type u} [CommRing R]

/-- A finite linear combination of the first n vectors of a single orbit. -/
def InInitialSpan (n : Nat) (A : Matrix R) (v z : Vector R) : Prop :=
  ∃ c : Nat → R, ∀ i, i<n → z i=sum (fun j => c j*orbit n A v j i) n

private theorem span_zero (n : Nat) (A : Matrix R) (v : Vector R) :
    InInitialSpan n A v (fun _ => 0) := by
  refine ⟨fun _ => 0,?_⟩
  intro i _
  simp only [Semiring.zero_mul,sum_zero]

private theorem span_add {n : Nat} {A : Matrix R} {v x y : Vector R}
    (hx : InInitialSpan n A v x) (hy : InInitialSpan n A v y) :
    InInitialSpan n A v (fun i => x i+y i) := by
  cases hx with
  | intro c hc =>
    cases hy with
    | intro d hd =>
      refine ⟨fun j => c j+d j,?_⟩
      intro i hi
      change x i+y i=sum (fun j => (c j+d j)*orbit n A v j i) n
      rw [hc _ hi,hd _ hi]
      simp only [Semiring.right_distrib,sum_add]

private theorem span_scale {n : Nat} {A : Matrix R} {v x : Vector R}
    (a : R) (hx : InInitialSpan n A v x) :
    InInitialSpan n A v (fun i => a*x i) := by
  cases hx with
  | intro c hc =>
    refine ⟨fun j => a*c j,?_⟩
    intro i hi
    change a*x i=sum (fun j => (a*c j)*orbit n A v j i) n
    rw [hc _ hi,← sum_mul_left]
    simp only [Semiring.mul_assoc]

private theorem span_sum {n : Nat} {A : Matrix R} {v : Vector R}
    (c : Nat → R) (x : Nat → Vector R) (m : Nat)
    (each : ∀ j, j<m → InInitialSpan n A v (x j)) :
    InInitialSpan n A v (fun i => sum (fun j => c j*x j i) m) := by
  induction m with
  | zero => exact span_zero n A v
  | succ m ih =>
    exact span_add (ih (fun j hj => each j (by omega))) (span_scale (c m) (each m (by omega)))

theorem orbit_in_initial_span (n : Nat) (A : Matrix R) (v : Vector R) (k : Nat) :
    InInitialSpan n A v (orbit n A v k) := by
  induction k using Nat.strongRecOn with
  | ind k ih =>
    by_cases small : k<n
    · refine ⟨fun j => if j=k then 1 else 0,?_⟩
      intro i _
      exact (sum_id_left (fun j => orbit n A v j i) small).symm
    · let c := fun j => -(characteristic n A).coeff j
      let x := fun j => orbit n A v (k-n+j)
      have hs : InInitialSpan n A v (fun i => sum (fun j => c j*x j i) n) :=
        span_sum c x n (fun j hj => ih (k-n+j) (by omega))
      cases hs with
      | intro co law =>
        refine ⟨co,?_⟩
        intro i hi
        have e := characteristic_recurrence n A v (k-n) i hi
        rw [show k-n+n=k by omega] at e
        exact e.trans (law i hi)

/-- No fibers of the observable are enumerated. If all of the first n
values are zero, the scalar characteristic recurrence fixes every later value. -/
theorem observed_zero_of_prefix (n : Nat) (A : Matrix R) (h v : Vector R)
    (quiet : ∀ k, k<n → sum (fun j => h j*orbit n A v k j) n=0) :
    ∀ k, sum (fun j => h j*orbit n A v k j) n=0 := by
  cases observed_recurrence n A h v with
  | intro c rec =>
    intro k
    induction k using Nat.strongRecOn with
    | ind k ih =>
      by_cases small : k<n
      · exact quiet k small
      have relation := rec (k-n)
      rw [show k-n+n=k by omega] at relation
      rw [relation,← sum_zero (R := R) n]
      apply sum_ext
      intro j hj
      rw [ih (k-n+j) (by omega),Semiring.mul_zero]

theorem first_nonzero_has_index (n : Nat) (A : Matrix R) (h v : Vector R) (B k : Nat)
    (inside : k<B) (hit : sum (fun j => h j*orbit n A v k j) n≠0)
    (quiet : ∀ l, l<k → sum (fun j => h j*orbit n A v l j) n=0) :
    k<min n B := by
  by_cases small : k<n
  · omega
  · exact (hit (observed_zero_of_prefix n A h v (fun l q => quiet l (by omega)) k)).elim

#print axioms orbit_in_initial_span
#print axioms first_nonzero_has_index

end Consequences
end CayleyHamilton

/-! ## Even characteristic coefficients from an upper-triangular parity image -/

namespace CayleyHamilton

open Lean.Grind

private structure Transport (R : Type u) (S : Type v) [CommRing R] [CommRing S] where
  map : R → S
  zero : map 0=0
  one : map 1=1
  add : ∀ a b, map (a+b)=map a+map b
  mul : ∀ a b, map (a*b)=map a*map b
  neg : ∀ a, map (-a)= -map a

private theorem transport_sum {R : Type u} {S : Type v} [CommRing R] [CommRing S]
    (f : Transport R S) (x : Nat → R) (n : Nat) :
    f.map (sum x n)=sum (fun j => f.map (x j)) n := by
  induction n with
  | zero => exact f.zero
  | succ n ih => rw [sum,sum,f.add,ih]

private theorem transport_sign {R : Type u} {S : Type v} [CommRing R] [CommRing S]
    (f : Transport R S) (n : Nat) : f.map (sign n)=sign n := by
  induction n with
  | zero => simp only [sign_zero]; exact f.one
  | succ n ih => rw [sign_succ,sign_succ,f.neg,ih]

private theorem transport_det {R : Type u} {S : Type v} [CommRing R] [CommRing S]
    (f : Transport R S) (n : Nat) (A : Matrix R) :
    f.map (determinant n A)=determinant n (fun i j => f.map (A i j)) := by
  induction n generalizing A with
  | zero => exact f.one
  | succ n ih =>
    rw [determinant,determinant,transport_sum]
    apply sum_ext
    intro j _
    rw [f.mul,f.mul,transport_sign,ih]
    rfl

private theorem det_first_column_zero {R : Type u} [CommRing R]
    (n : Nat) (positive : 0<n) {A : Matrix R} (first : ∀ i, i<n → A i 0=0) :
    determinant n A=0 := by
  have eq : determinant n A=determinant n (replaceColumn A 0 (fun _ => 0)) := by
    apply det_ext n
    intro r c hr _
    by_cases z : c=0
    · subst c
      simpa only [replaceColumn,if_true] using first r hr
    · simp only [replaceColumn,if_neg z]
  exact eq.trans (det_column_zero n positive)

private theorem det_constant_upper {R : Type u} [CommRing R]
    (n : Nat) (a : R) (A : Matrix R)
    (diag : ∀ i, i<n → A i i=a) (below : ∀ i j, i<n → j<i → A i j=0) :
    determinant n A=a^n := by
  induction n generalizing A with
  | zero => rw [determinant,Semiring.pow_zero]
  | succ n ih =>
    let f := fun j => sign j*A 0 j*determinant n (minor A j)
    change sum f (n+1)=a^(n+1)
    calc
      sum f (n+1) = sum (fun j => if j=0 then f j else 0) (n+1) := by
        apply sum_ext
        intro j hj
        by_cases z : j=0
        · rw [if_pos z]
        · rw [if_neg z]
          have h : determinant n (minor A j)=0 := by
            apply det_first_column_zero n (by omega)
            intro i hi
            change A (i+1) (skip j 0)=0
            rw [show skip j 0=0 by simp [skip,show 0<j by omega]]
            exact below (i+1) 0 (by omega) (by omega)
          simp only [f,h,Semiring.mul_zero]
      _ = f 0 := sum_single f (n+1) 0 (by omega)
      _ = a^(n+1) := by
        have sub := ih (minor A 0)
          (fun i hi => by simpa only [minor,skip, Nat.not_lt_zero,if_false] using diag (i+1) (by omega))
          (fun i j hi hj => by
            change A (i+1) (skip 0 j)=0
            rw [show skip 0 j=j+1 by simp [skip]]
            exact below (i+1) (j+1) (by omega) (by omega))
        simp only [f,sign_zero,Semiring.one_mul,diag 0 (Nat.zero_lt_succ n),sub,Semiring.pow_succ]
        exact CommSemiring.mul_comm _ _

private def bitTransport : Transport Int (BitVec 1) where
  map := BitVec.ofInt 1
  zero := by decide
  one := by decide
  add := BitVec.ofInt_add
  mul := BitVec.ofInt_mul
  neg _ := BitVec.ofInt_neg

private def reduceSeries (p : Series Int) : Series (BitVec 1) :=
  ⟨fun j => BitVec.ofInt 1 (p.coeff j)⟩

private def bitSeriesTransport : Transport (Series Int) (Series (BitVec 1)) where
  map := reduceSeries
  zero := by apply Series.ext; intro j; simp only [reduceSeries,Series.coeff_zero]; decide
  one := by
    apply Series.ext
    intro j
    change BitVec.ofInt 1 (if j=0 then 1 else 0)=if j=0 then 1 else 0
    split <;> decide
  add p q := by apply Series.ext; intro j; exact BitVec.ofInt_add _ _
  mul p q := by
    apply Series.ext
    intro k
    change BitVec.ofInt 1 (sum (fun j => p.coeff j*q.coeff (k-j)) (k+1))=
      sum (fun j => BitVec.ofInt 1 (p.coeff j)*BitVec.ofInt 1 (q.coeff (k-j))) (k+1)
    rw [show BitVec.ofInt 1 (sum (fun j => p.coeff j*q.coeff (k-j)) (k+1))=
      sum (fun j => BitVec.ofInt 1 (p.coeff j*q.coeff (k-j))) (k+1) from
      transport_sum bitTransport _ (k+1)]
    exact sum_ext _ (fun j _ => BitVec.ofInt_mul _ _)
  neg p := by apply Series.ext; intro j; exact BitVec.ofInt_neg

private theorem bit_zero_iff (a : Int) : BitVec.ofInt 1 a=0 ↔ (2:Int) ∣ a := by
  constructor
  · intro h
    have eq := congrArg BitVec.toNat h
    rw [BitVec.toNat_ofInt] at eq
    have e : (a%2).toNat=0 := eq
    have nn := Int.emod_nonneg a (by decide : (2:Int)≠0)
    exact Int.dvd_iff_emod_eq_zero.mpr (by omega)
  · intro h
    apply BitVec.eq_of_toNat_eq
    rw [BitVec.toNat_ofInt]
    change ((a%2).toNat)=0
    rw [Int.dvd_iff_emod_eq_zero.mp h]
    rfl

private theorem reduce_shifted (A : Matrix Int) (i j : Nat) :
    reduceSeries (shiftedMatrix A i j)=shiftedMatrix (fun r t => BitVec.ofInt 1 (A r t)) i j := by
  apply Series.ext
  intro k
  have id : BitVec.ofInt 1 (identity Int i j)=identity (BitVec 1) i j := by
    unfold identity
    split <;> decide
  unfold shiftedMatrix
  change BitVec.ofInt 1 ((Series.shift (Series.constant (identity Int i j))-
        Series.constant (A i j)).coeff k)=
      (Series.shift (Series.constant (identity (BitVec 1) i j))-
        Series.constant (BitVec.ofInt 1 (A i j))).coeff k
  rw [Series.coeff_sub,Series.coeff_sub,Int.sub_eq_add_neg,BitVec.ofInt_add,BitVec.ofInt_neg,Ring.sub_eq_add_neg]
  cases k with
  | zero => rfl
  | succ k =>
    change BitVec.ofInt 1 (if k=0 then identity Int i j else 0)+(-BitVec.ofInt 1 0)=
      (if k=0 then identity (BitVec 1) i j else 0)+(-0)
    split
    · rw [id]
      rfl
    · rfl

private theorem X_power_lower {R : Type u} [CommRing R] (m k : Nat) (lt : k<m) :
    ((Series.X : Series R)^m).coeff k=0 := by
  induction m generalizing k with
  | zero => omega
  | succ m ih =>
    have eq : (Series.X : Series R)^(m+1)=Series.shift ((Series.X : Series R)^m) := by
      rw [Semiring.pow_succ]
      change Series.mul (Series.X^m) (Series.shift (Series.constant 1))=Series.shift (Series.X^m)
      rw [Series.mul_comm,Series.mul_shift,Series.mul_constant]
      congr 1
      apply Series.ext
      intro i
      exact Semiring.one_mul _
    rw [eq]
    cases k with
    | zero => rfl
    | succ k => exact ih k (by omega)

theorem characteristic_even_of_upper (m : Nat) (A : Matrix Int)
    (upper : ∀ i j, i<m → j≤i → (2:Int) ∣ A i j) (k : Nat) (lt : k<m) :
    (2:Int) ∣ (characteristic m A).coeff k := by
  let B : Matrix (BitVec 1) := fun i j => BitVec.ofInt 1 (A i j)
  have Bzero (i j : Nat) (hi : i<m) (hj : j≤i) : B i j=0 := (bit_zero_iff _).mpr (upper i j hi hj)
  have det : reduceSeries (characteristic m A)=characteristic m B := by
    unfold characteristic
    have h := transport_det bitSeriesTransport m (shiftedMatrix A)
    change reduceSeries (determinant m (shiftedMatrix A))=
      determinant m (fun i j => reduceSeries (shiftedMatrix A i j)) at h
    rw [h]
    exact det_ext m (fun i j _ _ => reduce_shifted A i j)
  have tri : characteristic m B=(Series.X : Series (BitVec 1))^m := by
    apply det_constant_upper
    · intro i hi
      unfold shiftedMatrix
      rw [Bzero i i hi (Nat.le_refl _)]
      simp only [identity,if_true]
      change (Series.X : Series (BitVec 1))-0=Series.X
      apply Series.ext
      intro q
      rw [Series.coeff_sub,Series.coeff_zero]
      exact BitVec.sub_zero _
    · intro i j hi hj
      unfold shiftedMatrix
      rw [Bzero i j hi (Nat.le_of_lt hj)]
      simp only [identity,if_neg (show i≠j by omega)]
      apply Series.ext
      intro q
      rw [Series.coeff_sub,Series.coeff_zero]
      cases q <;> simp [Series.shift,Series.constant]
  apply (bit_zero_iff _).mp
  change (reduceSeries (characteristic m A)).coeff k=0
  rw [det,tri]
  exact X_power_lower m k lt

#print axioms characteristic_even_of_upper

end CayleyHamilton
