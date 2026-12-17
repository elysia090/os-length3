import Init

/-! # Exact dyadic polynomial roots and affine observations

Sections in reading order: Hasse centres and residual jumps; degree-weight
bounds; finite-difference admission and first events in a generated observation
module; and effective degree after denominator clearance. See PROOF.md for
the input model, algorithm, cost, and exact scope of machine verification.
-/

/-! # Hasse centres and exact batched root jumps

A single self-contained proof from Pascal coefficients and integer
polynomials. Read this in order:

1. `hasse_translate` constructs the jet from the integer coefficient vector.
2. `aux_normal_form` constructs the normalized auxiliary polynomial on a valid parity.
3. `liftedY_valid` and `short_full_distance` justify the two lifting precisions.
4. `compare_centre` and `persistent_cut_lower` bound the remaining nonterminal chain.
5. `short_jump` and `node_recenter` preserve solutions and their exact coordinates.

`Degree` and `Order` specify the normalized input; `UniqueGate` is needed
only to locate a competing centre in the same parity. No Rust or machine
semantics or wall-clock bound is assumed or asserted here.
-/
namespace HasseCentre

abbrev W (n : Nat) : Int := 2^n

private theorem pos (n : Nat) : 0 < W n := Int.pow_pos (by decide)
private theorem nz (n : Nat) : W n ≠ 0 := Int.ne_of_gt (pos n)
private theorem split (a b : Nat) : W (a+b) = W a*W b := Int.pow_add 2 a b

private theorem weaken {i j : Nat} {z : Int} (h : i ≤ j) (hz : W j ∣ z) : W i ∣ z := by
  obtain ⟨k, rfl⟩ := Nat.le.dest h
  exact Int.dvd_trans (by rw [split]; exact Int.dvd_mul_right _ _) hz

def Odd (x : Int) : Prop := ∃ k : Int, x = 1+2*k

private theorem oddMul {x y : Int} (hx : Odd x) (hy : Odd y) : Odd (x*y) := by
  obtain ⟨a,rfl⟩ := hx
  obtain ⟨b,rfl⟩ := hy
  exact ⟨a+b+2*a*b, by grind⟩

private theorem notEven {x : Int} (hx : Odd x) (h : (2:Int) ∣ x) : False := by
  obtain ⟨a,ha⟩ := hx
  obtain ⟨b,hb⟩ := h
  omega

private theorem shell (x : Int) (k : Nat) :
    W k ∣ x ∨ ∃ j, j < k ∧ ∃ u : Int, Odd u ∧ x = W j*u := by
  induction k with
  | zero => exact .inl ⟨x, by simp [W]⟩
  | succ n ih =>
    rcases ih with ⟨u,hu⟩ | ⟨j,hj,v,hv,he⟩
    · by_cases h : (2:Int) ∣ u
      · obtain ⟨v,rfl⟩ := h
        exact .inl ⟨v, by rw [hu, split n 1, Int.mul_assoc]; rfl⟩
      · exact .inr ⟨n, Nat.lt_succ_self n, u, ⟨u/2, by omega⟩, hu⟩
    · exact .inr ⟨j, by omega, v, hv, he⟩

private theorem cancelOdd {x u : Int} {k : Nat} (ho : Odd u) (h : W k ∣ x*u) :
    W k ∣ x := by
  rcases shell x k with ok | ⟨j,hj,v,hv,rfl⟩
  · exact ok
  have low := weaken (show j+1 ≤ k by omega) h
  rw [split j 1, Int.mul_assoc] at low
  exact (notEven (oddMul hv ho) ((Int.mul_dvd_mul_iff_left (nz j)).mp low)).elim

private theorem index_lt (i : Nat) : (i:Int) < W i := by
  induction i with
  | zero => decide
  | succ n ih =>
    rw [split n 1]
    change (n:Int)+1 < W n*2
    have pp := pos n
    omega

private theorem index_shell (i : Nat) (p : i > 0) :
    ∃ j, j < i ∧ ∃ u : Int, Odd u ∧ (i:Int) = W j*u := by
  rcases shell (i:Int) i with ⟨q,hq⟩ | ok
  · have hh := index_lt i
    have pi : (i:Int) > 0 := by omega
    have he : (i:Int) % W i = (i:Int) := Int.emod_eq_of_lt (by omega) hh
    have hz : (i:Int) % W i = 0 := Int.dvd_iff_emod_eq_zero.mp ⟨q,hq⟩
    omega
  · exact ok

def sum (f : Nat → Int) : Nat → Int
  | 0 => 0
  | n+1 => sum f n+f n

def eval (c : Nat → Int) (d : Nat) (x : Int) : Int :=
  sum (fun i => c i*x^i) (d+1)

private theorem eval_zero (c : Nat → Int) (d : Nat) : eval c d 0 = c 0 := by
  induction d with
  | zero => simp [eval,sum]
  | succ n ih =>
    change eval c n 0 + c (n+1)*0^(n+1) = c 0
    rw [ih,Int.pow_succ]
    simp

private theorem sum_dvd {A : Int} {f : Nat → Int} (n : Nat)
    (hd : ∀ i, i<n → A ∣ f i) : A ∣ sum f n := by
  induction n with
  | zero => exact ⟨0, by simp [sum]⟩
  | succ n ih => exact Int.dvd_add (ih fun i h => hd i (by omega)) (hd n (by omega))

theorem sum_except {A : Int} {f : Nat → Int} (n m : Nat) (inside : m < n)
    (h : ∀ i, i < n → i ≠ m → A ∣ f i) : A ∣ sum f n - f m := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases hm : m = n
    · subst m
      rw [sum, Int.add_sub_cancel]
      exact sum_dvd n fun i hi => h i (by omega) (by omega)
    · rw [sum, show sum f n + f n - f m = sum f n - f m + f n by omega]
      exact Int.dvd_add (ih (by omega) fun i hi => h i (by omega))
        (h n (by omega) (by omega))

/-! ## 1. Pascal coefficients and their two product identities -/

def binom : Nat → Nat → Nat
  | _, 0 => 1
  | 0, _+1 => 0
  | n+1, k+1 => binom n k+binom n (k+1)

private theorem binom_above {n k : Nat} (h : n<k) : binom n k=0 := by
  induction n generalizing k with
  | zero =>
    cases k with
    | zero => omega
    | succ k => rfl
  | succ n ih =>
    cases k with
    | zero => omega
    | succ k =>
      rw [binom,ih (show n<k by omega),ih (show n<k+1 by omega)]

private theorem binom_diag (n : Nat) : binom n n=1 := by
  induction n with
  | zero => rfl
  | succ n ih => rw [binom,ih,binom_above (Nat.lt_succ_self _)]

def fac : Nat → Nat
  | 0 => 1
  | n+1 => (n+1)*fac n

private theorem fac_pos (n : Nat) : 0<fac n := by
  induction n with
  | zero => decide
  | succ n ih => exact Nat.mul_pos (by omega) ih

private theorem fac_next (n : Nat) : fac (n+1)=(n+1)*fac n := rfl

private theorem binom_factor {n k : Nat} (le : k≤n) :
    binom n k*fac k*fac (n-k)=fac n := by
  induction n generalizing k with
  | zero =>
    have k0 : k=0 := by omega
    subst k
    decide
  | succ n ih =>
    cases k with
    | zero => simp [binom,fac]
    | succ k =>
      by_cases edge : k=n
      · subst k
        simp [binom_diag,fac]
      · have kn : k<n := by omega
        have p := ih (Nat.le_of_lt kn)
        have q := ih (show k+1≤n by omega)
        have drop : n-k=(n-(k+1))+1 := by omega
        have shift : fac (n-k)=(n-k)*fac (n-(k+1)) := by
          calc
            fac (n-k) = fac ((n-(k+1))+1) := congrArg fac drop
            _ = _ := by rw [fac_next,← drop]
        calc
          binom (n+1) (k+1)*fac (k+1)*fac ((n+1)-(k+1)) =
              (k+1)*(binom n k*fac k*fac (n-k))+
              (n-k)*(binom n (k+1)*fac (k+1)*fac (n-(k+1))) := by
                rw [binom,show (n+1)-(k+1)=n-k by omega,shift,fac_next k]
                grind
          _ = fac (n+1) := by
                rw [p,q,fac_next,← Nat.add_mul,show k+1+(n-k)=n+1 by omega]

/-- (i choose(k+i,k)) = ((k+1) choose(k+i,k+1)), including i=0. -/
theorem binom_adjacent (k i : Nat) :
    i*binom (k+i) k=(k+1)*binom (k+i) (k+1) := by
  cases i with
  | zero => simp [binom_above (Nat.lt_succ_self k)]
  | succ i =>
    let n := k+(i+1)
    have h := binom_factor (show k≤n by dsimp [n]; omega)
    have h' := binom_factor (show k+1≤n by dsimp [n]; omega)
    rw [show n-k=i+1 by dsimp [n]; omega,fac_next i] at h
    rw [show n-(k+1)=i by dsimp [n]; omega,fac_next k] at h'
    change (i+1)*binom n k=(k+1)*binom n (k+1)
    apply Nat.eq_of_mul_eq_mul_right (Nat.mul_pos (fac_pos k) (fac_pos i))
    calc
      _ = binom n k*fac k*((i+1)*fac i) := by grind
      _ = fac n := h
      _ = binom n (k+1)*((k+1)*fac k)*fac i := h'.symm
      _ = _ := by grind

/-- Choose from two nested slices in either order. This is the coefficient
identity needed by repeated Hasse translation. -/
theorem binom_slices (n k j : Nat) :
    binom n (k+j)*binom (k+j) k=binom n k*binom (n-k) j := by
  by_cases fit : k+j≤n
  · let u := n-(k+j)
    have p := binom_factor fit
    have q := binom_factor (show k≤k+j by omega)
    have a := binom_factor (show k≤n by omega)
    have b := binom_factor (show j≤n-k by omega)
    rw [show (k+j)-k=j by omega] at q
    rw [show (n-k)-j=u by dsimp [u]; omega] at b
    change binom n (k+j)*fac (k+j)*fac u=fac n at p
    apply Nat.eq_of_mul_eq_mul_right (Nat.mul_pos (Nat.mul_pos (fac_pos k) (fac_pos j)) (fac_pos u))
    calc
      _ = binom n (k+j)*(binom (k+j) k*fac k*fac j)*fac u := by grind
      _ = fac n := by rw [q,p]
      _ = binom n k*fac k*fac (n-k) := a.symm
      _ = binom n k*fac k*(binom (n-k) j*fac j*fac u) := by rw [b]
      _ = _ := by grind
  · have bad := binom_above (show n<k+j by omega)
    by_cases small : k≤n
    · have other := binom_above (show n-k<j by omega)
      simp [bad,other]
    · have other := binom_above (show n<k by omega)
      simp [bad,other]

/-! ## 2. Polynomial values and genuine Hasse translation

The sums are padded to the original degree bound. The zero-extended
Pascal coefficients make the triangular change of basis a rectangular
double sum. The translation is proved from this representation, not
supplied as a certificate premise.
-/

private theorem sum_zero_fun (n : Nat) : sum (fun _ => 0) n=0 := by
  induction n with
  | zero => rfl
  | succ n ih => rw [sum,ih,Int.add_zero]

private theorem sum_head (f : Nat → Int) (n : Nat) :
    sum f (n+1)=f 0+sum (fun i => f (i+1)) n := by
  induction n with
  | zero => simp [sum]
  | succ n ih =>
    change sum f (n+1)+f (n+1)=f 0+(sum (fun i => f (i+1)) n+f (n+1))
    rw [ih]
    omega

private theorem sum_congr_lt {f g : Nat → Int} (n : Nat) (h : ∀ i, i<n → f i=g i) :
    sum f n=sum g n := by
  induction n with
  | zero => rfl
  | succ n ih => rw [sum,sum,ih (fun i hi => h i (by omega)),h n (by omega)]

private theorem sum_scale (a : Int) (f : Nat → Int) (n : Nat) :
    sum (fun i => a*f i) n=a*sum f n := by
  induction n with
  | zero => simp [sum]
  | succ n ih => simp only [sum,Int.mul_add,ih]

private theorem sum_lin (a b : Int) (f g : Nat → Int) (n : Nat) :
    sum (fun i => a*f i+b*g i) n=a*sum f n+b*sum g n := by
  induction n with
  | zero => simp [sum]
  | succ n ih => simp only [sum,Int.mul_add,ih]; omega

private theorem sum_swap (f : Nat → Nat → Int) (a b : Nat) :
    sum (fun i => sum (f i) b) a=sum (fun j => sum (fun i => f i j) a) b := by
  induction a with
  | zero =>
    change 0=sum (fun _ => 0) b
    exact (sum_zero_fun b).symm
  | succ a ih =>
    change sum (fun i => sum (f i) b) a+sum (f a) b =
      sum (fun j => sum (fun i => f i j) a+f a j) b
    rw [ih]
    simpa [Int.one_mul] using (sum_lin 1 1 (fun j => sum (fun i => f i j) a) (f a) b).symm

private theorem sum_pad (f : Nat → Int) {start end_ : Nat} (le : start≤end_)
    (zero : ∀ i, start≤i → f i=0) : sum f end_=sum f start := by
  obtain ⟨k,rfl⟩ := Nat.le.dest le
  induction k with
  | zero => rfl
  | succ k ih => rw [Nat.add_succ,sum,ih (by omega),zero _ (by omega),Int.add_zero]

def powerTerm (n j : Nat) (a z : Int) : Int :=
  (binom n j:Int)*a^(n-j)*z^j

private theorem power_above {n j : Nat} (large : n<j) (a z : Int) :
    powerTerm n j a z=0 := by simp [powerTerm,binom_above large]

private theorem power_head (n : Nat) (a z : Int) :
    powerTerm (n+1) 0 a z=a*powerTerm n 0 a z := by
  simp only [powerTerm,binom,Nat.sub_zero,Int.pow_zero,Int.pow_succ a n]
  grind

private theorem power_pascal (n j : Nat) (a z : Int) :
    powerTerm (n+1) (j+1) a z=a*powerTerm n (j+1) a z+z*powerTerm n j a z := by
  simp only [powerTerm,binom,Int.natCast_add,show (n+1)-(j+1)=n-j by omega,Int.pow_succ z j]
  by_cases fit : j+1≤n
  · rw [show n-j=(n-(j+1))+1 by omega,Int.pow_succ a (n-(j+1))]
    grind
  · rw [binom_above (show n<j+1 by omega)]
    grind

private theorem power_sum (n : Nat) (a z : Int) :
    sum (fun j => powerTerm n j a z) (n+1)=(a+z)^n := by
  induction n with
  | zero => simp [sum,powerTerm,binom]
  | succ n ih =>
    let f := fun j => powerTerm n j a z
    have full : sum f (n+2)=sum f (n+1) := by
      change sum f (n+1)+powerTerm n (n+1) a z=sum f (n+1)
      rw [power_above (Nat.lt_succ_self _) a z,Int.add_zero]
    have line := sum_head f (n+1)
    rw [full] at line
    have rows : (fun j => powerTerm (n+1) (j+1) a z) =
        (fun j => a*f (j+1)+z*f j) := funext (fun j => power_pascal n j a z)
    rw [sum_head,power_head,rows,sum_lin,Int.pow_succ]
    change a*f 0+(a*sum (fun j => f (j+1)) (n+1)+z*sum f (n+1))=(a+z)^n*(a+z)
    calc
      _ = a*(f 0+sum (fun j => f (j+1)) (n+1))+z*sum f (n+1) := by grind
      _ = _ := by rw [← line,show sum f (n+1)=(a+z)^n from ih]; grind

private theorem power_padded {n d : Nat} (le : n≤d) (a z : Int) :
    sum (fun j => powerTerm n j a z) (d+1)=(a+z)^n := by
  rw [sum_pad _ (show n+1≤d+1 by omega)
        (fun i hi => power_above (show n<i by omega) a z),power_sum]

private theorem monomial_shift (n i d : Nat) (le : n≤d) (a z : Int) :
    (binom n i:Int)*(a+z)^(n-i) =
      sum (fun j => (binom (i+j) i:Int)*((binom n (i+j):Int)*a^(n-(i+j)))*z^j) (d+1) := by
  rw [← power_padded (show n-i≤d by omega) a z,← sum_scale]
  apply sum_congr_lt
  intro j _
  have terms := congrArg (fun b : Nat => (b:Int)) (binom_slices n i j)
  simp only [Int.natCast_mul] at terms
  unfold powerTerm
  rw [show n-(i+j)=(n-i)-j by omega]
  calc
    _ = ((binom n i:Int)*(binom (n-i) j:Int))*a^(n-i-j)*z^j := by grind
    _ = _ := by rw [← terms]; grind

def hasse (coeff : Nat → Int) (d : Nat) (a : Int) (i : Nat) : Int :=
  sum (fun j => coeff j*((binom j i:Int)*a^(j-i))) (d+1)

theorem hasse_zero (c : Nat → Int) (d : Nat) (a : Int) :
    hasse c d a 0=eval c d a := by simp [hasse,eval,binom]

theorem hasse_shift (c : Nat → Int) (d : Nat) (a z : Int) (i : Nat) :
    hasse c d (a+z) i =
      sum (fun j => (binom (i+j) i:Int)*(hasse c d a (i+j)*z^j)) (d+1) := by
  let F := fun n j => (binom (i+j) i:Int)*
    ((c n*((binom n (i+j):Int)*a^(n-(i+j))))*z^j)
  calc
    _ = sum (fun n => sum (F n) (d+1)) (d+1) := by
      unfold hasse
      apply sum_congr_lt
      intro n near
      rw [monomial_shift n i d (by omega) a z,← sum_scale]
      apply sum_congr_lt
      intro j _
      dsimp [F]
      grind
    _ = sum (fun j => sum (fun n => F n j) (d+1)) (d+1) := sum_swap F _ _
    _ = _ := by
      apply sum_congr_lt
      intro j _
      change sum (fun n => F n j) (d+1) =
        (binom (i+j) i:Int)*(sum (fun n => c n*((binom n (i+j):Int)*a^(n-(i+j)))) (d+1)*z^j)
      calc
        _ = ((binom (i+j) i:Int)*z^j) * sum (fun n => c n*((binom n (i+j):Int)*a^(n-(i+j)))) (d+1) := by
          rw [← sum_scale]
          apply sum_congr_lt
          intro n _
          dsimp [F]
          grind
        _ = _ := by grind

theorem hasse_translate (c : Nat → Int) (d : Nat) (a b : Int) (i : Nat) :
    hasse c d b i =
      sum (fun j => (binom (i+j) i:Int)*(hasse c d a (i+j)*(b-a)^j)) (d+1) := by
  simpa only [show a+(b-a)=b by omega] using hasse_shift c d a (b-a) i

/-- The degree here is the degree after reduction modulo 2, not d. -/
structure Degree (c : Nat → Int) (d m : Nat) : Prop where
  positive : 0<m
  bounded : m≤d
  pivot : Odd (c m)
  upper : ∀ i, m<i → i≤d → (2:Int) ∣ c i

private theorem hasse_even {c d m} (deg : Degree c d m) (a : Int) {i : Nat} (hi : m<i) :
    (2:Int) ∣ hasse c d a i := by
  unfold hasse
  apply sum_dvd
  intro j small
  by_cases low : j<i
  · simp [binom_above low]
  · exact Int.dvd_mul_of_dvd_left (deg.upper j (by omega) (by omega))

private theorem hasse_odd {c d m} (deg : Degree c d m) (a : Int) :
    Odd (hasse c d a m) := by
  let f := fun j => c j*((binom j m:Int)*a^(j-m))
  have other : (2:Int) ∣ sum f (d+1)-f m :=
    sum_except _ _ (by have := deg.bounded; omega) (by
      intro j small ne
      by_cases low : j<m
      · simp [f,binom_above low]
      · exact Int.dvd_mul_of_dvd_left (deg.upper j (by omega) (by omega)))
  have base : f m=c m := by simp [f,binom_diag]
  obtain ⟨z,hz⟩ := other
  obtain ⟨u,hu⟩ := deg.pivot
  refine ⟨u+z,?_⟩
  change sum f (d+1)=1+2*(u+z)
  omega

def aux (c : Nat → Int) (d m : Nat) (x : Int) : Int := hasse c d x (m-1)

def auxCoeff (c : Nat → Int) (d m : Nat) (e : Int) (i : Nat) : Int :=
  (binom ((m-1)+i) (m-1):Int)*hasse c d e ((m-1)+i)

theorem aux_expansion (c : Nat → Int) (d m : Nat) (e x : Int) :
    aux c d m (e+x)=eval (auxCoeff c d m e) d x := by
  rw [aux,hasse_shift]
  unfold eval auxCoeff
  apply sum_congr_lt
  intro j _
  grind

/-! ## 3. Normalize the auxiliary polynomial on one parity

Set g = P^[m-1]. At e, cᵢ is the coefficient of X^i in g(e+X).
The two Pascal identities give c₁ = m·P^[m](e) and
i·cᵢ = m·binomial(i+m-1,m)·P^[i+m-1](e) for i ≥ 2.
The coefficient P^[m](e) is odd, and P^[i+m-1](e) is even for i ≥ 2.
The following record puts those consequences in a form for arithmetic;
`aux_link` proves the real Hasse coefficients satisfy it. -/
structure HasseLink (c : Nat → Int) (m : Nat) : Prop where
  linear : ∃ u, Odd u ∧ c 1 = (m:Int)*u
  higher : ∀ (i : Nat), 2 ≤ i → ∃ weight v : Int, (2:Int) ∣ v ∧ (i:Int)*c i = (m:Int)*weight*v

structure AtParity (c : Nat → Int) (t : Nat) : Prop where
  linear : ∃ u, Odd u ∧ c 1 = W t*u
  higher : ∀ (i : Nat), 2 ≤ i → W (t+1) ∣ (i:Int)*c i

theorem hasse_to_valuation {c : Nat → Int} {m t : Nat} (h : HasseLink c m)
    (mt : ∃ u, Odd u ∧ (m:Int) = W t*u) : AtParity c t := by
  obtain ⟨u,hu,me⟩ := mt
  obtain ⟨v,hv,ve⟩ := h.linear
  refine ⟨⟨u*v,oddMul hu hv,by rw [ve,me,Int.mul_assoc]⟩, fun i hi => ?_⟩
  obtain ⟨weight,v',⟨r,hr⟩,eq⟩ := h.higher i hi
  refine ⟨u*weight*r, ?_⟩
  rw [eq,me,hr,split t 1]
  change W t*u*weight*(2*r) = W t*2*(u*weight*r)
  grind

theorem aux_link {p d m} (deg : Degree p d m) (e : Int) :
    HasseLink (auxCoeff p d m e) m := by
  have pm : m-1+1=m := by have := deg.positive; omega
  refine ⟨⟨hasse p d e m,hasse_odd deg e,?_⟩,?_⟩
  · have one := binom_adjacent (m-1) 1
    rw [pm,Nat.one_mul,binom_diag,Nat.mul_one] at one
    unfold auxCoeff
    rw [pm,one]
  · intro i hi
    have upper : m<m-1+i := by have := deg.positive; omega
    have adj := congrArg (fun n : Nat => (n:Int)) (binom_adjacent (m-1) i)
    simp only [Int.natCast_mul,pm] at adj
    refine ⟨(binom (m-1+i) m:Int),hasse p d e (m-1+i),hasse_even deg e upper,?_⟩
    unfold auxCoeff
    rw [← Int.mul_assoc,adj,Int.mul_assoc]

def Order (m t : Nat) : Prop := ∃ u : Int, Odd u ∧ (m:Int)=W t*u

theorem aux_at_parity {p d m t} (deg : Degree p d m) (order : Order m t) (e : Int) :
    AtParity (auxCoeff p d m e) t :=
  hasse_to_valuation (aux_link deg e) order

theorem order_exists (m : Nat) (pos : 0<m) : ∃ t, t<m ∧ Order m t := index_shell m pos

theorem aux_constant (p : Nat → Int) (d m : Nat) (e : Int) :
    auxCoeff p d m e 0=aux p d m e := by simp [auxCoeff,aux,binom_diag]

/-- Multiplying by 2^i more than compensates for the factor i in the
Hasse identity. The upper coefficients survive the division as even. -/
theorem higher_even {c : Nat → Int} {t i : Nat} (h : AtParity c t) (hi : 2 ≤ i) :
    W (t+2) ∣ W i*c i := by
  obtain ⟨j,hj,u,hu,ie⟩ := index_shell i (by omega)
  have old : W (t+1) ∣ (W j*c i)*u := by
    have orig := h.higher i hi
    rw [ie,show (W j*u)*c i = (W j*c i)*u by grind] at orig
    exact orig
  have d := cancelOdd hu old
  have v := Int.mul_dvd_mul (Int.dvd_refl (W (i-j))) d
  rw [← Int.mul_assoc, ← split (i-j) j, Nat.sub_add_cancel (Nat.le_of_lt hj),
      ← split (i-j) (t+1)] at v
  exact weaken (show t+2 ≤ i-j+(t+1) by omega) v

private theorem nonconstant_bits {c : Nat → Int} {t i : Nat} (h : AtParity c t) (hi : 0<i) :
    W (t+1) ∣ W i*c i := by
  by_cases one : i=1
  · subst i
    obtain ⟨u,_,eq⟩ := h.linear
    exact ⟨u, by rw [eq,split t 1]; grind⟩
  exact weaken (show t+1≤t+2 by omega) (higher_even h (by omega))

/-- The parity test is pointwise, including when it fails. -/
theorem parity_gate_iff {g : Int → Int} {c : Nat → Int} {t d : Nat} {e : Int}
    (h : AtParity c t) (expansion : ∀ x, g (e+x)=eval c d x) (y : Int) :
    W (t+1) ∣ g (e+2*y) ↔ W (t+1) ∣ c 0 := by
  rw [expansion]
  let f := fun i => c i*(2*y)^i
  have others : W (t+1) ∣ sum f (d+1)-f 0 :=
    sum_except _ _ (by omega) (by
      intro i _ notZero
      have scale := Int.dvd_mul_of_dvd_left (c := y^i) (nonconstant_bits h (by omega : 0<i))
      simpa only [f,Int.mul_pow,show (2:Int)^i = W i from rfl,
        show c i*(W i*y^i)=W i*c i*y^i by grind] using scale)
  have head : f 0=c 0 := by simp [f]
  rw [head] at others
  exact Int.dvd_iff_dvd_of_dvd_sub others

def normalize (c : Nat → Int) (t : Nat) (i : Nat) : Int := W i*c i/W (t+1)

theorem normalize_exact {c : Nat → Int} {t : Nat} (h : AtParity c t)
    (constant : W (t+1) ∣ c 0) (i : Nat) : W (t+1)*normalize c t i = W i*c i := by
  apply Int.mul_ediv_cancel_of_dvd
  by_cases zero : i=0
  · subst i
    simpa [W] using constant
  exact nonconstant_bits h (by omega)

theorem normalized_odd {c : Nat → Int} {t : Nat} (h : AtParity c t) :
    Odd (normalize c t 1) := by
  obtain ⟨u,hu,eq⟩ := h.linear
  unfold normalize
  rw [eq,split t 1, show W 1*(W t*u) = (W t*W 1)*u by grind,
      Int.mul_ediv_cancel_left _ (Int.mul_ne_zero (nz t) (nz 1))]
  exact hu

theorem normalized_even {c : Nat → Int} {t i : Nat} (h : AtParity c t) (hi : 2 ≤ i) :
    (2:Int) ∣ normalize c t i := by
  obtain ⟨v,he⟩ := higher_even h hi
  conv at he => rhs; rw [show t+2=t+1+1 by omega,split, Int.mul_assoc]
  unfold normalize
  rw [he,Int.mul_ediv_cancel_left _ (nz (t+1))]
  exact Int.dvd_mul_right _ _

theorem eval_scale {c : Nat → Int} {t : Nat} (h : AtParity c t)
    (constant : W (t+1) ∣ c 0) (d : Nat) (y : Int) :
    W (t+1)*eval (normalize c t) d y = eval c d (2*y) := by
  unfold eval
  generalize d+1=n
  induction n with
  | zero => simp [sum]
  | succ n ih =>
    simp only [sum,Int.mul_add,ih]
    congr 1
    rw [← Int.mul_assoc,normalize_exact h constant,Int.mul_pow]
    unfold W
    grind

/-- The admitted parity is exactly represented by an integer polynomial
whose linear coefficient is odd and all higher coefficients are even. -/
theorem parity_normalization {g : Int → Int} {c : Nat → Int} {t d : Nat} {e : Int}
    (h : AtParity c t) (expansion : ∀ x, g (e+x) = eval c d x)
    (constant : W (t+1) ∣ c 0) :
    (∀ y, g (e+2*y) = W (t+1)*eval (normalize c t) d y) ∧
      Odd (normalize c t 1) ∧ ∀ i, 2 ≤ i → (2:Int) ∣ normalize c t i :=
  ⟨fun y => (expansion _).trans (eval_scale h constant d y).symm,
    normalized_odd h,fun _ hi => normalized_even h hi⟩

private theorem pow_diff (y z : Int) (i : Nat) :
    ∃ u, y^i-z^i = (y-z)*u := by
  induction i with
  | zero => exact ⟨0, by simp⟩
  | succ n ih =>
    obtain ⟨u,eq⟩ := ih
    refine ⟨y^n+u*z, ?_⟩
    rw [Int.pow_succ,Int.pow_succ]
    calc
      y^n*y-z^n*z = (y-z)*y^n+(y^n-z^n)*z := by grind
      _ = (y-z)*(y^n+u*z) := by rw [eq]; grind

private theorem tail_quotient (b : Nat → Int) (even : ∀ i, 2 ≤ i → (2:Int) ∣ b i)
    (n : Nat) (y z : Int) :
    ∃ q, eval b (n+1) y - eval b (n+1) z = (y-z)*(b 1+2*q) := by
  induction n with
  | zero =>
    exact ⟨0, by simp [eval,sum] <;> grind⟩
  | succ n ih =>
    obtain ⟨s,he⟩ := ih
    obtain ⟨a,ha⟩ := even (n+2) (by omega)
    obtain ⟨r,hr⟩ := pow_diff y z (n+2)
    refine ⟨s+a*r, ?_⟩
    change (eval b (n+1) y+b (n+2)*y^(n+2))-
      (eval b (n+1) z+b (n+2)*z^(n+2)) = _
    calc
      _ = (eval b (n+1) y-eval b (n+1) z)+b (n+2)*(y^(n+2)-z^(n+2)) := by grind
      _ = _ := by rw [he,ha,hr]; grind

/-- Only the common parity matters. This replaces a t+1-bit premise in
the old chain proof when the producer chooses its centre this way. -/
theorem same_parity_slope {g : Int → Int} {c : Nat → Int} {t d : Nat} {e : Int}
    (h : AtParity c t) (constant : W (t+1) ∣ c 0)
    (expansion : ∀ x, g (e+x) = eval c (d+1) x) (y z : Int) :
    ∃ u, Odd u ∧ g (e+2*y)-g (e+2*z) = W t*((2*y-2*z)*u) := by
  obtain ⟨eq,⟨v,hv⟩,even⟩ := parity_normalization h expansion constant
  obtain ⟨q,hq⟩ := tail_quotient _ even d y z
  refine ⟨normalize c t 1+2*q, ⟨v+q, by rw [hv]; omega⟩, ?_⟩
  rw [eq y,eq z, ← Int.mul_sub,hq,split t 1]
  change W t*2*((y-z)*(normalize c t 1+2*q)) = _
  grind

/-- Divisibility by 2^L at both centres loses at most t bits on taking
the difference. Together with Hasse translation this yields L ≤ K+t. -/
theorem root_distance {g : Int → Int} {c : Nat → Int} {t d L : Nat} {e : Int}
    (h : AtParity c t) (constant : W (t+1) ∣ c 0)
    (expansion : ∀ x, g (e+x) = eval c (d+1) x) {y z : Int}
    (ry : W L ∣ g (e+2*y)) (rz : W L ∣ g (e+2*z)) :
    W (L-t) ∣ (e+2*y)-(e+2*z) := by
  rw [show (e+2*y)-(e+2*z)=2*y-2*z by omega]
  by_cases low : t≤L
  · obtain ⟨u,hu,eq⟩ := same_parity_slope h constant expansion y z
    have diff := Int.dvd_sub ry rz
    have ww : W L = W t*W (L-t) := by rw [← split, Nat.add_sub_of_le low]
    rw [eq,ww] at diff
    exact cancelOdd hu ((Int.mul_dvd_mul_iff_left (nz t)).mp diff)
  · rw [Nat.sub_eq_zero_of_le (by omega)]
    exact ⟨2*y-2*z,by simp [W]⟩

def Gate (p : Nat → Int) (d m t : Nat) (e : Int) : Prop :=
  W (t+1) ∣ aux p d m e

theorem aux_gate_iff {p d m t} (deg : Degree p d m) (order : Order m t) (e y : Int) :
    W (t+1) ∣ aux p d m (e+2*y) ↔ Gate p d m t e := by
  rw [Gate,← aux_constant p d m e]
  exact parity_gate_iff (aux_at_parity deg order e) (aux_expansion p d m e) y

def normalAux (p : Nat → Int) (d m t : Nat) (e y : Int) : Int :=
  eval (normalize (auxCoeff p d m e) t) d y

theorem aux_normal_form {p d m t} (deg : Degree p d m) (order : Order m t) {e : Int}
    (gate : Gate p d m t e) :
    (∀ y, aux p d m (e+2*y) = W (t+1)*normalAux p d m t e y) ∧
      Odd (normalize (auxCoeff p d m e) t 1) ∧
      ∀ i, 2≤i → (2:Int) ∣ normalize (auxCoeff p d m e) t i := by
  have constant : W (t+1) ∣ auxCoeff p d m e 0 := by rw [aux_constant]; exact gate
  exact parity_normalization (aux_at_parity deg order e) (aux_expansion p d m e) constant

theorem normal_aux_exact {p d m t} (deg : Degree p d m) (order : Order m t) {e : Int}
    (gate : Gate p d m t e) (y : Int) :
    aux p d m (e+2*y) = W (t+1)*normalAux p d m t e y :=
  (aux_normal_form deg order gate).1 y

/-! ## 4. Construct a short centre and a full centre -/

/-! ## Newton on an ordinary integer polynomial
The hypotheses on Taylor expansion are constructive: Horner evaluation
builds a value and derivative satisfying both remainders simultaneously. -/

structure Jet where
  val : Int → Int
  deriv : Int → Int
  taylor : ∀ x h, ∃ q, val (x+h) = val x + deriv x*h + h*h*q
  diff : ∀ x h, ∃ q, deriv (x+h) = deriv x + h*q

def Jet.zero : Jet where
  val _ := 0
  deriv _ := 0
  taylor _ _ := ⟨0, by simp⟩
  diff _ _ := ⟨0, by simp⟩

def Jet.push (c : Int) (p : Jet) : Jet where
  val x := c + x*p.val x
  deriv x := p.val x + x*p.deriv x
  taylor x h := by
    obtain ⟨q,hq⟩ := p.taylor x h
    exact ⟨p.deriv x + (x+h)*q, by rw [hq]; grind⟩
  diff x h := by
    obtain ⟨q,hq⟩ := p.taylor x h
    obtain ⟨r,hr⟩ := p.diff x h
    exact ⟨2*p.deriv x + h*q + (x+h)*r, by rw [hq,hr]; grind⟩

structure Good (G : Jet) (D x v : Int) : Prop where
  root : D ∣ G.val x
  inverse : D ∣ 1 - G.deriv x*v

def step (G : Jet) (x v : Int) : Int × Int :=
  let y := x + -(G.val x * v)
  (y, v * (2 - G.deriv y * v))

/-- One root correction and one inverse correction double *both* precisions. -/
theorem double (G : Jet) {D x v : Int} (ok : Good G D x v) :
    Good G (D*D) (step G x v).1 (step G x v).2 := by
  let h := -(G.val x * v)
  let y := x+h
  have hD : D ∣ h := by
    obtain ⟨q,hq⟩ := ok.root
    exact ⟨-(q*v), by dsimp [h]; rw [hq]; grind⟩
  have inv : D ∣ 1 - G.deriv y*v := by
    obtain ⟨q,hq⟩ := G.diff x h
    have old := ok.inverse
    have d : D ∣ h*(q*v) := Int.dvd_mul_of_dvd_left hD
    rw [show G.deriv y = G.deriv x + h*q from hq,
        show 1 - (G.deriv x+h*q)*v = 1 - G.deriv x*v - h*(q*v) by grind]
    exact Int.dvd_sub old d
  change Good G (D*D) y (v*(2-G.deriv y*v))
  constructor
  · obtain ⟨q,hq⟩ := G.taylor x h
    have main := Int.mul_dvd_mul ok.root ok.inverse
    have rest : D*D ∣ h*h*q := Int.dvd_mul_of_dvd_left (Int.mul_dvd_mul hD hD)
    rw [show G.val y = G.val x + G.deriv x*h + h*h*q from hq,
        show G.val x + G.deriv x*h = G.val x*(1-G.deriv x*v) by dsimp [h]; grind]
    exact Int.dvd_add main rest
  · rw [show 1 - G.deriv y*(v*(2-G.deriv y*v)) =
          (1-G.deriv y*v)*(1-G.deriv y*v) by grind]
    exact Int.mul_dvd_mul inv inv

def lift (G : Jet) (initial : Int) : Nat → Int × Int
  | 0 => (initial, 1)
  | n+1 => let z := lift G initial n; step G z.1 z.2

theorem lift_spec (G : Jet) {x : Int} (ok : Good G 2 x 1) (s : Nat) :
    Good G (W (2^s)) (lift G x s).1 (lift G x s).2 := by
  induction s with
  | zero => exact ok
  | succ n ih =>
    rw [Nat.pow_succ, Nat.mul_two, split]
    exact double G ih

theorem lift_to (G : Jet) {x : Int} (ok : Good G 2 x 1) (N : Nat) :
    let z := lift G x (N.log2+1)
    W N ∣ G.val z.1 ∧ W N ∣ 1 - G.deriv z.1*z.2 := by
  have high := lift_spec G ok (N.log2+1)
  have enough : N ≤ 2^(N.log2+1) := Nat.le_of_lt Nat.lt_log2_self
  exact ⟨weaken enough high.root, weaken enough high.inverse⟩

def AuxSlope (G : Int → Int) : Prop :=
  ∀ y z, ∃ u, Odd u ∧ G y-G z = (y-z)*u

/-- The normalization and same-parity difference proved in ParityCentre
give the odd slope used below. This does not assume equality of the roots. -/
theorem slope_from_parity {g G : Int → Int} {e : Int} {t : Nat}
    (normalized : ∀ y, g (e+2*y) = W (t+1)*G y)
    (slope : ∀ y z, ∃ u, Odd u ∧ g (e+2*y)-g (e+2*z) = W t*((2*y-2*z)*u)) :
    AuxSlope G := by
  intro y z
  obtain ⟨u,hu,eq⟩ := slope y z
  refine ⟨u,hu,Int.eq_of_mul_eq_mul_left (nz (t+1)) ?_⟩
  rw [Int.mul_sub, ← normalized y, ← normalized z, eq, split t 1]
  change W t*((2*y-2*z)*u) = W t*2*((y-z)*u)
  grind

def centre (e y : Int) : Int := e+2*y

theorem short_centre {G : Int → Int} {e yShort yFull : Int} {h precision : Nat}
    (slope : AuxSlope G) (ph : 0<h) (fits : h-1≤precision)
    (short : W (h-1) ∣ G yShort) (full : W precision ∣ G yFull) :
    W h ∣ centre e yFull-centre e yShort := by
  obtain ⟨u,hu,eq⟩ := slope yFull yShort
  have dv := Int.dvd_sub (weaken fits full) short
  rw [eq] at dv
  obtain ⟨q,he⟩ := cancelOdd hu dv
  refine ⟨q, ?_⟩
  have wr : W h = 2*W (h-1) := by
    calc
      W h = W (1+(h-1)) := congrArg W (by omega)
      _ = W 1*W (h-1) := split 1 (h-1)
      _ = 2*W (h-1) := rfl
  rw [wr,Int.mul_assoc,← he]
  unfold centre
  omega

def ceiling (n m : Nat) : Nat := (n+m-1)/m

theorem cut_room_iff {n m k : Nat} (hm : 0<m) :
    k < ceiling n m ↔ m*k<n := by
  unfold ceiling
  rw [Nat.lt_div_iff_mul_lt hm, Nat.mul_comm k m]
  rw [show n+m-1-(m-1) = n by omega]

private theorem ceiling_positive {n m : Nat} (p : 0<n) (pm : 0<m) :
    0 < ceiling n m := by
  change 1 ≤ (n+m-1)/m
  apply (Nat.le_div_iff_mul_le pm).mpr
  omega

/-- The production gate implies the full auxiliary precision is at least
h-1, where h=ceil(n/m); no exponent subtraction underflows. -/
theorem guarded_precision {n m t : Nat} (hm : 2≤m) (gate : m*(t+1)<n) :
    0 < ceiling n m ∧ ceiling n m+t ≤ n := by
  have mul := Nat.mul_le_mul_right (t+1) hm
  have bound : n ≤ (n-t)*m := by
    have fit : n ≤ 2*(n-t) := by omega
    exact Nat.le_trans fit (by rw [Nat.mul_comm 2 (n-t)]; exact Nat.mul_le_mul_left _ hm)
  have ce : ceiling n m ≤ n-t := by
    unfold ceiling
    apply (Nat.div_le_iff_le_mul_add_pred (show 0<m by omega)).mpr
    rw [Nat.mul_comm m (n-t)]
    omega
  exact ⟨ceiling_positive (by omega) (by omega),by omega⟩

private theorem guard_width {m t n : Nat} (pm : 0<m) (order : Order m t)
    (gate : m*(t+1)<n) :
    0<ceiling n m ∧ ceiling n m+t≤n := by
  by_cases small : m=1
  · subst m
    have zero : t=0 := by
      by_cases z : t=0
      · exact z
      obtain ⟨u,_,eq⟩ := order
      have no : W 1 ∣ (1:Int) := weaken (show 1≤t by omega) ⟨u,eq⟩
      obtain ⟨x,hx⟩ := no
      change (1:Int)=2*x at hx
      omega
    subst t
    simp only [ceiling,Nat.add_sub_cancel,Nat.div_one,Nat.add_zero]
    omega
  exact guarded_precision (by omega) gate

def coefficientJet (coeff : Nat → Int) : Nat → Jet
  | 0 => Jet.zero
  | n+1 => Jet.push (coeff 0) (coefficientJet (fun i => coeff (i+1)) n)

theorem coefficientJet_val (c : Nat → Int) (n : Nat) (x : Int) :
    (coefficientJet c n).val x=sum (fun i => c i*x^i) n := by
  induction n generalizing c with
  | zero => rfl
  | succ n ih =>
    change c 0+x*(coefficientJet (fun i => c (i+1)) n).val x =
      sum (fun i => c i*x^i) (n+1)
    rw [ih,sum_head]
    simp only [Int.pow_zero,Int.mul_one]
    rw [← sum_scale]
    congr 1
    apply sum_congr_lt
    intro i _
    rw [Int.pow_succ x i]
    grind

private theorem odd_deriv (J : Jet) (s : AuxSlope J.val) (x : Int) : Odd (J.deriv x) := by
  obtain ⟨u,⟨k,hk⟩,slope⟩ := s (x+2) x
  obtain ⟨q,hq⟩ := J.taylor x 2
  rw [hk] at slope
  exact ⟨k-q,by omega⟩

private theorem odd_seed (J : Jet) (s : AuxSlope J.val) :
    Good J 2 (J.val 0%2) 1 := by
  let y := J.val 0%2
  constructor
  · obtain ⟨u,⟨k,hk⟩,eq⟩ := s y 0
    have rem := Int.emod_add_mul_ediv (J.val 0) 2
    change y+2*(J.val 0/2)=J.val 0 at rem
    change (2:Int) ∣ J.val y
    refine ⟨J.val 0/2+y+y*k,?_⟩
    rw [hk,Int.sub_zero] at eq
    calc
      J.val y = (J.val y-J.val 0)+J.val 0 := by omega
      _ = _ := by rw [eq,← rem]; grind
  · obtain ⟨k,hk⟩ := odd_deriv J s y
    change (2:Int) ∣ 1-J.deriv y*1
    exact ⟨-k,by rw [hk]; grind⟩

theorem aux_slope {p d m t} (deg : Degree p d m) (order : Order m t) {e : Int}
    (gate : Gate p d m t e) :
    AuxSlope (normalAux p d m t e) := by
  have dd : d-1+1=d := by have := deg.positive; have := deg.bounded; omega
  have const : W (t+1) ∣ auxCoeff p d m e 0 := by rw [aux_constant]; exact gate
  have exp : ∀ x, aux p d m (e+x)=eval (auxCoeff p d m e) (d-1+1) x := by
    intro x
    rw [dd]
    exact aux_expansion p d m e x
  exact slope_from_parity (normal_aux_exact deg order gate)
    (same_parity_slope (aux_at_parity deg order e) const exp)

def auxJet (p : Nat → Int) (d m t : Nat) (e : Int) : Jet :=
  coefficientJet (normalize (auxCoeff p d m e) t) (d+1)

theorem auxJet_val (p : Nat → Int) (d m t : Nat) (e y : Int) :
    (auxJet p d m t e).val y=normalAux p d m t e y :=
  coefficientJet_val _ _ _

def liftedY (p : Nat → Int) (d m t : Nat) (e : Int) (bits : Nat) : Int :=
  let J := auxJet p d m t e
  (lift J (J.val 0%2) (bits.log2+1)).1

theorem liftedY_valid {p d m t} (deg : Degree p d m) (order : Order m t) {e : Int}
    (gate : Gate p d m t e) (bits : Nat) :
    W bits ∣ normalAux p d m t e (liftedY p d m t e bits) := by
  let J := auxJet p d m t e
  have st : AuxSlope J.val := by
    have eq : J.val=normalAux p d m t e := funext (auxJet_val p d m t e)
    rw [eq]
    exact aux_slope deg order gate
  rw [← auxJet_val]
  exact (lift_to J (odd_seed J st) bits).1

theorem lifted_position {p d m t} (deg : Degree p d m) (order : Order m t) {e : Int}
    (gate : Gate p d m t e) (bits : Nat) :
    W (t+1+bits) ∣ aux p d m (centre e (liftedY p d m t e bits)) := by
  unfold centre
  rw [normal_aux_exact deg order gate,split]
  exact Int.mul_dvd_mul (Int.dvd_refl _) (liftedY_valid deg order gate bits)

def shortCentre (p : Nat → Int) (d m n t : Nat) (e : Int) : Int :=
  centre e (liftedY p d m t e (ceiling n m-1))

def fullCentre (p : Nat → Int) (d m n t : Nat) (e : Int) : Int :=
  centre e (liftedY p d m t e (n-(t+1)))

theorem short_valid {p d m n t} (deg : Degree p d m) (order : Order m t) {e : Int}
    (gate : Gate p d m t e) (enough : m*(t+1)<n) :
    W (ceiling n m+t) ∣ aux p d m (shortCentre p d m n t e) := by
  have pos := (guard_width deg.positive order enough).1
  rw [show ceiling n m+t=t+1+(ceiling n m-1) by omega]
  exact lifted_position deg order gate _

/-- The fast and full auxiliary choices are identical modulo 2^h. -/
theorem short_full_distance {p d m n t} (deg : Degree p d m) (order : Order m t) {e : Int}
    (gate : Gate p d m t e) (enough : m*(t+1)<n) :
    W (ceiling n m) ∣ fullCentre p d m n t e-shortCentre p d m n t e := by
  obtain ⟨ph,fit⟩ := guard_width deg.positive order enough
  exact short_centre (aux_slope deg order gate) ph (by omega)
    (liftedY_valid deg order gate _) (liftedY_valid deg order gate _)

/-! ## 5. The admissible staircase and its largest cut -/

/-- For ordinary Hasse coefficients the weights are binomial(i+j,i).
The proof needs only integrality, in either direction of translation. -/
def Translates (p : Int → Nat → Int) (d : Nat) : Prop :=
  ∀ a b : Int, ∀ i, i≤d → ∃ weight : Nat → Int,
    p b i = sum (fun j => weight j*(p a (i+j)*(b-a)^j)) (d+1)

theorem concrete_translates (p : Nat → Int) (d : Nat) : Translates (hasse p d) d := by
  intro a b i _
  exact ⟨fun j => (binom (i+j) i:Int),hasse_translate p d a b i⟩

def Stair (c : Nat → Int) (m k : Nat) : Prop :=
  ∀ i, i<m → W ((m-i)*k) ∣ c i

private theorem power {k : Nat} {x : Int} (h : W k ∣ x) (j : Nat) :
    W (j*k) ∣ x^j := by
  obtain ⟨q,rfl⟩ := h
  refine ⟨q^j, ?_⟩
  rw [Int.mul_pow, Nat.mul_comm j k]
  exact congrArg (· * q^j) Int.pow_mul.symm

theorem shift_stair {p : Int → Nat → Int} {d m k : Nat} {a b : Int}
    (tr : Translates p d) (deg : m≤d) (near : W k ∣ b-a) (good : Stair (p a) m k) :
    Stair (p b) m k := by
  intro i hi
  obtain ⟨weight,e⟩ := tr a b i (by omega)
  rw [e]
  apply sum_dvd
  intro j _
  apply Int.dvd_mul_of_dvd_right
  by_cases low : i+j<m
  · have expr : (m-i)*k = (m-(i+j))*k+j*k := by
      rw [← Nat.add_mul, show m-(i+j)+j=m-i by omega]
    rw [expr,split]
    exact Int.mul_dvd_mul (good (i+j) low) (power near j)
  · exact Int.dvd_mul_of_dvd_right (weaken
      (Nat.mul_le_mul_right k (show m-i≤j by omega)) (power near j))

theorem stairs_iff {p : Int → Nat → Int} {d m k : Nat} {a b : Int}
    (tr : Translates p d) (deg : m≤d) (near : W k ∣ b-a) :
    Stair (p a) m k ↔ Stair (p b) m k := by
  have rev : W k ∣ a-b := by
    rw [show a-b = -(b-a) by omega,Int.dvd_neg]
    exact near
  exact ⟨shift_stair tr deg near, shift_stair tr deg rev⟩

/-- The triangular conditions use at most m*k bits of each coefficient. -/
theorem stair_shadow {a b : Nat → Int} {m k : Nat}
    (shadow : ∀ i, i<m → W (m*k) ∣ b i-a i) :
    Stair a m k ↔ Stair b m k := by
  have bitwise (i : Nat) (hi : i<m) :=
    Int.dvd_iff_dvd_of_dvd_sub (weaken
      (Nat.mul_le_mul_right k (Nat.sub_le m i)) (shadow i hi))
  exact ⟨fun ok i hi => (bitwise i hi).mpr (ok i hi),
    fun ok i hi => (bitwise i hi).mp (ok i hi)⟩

def MaxCut (c : Nat → Int) (m h K : Nat) : Prop :=
  K<h ∧ Stair c m K ∧ ∀ j, j<h → Stair c m j → j≤K

/-- The same short centre works for all candidate cuts at once, not just
for a cut known beforehand. This is an iff, hence the largest cut is the same. -/
theorem short_max_iff {p : Int → Nat → Int} {d m h K : Nat} {a b : Int}
    (tr : Translates p d) (deg : m≤d) (near : W h ∣ b-a) :
    MaxCut (p a) m h K ↔ MaxCut (p b) m h K := by
  have both (j : Nat) (hj : j<h) :=
    stairs_iff tr deg (weaken (Nat.le_of_lt hj) near)
  constructor
  · rintro ⟨small,pass,maximal⟩
    exact ⟨small,(both K small).mp pass,fun j hi ok => maximal j hi ((both j hi).mpr ok)⟩
  · rintro ⟨small,pass,maximal⟩
    exact ⟨small,(both K small).mpr pass,fun j hi ok => maximal j hi ((both j hi).mp ok)⟩

/-! ## Capped trailing zeros and the jump length

The recursive definition specifies ctz with ctz(0) = N at precision N.
It is not a proposed implementation of the word primitive. -/

def ct (x : Int) : Nat → Nat
  | 0 => 0
  | n+1 => if W (n+1) ∣ x then n+1 else ct x n

theorem ct_iff (x : Int) (k n : Nat) : k ≤ ct x n ↔ k ≤ n ∧ W k ∣ x := by
  induction n with
  | zero =>
    rw [ct]
    exact ⟨fun h => ⟨h, weaken h (show W 0 ∣ x from ⟨x,by simp [W]⟩)⟩, And.left⟩
  | succ n ih =>
    rw [ct]
    split
    · next h => exact ⟨fun le => ⟨le,weaken le h⟩, And.left⟩
    · next h =>
      rw [ih]
      constructor
      · exact fun ⟨le,div⟩ => ⟨by omega,div⟩
      · rintro ⟨le,div⟩
        have ne : k ≠ n+1 := fun he => h (he ▸ div)
        exact ⟨by omega,div⟩

theorem ct_shadow {x y : Int} {n : Nat} (h : W n ∣ x-y) : ct x n = ct y n := by
  have hx := (ct_iff x (ct x n) n).mp (Nat.le_refl _)
  have hy := (ct_iff y (ct y n) n).mp (Nat.le_refl _)
  apply Nat.le_antisymm
  · have d := Int.dvd_sub hx.2 (weaken hx.1 h)
    rw [show x-(x-y) = y by omega] at d
    exact (ct_iff y _ _).mpr ⟨hx.1,d⟩
  · have d := Int.dvd_add hy.2 (weaken hy.1 h)
    rw [show y+(x-y) = x by omega] at d
    exact (ct_iff x _ _).mpr ⟨hy.1,d⟩

def limit (c : Nat → Int) (m N : Nat) : Nat → Nat
  | 0 => (N-1)/m
  | i+1 => min (limit c m N i) (ct (c i) N / (m-i))

theorem limit_spec (c : Nat → Int) {m N : Nat} (pm : 0 < m) (pn : 0 < N)
    (j n : Nat) (hn : n ≤ m) :
    j ≤ limit c m N n ↔ m*j < N ∧ ∀ i, i < n → W ((m-i)*j) ∣ c i := by
  induction n with
  | zero =>
    rw [limit, Nat.le_div_iff_mul_le pm, Nat.mul_comm j m]
    exact ⟨fun h => ⟨by omega, fun i hi => (by omega)⟩, fun ⟨h,_⟩ => by omega⟩
  | succ n ih =>
    rw [limit, Nat.le_min, ih (by omega), Nat.le_div_iff_mul_le (show 0 < m-n by omega),
        Nat.mul_comm j (m-n), ct_iff]
    constructor
    · rintro ⟨⟨small,lo⟩, _, current⟩
      refine ⟨small, fun i hi => ?_⟩
      by_cases h : i=n
      · subst i; exact current
      · exact lo i (by omega)
    · rintro ⟨small,lo⟩
      exact ⟨⟨small,fun i hi => lo i (by omega)⟩,
        Nat.le_trans (Nat.mul_le_mul_right j (Nat.sub_le m n)) (Nat.le_of_lt small),
        lo n (Nat.lt_succ_self _)⟩

theorem K_iff (c : Nat → Int) {m N : Nat} (pm : 0 < m) (pn : 0 < N) (j : Nat) :
    j ≤ limit c m N m ↔ m*j < N ∧ Stair c m j :=
  limit_spec c pm pn j m (Nat.le_refl _)


theorem computed_max (c : Nat → Int) {m n : Nat} (pm : 0<m) (pn : 0<n) :
    MaxCut c m (ceiling n m) (limit c m n m) := by
  have valid := (K_iff c pm pn _).mp (Nat.le_refl (limit c m n m))
  exact ⟨(cut_room_iff pm).mpr valid.1,valid.2,
    fun j room pass => (K_iff c pm pn j).mpr ⟨(cut_room_iff pm).mp room,pass⟩⟩

def shortCut (p : Nat → Int) (d m n t : Nat) (e : Int) : Nat :=
  limit (hasse p d (shortCentre p d m n t e)) m n m

theorem short_max {p d m n t} (deg : Degree p d m) (e : Int)
    (enough : m*(t+1)<n) :
    MaxCut (hasse p d (shortCentre p d m n t e)) m (ceiling n m) (shortCut p d m n t e) :=
  computed_max _ deg.positive (by omega)

theorem short_full_cut {p d m n t} (deg : Degree p d m) (order : Order m t) {e : Int}
    (gate : Gate p d m t e) (enough : m*(t+1)<n) :
    shortCut p d m n t e=limit (hasse p d (fullCentre p d m n t e)) m n m := by
  have short := short_max (t := t) deg e enough
  have moved := (short_max_iff (concrete_translates p d) deg.bounded
    (short_full_distance deg order gate enough)).mp short
  have full := computed_max (hasse p d (fullCentre p d m n t e)) deg.positive (n := n) (by omega)
  exact Nat.le_antisymm (full.2.2 _ moved.1 moved.2.1) (moved.2.2 _ full.1 full.2.1)

/-- The actual gate selects exactly one of the two possible parity seeds. -/
structure UniqueGate (p : Nat → Int) (d m t : Nat) (e : Int) : Prop where
  bit : e=0 ∨ e=1
  pass : Gate p d m t e
  only : ∀ z, (z=0 ∨ z=1) → Gate p d m t z → z=e

/-- If L ≤ t the congruence is trivial. Otherwise the divisible g(b)
forces b to lie in the unique admitted parity; no extra parity premise
on b is needed. The short lift already has h+t ≥ L correct bits of g. -/
theorem compare_centre {p d m n t L} (deg : Degree p d m) (order : Order m t)
    {e b : Int} (gate : UniqueGate p d m t e) (enough : m*(t+1)<n)
    (nonterminal : m*L<n) (root : W L ∣ aux p d m b) :
    W (L-t) ∣ b-shortCentre p d m n t e := by
  by_cases low : L≤t
  · rw [Nat.sub_eq_zero_of_le low]
    exact ⟨b-shortCentre p d m n t e,by simp [W]⟩
  let z := b/2
  let r := b%2
  have br : b=r+2*z := (Int.emod_add_mul_ediv _ _).symm
  have bit : r=0 ∨ r=1 := by
    have floor : 0≤r := Int.emod_nonneg b (by decide)
    have ceil : r<2 := Int.emod_lt_of_pos b (by decide)
    omega
  have parityRoot := weaken (show t+1≤L by omega) root
  rw [br] at parityRoot
  have same := gate.only r bit ((aux_gate_iff deg order r z).mp parityRoot)
  have be : b=e+2*z := by omega
  let y := liftedY p d m t e (ceiling n m-1)
  have room : L<ceiling n m := (cut_room_iff deg.positive).mpr nonterminal
  have qa : W L ∣ aux p d m (e+2*y) :=
    weaken (show L≤ceiling n m+t by omega) (short_valid deg order gate.pass enough)
  have qb : W L ∣ aux p d m (e+2*z) := by rw [← be]; exact root
  have dd : d-1+1=d := by have := deg.bounded; have := deg.positive; omega
  have exp : ∀ x, aux p d m (e+x)=eval (auxCoeff p d m e) (d-1+1) x := by
    intro x
    rw [dd]
    exact aux_expansion p d m e x
  have base : W (t+1) ∣ auxCoeff p d m e 0 := by rw [aux_constant]; exact gate.pass
  rw [be]
  exact root_distance (aux_at_parity deg order e) base exp qb qa

private theorem stair_weaken {c : Nat → Int} {m k L} (le : k≤L) :
    Stair c m L → Stair c m k := by
  intro h i small
  exact weaken (Nat.mul_le_mul_left _ le) (h i small)

/-- Every persistent nonterminal centre contributes a safe cut of length
L−t at the short centre, so the calculated largest cut is at least that long. -/
theorem persistent_cut_lower {p d m n t L} (deg : Degree p d m) (order : Order m t)
    {e b : Int} (gate : UniqueGate p d m t e) (enough : m*(t+1)<n)
    (nonterminal : m*L<n) (persistent : Stair (hasse p d b) m L) :
    L-t≤shortCut p d m n t e := by
  have g0 := persistent (m-1) (by have := deg.positive; omega)
  rw [show m-(m-1)=1 by have := deg.positive; omega,Nat.one_mul] at g0
  have wide := compare_centre deg order gate enough nonterminal g0
  let a := shortCentre p d m n t e
  have near : W (L-t) ∣ a-b := by
    rw [show a-b= -(b-a) by omega,Int.dvd_neg]
    exact wide
  have shifted := shift_stair (concrete_translates p d) deg.bounded near
    (stair_weaken (Nat.sub_le L t) persistent)
  have active : L-t<ceiling n m :=
    Nat.lt_of_le_of_lt (Nat.sub_le _ _) ((cut_room_iff deg.positive).mpr nonterminal)
  exact (short_max (t := t) deg e enough).2.2 _ active shifted

/-- Only the t possible extra same-degree nonterminal steps remain. -/
theorem remaining_after_short_cut {p d m n t L} (deg : Degree p d m) (order : Order m t)
    {e b : Int} (gate : UniqueGate p d m t e) (enough : m*(t+1)<n)
    (nonterminal : m*L<n) (persistent : Stair (hasse p d b) m L) :
    L-shortCut p d m n t e≤t := by
  have k := persistent_cut_lower deg order gate enough nonterminal persistent
  omega

/-! ## Coordinate change, never a different residual problem -/

def residual (P : Int → Int) (a : Int) (m k : Nat) (y : Int) : Int :=
  P (a+W k*y)/W (m*k)

def origin (O a : Int) (J : Nat) : Int := O+W J*a

/-- The same integer translation q relates the quotient values *and*
the outer coordinates. No remainder is lost in the coordinate change.
Exact divisibility of the quotient is supplied separately by the jump proof. -/
theorem node_recenter (P : Int → Int) {O a b : Int} {J m k : Nat}
    (near : W k ∣ b-a) :
    ∃ q : Int, ∀ y,
      (origin O b J+W (J+k)*y, residual P b m k y) =
        (origin O a J+W (J+k)*(y+q), residual P a m k (y+q)) := by
  obtain ⟨q,hq⟩ := near
  refine ⟨q,fun y => ?_⟩
  have base : b = a+W k*q := by omega
  have coord : b+W k*y = a+W k*(y+q) := by rw [base]; grind
  apply Prod.ext
  · change O+W J*b+W (J+k)*y = O+W J*a+W (J+k)*(y+q)
    rw [base,split]
    grind
  · change P (b+W k*y)/W (m*k) = P (a+W k*(y+q))/W (m*k)
    rw [coord]

theorem same_residue {a b : Int} {h k : Nat} (hk : k≤h) (near : W h ∣ b-a) :
    b%W k = a%W k :=
  Int.emod_eq_emod_iff_emod_sub_eq_zero.mpr (Int.dvd_iff_emod_eq_zero.mp (weaken hk near))

/-! ## 6. Execute the certified cut; keep exact residual coordinates -/

private theorem oddPow {x : Int} (h : Odd x) (i : Nat) : Odd (x^i) := by
  induction i with
  | zero => exact ⟨0,by simp⟩
  | succ i ih => rw [Int.pow_succ]; exact oddMul ih h

structure Expansion (P : Int → Int) (p : Int → Nat → Int) (d : Nat) : Prop where
  eval : ∀ a x, P (a+x) = sum (fun i => p a i*x^i) (d+1)

structure Jump (c : Nat → Int) (d m K N : Nat) : Prop where
  degree : m ≤ d
  room : m*K < N
  lower : Stair c m K
  pivot : Odd (c m)
  upper : ∀ i, m < i → i ≤ d → (2:Int) ∣ c i

theorem inner {c : Nat → Int} {m K : Nat} {x : Int} (lo : Stair c m K)
    (h : W K ∣ x) (i : Nat) : W (m*K) ∣ c i*x^i := by
  by_cases small : i < m
  · have e : m*K = (m-i)*K + i*K := by
      rw [← Nat.add_mul, Nat.sub_add_cancel (Nat.le_of_lt small)]
    rw [e, split]
    exact Int.mul_dvd_mul (lo i small) (power h i)
  · exact Int.dvd_mul_of_dvd_right (weaken (Nat.mul_le_mul_right K (by omega)) (power h i))

theorem outer {c : Nat → Int} {d m K N j : Nat} {x : Int}
    (ok : Jump c d m K N) (h : W j ∣ x) (short : j < K)
    (i : Nat) (hi : i ≤ d) (other : i ≠ m) :
    W (m*j+1) ∣ c i*x^i := by
  by_cases small : i < m
  · have less := Nat.mul_lt_mul_of_pos_left short (show m-i > 0 by omega)
    have eq : (m-i)*j + i*j = m*j := by
      rw [← Nat.add_mul, Nat.sub_add_cancel (Nat.le_of_lt small)]
    apply weaken (show m*j+1 ≤ (m-i)*K + i*j by omega)
    rw [split]
    exact Int.mul_dvd_mul (ok.lower i small) (power h i)
  · have le := Nat.mul_le_mul_right j (show m ≤ i by omega)
    apply weaken (show m*j+1 ≤ 1+i*j by omega)
    rw [split]
    exact Int.mul_dvd_mul (ok.upper i (by omega) hi) (power h i)

/-- Reverse implication by contradiction: a missed root would have exactly
one term of strictly smallest valuation, the m-th Taylor coefficient. -/
theorem forced {P : Int → Int} {p : Int → Nat → Int} {d m K N : Nat}
    {a x : Int} (exp : Expansion P p d) (ok : Jump (p a) d m K N)
    (root : W N ∣ P x) : W K ∣ x-a := by
  rcases shell (x-a) K with yes | ⟨j,hj,u,hu,he⟩
  · exact yes
  have hx : W j ∣ x-a := ⟨u,he⟩
  let f := fun i : Nat => p a i * (x-a)^i
  have bound := Nat.mul_le_mul_left m (Nat.le_of_lt hj)
  have low := weaken (show m*j+1 ≤ N by have := ok.room; omega) root
  have ev : P x = sum f (d+1) := by
    have h := exp.eval a (x-a)
    rw [show a+(x-a)=x by omega] at h
    exact h
  rw [ev] at low
  have others : W (m*j+1) ∣ sum f (d+1)-f m :=
    sum_except _ _ (by have := ok.degree; omega)
      (fun i hi ne => outer ok hx hj i (by omega) ne)
  have piv := Int.dvd_sub low others
  rw [show sum f (d+1) - (sum f (d+1) - f m) = f m by omega] at piv
  have eq : f m = W (m*j) * (p a m * u^m) := by
    dsimp [f]
    rw [he, Int.mul_pow, Nat.mul_comm m j]
    unfold W
    rw [Int.pow_mul]
    grind
  rw [eq, split] at piv
  exact (notEven (oddMul ok.pivot (oddPow hu m))
    ((Int.mul_dvd_mul_iff_left (nz (m*j))).mp piv)).elim

/-- r, not the untruncated auxiliary root a, determines child coordinates. -/
theorem jump_iff {P : Int → Int} {p : Int → Nat → Int} {d m K N : Nat}
    {a : Int} (exp : Expansion P p d) (ok : Jump (p a) d m K N) (x : Int) :
    let r := a % W K
    W N ∣ P x ↔ ∃ y, x = r + W K*y ∧
      W (N-m*K) ∣ P (r + W K*y) / W (m*K) := by
  let r := a % W K
  have ha : W K ∣ a-r := ⟨a/W K, by have hh := Int.emod_add_mul_ediv a (W K); dsimp [r]; omega⟩
  have residual (y : Int) : W N ∣ P (r + W K*y) ↔
      W (N-m*K) ∣ P (r + W K*y) / W (m*K) := by
    let z := r + W K*y
    have hz : W K ∣ z-a := by
      rw [show z-a = W K*y-(a-r) by dsimp [z]; omega]
      exact Int.dvd_sub (Int.dvd_mul_right _ _) ha
    have eval := exp.eval a (z-a)
    rw [show a+(z-a) = z by omega] at eval
    have div : W (m*K) ∣ P z := by
      rw [eval]
      exact sum_dvd _ fun i _ => inner ok.lower hz i
    obtain ⟨q,hq⟩ := div
    change W N ∣ P z ↔ W (N-m*K) ∣ P z / W (m*K)
    have e : W N = W (m*K) * W (N-m*K) := by
      rw [← split, Nat.add_sub_of_le (Nat.le_of_lt ok.room)]
    rw [hq, e, Int.mul_ediv_cancel_left _ (nz (m*K))]
    exact Int.mul_dvd_mul_iff_left (nz (m*K))
  constructor
  · intro h
    have hxr := Int.dvd_add (forced exp ok h) ha
    rw [show x-a+(a-r) = x-r by omega] at hxr
    obtain ⟨y,hy⟩ := hxr
    have eq : x = r + W K*y := by omega
    exact ⟨y, eq, (residual y).mp (eq ▸ h)⟩
  · rintro ⟨y, rfl, h⟩
    exact (residual y).mpr h


theorem concrete_expansion (p : Nat → Int) (d : Nat) :
    Expansion (eval p d) (hasse p d) d := by
  constructor
  intro a x
  simpa [hasse_zero,binom] using hasse_shift p d a x 0

/-- The short Hasse centre and calculated largest cut give exactly the
same roots, via one congruence cylinder and an exact residual quotient. -/
theorem short_jump {p d m n t} (deg : Degree p d m) {e : Int}
    (enough : m*(t+1)<n) (x : Int) :
    let a := shortCentre p d m n t e
    let K := shortCut p d m n t e
    let r := a%W K
    W n ∣ eval p d x ↔ ∃ y, x=r+W K*y ∧ W (n-m*K) ∣ residual (eval p d) r m K y := by
  let a := shortCentre p d m n t e
  let K := shortCut p d m n t e
  have k := short_max (t := t) deg e enough
  have safe : Jump (hasse p d a) d m K n :=
    ⟨deg.bounded,(cut_room_iff deg.positive).mp k.1,k.2.1,hasse_odd deg a,
      fun _ hi _ => hasse_even deg a hi⟩
  exact jump_iff (concrete_expansion p d) safe x

#print axioms binom_adjacent
#print axioms binom_slices
#print axioms hasse_translate
#print axioms aux_link
#print axioms aux_gate_iff
#print axioms aux_normal_form
#print axioms aux_slope
#print axioms lift_to
#print axioms liftedY_valid
#print axioms short_full_distance
#print axioms short_full_cut
#print axioms compare_centre
#print axioms persistent_cut_lower
#print axioms remaining_after_short_cut
#print axioms short_jump
#print axioms node_recenter

end HasseCentre

/-! # Linear dyadic budget of a degree tree

Every weight is a positive remaining mod-2 degree. A single child is
strictly lighter, while two children share the parent's budget. This is
the tree after contracting the unique same-degree chains.

Read `layer_count`, `floor_sum_add_popcount`, and `valuation_budget`.
The proof counts directly in the original binary tree, so it never adds
a synthetic root to the forest retained at a given divisibility layer.
-/
namespace DegreeWeight

inductive Tree : Nat → List Nat → Prop
  | leaf {m} : 0<m → Tree m [m]
  | single {m a xs} : a<m → Tree a xs → Tree m (m::xs)
  | fork {m a b xs ys} : a+b≤m → Tree a xs → Tree b ys → Tree m (m::(xs++ys))

theorem mass_positive {m xs} (t : Tree m xs) : 0<m := by
  induction t with
  | leaf h => exact h
  | single h _ ih => omega
  | fork h _ _ ih ih' => omega

theorem weights_le {m xs} (t : Tree m xs) (p : Nat) (on : p ∈ xs) : 0<p ∧ p≤m := by
  induction t with
  | @leaf m hm =>
    have e : p=m := by simpa using on
    omega
  | @single m a tail lt _ ih =>
    rcases List.mem_cons.mp on with h | h
    · omega
    · have z := ih h
      omega
  | @fork m a b left right budget l r ih ih' =>
    have ap := mass_positive l
    have bp := mass_positive r
    rcases List.mem_cons.mp on with h | h
    · omega
    · rcases List.mem_append.mp h with h | h
      · have a := ih h
        omega
      · have b := ih' h
        omega

def mark (q m : Nat) : Nat := if q ∣ m then 1 else 0

def hits (q : Nat) : List Nat → Nat
  | [] => 0
  | x::xs => mark q x+hits q xs

private theorem hits_append (q : Nat) (xs ys : List Nat) :
    hits q (xs++ys)=hits q xs+hits q ys := by
  induction xs with
  | nil => simp [hits]
  | cons x xs ih => simp [hits,ih,Nat.add_assoc]

private theorem divisor_positive {q m : Nat} (pm : 0<m) (h : q ∣ m) :
    0<m/q := by
  apply Nat.pos_of_ne_zero
  intro z
  have eq := Nat.div_mul_cancel h
  rw [z,Nat.zero_mul] at eq
  omega

private theorem strict_floor {a m q : Nat} (lt : a<m) (h : q ∣ m) :
    a/q<m/q := by
  by_cases ok : a/q < m/q
  · exact ok
  have le : m/q≤a/q := by omega
  have aa := Nat.mul_le_mul_right q le
  have mm := Nat.div_mul_cancel h
  have end_ := Nat.div_mul_le_self a q
  omega

private theorem floors_add {a b q : Nat} (pq : 0<q) :
    a/q+b/q≤(a+b)/q := by
  apply (Nat.le_div_iff_mul_le pq).mpr
  rw [Nat.add_mul]
  exact Nat.add_le_add (Nat.div_mul_le_self a q) (Nat.div_mul_le_self b q)

/-- A counted current node either has two nonempty child budgets, or
pays for its sole nonempty child by strict decrease in the scaled mass. -/
private theorem accounting {M A B current : Nat}
    (share : A+B≤M) (one : current≤1)
    (charged : current=1 → 0<M ∧ A<M ∧ B<M) :
    current+(2*A-1)+(2*B-1)≤2*M-1 := by
  by_cases zero : current=0
  · by_cases aa : A=0 <;> by_cases bb : B=0 <;> omega
  · have h := charged (by omega)
    by_cases aa : A=0 <;> by_cases bb : B=0 <;> omega

/-- For any positive divisor q, count only the vertices with q | m.
Saturating subtraction expresses the empty high-layer case. -/
theorem count_bound {d xs} (t : Tree d xs) (q : Nat) (pq : 0<q) :
    hits q xs≤2*(d/q)-1 := by
  induction t with
  | @leaf m pm =>
    by_cases h : q ∣ m
    · have p := divisor_positive pm h
      simp only [hits,mark,if_pos h,Nat.add_zero]
      omega
    · simp [hits,mark,h]
  | @single m a tail lt t ih =>
    have size := Nat.div_le_div_right (c := q) (Nat.le_of_lt lt)
    have pay : mark q m+(2*(a/q)-1)+(2*0-1)≤2*(m/q)-1 := by
      apply accounting (by omega) (by unfold mark; split <;> omega)
      intro used
      have div : q ∣ m := by
        by_cases yes : q ∣ m
        · exact yes
        · simp [mark,yes] at used
      exact ⟨divisor_positive (by omega) div,strict_floor lt div,divisor_positive (by omega) div⟩
    change mark q m+hits q tail ≤ 2*(m/q)-1
    omega
  | @fork m a b left right budget l r ih ih' =>
    have ap := mass_positive l
    have bp := mass_positive r
    have size := Nat.le_trans (floors_add (a := a) (b := b) pq) (Nat.div_le_div_right budget)
    have pay : mark q m+(2*(a/q)-1)+(2*(b/q)-1)≤2*(m/q)-1 := by
      apply accounting size (by unfold mark; split <;> omega)
      intro used
      have div : q ∣ m := by
        by_cases yes : q ∣ m
        · exact yes
        · simp [mark,yes] at used
      exact ⟨divisor_positive (by omega) div,strict_floor (by omega) div,strict_floor (by omega) div⟩
    rw [hits,hits_append]
    omega

theorem layer_count {d xs} (t : Tree d xs) (r : Nat) :
    hits (2^r) xs≤2*(d/2^r)-1 :=
  count_bound t _ (Nat.pow_pos (by decide))

theorem late_layer_empty {d xs} (t : Tree d xs) {r : Nat} (late : d.log2<r) :
    hits (2^r) xs=0 := by
  have small : d<2^r := (Nat.log2_lt (Nat.ne_of_gt (mass_positive t))).mp late
  have h := layer_count t r
  rw [(Nat.div_eq_zero_iff_lt (Nat.pow_pos (by decide))).mpr small] at h
  omega

/-! A separate aggregate lemma: nonempty projected forests lose one unit
per real root. No sentinel is part of this budget. -/

def massSum : List (Nat × Nat) → Nat
  | [] => 0
  | p::ps => p.1+massSum ps

def nodesSum : List (Nat × Nat) → Nat
  | [] => 0
  | p::ps => p.2+nodesSum ps

theorem forest_budget (components : List (Nat × Nat))
    (h : ∀ p, p ∈ components → p.2+1≤2*p.1) :
    nodesSum components+components.length≤2*massSum components := by
  induction components with
  | nil => decide
  | cons p ps ih =>
    have head := h p (by simp)
    have tail := ih (fun q hq => h q (by simp [hq]))
    change p.2+nodesSum ps+(ps.length+1)≤2*(p.1+massSum ps)
    omega

/-! ## Summing all dyadic layers -/

def divisorsUpTo (m : Nat) : Nat → Nat
  | 0 => 0
  | r+1 => divisorsUpTo m r+mark (2^(r+1)) m

/-- The counted powers form an initial segment, not an arbitrary set. -/
theorem prefix_iff (m j L : Nat) :
    j≤divisorsUpTo m L ↔ j≤L ∧ 2^j ∣ m := by
  induction L generalizing j with
  | zero =>
    constructor
    · intro h
      have z : j=0 := by change j≤0 at h; omega
      subst j
      exact ⟨Nat.le_refl _, by simp⟩
    · exact And.left
  | succ L ih =>
    by_cases d : 2^(L+1) ∣ m
    · have bound := (ih (divisorsUpTo m L)).mp (Nat.le_refl _)
      have full := (ih L).mpr ⟨Nat.le_refl _,Nat.pow_dvd_of_le_of_pow_dvd (Nat.le_succ _) d⟩
      have eq : divisorsUpTo m L=L := Nat.le_antisymm bound.1 full
      rw [divisorsUpTo,mark,if_pos d,eq]
      exact ⟨fun hi => ⟨hi,Nat.pow_dvd_of_le_of_pow_dvd hi d⟩,And.left⟩
    · rw [divisorsUpTo,mark,if_neg d,Nat.add_zero,ih]
      constructor
      · exact fun h => ⟨by omega,h.2⟩
      · rintro ⟨le,dd⟩
        have ne : j ≠ L+1 := fun e => d (e ▸ dd)
        exact ⟨by omega,dd⟩

/-- Positive m is essential: v₂(0) is not defined here. -/
def valuation (m : Nat) : Nat := divisorsUpTo m m.log2

theorem valuation_iff {m : Nat} (pos : 0<m) (r : Nat) :
    r≤valuation m ↔ 2^r ∣ m := by
  rw [valuation,prefix_iff]
  exact ⟨And.right,fun dd =>
    ⟨(Nat.le_log2 (Nat.ne_of_gt pos)).mpr (Nat.le_of_dvd pos dd),dd⟩⟩

def layerSum (xs : List Nat) : Nat → Nat
  | 0 => 0
  | r+1 => layerSum xs r+hits (2^(r+1)) xs

private theorem layer_cons (m : Nat) (xs : List Nat) (L : Nat) :
    layerSum (m::xs) L=divisorsUpTo m L+layerSum xs L := by
  induction L with
  | zero => rfl
  | succ n ih =>
    change layerSum (m::xs) n+(mark (2^(n+1)) m+hits (2^(n+1)) xs) =
      (divisorsUpTo m n+mark (2^(n+1)) m)+(layerSum xs n+hits (2^(n+1)) xs)
    rw [ih]
    omega

def work : List Nat → Nat
  | [] => 0
  | m::ms => valuation m+work ms

private theorem prefix_saturated {m L : Nat} (pos : 0<m) (le : m.log2≤L) :
    divisorsUpTo m L=valuation m := by
  apply Nat.le_antisymm
  · exact (valuation_iff pos _).mpr ((prefix_iff m (divisorsUpTo m L) L).mp (Nat.le_refl _)).2
  · have claim := (prefix_iff m (valuation m) m.log2).mp (Nat.le_refl _)
    exact (prefix_iff m (valuation m) L).mpr ⟨Nat.le_trans claim.1 le,claim.2⟩

private theorem double_count (xs : List Nat) (L : Nat)
    (h : ∀ m, m ∈ xs → 0<m ∧ m.log2≤L) :
    work xs=layerSum xs L := by
  induction xs with
  | nil =>
    clear h
    induction L with
    | zero => rfl
    | succ n ih =>
      change 0=layerSum [] n+hits (2^(n+1)) []
      rw [← ih] <;> rfl
  | cons m ms ih =>
    have hm := h m (by simp)
    have tail := ih (fun a ha => h a (by simp [ha]))
    rw [work,layer_cons, prefix_saturated hm.1 hm.2,tail]

def floorSum (d : Nat) : Nat → Nat
  | 0 => 0
  | r+1 => floorSum d r+d/2^(r+1)

private theorem floor_half (d L : Nat) :
    floorSum d (L+1)=d/2+floorSum (d/2) L := by
  induction L with
  | zero => simp [floorSum]
  | succ r ih =>
    change floorSum d (r+1)+d/2^(r+2)=d/2+(floorSum (d/2) r+(d/2)/2^(r+1))
    rw [ih,Nat.div_div_eq_div_mul,Nat.pow_add_one' (m := 2) (n := r+1)]
    omega

/-- Binary digit count, specified only by repeated halving. -/
def popcount (d : Nat) : Nat :=
  if h : d=0 then 0 else d%2+popcount (d/2)
termination_by d
decreasing_by exact Nat.div_lt_self (Nat.pos_of_ne_zero h) (by decide)

theorem floor_sum_add_popcount (d : Nat) : floorSum d d.log2+popcount d=d := by
  by_cases big : 2≤d
  · have rest := floor_sum_add_popcount (d/2)
    have digits : popcount d = d%2+popcount (d/2) := by
      rw [popcount,dif_neg (show d≠0 by omega)]
    rw [Nat.log2_def,if_pos big,floor_half,digits]
    have mod := Nat.mod_add_div d 2
    omega
  · have h : d=0 ∨ d=1 := by omega
    rcases h with h | h <;> subst d <;> simp [floorSum,Nat.log2_def,popcount]
termination_by d
decreasing_by exact Nat.log2_terminates _ big

private theorem layer_budget {d xs} (t : Tree d xs) (L : Nat) (range : L≤d.log2) :
    layerSum xs L+L≤2*floorSum d L := by
  induction L with
  | zero =>
    change (0:Nat)≤0
    decide
  | succ L ih =>
    have last := layer_count t (L+1)
    have pp : 0<2^(L+1) := Nat.pow_pos (by decide)
    have le : 2^(L+1)≤d := (Nat.le_log2 (Nat.ne_of_gt (mass_positive t))).mp range
    have positive := Nat.div_pos le pp
    have lower := ih (by omega)
    change layerSum xs L+hits (2^(L+1)) xs+(L+1)≤2*(floorSum d L+d/2^(L+1))
    omega

theorem valuation_budget {d xs} (t : Tree d xs) :
    work xs+2*popcount d+d.log2≤2*d := by
  have wt (m : Nat) (on : m ∈ xs) : 0<m ∧ m.log2≤d.log2 := by
    have positive := weights_le t m on
    have md := Nat.log2_self_le (Nat.ne_of_gt positive.1)
    exact ⟨positive.1,(Nat.le_log2 (Nat.ne_of_gt (mass_positive t))).mpr (Nat.le_trans md positive.2)⟩
  rw [double_count xs d.log2 wt]
  have all := layer_budget t d.log2 (Nat.le_refl _)
  have digits := floor_sum_add_popcount d
  omega

theorem exact_upper {d xs} (t : Tree d xs) :
    work xs≤2*d-2*popcount d-d.log2 := by
  have h := valuation_budget t
  omega

private theorem hits_one (xs : List Nat) : hits 1 xs=xs.length := by
  induction xs with
  | nil => rfl
  | cons x xs ih => simp [hits,mark,ih,Nat.add_comm]

theorem charged_nodes_upper {d xs} (t : Tree d xs) :
    xs.length+work xs≤4*d-2*popcount d-d.log2-1 := by
  have nodes := count_bound t 1 (by decide)
  rw [hits_one,Nat.div_one] at nodes
  have pd := mass_positive t
  have loops := valuation_budget t
  omega

#print axioms layer_count
#print axioms late_layer_empty
#print axioms forest_budget
#print axioms valuation_iff
#print axioms floor_sum_add_popcount
#print axioms valuation_budget
#print axioms exact_upper
#print axioms charged_nodes_upper

end DegreeWeight

/-!
# Odd-factor removal for a cubic modulo 2^n

Read `factor_identity`, `one_bit_lift`, `canonical_even_root`, and
`cubic_to_quadratic` first. The unique root is in the *even* parity class;
the reverse polynomial may have odd roots as well.
-/
namespace ReverseCubic

abbrev W (n : Nat) : Int := 2^n

private theorem pos (n : Nat) : 0 < W n := Int.pow_pos (by decide)
private theorem nz (n : Nat) : W n ≠ 0 := Int.ne_of_gt (pos n)
private theorem split (a b : Nat) : W (a+b) = W a*W b := Int.pow_add 2 a b

private theorem succ_power (n : Nat) : W (n+1) = 2*W n := by
  rw [show n+1=1+n by omega,split] <;> rfl

private theorem weaken {i j : Nat} {z : Int} (h : i ≤ j) (hz : W j ∣ z) : W i ∣ z := by
  obtain ⟨k, rfl⟩ := Nat.le.dest h
  exact Int.dvd_trans (by rw [split]; exact Int.dvd_mul_right _ _) hz

def Odd (u : Int) : Prop := ∃ a : Int, u=1+2*a

private theorem cancel_aux {u : Int} (odd : Odd u) (n : Nat) {x : Int}
    (good : W n ∣ x*u) : W n ∣ x := by
  induction n generalizing x with
  | zero => exact ⟨x, by simp [W]⟩
  | succ n ih =>
    obtain ⟨a,ha⟩ := odd
    have lo : (2:Int) ∣ x*u := weaken (show 1≤n+1 by omega) good
    have lo' := Int.dvd_sub lo (Int.dvd_mul_right 2 (x*a))
    rw [show x*u-2*(x*a)=x by rw [ha]; grind] at lo'
    obtain ⟨y,hy⟩ := lo'
    rw [hy,Int.mul_assoc,succ_power] at good
    have inner := ih ((Int.mul_dvd_mul_iff_left (a := 2) (by decide)).mp good)
    rw [hy,succ_power]
    exact Int.mul_dvd_mul (Int.dvd_refl _) inner

theorem odd_cancel {u x : Int} (hu : Odd u) (n : Nat) :
    W n ∣ u*x ↔ W n ∣ x := by
  rw [Int.mul_comm]
  exact ⟨cancel_aux hu n,fun hx => Int.dvd_mul_of_dvd_left hx⟩

structure Cubic where
  a : Int
  b : Int
  c : Int
  d : Int

def Cubic.eval (p : Cubic) (x : Int) : Int :=
  p.a+p.b*x+p.c*x^2+p.d*x^3

def Cubic.reverse (p : Cubic) (y : Int) : Int :=
  p.d+p.c*y+p.b*y^2+p.a*y^3

def Cubic.quadratic (p : Cubic) (y x : Int) : Int :=
  p.a+(p.b+y*p.a)*x+(p.c+y*(p.b+y*p.a))*x^2

/-- No quotient or inversion of x is used, including even or zero x. -/
theorem factor_identity (p : Cubic) (y x : Int) :
    p.eval x = (1-y*x)*p.quadratic y x+x^3*p.reverse y := by
  unfold Cubic.eval Cubic.quadratic Cubic.reverse
  grind

theorem quadratic_leading_odd {p : Cubic} {y : Int} (hc : Odd p.c) (ey : (2:Int) ∣ y) :
    Odd (p.c+y*(p.b+y*p.a)) := by
  obtain ⟨k,hk⟩ := ey
  obtain ⟨a,ha⟩ := hc
  refine ⟨a+k*(p.b+2*k*p.a),?_⟩
  rw [ha,hk]
  grind

/-- Factorization modulo 2^n is an iff because the factor is odd at *every* x. -/
theorem quadratic_iff (p : Cubic) (n : Nat) {y : Int}
    (ey : (2:Int) ∣ y) (zero : W n ∣ p.reverse y) (x : Int) :
    W n ∣ p.eval x ↔ W n ∣ p.quadratic y x := by
  have unit : Odd (1-y*x) := by
    obtain ⟨k,hk⟩ := ey
    exact ⟨-(k*x),by rw [hk]; grind⟩
  have hd : W n ∣ p.eval x-(1-y*x)*p.quadratic y x := by
    rw [show p.eval x-(1-y*x)*p.quadratic y x=x^3*p.reverse y by rw [factor_identity p y x]; omega]
    exact Int.dvd_mul_of_dvd_right zero
  exact (Int.dvd_iff_dvd_of_dvd_sub hd).trans (odd_cancel unit n)

/-! ## The even reverse root lifts one bit at a time -/

theorem odd_slope {p : Cubic} (hc : Odd p.c) {y z : Int}
    (ey : (2:Int) ∣ y) (ez : (2:Int) ∣ z) :
    ∃ u, Odd u ∧ p.reverse y-p.reverse z=(y-z)*u := by
  let u := p.c+p.b*(y+z)+p.a*(y^2+y*z+z^2)
  have fact : p.reverse y-p.reverse z=(y-z)*u := by
    unfold Cubic.reverse u
    grind
  obtain ⟨a,ha⟩ := hc
  obtain ⟨b,hb⟩ := ey
  obtain ⟨c,hc'⟩ := ez
  refine ⟨u,⟨a+p.b*(b+c)+2*p.a*(b^2+b*c+c^2),?_⟩,fact⟩
  dsimp [u]
  rw [ha,hb,hc']
  grind

private theorem even_shift {y : Int} {n : Nat} (pn : 0<n) (ey : (2:Int) ∣ y)
    (bit : Int) : (2:Int) ∣ y+W n*bit :=
  Int.dvd_add ey (weaken pn (Int.dvd_mul_right (W n) bit))

/-- After dividing the exact residual by 2^n, the next bit is its parity.
The criterion applies for any integer shift, rather than only 0 or 1. -/
theorem lift_criterion {p : Cubic} (hc : Odd p.c) {n : Nat} (pn : 0<n) {y : Int}
    (ey : (2:Int) ∣ y) (root : W n ∣ p.reverse y) (s : Int) :
    W (n+1) ∣ p.reverse (y+W n*s) ↔ (2:Int) ∣ (p.reverse y)/W n+s := by
  let q := (p.reverse y)/W n
  obtain ⟨u,⟨a,ha⟩,slope⟩ := odd_slope hc (even_shift pn ey s) ey
  have original : p.reverse y=W n*q := (Int.mul_ediv_cancel_of_dvd root).symm
  have step : p.reverse (y+W n*s) = W n*(q+s*u) := by
    calc
      _ = (p.reverse (y+W n*s)-p.reverse y)+p.reverse y := by omega
      _ = _ := by rw [slope,original,show y+W n*s-y=W n*s by omega]; grind
  rw [step,succ_power, Int.mul_comm 2 (W n), Int.mul_dvd_mul_iff_left (nz n)]
  change (2:Int) ∣ q+s*u ↔ (2:Int) ∣ q+s
  apply Int.dvd_iff_dvd_of_dvd_sub
  refine ⟨s*a,?_⟩
  rw [ha]
  grind

theorem one_bit_lift {p : Cubic} (hc : Odd p.c) {n : Nat} (pn : 0<n) {y : Int}
    (ey : (2:Int) ∣ y) (root : W n ∣ p.reverse y) :
    let bit := ((p.reverse y)/W n)%2
    (bit=0 ∨ bit=1) ∧ (2:Int) ∣ y+W n*bit ∧
    ∀ e : Int, (e=0 ∨ e=1) → (W (n+1) ∣ p.reverse (y+W n*e) ↔ e=bit) := by
  let q := (p.reverse y)/W n
  let bit := q%2
  have low : 0≤bit := Int.emod_nonneg q (by decide)
  have high : bit<2 := Int.emod_lt_of_pos q (by decide)
  have cb : (2:Int) ∣ q+bit := ⟨q/2+bit,by have eq := Int.emod_add_mul_ediv q 2; omega⟩
  refine ⟨by omega,even_shift pn ey bit,fun e eb => ?_⟩
  rw [lift_criterion hc pn ey root]
  change (2:Int) ∣ q+e ↔ e=bit
  constructor
  · intro he
    obtain ⟨u,hu⟩ := Int.dvd_sub he cb
    rcases eb with h | h <;> omega
  · intro eq
    rwa [eq]

abbrev EvenRoot (p : Cubic) (n : Nat) (y : Int) : Prop :=
  0≤y ∧ y<W n ∧ (2:Int) ∣ y ∧ W n ∣ p.reverse y

private theorem even_root_exists (p : Cubic) (hc : Odd p.c) (hd : (2:Int) ∣ p.d)
    (n : Nat) (pn : 0<n) : ∃ y, EvenRoot p n y := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases z : n=0
    · subst n
      refine ⟨0,by decide,by decide,⟨0,by decide⟩, ?_⟩
      simpa [Cubic.reverse,W,Int.pow_succ] using hd
    obtain ⟨y,ylo,yhi,even,root⟩ := ih (by omega)
    let bit := ((p.reverse y)/W n)%2
    obtain ⟨range,parity,spec⟩ := one_bit_lift hc (by omega) even root
    change bit=0 ∨ bit=1 at range
    have lifted := (spec bit range).mpr rfl
    have pp := pos n
    refine ⟨y+W n*bit,?_ ,?_ ,parity,lifted⟩
    · rcases range with h | h <;> rw [h] <;> omega
    · rw [succ_power]
      rcases range with h | h <;> rw [h] <;> omega

theorem even_centre_available (p : Cubic) (hc : Odd p.c) (n : Nat) (pn : 0<n) :
    (∃ y, EvenRoot p n y) ↔ (2:Int) ∣ p.d := by
  constructor
  · rintro ⟨y,_,_,ey,rt⟩
    obtain ⟨u,_,eq⟩ := odd_slope hc ey (show (2:Int) ∣ 0 from ⟨0,by decide⟩)
    have evenDiff : (2:Int) ∣ p.reverse y-p.reverse 0 := by
      rw [eq,Int.sub_zero]
      exact Int.dvd_mul_of_dvd_left ey
    have base := Int.dvd_sub (weaken pn rt) evenDiff
    rw [show p.reverse y-(p.reverse y-p.reverse 0)=p.reverse 0 by omega] at base
    simpa [Cubic.reverse,Int.pow_succ] using base
  · exact fun hd => even_root_exists p hc hd n pn

theorem canonical_even_root (p : Cubic) (hc : Odd p.c) (hd : (2:Int) ∣ p.d)
    (n : Nat) (pn : 0<n) : ∃ y, EvenRoot p n y ∧ ∀ z, EvenRoot p n z → z=y := by
  obtain ⟨y,hy⟩ := even_root_exists p hc hd n pn
  refine ⟨y,hy,fun z hz => ?_⟩
  obtain ⟨u,hu,eq⟩ := odd_slope hc hz.2.2.1 hy.2.2.1
  have dd := Int.dvd_sub hz.2.2.2 hy.2.2.2
  rw [eq] at dd
  have same := Int.emod_eq_emod_iff_emod_sub_eq_zero.mpr
    (Int.dvd_iff_emod_eq_zero.mp (cancel_aux hu n dd))
  rwa [Int.emod_eq_of_lt hz.1 hz.2.1,Int.emod_eq_of_lt hy.1 hy.2.1] at same

theorem cubic_to_quadratic (p : Cubic) (hc : Odd p.c) (hd : (2:Int) ∣ p.d)
    (n : Nat) (pn : 0<n) :
    ∃ y, EvenRoot p n y ∧
      Odd (p.c+y*(p.b+y*p.a)) ∧
      ∀ x, W n ∣ p.eval x ↔ W n ∣ p.quadratic y x := by
  obtain ⟨y,hy⟩ := even_root_exists p hc hd n pn
  exact ⟨y,hy,quadratic_leading_odd hc hy.2.2.1,quadratic_iff p n hy.2.2.1 hy.2.2.2⟩

#print axioms odd_cancel
#print axioms factor_identity
#print axioms quadratic_iff
#print axioms odd_slope
#print axioms lift_criterion
#print axioms one_bit_lift
#print axioms even_centre_available
#print axioms canonical_even_root
#print axioms cubic_to_quadratic

end ReverseCubic

/-!
# Affine certificates for the cubic fold

A row consists of a constant and one weight per free entry coordinate.
The proofs range over all 64-bit entry states. Only the low t+1 bits of
the symbolic rows are needed for admission; full-width coefficients of
the polynomial consumed by ReverseCubic are a separate concern.

Read `claim_iff`, `folded_gate_iff`, and `reverse_input` first.
-/
namespace CubicFoldAdmission

abbrev W (n : Nat) : Int := 2^n
private theorem nz (n : Nat) : W n ≠ 0 := Int.pow_ne_zero (by decide)
private theorem split (a b : Nat) : W (a+b) = W a*W b := Int.pow_add 2 a b

private theorem step (n : Nat) : W (n+1) = W n*2 := by
  rw [split n 1] <;> rfl

private theorem weaken {i j : Nat} {z : Int} (h : i ≤ j) (hz : W j ∣ z) : W i ∣ z := by
  obtain ⟨k, rfl⟩ := Nat.le.dest h
  exact Int.dvd_trans (by rw [split]; exact Int.dvd_mul_right _ _) hz

def sum (f : Nat → Int) : Nat → Int
  | 0 => 0
  | n+1 => sum f n+f n

private theorem sum_dvd {a : Int} {f : Nat → Int} (n : Nat)
    (h : ∀ i, i<n → a ∣ f i) : a ∣ sum f n := by
  induction n with
  | zero => exact ⟨0,by simp [sum]⟩
  | succ n ih => exact Int.dvd_add (ih fun i hi => h i (by omega)) (h n (by omega))

private theorem sum_zero (f : Nat → Int) (n : Nat) : sum (fun i => f i*0) n = 0 := by
  induction n with
  | zero => rfl
  | succ n ih =>
    change sum (fun i => f i*0) n+f n*0=0
    rw [ih,Int.mul_zero,Int.zero_add]

private theorem sum_mix (a b : Int) (f g : Nat → Int) (n : Nat) :
    sum (fun i => a*f i+b*g i) n=a*sum f n+b*sum g n := by
  induction n with
  | zero => simp [sum]
  | succ n ih => simp only [sum,ih]; grind

def basis (i j : Nat) : Int := if j=i then 1 else 0

private theorem sum_basis (f : Nat → Int) (i n : Nat) :
    sum (fun j => f j*basis i j) n = if i<n then f i else 0 := by
  induction n with
  | zero => simp [sum]
  | succ n ih =>
    change sum (fun j => f j*basis i j) n+f n*basis i n = _
    rw [ih]
    by_cases e : n=i
    · subst n
      simp [basis]
    · have hd : i<n+1 ↔ i<n := by omega
      simp [basis,e,hd]

def Entry64 (dim : Nat) (x : Nat → Int) : Prop :=
  ∀ i, i<dim → 0≤x i ∧ x i<W 64

private theorem zerovec (dim : Nat) : Entry64 dim (fun _ => 0) := by
  intro _ _
  change (0:Int)≤0 ∧ (0:Int)<W 64
  decide

private theorem onevec (dim i : Nat) : Entry64 dim (basis i) := by
  intro j _
  unfold basis
  split <;> decide

structure Row where
  constant : Int
  weight : Nat → Int

def Row.eval (r : Row) (dim : Nat) (x : Nat → Int) : Int :=
  r.constant+sum (fun i => r.weight i*x i) dim

def Row.Claim (r : Row) (dim bits : Nat) (value : Int) : Prop :=
  W bits ∣ r.constant-value ∧ ∀ i, i<dim → W bits ∣ r.weight i

/-- Necessity uses exactly the zero state and one coordinate at a time.
No assertion is inferred from a sample of executed states. -/
theorem claim_iff (r : Row) (dim bits : Nat) (value : Int) :
    r.Claim dim bits value ↔ ∀ x, Entry64 dim x → W bits ∣ r.eval dim x-value := by
  constructor
  · rintro ⟨c,weights⟩ x _
    have ds := sum_dvd dim fun i hi => Int.dvd_mul_of_dvd_left (c := x i) (weights i hi)
    unfold Row.eval
    rw [show r.constant+sum (fun i => r.weight i*x i) dim-value =
      (r.constant-value)+sum (fun i => r.weight i*x i) dim by omega]
    exact Int.dvd_add c ds
  · intro all
    have constant : W bits ∣ r.constant-value := by
      have zero := all (fun _ => 0) (zerovec dim)
      change W bits ∣ r.constant+sum (fun i => r.weight i*0) dim-value at zero
      rwa [sum_zero,Int.add_zero] at zero
    refine ⟨constant,fun i hi => ?_⟩
    have got := all (basis i) (onevec dim i)
    rw [Row.eval, sum_basis, if_pos hi] at got
    have s := Int.dvd_sub got constant
    rwa [show r.constant+r.weight i-value-(r.constant-value)=r.weight i by omega] at s

/-! ## Affine operations and the 64-bit row shadow -/

def Row.mix (a b : Int) (r s : Row) : Row where
  constant := a*r.constant+b*s.constant
  weight i := a*r.weight i+b*s.weight i

theorem mix_eval (a b : Int) (r s : Row) (dim : Nat) (x : Nat → Int) :
    (Row.mix a b r s).eval dim x=a*r.eval dim x+b*s.eval dim x := by
  simp only [Row.eval,Row.mix]
  rw [show (fun i => (a*r.weight i+b*s.weight i)*x i) =
      (fun i => a*(r.weight i*x i)+b*(s.weight i*x i)) by funext i; grind,
      sum_mix]
  grind

def Row.Shadow (r s : Row) (dim bits : Nat) : Prop :=
  W bits ∣ r.constant-s.constant ∧ ∀ i, i<dim → W bits ∣ r.weight i-s.weight i

def Row.word (r : Row) : Row where
  constant := r.constant%W 64
  weight i := r.weight i%W 64

theorem word_shadow (r : Row) (dim : Nat) : r.word.Shadow r dim 64 :=
  ⟨Int.dvd_emod_sub_self,fun _ _ => Int.dvd_emod_sub_self⟩

private theorem shadow_trans {r s v : Row} {dim bits : Nat}
    (rs : r.Shadow s dim bits) (sv : s.Shadow v dim bits) :
    r.Shadow v dim bits := by
  refine ⟨?_,fun i hi => ?_⟩
  · rw [show r.constant-v.constant=(r.constant-s.constant)+(s.constant-v.constant) by omega]
    exact Int.dvd_add rs.1 sv.1
  · rw [show r.weight i-v.weight i=(r.weight i-s.weight i)+(s.weight i-v.weight i) by omega]
    exact Int.dvd_add (rs.2 i hi) (sv.2 i hi)

theorem mix_shadow (a b : Int) {r s r' s' : Row} {dim bits : Nat}
    (hr : r.Shadow r' dim bits) (hs : s.Shadow s' dim bits) :
    (Row.mix a b r s).Shadow (Row.mix a b r' s') dim bits := by
  have combine (x y x' y' : Int) (hx : W bits ∣ x-x') (hy : W bits ∣ y-y') :
      W bits ∣ a*x+b*y-(a*x'+b*y') := by
    rw [show a*x+b*y-(a*x'+b*y')=a*(x-x')+b*(y-y') by grind]
    exact Int.dvd_add (Int.dvd_mul_of_dvd_right hx) (Int.dvd_mul_of_dvd_right hy)
  exact ⟨combine _ _ _ _ hr.1 hs.1,
    fun i hi => combine _ _ _ _ (hr.2 i hi) (hs.2 i hi)⟩

theorem word_mix_shadow (a b : Int) {r s r' s' : Row} {dim : Nat}
    (hr : r.Shadow r' dim 64) (hs : s.Shadow s' dim 64) :
    (Row.mix a b r s).word.Shadow (Row.mix a b r' s') dim 64 :=
  shadow_trans (word_shadow _ _) (mix_shadow a b hr hs)

theorem claim_shadow {r s : Row} {dim bits precision : Nat}
    (h : r.Shadow s dim precision) (le : bits≤precision) (target : Int) :
    r.Claim dim bits target ↔ s.Claim dim bits target := by
  have c : W bits ∣ (r.constant-target)-(s.constant-target) := by
    rw [show (r.constant-target)-(s.constant-target)=r.constant-s.constant by omega]
    exact weaken le h.1
  have row (i : Nat) (hi : i<dim) :=
    Int.dvd_iff_dvd_of_dvd_sub (weaken le (h.2 i hi))
  exact ⟨fun a => ⟨(Int.dvd_iff_dvd_of_dvd_sub c).mp a.1,
    fun i hi => (row i hi).mp (a.2 i hi)⟩,
    fun a => ⟨(Int.dvd_iff_dvd_of_dvd_sub c).mpr a.1,
      fun i hi => (row i hi).mpr (a.2 i hi)⟩⟩

/-! ## Cubic gate and normalized integer coefficients -/

structure NewtonRows where
  a : Row
  b : Row
  c : Row
  d : Row

structure PowerRows where
  p0 : Row
  p1 : Row
  p2 : Row
  p3 : Row

def powers (r : NewtonRows) : PowerRows :=
  ⟨Row.mix 6 0 r.a r.a,
    Row.mix 1 2 (Row.mix 6 (-3) r.b r.c) r.d,
    Row.mix 3 (-3) r.c r.d,
    r.d⟩

/-- Example of wrapping every intermediate combination, not just its output.
The shadow theorem also applies to other arrangements of these operations. -/
def folded (r : NewtonRows) : PowerRows :=
  ⟨(Row.mix 6 0 r.a.word r.a.word).word,
    (Row.mix 1 2 (Row.mix 6 (-3) r.b.word r.c.word).word r.d.word).word,
    (Row.mix 3 (-3) r.c.word r.d.word).word,
    r.d.word⟩

def Poly (a b c d k : Int) : Int := a+b*k+c*k^2+d*k^3

def ScaledNewton (a b c d k : Int) : Int :=
  6*a+6*b*k+3*c*k*(k-1)+d*k*(k-1)*(k-2)

theorem powers_eval (r : NewtonRows) (dim : Nat) (x : Nat → Int) (k : Int) :
    let p := powers r
    Poly (p.p0.eval dim x) (p.p1.eval dim x) (p.p2.eval dim x) (p.p3.eval dim x) k =
      ScaledNewton (r.a.eval dim x) (r.b.eval dim x) (r.c.eval dim x) (r.d.eval dim x) k := by
  simp only [powers,Poly,ScaledNewton,mix_eval]
  grind

structure Cert (p : PowerRows) (dim t : Nat) : Prop where
  zero : p.p0.Claim dim t 0
  linear : p.p1.Claim dim t 0
  square : p.p2.Claim dim (t+1) (W t)
  cube : p.p3.Claim dim (t+1) 0

structure AtEntry (p : PowerRows) (dim t : Nat) (x : Nat → Int) : Prop where
  zero : W t ∣ p.p0.eval dim x
  linear : W t ∣ p.p1.eval dim x
  square : W (t+1) ∣ p.p2.eval dim x-W t
  cube : W (t+1) ∣ p.p3.eval dim x

theorem cert_iff (p : PowerRows) (dim t : Nat) :
    Cert p dim t ↔ ∀ x, Entry64 dim x → AtEntry p dim t x := by
  constructor
  · intro h x e
    refine ⟨?_,?_,(claim_iff _ _ _ _).mp h.square x e,?_⟩
    · simpa using (claim_iff _ _ _ _).mp h.zero x e
    · simpa using (claim_iff _ _ _ _).mp h.linear x e
    · simpa using (claim_iff _ _ _ _).mp h.cube x e
  · intro all
    refine ⟨(claim_iff _ _ _ _).mpr ?_,(claim_iff _ _ _ _).mpr ?_,
      (claim_iff _ _ _ _).mpr (fun x e => (all x e).square),(claim_iff _ _ _ _).mpr ?_⟩
    · intro x e; simpa using (all x e).zero
    · intro x e; simpa using (all x e).linear
    · intro x e; simpa using (all x e).cube

def PowerRows.Shadow (p q : PowerRows) (dim bits : Nat) : Prop :=
  p.p0.Shadow q.p0 dim bits ∧ p.p1.Shadow q.p1 dim bits ∧
  p.p2.Shadow q.p2 dim bits ∧ p.p3.Shadow q.p3 dim bits

theorem cert_shadow {p q : PowerRows} {dim t : Nat} (hi : t≤63)
    (h : p.Shadow q dim 64) :
    Cert p dim t ↔ Cert q dim t := by
  obtain ⟨p0,p1,p2,p3⟩ := h
  have a := claim_shadow p0 (show t≤64 by omega) 0
  have b := claim_shadow p1 (show t≤64 by omega) 0
  have c := claim_shadow p2 (show t+1≤64 by omega) (W t)
  have d := claim_shadow p3 (show t+1≤64 by omega) 0
  exact ⟨fun z => ⟨a.mp z.zero,b.mp z.linear,c.mp z.square,d.mp z.cube⟩,
         fun z => ⟨a.mpr z.zero,b.mpr z.linear,c.mpr z.square,d.mpr z.cube⟩⟩

/-- Upstream row extraction may choose any representatives modulo 2^64. -/
theorem powers_shadow {r s : NewtonRows} {dim : Nat}
    (ha : r.a.Shadow s.a dim 64) (hb : r.b.Shadow s.b dim 64)
    (hc : r.c.Shadow s.c dim 64) (hd : r.d.Shadow s.d dim 64) :
    (powers r).Shadow (powers s) dim 64 :=
  ⟨mix_shadow 6 0 ha ha,mix_shadow 1 2 (mix_shadow 6 (-3) hb hc) hd,
    mix_shadow 3 (-3) hc hd,hd⟩

/-- One 64-bit run of row arithmetic can certify this for every entry,
even when the exact integer power coefficients exceed 64 bits. -/
theorem folded_gate_iff (r : NewtonRows) (dim t : Nat) (hi : t≤63) :
    Cert (folded r) dim t ↔ Cert (powers r) dim t :=
  cert_shadow hi
    ⟨word_mix_shadow 6 0 (word_shadow _ _) (word_shadow _ _),
      word_mix_shadow 1 2
        (word_mix_shadow 6 (-3) (word_shadow _ _) (word_shadow _ _)) (word_shadow _ _),
      word_mix_shadow 3 (-3) (word_shadow _ _) (word_shadow _ _),
      word_shadow _ _⟩

def Odd (v : Int) : Prop := ∃ q : Int, v=1+2*q

/-- Exact normalized coefficients satisfy the input to ReverseCubic.
This states a polynomial identity before taking residues, in particular
it does not divide a 64-bit truncated numerator as an integer. -/
theorem normalize_entry {p : PowerRows} {dim t : Nat} {x : Nat → Int}
    (ok : AtEntry p dim t x) :
    ∃ A B C D : Int, Odd C ∧ (2:Int) ∣ D ∧ ∀ k,
      Poly (p.p0.eval dim x) (p.p1.eval dim x) (p.p2.eval dim x) (p.p3.eval dim x) k =
        W t*Poly A B C D k := by
  obtain ⟨A,hA⟩ := ok.zero
  obtain ⟨B,hB⟩ := ok.linear
  obtain ⟨q,hq⟩ := ok.square
  obtain ⟨v,hv⟩ := ok.cube
  have c : p.p2.eval dim x = W t*(1+2*q) := by
    calc
      _ = p.p2.eval dim x-W t+W t := by omega
      _ = _ := by rw [hq,step]; grind
  refine ⟨A,B,1+2*q,2*v,⟨q,rfl⟩,Int.dvd_mul_right _ _,fun k => ?_⟩
  unfold Poly
  rw [hA,hB,c,hv,step]
  grind

theorem reverse_input {r : NewtonRows} {dim t : Nat} {x : Nat → Int}
    (hi : t≤63) (h : Cert (folded r) dim t) (e : Entry64 dim x) :
    ∃ A B C D : Int, Odd C ∧ (2:Int) ∣ D ∧ ∀ k n,
      W (t+n) ∣ ScaledNewton (r.a.eval dim x) (r.b.eval dim x)
          (r.c.eval dim x) (r.d.eval dim x) k ↔ W n ∣ Poly A B C D k := by
  obtain ⟨A,B,C,D,co,de,eq⟩ :=
    normalize_entry ((cert_iff _ _ _).mp ((folded_gate_iff _ _ _ hi).mp h) x e)
  refine ⟨A,B,C,D,co,de,fun k n => ?_⟩
  rw [← powers_eval r dim x k,eq k,split t n]
  exact Int.mul_dvd_mul_iff_left (nz t)

#print axioms claim_iff
#print axioms word_mix_shadow
#print axioms powers_eval
#print axioms cert_iff
#print axioms powers_shadow
#print axioms folded_gate_iff
#print axioms normalize_entry
#print axioms reverse_input

end CubicFoldAdmission


/-! # Review: the three roles of a dyadic execution family

This namespace connects the algebraic proofs. It is not a proof of the
Rust recognizer, of Cayley–Hamilton for an extracted matrix, or of a
particular latency model. Certificates used at such a boundary are named.
-/
namespace DyadicReview

open Lean.Grind

/-! ## One high-degree pass: delayed inverse and factor correction

All equalities below hold in an arbitrary commutative ring, in particular
in an integer polynomial ring. No cancellation by a non-monic divisor,
assumption of a field, or unchecked integer division is used.
-/
section FactorLift

variable {R : Type u} [CommRing R]

def scale (k : Nat) : R := (2:R)^k

private theorem scale_add (k s : Nat) : (scale (R := R) (k+s))=scale k*scale s := by
  induction s with
  | zero => simp [scale,Semiring.pow_zero,Semiring.mul_one]
  | succ s ih =>
    change ((2:R)^((k+s)+1)) = (2:R)^k*(2:R)^(s+1)
    rw [Semiring.pow_succ (2:R) (k+s),Semiring.pow_succ (2:R) s]
    have ev : (2:R)^(k+s) = (2:R)^k*(2:R)^s := ih
    rw [ev]
    grind

def At (q : R) (k : Nat) (x y : R) : Prop :=
  ∃ a b : R, x-y=q*a+scale k*b

theorem at_weaken {q x y : R} {j k : Nat} (h : j≤k) (same : At q k x y) :
    At q j x y := by
  obtain ⟨a,b,e⟩ := same
  obtain ⟨s,rfl⟩ := Nat.le.dest h
  refine ⟨a,scale s*b,?_⟩
  rw [e,scale_add]
  grind

/-- The large input is reduced modulo Q². The small remainder T is then
divided by Q. This identifies the remainder and the quotient modulo Q;
it does not construct the full high-degree quotient. -/
theorem square_pass {p q S T u r err : R} (n : Nat)
    (big : p=q*q*S+T+scale n*err) (small : T=q*u+r) :
    p=q*(q*S+u)+r+scale n*err ∧ At q n (q*S+u) u := by
  refine ⟨?_,⟨S,0,?_⟩⟩
  · rw [big,small]
    grind
  · grind

/-- Carry the old inverse through the changed modulus and quotient at the
old precision. The quotient shadow is what monic division must supply. -/
theorem inverse_transport {q q' u u' v dq : R} {k : Nat}
    (stage : q'=q+scale k*dq) (quotient : At q' k u' u)
    (old : At q k (u*v) 1) : At q' k (u'*v) 1 := by
  obtain ⟨a,b,h⟩ := old
  obtain ⟨c,d,h'⟩ := quotient
  refine ⟨a+c*v,b-dq*a+d*v,?_⟩
  calc
    _ = (u*v-1)+(u'-u)*v := by grind
    _ = _ := by rw [h,h',stage]; grind

def refresh (u v : R) : R := v*(2-u*v)

theorem inverse_square (u v : R) : u*refresh u v-1 = -(u*v-1)^2 := by
  unfold refresh
  grind

theorem refresh_doubles {q u v : R} {k : Nat} (old : At q k (u*v) 1) :
    At q (k+k) (u*refresh u v) 1 := by
  obtain ⟨a,b,h⟩ := old
  refine ⟨-(q*a*a+2*scale k*a*b),-(b*b),?_⟩
  rw [inverse_square,h,scale_add]
  grind

/-- Ask for s bits only. The first pass returns current u; the old inverse
is still valid there at vprec bits, and one update suffices if needed. -/
theorem delayed_inverse {q q' u u' v dq : R} {vprec s : Nat}
    (limit : s≤2*vprec) (stage : q'=q+scale vprec*dq)
    (quotient : At q' vprec u' u) (old : At q vprec (u*v) 1) :
    At q' s (u'*(if s≤vprec then v else refresh u' v)) 1 := by
  have held := inverse_transport stage quotient old
  split
  · next fit => exact at_weaken fit held
  · next _ => exact at_weaken (by omega) (refresh_doubles held)

theorem stage_budget {k valid s : Nat} (paid : s≤k) (held : k≤2*valid) :
    s≤valid ∨ valid<s ∧ s≤2*valid := by omega

theorem next_stage_after_full_doubling {k valid : Nat} (old : valid≤k) :
    max k valid=k ∧ 2*k≤2*max k valid := by
  rw [Nat.max_eq_left old]
  exact ⟨rfl,Nat.le_refl _⟩

/-- Multiplying the scaled remainder by the s-bit inverse selects a
valid correction. The equality names the quotient and error witnesses
rather than equating distinct quotient representatives. -/
theorem correction_shadow {q u v z delta : R} {s : Nat}
    (inv : At q s (u*v) 1) (candidate : At q s delta (z*v)) :
    At q s z (delta*u) := by
  obtain ⟨a,b,h⟩ := inv
  obtain ⟨c,d,h'⟩ := candidate
  refine ⟨-(z*a+u*c),-(z*b+u*d),?_⟩
  calc
    _ = -z*(u*v-1)-u*(delta-z*v) := by grind
    _ = _ := by rw [h,h']; grind

/-- q lifts to q+2^k delta. Its quotient also has an algebraic witness;
the implementation need not evaluate that witness before the next pass. -/
theorem hensel_correction {p q u r v delta : R} {k s : Nat}
    (smaller : s≤k) (division : p=q*u+scale k*r)
    (inv : At q s (u*v) 1) (candidate : At q s delta (r*v)) :
    ∃ U error : R, p=(q+scale k*delta)*U+scale (k+s)*error := by
  obtain ⟨e,f,he⟩ := correction_shadow inv candidate
  refine ⟨u+scale k*e, f-scale (k-s)*delta*e,?_⟩
  have exactly_ : (scale (R := R) k)*scale k=scale (k+s)*scale (k-s) := by
    rw [← scale_add,← scale_add,show k+s+(k-s)=k+k by omega]
  apply (show p-(q+scale k*delta)*(u+scale k*e) =
      scale (k+s)*(f-scale (k-s)*delta*e) → _ from fun hh => by grind)
  calc
    _ = scale k*(r-delta*u-q*e)-(scale k*scale k)*(delta*e) := by rw [division]; grind
    _ = _ := by
      rw [show r-delta*u-q*e=scale s*f by grind,exactly_]
      rw [scale_add]
      grind

end FactorLift

/-! ## Fixed-width comparisons use a finite period, not a growing width -/

theorem first_with_period {P : Nat → Prop} {period k : Nat} (positive : 0<period)
    (periodic : ∀ a, P (a+period) ↔ P a)
    (hit : P k) (before : ∀ j, j<k → ¬ P j) : k<period := by
  by_cases early : k<period
  · exact early
  have eq : k-period+period=k := by omega
  have h : P (k-period+period) := by rwa [eq]
  exact (before (k-period) (by omega) ((periodic _).mp h)).elim

theorem total_finite_runs (lengths : List Nat) (period : Nat)
    (bounds : ∀ n, n ∈ lengths → n≤period) :
    lengths.sum≤lengths.length*period := by
  induction lengths with
  | nil => simp
  | cons n ns ih =>
    have head := bounds n (by simp)
    have tail := ih (fun k hk => bounds k (by simp [hk]))
    simp only [List.sum_cons,List.length_cons,Nat.add_mul,Nat.one_mul]
    omega


/-! ## The observation module and the first nonzero observation

The type M models the observation module itself (not its ambient
coordinate space). In the affine application its elements are rows
restricted to the reachable span. It may have torsion. The interface
`Generated` is the cyclic span certificate supplied, e.g., by
Cayley–Hamilton for a homogeneous matrix of dimension n.
-/
section Observation

variable {M : Type u} [IntModule M]

structure Linear (M : Type u) [IntModule M] where
  apply : M → M
  onZero : apply 0=0
  onAdd : ∀ x y, apply (x+y)=apply x+apply y
  onScale : ∀ (z : Int) x, apply (z • x)=z • apply x

instance : CoeFun (Linear M) (fun _ => M → M) := ⟨Linear.apply⟩

def comp (f g : Linear M) : Linear M where
  apply x := f (g x)
  onZero := by
    change f (g 0)=0
    rw [g.onZero,f.onZero]
  onAdd := by
    intro x y
    change f (g (x+y))=f (g x)+f (g y)
    rw [g.onAdd,f.onAdd]
  onScale := by
    intro a x
    change f (g (a • x))=a • f (g x)
    rw [g.onScale,f.onScale]

def power (f : Linear M) : Nat → Linear M
  | 0 => ⟨id,rfl,fun _ _ => rfl,fun _ _ => rfl⟩
  | n+1 => comp f (power f n)

theorem power_add (f : Linear M) (a b : Nat) (x : M) :
    power f (a+b) x = power f a (power f b x) := by
  induction a with
  | zero => simp only [Nat.zero_add]; rfl
  | succ a ih =>
    rw [Nat.succ_add]
    change f (power f (a+b) x)=f (power f a (power f b x))
    rw [ih]

def sumM (v : Nat → M) : Nat → M
  | 0 => 0
  | n+1 => sumM v n+v n

private theorem sumM_closed {P : M → Prop} (zero : P 0)
    (add : ∀ {a b}, P a → P b → P (a+b)) (v : Nat → M) (n : Nat)
    (each : ∀ i, i<n → P (v i)) : P (sumM v n) := by
  induction n with
  | zero => exact zero
  | succ n ih => exact add (ih fun i hi => each i (by omega)) (each n (by omega))

private theorem sumM_congr {v z : Nat → M} (n : Nat) (h : ∀ i, i<n → v i=z i) :
    sumM v n=sumM z n := by
  induction n with
  | zero => rfl
  | succ n ih => rw [sumM,sumM,ih (fun i hi => h i (by omega)),h n (by omega)]

private theorem power_sum_map (f : Linear M) (v : Nat → M) (n : Nat) :
    f (sumM v n)=sumM (fun i => f (v i)) n := by
  induction n with
  | zero => exact f.onZero
  | succ n ih => rw [sumM,sumM,f.onAdd,ih]

def Recurrence (n : Nat) (c : Nat → Int) (v : Nat → M) : Prop :=
  ∀ k, v (k+n)=sumM (fun i => c i • v (k+i)) n

/-- A recurrence preserves every additive, integer-scaling-closed
property seeded on its first n entries. This is used for both ordinary
zero tests and coefficient-divisibility tests. -/
theorem recurrence_closed {n c} {v : Nat → M} (r : Recurrence n c v)
    {P : M → Prop} (zero : P 0)
    (add : ∀ {a b}, P a → P b → P (a+b))
    (scalar : ∀ (q : Int) {a : M}, P a → P (q • a))
    (first : ∀ i, i<n → P (v i)) (k : Nat) : P (v k) := by
  induction k using Nat.strongRecOn with
  | ind k ih =>
    by_cases small : k<n
    · exact first k small
    have h : k-n+n=k := by omega
    rw [← h,r (k-n)]
    apply sumM_closed zero add
    intro i it
    apply scalar
    exact ih (k-n+i) (by omega)

theorem recurrence_zero {n c} {v : Nat → M} (r : Recurrence n c v)
    (first : ∀ i, i<n → v i=0) : ∀ k, v k=0 := by
  apply recurrence_closed (P := fun x : M => x=0) r rfl ?_ ?_ first
  · intro a b ha hb
    change a+b=0
    rw [ha,hb,AddCommMonoid.add_zero]
  · intro q a ha
    change q • a=0
    rw [ha,IntModule.zsmul_zero]

def FirstNonzero (v : Nat → M) (B k : Nat) : Prop :=
  k<B ∧ v k≠0 ∧ ∀ i, i<k → v i=0

/-- The first nonzero consumes at most min(n,B) observed entries, even
when the equality/first-zero family is not admitted. -/
theorem first_nonzero_prefix {n c} {v : Nat → M} (r : Recurrence n c v) (B k : Nat) :
    FirstNonzero v B k ↔ FirstNonzero v (min n B) k := by
  constructor
  · rintro ⟨h,hit,earlierZero⟩
    have small : k<n := by
      by_cases early : k<n
      · exact early
      have all := recurrence_zero r (fun i hi => earlierZero i (by omega))
      exact (hit (all k)).elim
    exact ⟨by omega,hit,earlierZero⟩
  · rintro ⟨h,hit,earlierZero⟩
    exact ⟨by omega,hit,earlierZero⟩

def Generated (D : Linear M) (h : M) (n : Nat) : Prop :=
  ∀ x, ∃ c : Nat → Int, x=sumM (fun i => c i • power D i h) n

/-- The span certificate yields the needed monic recurrence directly. -/
theorem recurrence_of_generated {D : Linear M} {h : M} {n : Nat} (g : Generated D h n) :
    ∃ c, Recurrence n c (fun i => power D i h) := by
  obtain ⟨c,hc⟩ := g (power D n h)
  refine ⟨c,fun k => ?_⟩
  change power D (k+n) h=sumM (fun i => c i • power D (k+i) h) n
  rw [power_add,hc,power_sum_map]
  apply sumM_congr
  intro i _
  rw [(power D k).onScale,power_add D k i]

/-! ## Exact acceptance without treating the observation module as free -/

def Layer (a : Int) (x : M) : Prop := ∃ y : M, x=a • y

private theorem layer_zero (a : Int) : Layer a (0:M) :=
  ⟨0,(IntModule.zsmul_zero a).symm⟩

private theorem layer_add {a : Int} {x y : M} (hx : Layer a x) (hy : Layer a y) : Layer a (x+y) := by
  obtain ⟨u,hu⟩ := hx
  obtain ⟨v,hv⟩ := hy
  exact ⟨u+v,by rw [hu,hv,IntModule.zsmul_add]⟩

private theorem layer_sub {a : Int} {x y : M} (hx : Layer a x) (hy : Layer a y) : Layer a (x-y) := by
  obtain ⟨u,hu⟩ := hx
  obtain ⟨v,hv⟩ := hy
  exact ⟨u-v,by rw [hu,hv,IntModule.zsmul_sub]⟩

private theorem layer_scale {a : Int} (b : Int) {x : M} (hx : Layer a x) : Layer a (b • x) := by
  obtain ⟨u,eq⟩ := hx
  refine ⟨b • u,?_⟩
  rw [eq,← IntModule.mul_zsmul,← IntModule.mul_zsmul,Int.mul_comm a b]

private theorem even_smul_of_not_odd {a : Int} (na : ¬ HasseCentre.Odd a) (x : M) :
    Layer 2 (a • x) := by
  have mod := Int.emod_add_mul_ediv a 2
  by_cases odd : a%2=1
  · exact (na ⟨a/2,by omega⟩).elim
  have e : a=2*(a/2) := by omega
  exact ⟨(a/2) • x,by rw [← IntModule.mul_zsmul,← e]⟩

private theorem odd_term_even {a : Int} (odd : HasseCentre.Odd a) {x : M}
    (hx : Layer 2 (a • x)) : Layer 2 x := by
  obtain ⟨k,e⟩ := odd
  have y : Layer 2 ((2*k) • x) := ⟨k • x,IntModule.mul_zsmul 2 k x⟩
  have diff := layer_sub hx y
  rw [e,IntModule.add_zsmul,IntModule.one_zsmul] at diff
  rwa [show x+(2*k) • x-(2*k) • x=x by grind] at diff

private theorem sumM_except {v : Nat → M} (n j : Nat) (inside : j<n)
    (h : ∀ i, i<n → i≠j → Layer 2 (v i)) :
    Layer 2 (sumM v n-v j) := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases last : j=n
    · subst j
      rw [sumM,show sumM v n+v n-v n=sumM v n by grind]
      exact sumM_closed (layer_zero 2) layer_add v n (fun i hi => h i (by omega) (by omega))
    · rw [sumM,show sumM v n+v n-v j=(sumM v n-v j)+v n by grind]
      exact layer_add (ih (by omega) (fun i hi ne => h i (by omega) ne)) (h n (by omega) (by omega))

private theorem least_bounded {P : Nat → Prop} (n : Nat)
    (some : ∃ i, i<n ∧ P i) : ∃ j, j<n ∧ P j ∧ ∀ i, i<j → ¬ P i := by
  induction n with
  | zero => obtain ⟨i,bad,_⟩ := some; omega
  | succ n ih =>
    by_cases earlier : ∃ i, i<n ∧ P i
    · obtain ⟨j,jl,h,before⟩ := ih earlier
      exact ⟨j,by omega,h,before⟩
    · obtain ⟨i,il,ip⟩ := some
      have atEnd : i=n := by
        by_cases low : i<n
        · exact (earlier ⟨i,low,ip⟩).elim
        · omega
      exact ⟨i,il,ip,fun j hj h => earlier ⟨j,by omega,h⟩⟩

private theorem backward_from_tail {P : Nat → Prop} (d : Nat)
    (tail : ∀ i, d≤i → P i) (step : ∀ i, (∀ j, i<j → P j) → P i) : ∀ i, P i := by
  induction d with
  | zero => exact fun i => tail i (Nat.zero_le _)
  | succ d ih =>
    apply ih
    intro i hi
    by_cases same : i=d
    · subst i
      exact step d (fun j hj => tail j (by omega))
    · exact tail i (by omega)

/-- Backwards elimination over W/2W, written with internal witnesses in W
instead of assuming coordinates or constructing a quotient type. The first
odd recurrence coefficient propagates all sufficiently late divisibilities
backwards; if no coefficient is odd, each recurrence result is already even. -/
private theorem recurrence_even_from_tail {n c} {v : Nat → M} (rec : Recurrence n c v)
    (d : Nat) (tail : ∀ i,d≤i → Layer 2 (v i)) :
    ∀ i,n≤i → Layer 2 (v i) := by
  by_cases ex : ∃ j, j<n ∧ HasseCentre.Odd (c j)
  · obtain ⟨j,jn,odd,earlier⟩ := least_bounded n ex
    have all := backward_from_tail (P := fun i => j≤i → Layer 2 (v i)) d
      (fun i hi _ => tail i hi) (by
        intro i future ji
        let b := i-j
        let f := fun s => c s • v (b+s)
        have vlater : Layer 2 (v (b+n)) := future (b+n) (by dsimp [b]; omega) (by dsimp [b]; omega)
        have eq := rec b
        change v (b+n)=sumM f n at eq
        rw [eq] at vlater
        have others : Layer 2 (sumM f n-f j) := sumM_except n j jn (by
          intro l _ ne
          by_cases low : l<j
          · exact even_smul_of_not_odd (earlier l low) _
          · exact layer_scale (c l)
              (future (b+l) (by dsimp [b]; omega) (by dsimp [b]; omega)))
        have last := layer_sub vlater others
        rw [show sumM f n-(sumM f n-f j)=f j by grind] at last
        change Layer 2 (c j • v (b+j)) at last
        rw [show b+j=i by dsimp [b]; omega] at last
        exact odd_term_even odd last)
    exact fun i hi => all i (by omega)
  · intro i hi
    have e : i-n+n=i := by omega
    rw [← e,rec (i-n)]
    apply sumM_closed (layer_zero 2) layer_add
    intro j jn
    exact even_smul_of_not_odd (fun od => ex ⟨j,jn,od⟩) _

private theorem positive_power_zero {D : Linear M} {h : M} {d : Nat}
    (dead : power D d h=0) {k : Nat} (le : d≤k) : power D k h=0 := by
  obtain ⟨i,rfl⟩ := Nat.le.dest le
  rw [Nat.add_comm d i,power_add,dead,(power D i).onZero]

theorem finite_to_internal_halving {D : Linear M} {h : M} {n : Nat}
    (gen : Generated D h n) (finite : ∃ d, power D d h=0) :
    ∀ x, Layer 2 (power D n x) := by
  obtain ⟨d,dead⟩ := finite
  obtain ⟨c,r⟩ := recurrence_of_generated gen
  have even := recurrence_even_from_tail r d
    (fun i hi => by rw [positive_power_zero dead hi]; exact layer_zero 2)
  intro x
  obtain ⟨co,eq⟩ := gen x
  rw [eq,power_sum_map]
  apply sumM_closed (layer_zero 2) layer_add
  intro j _
  rw [(power D n).onScale,← power_add D n j]
  exact layer_scale (co j) (even _ (by omega))

private theorem layered_iterate (F : Linear M) (a : Int) (push : ∀ x, Layer a (F x)) :
    ∀ r x, Layer (a^r) (power F r x) := by
  intro r
  induction r with
  | zero =>
    intro x
    exact ⟨x,by change x=(a^0) • x; rw [Int.pow_zero,IntModule.one_zsmul]⟩
  | succ r ih =>
    intro x
    obtain ⟨u,hu⟩ := ih x
    obtain ⟨v,hv⟩ := push u
    refine ⟨v,?_⟩
    change F (power F r x)=(a^(r+1)) • v
    rw [hu,F.onScale,hv,Int.pow_succ,IntModule.mul_zsmul]

private theorem block_power (D : Linear M) (n w : Nat) (x : M) :
    power (power D n) w x=power D (n*w) x := by
  induction w with
  | zero => simp only [Nat.mul_zero]; rfl
  | succ w ih =>
    change power D n (power (power D n) w x)=power D (n*(w+1)) x
    rw [ih,← power_add D n (n*w) x,Nat.mul_succ,Nat.add_comm n (n*w)]

def WordTorsion (M : Type u) [IntModule M] (w : Nat) : Prop :=
  ∀ x : M, ((2:Int)^w) • x=0

theorem internal_halving_to_test {D : Linear M} {h : M} {n w : Nat}
    (word : WordTorsion M w) (half : ∀ x, Layer 2 (power D n x)) :
    power D (n*w) h=0 := by
  obtain ⟨v,eq⟩ := layered_iterate (power D n) 2 half w h
  rw [block_power,word v] at eq
  exact eq

theorem membership_test {D : Linear M} {h : M} {n w : Nat}
    (word : WordTorsion M w) (gen : Generated D h n) :
    (∃ d, power D d h=0) ↔ power D (n*w) h=0 :=
  ⟨fun finite => internal_halving_to_test word (finite_to_internal_halving gen finite),
    fun tested => ⟨n*w,tested⟩⟩

theorem membership_via_internal_layer {D : Linear M} {h : M} {n w : Nat}
    (word : WordTorsion M w) (gen : Generated D h n) :
    (∃ d, power D d h=0) ↔ ∀ x, Layer 2 (power D n x) :=
  ⟨finite_to_internal_halving gen,fun half => ⟨n*w,internal_halving_to_test word half⟩⟩

end Observation

/-! ## The guaranteed dyadic phase, and a further factor of two

The chosen dyadic stride is at least n. Reducing the doubled expression
requires a map into 2W on the entire observation module W, not merely a
short nilpotence certificate for one seed. No dimension or free-basis
assumption on W is used in the doubling argument.
-/
section Phases

variable {M : Type u} [IntModule M]

def advance (D : Linear M) : Linear M where
  apply x := x+D x
  onZero := by
    change 0+D 0=0
    rw [D.onZero,AddCommMonoid.add_zero]
  onAdd := by
    intro x y
    change x+y+D (x+y)=x+D x+(y+D y)
    rw [D.onAdd]
    grind
  onScale := by
    intro a x
    change a • x+D (a • x)=a • (x+D x)
    rw [D.onScale,IntModule.zsmul_add]

def diff (A : Linear M) : Linear M where
  apply x := A x-x
  onZero := by
    change A 0-0=0
    rw [A.onZero,AddCommGroup.sub_self]
  onAdd := by
    intro x y
    change A (x+y)-(x+y)=(A x-x)+(A y-y)
    rw [A.onAdd]
    grind
  onScale := by
    intro a x
    change A (a • x)-a • x=a • (A x-x)
    rw [A.onScale,IntModule.zsmul_sub]

def phaseDiff (A : Linear M) (p : Nat) : Linear M := diff (power A p)

def strideExponent (n : Nat) : Nat :=
  if n≤2^n.log2 then n.log2 else n.log2+1

theorem dyadic_stride_enough (n : Nat) : n≤2^strideExponent n := by
  unfold strideExponent
  split
  · next small => exact small
  · exact Nat.le_of_lt Nat.lt_log2_self

/-- In W/2W the dyadic power of (I+D) is I+D^p. The induction uses
squaring with internal even witnesses, so it applies to torsion W. -/
theorem dyadic_approx (D : Linear M) (r : Nat) :
    ∀ x, ∃ z : M, power (advance D) (2^r) x =
      x+power D (2^r) x+(2:Int) • z := by
  induction r with
  | zero =>
    intro x
    refine ⟨0,?_⟩
    change x+D x=x+D x+(2:Int) • (0:M)
    rw [IntModule.zsmul_zero,AddCommMonoid.add_zero]
  | succ r ih =>
    intro x
    let R := power (advance D) (2^r)
    let T := power D (2^r)
    obtain ⟨u,hu⟩ := ih x
    obtain ⟨v,hv⟩ := ih (R x)
    change R x=x+T x+(2:Int) • u at hu
    change R (R x)=R x+T (R x)+(2:Int) • v at hv
    refine ⟨T x+u+T u+v,?_⟩
    rw [Nat.two_pow_succ,power_add,power_add]
    change R (R x)=x+T (T x)+(2:Int) • (T x+u+T u+v)
    rw [hv,hu,T.onAdd,T.onAdd,T.onScale]
    grind

theorem dyadic_suffices {D : Linear M} {n r : Nat} (size : n≤2^r)
    (half : ∀ x, Layer 2 (power D n x)) :
    ∀ x, Layer 2 (phaseDiff (advance D) (2^r) x) := by
  intro x
  have hd : Layer 2 (power D (2^r) x) := by
    have e : n+(2^r-n)=2^r := by omega
    rw [← e,power_add]
    exact half _
  obtain ⟨v,hv⟩ := hd
  obtain ⟨u,hu⟩ := dyadic_approx D r x
  refine ⟨v+u,?_⟩
  change power (advance D) (2^r) x-x=(2:Int) • (v+u)
  rw [hu,hv,IntModule.zsmul_add]
  grind

/-- One further squaring maps W into 4W. It is the internal layer
hypothesis on phaseDiff A p, not mere orbit nilpotence, that matters. -/
theorem doubled_internal_layer (A : Linear M) (p : Nat)
    (half : ∀ x, Layer 2 (phaseDiff A p x)) :
    ∀ x, Layer 4 (phaseDiff A (p+p) x) := by
  intro x
  let P := power A p
  obtain ⟨u,hu⟩ := half x
  obtain ⟨v,hv⟩ := half u
  change P x-x=(2:Int) • u at hu
  change P u-u=(2:Int) • v at hv
  have xeq : P x=x+(2:Int) • u := by grind
  have ueq : P u=u+(2:Int) • v := by grind
  refine ⟨u+v,?_⟩
  change power A (p+p) x-x=(4:Int) • (u+v)
  rw [power_add]
  change P (P x)-x=(4:Int) • (u+v)
  rw [xeq,P.onAdd,P.onScale,xeq,ueq]
  grind

private theorem word_layer_zero {w k : Nat} (word : WordTorsion M w) (later : w≤k)
    {x : M} (h : Layer ((2:Int)^k) x) : x=0 := by
  obtain ⟨y,hy⟩ := h
  have e : w+(k-w)=k := by omega
  rw [hy,← e,Int.pow_add,IntModule.mul_zsmul,word _]

theorem phase_degree {A : Linear M} {p w : Nat}
    (word : WordTorsion M w) (half : ∀ x, Layer 2 (phaseDiff A p x)) :
    ∀ i,w≤i → ∀ x, power (phaseDiff A p) i x=0 := by
  intro i late x
  exact word_layer_zero word late (layered_iterate _ 2 half i x)

theorem doubled_phase_degree {A : Linear M} {p w : Nat}
    (word : WordTorsion M w) (half : ∀ x, Layer 2 (phaseDiff A p x)) :
    ∀ i,w≤2*i → ∀ x, power (phaseDiff A (p+p)) i x=0 := by
  intro i late x
  have four := layered_iterate (phaseDiff A (p+p)) 4 (doubled_internal_layer A p half) i x
  have e : (4:Int)^i = (2:Int)^(2*i) := by rw [Int.pow_mul]; rfl
  rw [e] at four
  exact word_layer_zero word late four

theorem admitted_doubled_64 {D : Linear M} {h : M} {n : Nat}
    (word : WordTorsion M 64) (gen : Generated D h n) (test : power D (n*64) h=0) :
    let p := 2^strideExponent n
    ∀ i, 32≤i → ∀ x, power (phaseDiff (advance D) (p+p)) i x=0 := by
  have even := finite_to_internal_halving gen ⟨n*64,test⟩
  have dyadic := dyadic_suffices (dyadic_stride_enough n) even
  dsimp only
  intro i hi x
  exact doubled_phase_degree word dyadic i (by omega) x

end Phases

/-! At width 3, a nonstandard small stride can pass the orbit test but
fail the factor-of-four guarantee after squaring. The first row of the
strictly upper-triangular Jordan block is an explicit witness. -/
example :
    let J := fun (x : BitVec 3 × BitVec 3 × BitVec 3) => ((0:BitVec 3),x.1,x.2.1)
    let A := fun (x : BitVec 3 × BitVec 3 × BitVec 3) =>
      (x.1,x.2.1+x.1,x.2.2+x.2.1)
    let B := fun (x : BitVec 3 × BitVec 3 × BitVec 3) =>
      let y := A (A x); (y.1-x.1,y.2.1-x.2.1,y.2.2-x.2.2)
    let h : BitVec 3 × BitVec 3 × BitVec 3 := (1,0,0)
    J (J (J h))=(0,0,0) ∧ B (B h)=(0,0,4) := by decide

#print axioms square_pass
#print axioms inverse_transport
#print axioms refresh_doubles
#print axioms delayed_inverse
#print axioms hensel_correction
#print axioms first_with_period
#print axioms total_finite_runs
#print axioms recurrence_closed
#print axioms recurrence_zero
#print axioms first_nonzero_prefix
#print axioms recurrence_of_generated
#print axioms finite_to_internal_halving
#print axioms membership_via_internal_layer
#print axioms membership_test
#print axioms dyadic_approx
#print axioms dyadic_suffices
#print axioms doubled_internal_layer
#print axioms phase_degree
#print axioms doubled_phase_degree
#print axioms admitted_doubled_64

/-! ## From the orbit itself to its Newton coefficients

A matrix/extractor need only identify the observation space and supply
`Generated`. Membership now refers to the literal forward differences
of the orbit, and the degree cap yields a finite Newton representation.
-/
section NewtonObservation

variable {M : Type u} [IntModule M]

def delta (v : Nat → M) (k : Nat) : M := v (k+1)-v k

def differences : Nat → (Nat → M) → Nat → M
  | 0, v => v
  | i+1, v => delta (differences i v)

theorem orbit_difference (A : Linear M) (h : M) (r k : Nat) :
    differences r (fun j => power A j h) k=power A k (power (diff A) r h) := by
  induction r generalizing k with
  | zero => rfl
  | succ r ih =>
    change differences r (fun j => power A j h) (k+1)-
      differences r (fun j => power A j h) k =
      power A k (diff A (power (diff A) r h))
    rw [ih (k+1),ih k,power_add A k 1]
    let x := power (diff A) r h
    change power A k (A x)-power A k x=power A k (diff A x)
    have eq : A x=x+diff A x := by change A x=x+(A x-x); grind
    rw [eq,(power A k).onAdd]
    grind

theorem exact_finite_difference_membership (A : Linear M) (h : M) {n w : Nat}
    (word : WordTorsion M w) (gen : Generated (diff A) h n) :
    (∃ r, ∀ k, differences r (fun j => power A j h) k=0) ↔
      power (diff A) (n*w) h=0 := by
  rw [← membership_test word gen]
  constructor
  · rintro ⟨r,all⟩
    exact ⟨r,(orbit_difference A h r 0).symm.trans (all 0)⟩
  · rintro ⟨r,zero⟩
    refine ⟨r,fun k => ?_⟩
    rw [orbit_difference,zero,(power A k).onZero]

private theorem mSum_head (f : Nat → M) (n : Nat) :
    sumM f (n+1)=f 0+sumM (fun i => f (i+1)) n := by
  induction n with
  | zero =>
    change (0:M)+f 0=f 0+0
    grind
  | succ n ih =>
    change sumM f (n+1)+f (n+1)=f 0+(sumM (fun i => f (i+1)) n+f (n+1))
    rw [ih]
    grind

private theorem mSum_sub (f g : Nat → M) (n : Nat) :
    sumM f n-sumM g n=sumM (fun i => f i-g i) n := by
  induction n with
  | zero => exact AddCommGroup.sub_self _
  | succ n ih =>
    change sumM f n+f n-(sumM g n+g n)=sumM (fun i => f i-g i) n+(f n-g n)
    rw [← ih]
    grind

def newtonM (c : Nat → M) (len k : Nat) : M :=
  sumM (fun i => (HasseCentre.binom k i:Int) • c i) len

private theorem newton_initial (c : Nat → M) (n : Nat) :
    newtonM c (n+1) 0=c 0 := by
  unfold newtonM
  rw [mSum_head]
  change (1:Int) • c 0+sumM (fun i => (0:Int) • c (i+1)) n=c 0
  have rest : sumM (fun i => (0:Int) • c (i+1)) n=0 :=
    sumM_closed (P := fun x : M => x=0) rfl
      (by intro a b ha hb; change a+b=0; rw [ha,hb,AddCommMonoid.add_zero])
      (fun i => (0:Int) • c (i+1)) n (fun i _ => IntModule.zero_zsmul (c (i+1)))
  rw [IntModule.one_zsmul,rest,AddCommMonoid.add_zero]

private theorem newton_delta (c : Nat → M) (n k : Nat) :
    delta (newtonM c (n+1)) k = newtonM (fun i => c (i+1)) n k := by
  unfold delta newtonM
  rw [mSum_sub,mSum_head]
  have one (x : Nat) : HasseCentre.binom x 0=1 := by cases x <;> rfl
  rw [one k,one (k+1)]
  change ((1:Int) • c 0-(1:Int) • c 0)+
    sumM (fun i => (HasseCentre.binom (k+1) (i+1):Int) • c (i+1)-
      (HasseCentre.binom k (i+1):Int) • c (i+1)) n =
    sumM (fun i => (HasseCentre.binom k i:Int) • c (i+1)) n
  rw [AddCommGroup.sub_self,AddCommMonoid.zero_add]
  apply sumM_congr
  intro i _
  rw [HasseCentre.binom,Int.natCast_add,IntModule.add_zsmul]
  grind

private theorem differences_delta (v : Nat → M) (n k : Nat) :
    differences n (delta v) k=differences (n+1) v k := by
  induction n generalizing k with
  | zero => rfl
  | succ n ih =>
    change differences n (delta v) (k+1)-differences n (delta v) k =
      differences (n+1) v (k+1)-differences (n+1) v k
    rw [ih (k+1),ih k]

/-- A zero l-th difference gives a Newton representation of length l,
over the observation module itself and hence under its evaluations. -/
theorem newton_representation (l : Nat) (v : Nat → M)
    (zero : ∀ k, differences l v k=0) (k : Nat) :
    v k=newtonM (fun i => differences i v 0) l k := by
  induction l generalizing v k with
  | zero => exact zero k
  | succ l ih =>
    let c := fun i => differences i v 0
    have diff_eq (j : Nat) : delta v j=newtonM (fun i => c (i+1)) l j := by
      have t := ih (delta v) (fun k => (differences_delta v l k).trans (zero k)) j
      have eq : (fun i => differences i (delta v) 0)=(fun i => c (i+1)) :=
        funext (fun i => differences_delta v i 0)
      rw [eq] at t
      exact t
    induction k with
    | zero => exact (newton_initial c l).symm
    | succ k step =>
      have eq := (diff_eq k).trans (newton_delta c l k).symm
      change v (k+1)-v k=newtonM c (l+1) (k+1)-newtonM c (l+1) k at eq
      change v (k+1)=newtonM c (l+1) (k+1)
      grind

theorem newton_degree31 {A : Linear M} {p : Nat} (word : WordTorsion M 64)
    (half : ∀ x, Layer 2 (phaseDiff A p x)) (h : M) (k : Nat) :
    let v := fun j => power (power A (p+p)) j h
    v k=newtonM (fun i => differences i v 0) 32 k := by
  dsimp only
  refine newton_representation 32 (fun j => power (power A (p+p)) j h) ?_ k
  intro j
  have halt : power (diff (power A (p+p))) 32 h=0 :=
    doubled_phase_degree word half 32 (by decide) h
  rw [orbit_difference,halt,(power (power A (p+p)) j).onZero]

end NewtonObservation

/-! ## Exact first-event selection

Each phase contributes its own first paid candidate or contributes none.
Coverage needs only a candidate no later than each genuine event, not a
list containing every event. Comparison is by lap first, then by position.
-/
structure EventKey where
  lap : Nat
  pos : Nat

def Earlier (x y : EventKey) : Prop :=
  x.lap<y.lap ∨ x.lap=y.lap ∧ x.pos<y.pos

def NoLater (x y : EventKey) : Prop :=
  x.lap<y.lap ∨ x.lap=y.lap ∧ x.pos≤y.pos

def Earliest (occurred : EventKey → Prop) (x : EventKey) : Prop :=
  occurred x ∧ ∀ y, Earlier y x → ¬ occurred y

theorem candidate_min_exact {occurred candidate : EventKey → Prop} {chosen : EventKey}
    (sound : ∀ y, candidate y → occurred y)
    (covered : ∀ y, occurred y → ∃ z, candidate z ∧ NoLater z y)
    (picked : candidate chosen) (minimum : ∀ y, candidate y → NoLater chosen y) :
    Earliest occurred chosen := by
  refine ⟨sound chosen picked,fun y early hit => ?_⟩
  obtain ⟨z,hz,zy⟩ := covered y hit
  have cz := minimum z hz
  unfold NoLater at cz zy
  unfold Earlier at early
  omega

#print axioms orbit_difference
#print axioms exact_finite_difference_membership
#print axioms newton_representation
#print axioms newton_degree31
#print axioms candidate_min_exact
end DyadicReview


/-! # Degree after one more dyadic split

This section separates the full Newton degree from the degree modulo 2 after
normalization. A recurrence for integer lifts gives the degree cutoff. A scalar
example at stride one shows why divisibility by 2 alone cannot give that cutoff.
-/
namespace EffectiveDegree

open HasseCentre (W fac sum)
open DegreeWeight (popcount)

private theorem power_pos (k : Nat) : 0 < W k := Int.pow_pos (by decide)
private theorem power_ne (k : Nat) : W k ≠ 0 := Int.ne_of_gt (power_pos k)
private theorem power_add (a b : Nat) : W (a+b) = W a * W b := Int.pow_add 2 a b

private theorem power_dvd {i j : Nat} (ij : i ≤ j) : W i ∣ W j := by
  obtain ⟨k,rfl⟩ := Nat.le.dest ij
  rw [power_add]
  exact Int.dvd_mul_right _ _

private theorem div_weaken {i j : Nat} {z : Int} (ij : i ≤ j)
    (h : W j ∣ z) : W i ∣ z := Int.dvd_trans (power_dvd ij) h

private theorem bits (n : Nat) : popcount n = n % 2 + popcount (n/2) := by
  by_cases h : n=0
  · subst n
    rw [popcount]
    simp
  · rw [popcount,dif_neg h]

private theorem count_power_le_succ (n : Nat) : 2^popcount n ≤ n+1 := by
  induction n using Nat.strongRecOn with
  | ind n ih =>
    cases n with
    | zero => simp [popcount]
    | succ n =>
      have less : (n+1)/2 < n+1 := Nat.div_lt_self (by omega) (by decide)
      have half := ih ((n+1)/2) less
      rw [bits]
      rcases (show (n+1)%2=0 ∨ (n+1)%2=1 by omega) with even | odd
      · rw [even,Nat.zero_add]
        omega
      · rw [odd,Nat.add_comm,Nat.pow_succ]
        omega

theorem popcount_bound {j m : Nat} (lt : j < m) : popcount j ≤ m.log2 :=
  (Nat.le_log2 (show m≠0 by omega)).mpr (by have h := count_power_le_succ j; omega)

theorem popcount_positive {n : Nat} (pos : 0<n) : 0 < popcount n := by
  induction n using Nat.strongRecOn with
  | ind n ih =>
    have less : n/2<n := Nat.div_lt_self pos (by decide)
    by_cases h : n/2=0
    · rw [bits,h]
      omega
    · have more := ih (n/2) less (Nat.pos_of_ne_zero h)
      rw [bits]
      omega

theorem popcount_one_iff (n : Nat) :
    popcount n = 1 ↔ 0<n ∧ n=2^n.log2 := by
  induction n using Nat.strongRecOn with
  | ind n ih =>
    by_cases big : 2≤n
    · have less : n/2<n := Nat.div_lt_self (by omega) (by decide)
      have halfPos : 0<n/2 := by omega
      have halfCount := popcount_positive halfPos
      have half := ih (n/2) less
      have log : n.log2 = (n/2).log2+1 := by rw [Nat.log2_def n,if_pos big]
      constructor
      · intro one
        have bit := bits n
        have q : popcount (n/2)=1 := by omega
        have z : n%2=0 := by omega
        have eq := (half.mp q).2
        exact ⟨by omega, by rw [log,Nat.pow_succ,←eq]; omega⟩
      · rintro ⟨_,eq⟩
        rw [log,Nat.pow_succ] at eq
        have z : n%2=0 := by omega
        have q : popcount (n/2)=1 := half.mpr ⟨halfPos,by omega⟩
        rw [bits,z,q]
    · rcases (show n=0 ∨ n=1 by omega) with h | h <;> subst n <;> simp [popcount,Nat.log2_def]

/-- Split a factorial into the even factors and the product of the odd ones. -/
private def oddFactors : Nat → Nat
  | 0 => 1
  | n+1 => (if (n+1)%2=0 then 1 else n+1) * oddFactors n

private theorem oddFactors_odd (n : Nat) : oddFactors n % 2 = 1 := by
  induction n with
  | zero => decide
  | succ n ih =>
    rw [oddFactors,Nat.mul_mod,ih]
    split
    · decide
    · have : (n+1)%2=1 := by omega
      rw [this]

private theorem factorial_half (n : Nat) :
    fac n = 2^(n/2) * fac (n/2) * oddFactors n := by
  induction n with
  | zero => decide
  | succ n ih =>
    rw [fac,ih,oddFactors]
    by_cases even : (n+1)%2=0
    · have next : (n+1)/2 = n/2+1 := by omega
      have twice : n+1 = (n/2+1)*2 := by omega
      rw [if_pos even,next,fac,Nat.pow_succ,Nat.one_mul]
      grind
    · have same : (n+1)/2 = n/2 := by omega
      rw [if_neg even,same]
      grind

/-- Legendre's formula, with a concrete odd cofactor and no valuation of zero. -/
theorem factorial_odd_part (n : Nat) :
    ∃ u : Nat, u%2=1 ∧ fac n=2^(n-popcount n)*u := by
  induction n using Nat.strongRecOn with
  | ind n ih =>
    by_cases h : n=0
    · subst n
      exact ⟨1,by decide,by simp [popcount,fac]⟩
    · have lt : n/2<n := Nat.div_lt_self (Nat.pos_of_ne_zero h) (by decide)
      obtain ⟨u,hu,eq⟩ := ih (n/2) lt
      have pop_le : popcount (n/2) ≤ n/2 := by
        have p := DegreeWeight.floor_sum_add_popcount (n/2)
        omega
      have indices : n/2+(n/2-popcount (n/2))=n-popcount n := by
        rw [bits n]
        omega
      refine ⟨u * oddFactors n, ?_, ?_⟩
      · rw [Nat.mul_mod,hu,oddFactors_odd]
      · rw [factorial_half,eq,←indices,Nat.pow_add] <;> simp only [Nat.mul_assoc]


/-- Exact 2-adic order, defined only when a finite order exists. -/
def Exact (k : Nat) (x : Int) : Prop := W k ∣ x ∧ ¬ W (k+1) ∣ x

private theorem exact_iff_odd {k : Nat} {x : Int} :
    Exact k x ↔ ∃ u, HasseCentre.Odd u ∧ x = W k*u := by
  constructor
  · rintro ⟨⟨u,rfl⟩,h⟩
    have no : ¬ (2:Int) ∣ u := by
      intro du
      apply h
      rw [power_add]
      exact Int.mul_dvd_mul (Int.dvd_refl _) du
    exact ⟨u,⟨u/2,by omega⟩,rfl⟩
  · rintro ⟨u,ho,rfl⟩
    refine ⟨Int.dvd_mul_right _ _,?_⟩
    intro h
    rw [power_add] at h
    exact HasseCentre.notEven ho ((Int.mul_dvd_mul_iff_left (power_ne k)).mp h)

private theorem exact_power (k : Nat) : Exact k (W k) := by
  apply exact_iff_odd.mpr
  exact ⟨1,⟨0,by decide⟩,by simp⟩

private theorem exact_product {i j : Nat} {x y : Int}
    (hx : Exact i x) (hy : Exact j y) : Exact (i+j) (x*y) := by
  rcases exact_iff_odd.mp hx with ⟨u,ou,rfl⟩
  rcases exact_iff_odd.mp hy with ⟨v,ov,rfl⟩
  exact exact_iff_odd.mpr ⟨u*v,HasseCentre.oddMul ou ov,by rw [power_add]; grind⟩

private theorem exact_unique {i j : Nat} {x : Int}
    (hi : Exact i x) (hj : Exact j x) : i=j := by
  by_cases same : i=j
  · exact same
  · rcases (show i<j ∨ j<i by omega) with lt | lt
    · exact (hi.2 (div_weaken lt hj.1)).elim
    · exact (hj.2 (div_weaken lt hi.1)).elim

private theorem exact_of_nonzero {x : Int} (h : x≠0) : ∃ k, Exact k x := by
  rcases HasseCentre.shell x x.natAbs with div | ⟨k,_,u,ou,eq⟩
  · have hx : W x.natAbs ∣ (x.natAbs : Int) := Int.dvd_natAbs.mpr div
    have emod := Int.dvd_iff_emod_eq_zero.mp hx
    rw [Int.emod_eq_of_lt (by omega) (HasseCentre.index_lt _)] at emod
    exact (h (Int.natAbs_eq_zero.mp (by omega))).elim
  · exact ⟨k,exact_iff_odd.mpr ⟨u,ou,eq⟩⟩

private theorem exact_congruence {k w : Nat} {x y : Int} (low : k<w)
    (hx : Exact k x) (hy : W w ∣ y-x) : Exact k y := by
  constructor
  · have h := Int.dvd_add (div_weaken (show k≤w by omega) hy) hx.1
    rw [show y-x+x=y by omega] at h
    exact h
  · intro bad
    have h := Int.dvd_sub bad (div_weaken low hy)
    rw [show y-(y-x)=x by omega] at h
    exact hx.2 h

def facOrder (n : Nat) : Nat := n-popcount n

theorem exact_factorial (n : Nat) : Exact (facOrder n) (fac n : Int) := by
  obtain ⟨u,hu,eq⟩ := factorial_odd_part n
  apply exact_iff_odd.mpr
  refine ⟨(u:Int),⟨(u:Int)/2,by omega⟩,?_⟩
  rw [eq,Int.natCast_mul,Int.natCast_pow]
  rfl

private theorem factorial_dvd_factorial {j d : Nat} (h : j≤d) : fac j ∣ fac d := by
  obtain ⟨r,rfl⟩ := Nat.le.dest h
  clear h
  induction r with
  | zero => exact Nat.dvd_refl _
  | succ r ih => exact Nat.dvd_trans ih (by
      rw [show j+(r+1)=(j+r)+1 by omega, fac, Nat.mul_comm]
      exact Nat.dvd_mul_right _ _)

/-- Integral multiplier converting a Newton coefficient to the falling-factorial basis. -/
def scale (d j : Nat) : Int := ((fac d / fac j : Nat) : Int)

def scaled (a : Nat → Int) (d : Nat) (j : Nat) : Int := scale d j*a j

theorem scale_order {j d : Nat} (h : j≤d) :
    facOrder j ≤ facOrder d ∧ Exact (facOrder d-facOrder j) (scale d j) := by
  have div := factorial_dvd_factorial h
  have mult : scale d j * (fac j : Int) = (fac d : Int) := by
    unfold scale
    rw [←Int.natCast_mul,Nat.div_mul_cancel div]
  have nz : scale d j ≠ 0 := by
    intro z
    rw [z,Int.zero_mul] at mult
    have pos := HasseCentre.fac_pos d
    omega
  obtain ⟨e,he⟩ := exact_of_nonzero nz
  have eprod := exact_product he (exact_factorial j)
  rw [mult] at eprod
  have esum := exact_unique eprod (exact_factorial d)
  exact ⟨by omega, (show e=facOrder d-facOrder j by omega) ▸ he⟩

private theorem low_scaled {a : Nat → Int} {d j v : Nat} (inside : j≤d)
    (ha : W (v+2*j) ∣ a j) :
    W (facOrder d+v+j+popcount j) ∣ scaled a d j := by
  have hs := scale_order inside
  have h := Int.mul_dvd_mul hs.2.1 ha
  rw [←power_add] at h
  have jcount : popcount j≤j := by have eq := DegreeWeight.floor_sum_add_popcount j; omega
  exact (show facOrder d-facOrder j+(v+2*j)=facOrder d+v+j+popcount j by
    have hj : facOrder j=j-popcount j := rfl
    omega) ▸ h

private theorem exact_scaled {a : Nat → Int} {d j v : Nat} (inside : j≤d)
    (ha : Exact (v+2*j) (a j)) :
    Exact (facOrder d+v+j+popcount j) (scaled a d j) := by
  have hs := scale_order inside
  have h := exact_product hs.2 ha
  have jcount : popcount j≤j := by have eq := DegreeWeight.floor_sum_add_popcount j; omega
  exact (show facOrder d-facOrder j+(v+2*j)=facOrder d+v+j+popcount j by
    have hj : facOrder j=j-popcount j := rfl
    omega) ▸ h

/-- The first m integers either vanish, or one attains their least finite order. -/
private theorem common_or_zero (a : Nat → Int) (m : Nat) :
    (∀ j, j<m → a j=0) ∨
    ∃ v j, j<m ∧ Exact v (a j) ∧ ∀ i, i<m → W v ∣ a i := by
  induction m with
  | zero => exact .inl (fun j h => by omega)
  | succ m ih =>
    rcases ih with z | ⟨v,j,jm,hj,div⟩
    · by_cases hm : a m=0
      · exact .inl (fun i im => if eq : i=m then eq ▸ hm else z i (by omega))
      · obtain ⟨vm,ex⟩ := exact_of_nonzero hm
        refine .inr ⟨vm,m,by omega,ex,fun i im => ?_⟩
        by_cases eq : i=m
        · subst i; exact ex.1
        · rw [z i (by omega)]
          exact Int.dvd_zero _
    · by_cases hm : a m=0
      · refine .inr ⟨v,j,by omega,hj,fun i im => ?_⟩
        by_cases eq : i=m
        · subst i; rw [hm]; exact Int.dvd_zero _
        · exact div i (by omega)
      · obtain ⟨vm,ex⟩ := exact_of_nonzero hm
        by_cases le : v≤vm
        · refine .inr ⟨v,j,by omega,hj,fun i im => ?_⟩
          by_cases eq : i=m
          · subst i; exact div_weaken le ex.1
          · exact div i (by omega)
        · refine .inr ⟨vm,m,by omega,ex,fun i im => ?_⟩
          by_cases eq : i=m
          · subst i; exact ex.1
          · exact div_weaken (show vm≤v by omega) (div i (by omega))

/-- An order-m scalar integer recurrence. The shifts start at the paid phase's entry. -/
def Recurrence (m : Nat) (b : Nat → Int) : Prop :=
  ∃ c : Nat → Int, ∀ k, b (m+k)=sum (fun j => c j*b (k+j)) m

theorem recurrence_divisibility {m : Nat} {b : Nat → Int} {z : Int}
    (rec : Recurrence m b) (initial : ∀ j, j<m → z ∣ b j) :
    ∀ i, z ∣ b i := by
  obtain ⟨c,law⟩ := rec
  intro i
  induction i using Nat.strongRecOn with
  | ind i ih =>
    by_cases early : i<m
    · exact initial i early
    · have eq := law (i-m)
      rw [show m+(i-m)=i by omega] at eq
      rw [eq]
      apply HasseCentre.sum_dvd
      intro j hj
      exact Int.dvd_trans (ih (i-m+j) (by omega)) (Int.dvd_mul_left _ _)


/-- Inputs to the cutoff: the integer recurrence for the lifted sequence and
    the word representatives of 4^i times that sequence. -/
structure Phase (w m : Nat) where
  lift : Nat → Int
  coeff : Nat → Int
  recurrence : Recurrence m lift
  canonical : ∀ i, 0 ≤ coeff i ∧ coeff i < W w
  congruent : ∀ i, W w ∣ coeff i-W (2*i)*lift i

/-- A zero vector, or a primitive reduction with no coefficient above q.
    Multiplying by the common power 2^t is retained in this specification. -/
def BoundedPrimitive (c : Nat → Int) (d q : Nat) : Prop :=
  (∀ i, i≤d → c i=0) ∨ ∃ t,
    (∀ i, i≤d → W t ∣ c i) ∧
    (∃ j, j≤d ∧ Exact t (c j)) ∧
    (∀ i, i≤d → q<i → W (t+1) ∣ c i)

private theorem zero_tail_bound {c : Nat → Int} {d q : Nat}
    (zero : ∀ i, i≤d → q<i → c i=0) : BoundedPrimitive c d q := by
  rcases common_or_zero c (d+1) with all | ⟨t,j,hj,exactj,div⟩
  · exact .inl (fun i hi => all i (by omega))
  · refine .inr ⟨t,fun i hi => div i (by omega),⟨j,by omega,exactj⟩,?_⟩
    intro i hi hq
    rw [zero i hi hq]
    exact Int.dvd_zero _

private theorem higher_than_witness_bound {c : Nat → Int} {d q j t : Nat}
    (hj : j≤d) (witness : Exact t (c j))
    (tail : ∀ i, i≤d → q<i → W (t+1) ∣ c i) : BoundedPrimitive c d q := by
  rcases common_or_zero c (d+1) with all | ⟨u,k,hk,exactk,div⟩
  · exact (witness.2 (by rw [all j (by omega)]; exact Int.dvd_zero _)).elim
  · have le : u≤t := by
      by_cases ok : u≤t
      · exact ok
      · exact (witness.2 (div_weaken (show t+1≤u by omega) (div j (by omega)))).elim
    exact .inr ⟨u,fun i hi => div i (by omega),⟨k,by omega,exactk⟩,
      fun i hi hq => div_weaken (show u+1≤t+1 by omega) (tail i hi hq)⟩

private theorem zero_of_word_div {w : Nat} {x : Int}
    (range : 0≤x ∧ x<W w) (div : W w ∣ x) : x=0 := by
  have eq := Int.dvd_iff_emod_eq_zero.mp div
  rwa [Int.emod_eq_of_lt range.1 range.2] at eq

private theorem lifted_div {v i : Nat} {b : Int} (div : W v ∣ b) :
    W (v+2*i) ∣ W (2*i)*b := by
  rw [Nat.add_comm v,power_add]
  exact Int.mul_dvd_mul (Int.dvd_refl _) div

private theorem coeff_div {w m i v : Nat} (p : Phase w m)
    (le : v+2*i≤w) (div : W v ∣ p.lift i) : W (v+2*i) ∣ p.coeff i := by
  have h := Int.dvd_add (div_weaken le (p.congruent i)) (lifted_div (i := i) div)
  rwa [show p.coeff i-W (2*i)*p.lift i+W (2*i)*p.lift i=p.coeff i by omega] at h

private theorem coeff_zero {w m i v : Nat} (p : Phase w m)
    (high : w≤v+2*i) (div : W v ∣ p.lift i) : p.coeff i=0 := by
  have h := Int.dvd_add (p.congruent i) (div_weaken high (lifted_div (i := i) div))
  rw [show p.coeff i-W (2*i)*p.lift i+W (2*i)*p.lift i=p.coeff i by omega] at h
  exact zero_of_word_div (p.canonical i) h

private theorem all_coeff_zero {w m : Nat} (p : Phase w m)
    (initial : ∀ j, j<m → p.lift j=0) : ∀ i, p.coeff i=0 := by
  have zero := recurrence_divisibility (z := 0) p.recurrence
    (fun j hj => (initial j hj).symm ▸ Int.dvd_zero 0)
  intro i
  have zi : p.lift i=0 := by obtain ⟨k,h⟩ := zero i; simpa using h
  apply zero_of_word_div (p.canonical i)
  have cong := p.congruent i
  rwa [zi,Int.mul_zero,Int.sub_zero] at cong

def cutoff (m : Nat) : Nat := m-2+m.log2

private theorem cutoff_ge {m : Nat} (pos : 0<m) : m-1≤cutoff m := by
  by_cases small : m=1
  · subst m
    decide
  · have l : 1≤m.log2 := (Nat.le_log2 (by omega)).mpr (by omega)
    unfold cutoff
    omega

private theorem cutoff_order {m i j : Nat} (jm : j<m) (large : cutoff m<i) :
    j+popcount j < i+popcount i := by
  have ij : i≥m := by have c := cutoff_ge (show 0<m by omega); omega
  have pj := popcount_bound jm
  have pi := popcount_positive (show 0<i by omega)
  unfold cutoff at large
  omega

/-- Once the lifted phase is 4^i times an order-m recurrence, the actual
    denominator-cleared primitive reduction has degree ≤ m−2+floor(log₂ m).
    Natural subtraction makes the bound zero when m=1. No coefficient
    valuation is hypothesized: a witness is located in the first m lifts. -/
theorem doubled_phase_degree {w m : Nat} (p : Phase w m) (pos : 0<m) (d : Nat) :
    BoundedPrimitive (scaled p.coeff d) d (cutoff m) := by
  rcases common_or_zero p.lift m with initial | ⟨v,j,jm,least,initial⟩
  · exact .inl (fun i _ => by simp [scaled,all_coeff_zero p initial i])
  · have div := recurrence_divisibility p.recurrence initial
    by_cases live : v+2*j<w
    · by_cases inside : j≤d
      · have liftExact := exact_product (exact_power (2*j)) least
        rw [Nat.add_comm (2*j)] at liftExact
        have ex := exact_congruence live liftExact (p.congruent j)
        refine higher_than_witness_bound inside (exact_scaled inside ex) ?_
        intro i hi hq
        have exps := cutoff_order jm hq
        by_cases enough : v+2*i≤w
        · apply div_weaken (show facOrder d+v+j+popcount j+1 ≤
                                 facOrder d+v+i+popcount i by omega)
          exact low_scaled hi (coeff_div p enough (div i))
        · rw [scaled,coeff_zero p (show w≤v+2*i by omega) (div i),Int.mul_zero]
          exact Int.dvd_zero _
      · apply zero_tail_bound
        intro i hi hq
        have c := cutoff_ge pos
        omega
    · apply zero_tail_bound
      intro i hi hq
      have c := cutoff_ge pos
      have vanishes := coeff_zero p (show w≤v+2*i by omega) (div i)
      simp [scaled,vanishes]


/-- The nominal degree is at most ⌈w/2⌉−1 for w>0. -/
theorem doubled_phase_truncates {w m i : Nat} (p : Phase w m)
    (hi : (w+1)/2≤i) : p.coeff i=0 :=
  coeff_zero (v := 0) p (by omega) (by simp [W])

/-! ## A scalar witness for divisibility by two only -/

def difference (f : Nat → Int) : Nat → Nat → Int
  | 0,k => f k
  | r+1,k => difference f r (k+1)-difference f r k

theorem three_difference (r k : Nat) :
    difference (fun n => (3:Int)^n-1) (r+1) k = W (r+1)*(3:Int)^k := by
  induction r generalizing k with
  | zero =>
    change (3:Int)^(k+1)-1-((3:Int)^k-1)=2*(3:Int)^k
    rw [Int.pow_succ]
    omega
  | succ r ih =>
    change difference (fun n => (3:Int)^n-1) (r+1) (k+1)-
        difference (fun n => (3:Int)^n-1) (r+1) k =
          W (r+1+1)*(3:Int)^k
    rw [ih,ih,Int.pow_succ, power_add (r+1) 1]
    change W (r+1)*((3:Int)^k*3)-W (r+1)*(3:Int)^k =
      W (r+1)*2*(3:Int)^k
    grind

def threeWords (w j : Nat) : Int :=
  difference (fun n => (3:Int)^n-1) j 0 % W w

private theorem three_zero (w : Nat) : threeWords w 0=0 := by
  simp [threeWords,difference]

private theorem power_lt {j w : Nat} (h : j<w) : W j<W w := by
  have exp := Nat.pow_lt_pow_right (a := 2) (by decide) h
  have casted : ((2^j:Nat):Int)<((2^w:Nat):Int) := by omega
  simpa only [Int.natCast_pow] using casted

theorem three_word {w j : Nat} (pos : 0<j) (small : j<w) : threeWords w j=W j := by
  cases j with
  | zero => omega
  | succ j =>
    rw [threeWords,three_difference,Int.pow_zero,Int.mul_one,
      Int.emod_eq_of_lt (Int.le_of_lt (power_pos _)) (power_lt small)]

private theorem three_terms {w j : Nat} (pos : 0<j) (inside : j≤w-1) :
    Exact (facOrder (w-1)+popcount j) (scaled (threeWords w) (w-1) j) := by
  have hs := scale_order inside
  have h := exact_product hs.2 (exact_power j)
  rw [scaled,three_word pos (by omega)]
  have jcount : popcount j≤j := by have eq := DegreeWeight.floor_sum_add_popcount j; omega
  exact (show facOrder (w-1)-facOrder j+j=facOrder (w-1)+popcount j by
    have hj : facOrder j=j-popcount j := rfl
    omega) ▸ h

/-- In the normalized polynomial for 3^k−1 at stride one, the term at j is
    odd exactly at the powers of two. This is a scalar example, not a claim
    about the least structural stride of its observed submodule. -/
theorem three_primitive_orders (w : Nat) {j : Nat} (inside : j≤w-1) :
    W (facOrder (w-1)+1) ∣ scaled (threeWords w) (w-1) j ∧
    (Exact (facOrder (w-1)+1) (scaled (threeWords w) (w-1) j) ↔
      0<j ∧ j=2^j.log2) := by
  by_cases pos : 0<j
  · have ex := three_terms pos inside
    have lower := popcount_positive pos
    refine ⟨div_weaken (show facOrder (w-1)+1≤facOrder (w-1)+popcount j by omega) ex.1,?_⟩
    constructor
    · intro exactj
      have eq := exact_unique exactj ex
      exact (popcount_one_iff j).mp (by omega)
    · intro pow
      have eq := (popcount_one_iff j).mpr pow
      rwa [eq] at ex
  · have zero : j=0 := by omega
    subst j
    rw [scaled,three_zero,Int.mul_zero]
    refine ⟨Int.dvd_zero _,?_⟩
    exact ⟨fun h => (h.2 (Int.dvd_zero _)).elim,fun h => (Nat.lt_irrefl _ h.1).elim⟩

/-- The highest odd falling-factorial coefficient (hence the effective degree)
    of the stride-one example is 2^floor(log₂(w−1)). -/
theorem three_primitive_degree {w : Nat} (width : 2≤w) :
    let d := w-1
    let q := 2^d.log2
    let c := scaled (threeWords w) d
    q≤d ∧ (∀ j, j≤d → W (facOrder d+1) ∣ c j) ∧
      Exact (facOrder d+1) (c q) ∧ (∀ j, j≤d → q<j → W (facOrder d+2) ∣ c j) := by
  dsimp only
  have dpos : w-1 ≠ 0 := by omega
  have qd : 2^(w-1).log2≤w-1 := (Nat.le_log2 dpos).mp (Nat.le_refl _)
  refine ⟨qd,fun _ hj => (three_primitive_orders w hj).1, ?_,?_⟩
  · apply (three_primitive_orders w qd).2.mpr
    exact ⟨Nat.two_pow_pos _,by rw [Nat.log2_two_pow]⟩
  · intro j hj gt
    have ord := three_primitive_orders w hj
    have notpow : ¬ (0<j ∧ j=2^j.log2) := by
      rintro ⟨_,eq⟩
      have logle : j.log2≤(w-1).log2 :=
        (Nat.le_log2 dpos).mpr (eq ▸ hj)
      have powle : 2^j.log2≤2^(w-1).log2 := Nat.pow_le_pow_right (by decide) logle
      omega
    by_cases h : W (facOrder (w-1)+2) ∣ scaled (threeWords w) (w-1) j
    · exact h
    · exact (notpow (ord.2.mp ⟨ord.1,h⟩)).elim


/-! ## Passing from falling factorials to monomials -/

/-- The coefficient of X^j in (X)_i. The recursion multiplies by X−i. -/
def fallCoeff : Nat → Nat → Int
  | 0,j => if j=0 then 1 else 0
  | i+1,0 => -(i:Int)*fallCoeff i 0
  | i+1,j+1 => fallCoeff i j-(i:Int)*fallCoeff i (j+1)

private theorem fall_above {i j : Nat} (lt : i<j) : fallCoeff i j=0 := by
  induction i generalizing j with
  | zero => simp [fallCoeff,show j≠0 by omega]
  | succ i ih =>
    cases j with
    | zero => omega
    | succ j => simp [fallCoeff,ih (show i<j by omega),ih (show i<j+1 by omega)]

private theorem fall_diagonal (i : Nat) : fallCoeff i i=1 := by
  induction i with
  | zero => decide
  | succ i ih => simp [fallCoeff,ih,fall_above (Nat.lt_succ_self i)]

def monomial (c : Nat → Int) (d : Nat) (j : Nat) : Int :=
  sum (fun i => c i*fallCoeff i j) (d+1)

private theorem monomial_common {c : Nat → Int} {d t : Nat}
    (common : ∀ i, i≤d → W t ∣ c i) (j : Nat) : W t ∣ monomial c d j := by
  apply HasseCentre.sum_dvd
  intro i hi
  exact Int.dvd_trans (common i (by omega)) (Int.dvd_mul_right _ _)

private theorem monomial_tail {c : Nat → Int} {d q t j : Nat}
    (tail : ∀ i, i≤d → q<i → W t ∣ c i) (hj : q<j) : W t ∣ monomial c d j := by
  apply HasseCentre.sum_dvd
  intro i hi
  by_cases below : i<j
  · rw [fall_above below,Int.mul_zero]
    exact Int.dvd_zero _
  · exact Int.dvd_trans (tail i (by omega) (by omega)) (Int.dvd_mul_right _ _)

private theorem monomial_leading {c : Nat → Int} {d q t : Nat}
    (hq : q≤d) (tail : ∀ i, i≤d → q<i → W t ∣ c i) :
    W t ∣ monomial c d q-c q := by
  have h := HasseCentre.sum_except (A := W t) (f := fun i => c i*fallCoeff i q)
    (d+1) q (by omega) (by
      intro i hi ne
      change W t ∣ c i*fallCoeff i q
      by_cases below : i<q
      · rw [fall_above below,Int.mul_zero]
        exact Int.dvd_zero _
      · exact Int.dvd_trans (tail i (by omega) (by omega)) (Int.dvd_mul_right _ _))
  simpa only [monomial,fall_diagonal,Int.mul_one] using h

private theorem last_not_dvd (c : Nat → Int) (a : Int) {d : Nat}
    (h : ∃ j, j≤d ∧ ¬ a ∣ c j) :
    ∃ j, j≤d ∧ (¬ a ∣ c j) ∧ (∀ i, i≤d → j<i → a ∣ c i) := by
  induction d with
  | zero =>
    rcases h with ⟨j,hj,bad⟩
    exact ⟨j,hj,bad,fun i hi gt => by omega⟩
  | succ d ih =>
    by_cases yes : a ∣ c (d+1)
    · have earlier : ∃ j, j≤d ∧ ¬ a ∣ c j := by
        rcases h with ⟨j,hj,bad⟩
        by_cases eq : j=d+1
        · subst j; exact (bad yes).elim
        · exact ⟨j,by omega,bad⟩
      rcases ih earlier with ⟨j,hj,bad,tail⟩
      refine ⟨j,by omega,bad,fun i hi gt => ?_⟩
      by_cases edge : i=d+1
      · subst i; exact yes
      · exact tail i (by omega) gt
    · exact ⟨d+1,by omega,yes,fun i hi gt => by omega⟩

theorem primitive_to_monomial {c : Nat → Int} {d q : Nat}
    (bound : BoundedPrimitive c d q) : BoundedPrimitive (monomial c d) d q := by
  rcases bound with z | ⟨t,common,⟨j,hj,exactj⟩,tail⟩
  · apply Or.inl
    intro j ignored
    clear ignored
    unfold monomial
    induction d with
    | zero => simp [sum,z 0 (by omega)]
    | succ d ih =>
      rw [sum,z (d+1) (by omega),Int.zero_mul,Int.add_zero]
      exact ih (fun i hi => z i (by omega))
  · obtain ⟨k,hk,notD,rest⟩ := last_not_dvd c (W (t+1)) ⟨j,hj,exactj.2⟩
    have ex := exact_congruence (show t<t+1 by omega) ⟨common k hk,notD⟩
      (monomial_leading hk rest)
    exact .inr ⟨t,fun i _ => monomial_common common i,⟨k,hk,ex⟩,
      fun _ _ hq => monomial_tail tail hq⟩

theorem doubled_phase_monomial_degree {w m : Nat} (p : Phase w m) (pos : 0<m)
    (d : Nat) : BoundedPrimitive (monomial (scaled p.coeff d) d) d (cutoff m) :=
  primitive_to_monomial (doubled_phase_degree p pos d)

theorem three_primitive_monomial_degree {w : Nat} (width : 2≤w) :
    let d := w-1
    let q := 2^d.log2
    let c := monomial (scaled (threeWords w) d) d
    q≤d ∧ (∀ j, j≤d → W (facOrder d+1) ∣ c j) ∧
      Exact (facOrder d+1) (c q) ∧ (∀ j, j≤d → q<j → W (facOrder d+2) ∣ c j) := by
  obtain ⟨hq,common,ex,tail⟩ := three_primitive_degree width
  exact ⟨hq,fun i _ => monomial_common common i,
    exact_congruence (by omega) ex (monomial_leading hq tail),
    fun _ _ hi => monomial_tail tail hi⟩

#print axioms factorial_odd_part
#print axioms recurrence_divisibility
#print axioms doubled_phase_truncates
#print axioms doubled_phase_monomial_degree
#print axioms three_primitive_monomial_degree

end EffectiveDegree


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
  rw [liftScheduleFrom, dif_pos h]
  by_cases hd : 2 * k < prec
  · rw [dif_pos hd, List.sum_cons]
    have ih := liftSchedule_sum_add_lt (2 * k) prec ⟨by omega, hd⟩
    omega
  · rw [dif_neg hd, List.sum_cons, List.sum_nil]
    omega
termination_by prec - k
decreasing_by omega

theorem liftSchedule_member (b k prec : Nat) (hb : b ∈ liftScheduleFrom k prec) :
    0 < b ∧ b ≤ prec := by
  by_cases h : 1 ≤ k ∧ k < prec
  · rw [liftScheduleFrom, dif_pos h] at hb
    by_cases hd : 2 * k < prec
    · rw [dif_pos hd, List.mem_cons] at hb
      cases hb with
      | inl hb => omega
      | inr hb => exact liftSchedule_member b (2 * k) prec hb
    · rw [dif_neg hd, List.mem_singleton] at hb
      omega
  · rw [liftScheduleFrom, dif_neg h] at hb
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
    · rw [liftScheduleFrom, dif_neg h, List.sum_nil]
      omega
  apply Nat.le_of_mul_le_mul_left _ hp
  calc
    prec * liftWork mul k prec
        ≤ (liftScheduleFrom k prec).sum * mul.M prec :=
          scaled_sum mul prec _ (fun b hb => liftSchedule_member b k prec hb)
    _ ≤ (3 * prec) * mul.M prec := Nat.mul_le_mul_right _ hwidth
    _ = prec * (3 * mul.M prec) := by simp only [Nat.mul_assoc, Nat.mul_left_comm]

private theorem stage_sum_le (cost budget : Nat → Nat) (scale : Nat) (xs : List Nat)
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


/-! ## Effective degree before the second doubling

The input from the cyclic observation module is a scalar recurrence whose
coefficients are even after removing the scalar part of the lifted matrix.
This section proves the valuation growth, selects the minimum weight *only*
among coefficients surviving the word modulus, and transfers its degree
bound through the optional binomial transform.
-/
namespace UndoubledCyclicBound

open HasseCentre (W fac binom sum)
open DegreeWeight (popcount)
open EffectiveDegree (Exact facOrder scaled BoundedPrimitive)

private theorem fact_split (i : Nat) : facOrder i+popcount i=i := by
  have h := DegreeWeight.floor_sum_add_popcount i
  unfold facOrder
  omega

private theorem pow_shift (a b : Nat) : W (a+b)=W a*W b :=
  Int.pow_add 2 a b

private theorem exact_ge {e v : Nat} {x : Int} (h : Exact e x)
    (lo : W v ∣ x) : v≤e := by
  by_cases yes : v≤e
  · exact yes
  · exact (h.2 (EffectiveDegree.div_weaken (show e+1≤v by omega) lo)).elim

/-- Kummer's order identity follows from the factorial product and Legendre. -/
theorem kummer {i j : Nat} (hj : j≤i) :
    ∃ r, Exact r (binom i j : Int) ∧ r+popcount i=popcount j+popcount (i-j) := by
  have facEq := HasseCentre.binom_factor hj
  have pos := HasseCentre.fac_pos i
  have nz : (binom i j : Int)≠0 := by
    intro z
    have zn : binom i j=0 := by omega
    rw [zn,Nat.zero_mul,Nat.zero_mul] at facEq
    omega
  match EffectiveDegree.exact_of_nonzero nz with
  | ⟨r,hr⟩ =>
    have ex := EffectiveDegree.exact_product
      (EffectiveDegree.exact_product hr (EffectiveDegree.exact_factorial j))
      (EffectiveDegree.exact_factorial (i-j))
    have castEq : (binom i j : Int)*(fac j : Int)*(fac (i-j) : Int)=(fac i : Int) := by
      rw [←Int.natCast_mul,←Int.natCast_mul,facEq]
    rw [castEq] at ex
    have expEq := EffectiveDegree.exact_unique ex (EffectiveDegree.exact_factorial i)
    have e₁ := fact_split i
    have e₂ := fact_split j
    have e₃ := fact_split (i-j)
    exact ⟨r,hr,by omega⟩

/-- The scalar sequence associated to the nilpotent part of the lift.
    Cayley–Hamilton supplies this recurrence when the matrix has reduction
    with characteristic polynomial X^m. -/
def EvenRecurrence (m : Nat) (gamma : Nat → Int) : Prop :=
  ∃ c : Nat → Int, ∀ k,
    gamma (m+k)=2*sum (fun j => c j*gamma (k+j)) m

theorem even_recurrence_growth {m v : Nat} {gamma : Nat → Int}
    (pos : 0<m) (rec : EvenRecurrence m gamma)
    (initial : ∀ j, j<m → W v ∣ gamma j) :
    ∀ i, W (v+i/m) ∣ gamma i := by
  match rec with
  | ⟨c,law⟩ =>
    intro i
    induction i using Nat.strongRecOn with
    | ind i ih =>
      by_cases early : i<m
      · rw [Nat.div_eq_of_lt early,Nat.add_zero]
        exact initial i early
      · have eq := law (i-m)
        rw [show m+(i-m)=i by omega] at eq
        have expShift : i/m=(i-m)/m+1 := by
          have h := Nat.add_div_right (i-m) pos
          rwa [show i-m+m=i by omega] at h
        have all : W (v+(i-m)/m) ∣ sum (fun j => c j*gamma (i-m+j)) m := by
          apply HasseCentre.sum_dvd
          intro j hj
          have lo := Nat.div_le_div_right (c := m) (show i-m≤i-m+j by omega)
          exact Int.dvd_trans
            (EffectiveDegree.div_weaken (show v+(i-m)/m≤v+(i-m+j)/m by omega)
              (ih (i-m+j) (by omega))) (Int.dvd_mul_left _ _)
        rw [eq,expShift,show v+((i-m)/m+1)=1+(v+(i-m)/m) by omega,pow_shift]
        exact Int.mul_dvd_mul (Int.dvd_refl (2:Int)) all

private def word (w : Nat) (x : Int) : Int := x % W w

private theorem word_congruence (w : Nat) (x : Int) : W w ∣ word w x-x := by
  apply Int.dvd_iff_emod_eq_zero.mpr
  rw [word,Int.sub_emod,Int.emod_emod,Int.sub_self,Int.zero_emod]

private theorem word_div {w e : Nat} {x : Int} (le : e≤w)
    (div : W e ∣ x) : W e ∣ word w x := by
  have h := Int.dvd_add (EffectiveDegree.div_weaken le (word_congruence w x)) div
  rwa [show word w x-x+x=word w x by omega] at h

private theorem word_zero {w : Nat} {x : Int} (div : W w ∣ x) : word w x=0 :=
  Int.emod_eq_zero_of_dvd div

private theorem word_exact {w e : Nat} {x : Int} (le : e<w)
    (ex : Exact e x) : Exact e (word w x) :=
  EffectiveDegree.exact_congruence le ex (word_congruence w x)

/-- A survivor uses the true order of a nonzero integer lift, not a
    truncated representative of valuation zero. -/
def Survives (w : Nat) (gamma : Nat → Int) (i e : Nat) : Prop :=
  Exact e (gamma i) ∧ i+e<w

private theorem vanished {w j : Nat} {gamma : Nat → Int}
    (absent : ¬ ∃ e, Survives w gamma j e) : W w ∣ W j*gamma j := by
  by_cases z : gamma j=0
  · rw [z,Int.mul_zero]
    exact Int.dvd_zero _
  · match EffectiveDegree.exact_of_nonzero z with
    | ⟨e,he⟩ =>
      have high : w≤j+e := by
        by_cases ok : w≤j+e
        · exact ok
        · exact (absent ⟨e,he,by omega⟩).elim
      exact EffectiveDegree.div_weaken high
        (EffectiveDegree.exact_product (EffectiveDegree.exact_power j) he).1

/-- Either nothing survives in the prefix of length n, or some surviving
    index attains the smallest weight. The weight includes binary digit count. -/
theorem survivor_min (w : Nat) (gamma : Nat → Int) (n : Nat) :
    (∀ i, i<n → ¬ ∃ e, Survives w gamma i e) ∨
    ∃ k e, k<n ∧ Survives w gamma k e ∧
      ∀ i r, i<n → Survives w gamma i r → e+popcount k≤r+popcount i := by
  induction n with
  | zero => exact .inl (fun _ hi => by omega)
  | succ n ih =>
    by_cases h : ∃ r, Survives w gamma n r
    · match h with
      | ⟨r,hr⟩ =>
        match ih with
        | .inl empty =>
          refine .inr ⟨n,r,by omega,hr,?_⟩
          intro i e hi he
          by_cases eq : i=n
          · subst i
            rw [EffectiveDegree.exact_unique hr.1 he.1] <;> omega
          · exact (empty i (by omega) ⟨e,he⟩).elim
        | .inr ⟨k,e,hk,he,least⟩ =>
          by_cases old : e+popcount k≤r+popcount n
          · refine .inr ⟨k,e,by omega,he,?_⟩
            intro i v hi hv
            by_cases eq : i=n
            · subst i
              rwa [EffectiveDegree.exact_unique hv.1 hr.1]
            · exact least i v (by omega) hv
          · refine .inr ⟨n,r,by omega,hr,?_⟩
            intro i v hi hv
            by_cases eq : i=n
            · subst i
              rw [EffectiveDegree.exact_unique hr.1 hv.1] <;> omega
            · have oldLe := least i v (by omega) hv
              omega
    · match ih with
      | .inl empty =>
        exact .inl (fun i hi => if eq : i=n then eq ▸ h else empty i (by omega))
      | .inr ⟨k,e,hk,he,least⟩ =>
        refine .inr ⟨k,e,by omega,he,?_⟩
        intro i v hi hv
        by_cases eq : i=n
        · subst i
          exact (h ⟨v,hv⟩).elim
        · exact least i v (by omega) hv


/-- Terms of the scalar-plus-nilpotent transform. If the scalar is zero,
    the transform has only diagonal terms. -/
private def weight (scalar : Bool) (i j : Nat) : Int :=
  if scalar then (binom i j : Int) else if j=i then 1 else 0

private def term (scalar : Bool) (gamma : Nat → Int) (i j : Nat) : Int :=
  W i * weight scalar i j * gamma j

private def raw (scalar : Bool) (gamma : Nat → Int) (i : Nat) : Int :=
  sum (term scalar gamma i) (i+1)

/-- Newton coefficients of the whole lift, reduced at the word width. -/
def coefficient (w : Nat) (scalar : Bool) (gamma : Nat → Int) (i : Nat) : Int :=
  word w (raw scalar gamma i)

private theorem diagonal (scalar : Bool) (gamma : Nat → Int) (i : Nat) :
    term scalar gamma i i=W i*gamma i := by
  cases scalar <;> simp [term,weight,HasseCentre.binom_diag]

private theorem term_vanished {w i j : Nat} {scalar : Bool} {gamma : Nat → Int}
    (ji : j≤i) (div : W w ∣ W j*gamma j) : W w ∣ term scalar gamma i j := by
  have p : W i=W j*W (i-j) := by rw [←pow_shift,show j+(i-j)=i by omega]
  have h : term scalar gamma i j=(W j*gamma j)*(W (i-j)*weight scalar i j) := by
    rw [term,p]
    simp only [Int.mul_assoc,Int.mul_comm]
  rw [h]
  exact Int.dvd_trans div (Int.dvd_mul_right _ _)

private theorem offdiag_of_survival {w i j e g : Nat} {scalar : Bool}
    {gamma : Nat → Int} (ji : j<i) (live : Survives w gamma j e)
    (low : g≤e+popcount j) :
    W (facOrder i+g+1) ∣ term scalar gamma i j := by
  cases scalar with
  | false =>
    simp [term,weight,show j≠i by omega]
  | true =>
    match kummer (show j≤i by omega) with
    | ⟨r,order,identity⟩ =>
      have ex := EffectiveDegree.exact_product
        (EffectiveDegree.exact_product (EffectiveDegree.exact_power i) order) live.1
      have positive := EffectiveDegree.popcount_positive (show 0<i-j by omega)
      have e_i := fact_split i
      have hu : facOrder i+g+1≤i+r+e := by omega
      simpa [term,weight] using EffectiveDegree.div_weaken hu ex.1

private theorem offdiag_clipping {w i j g : Nat} {scalar : Bool} {gamma : Nat → Int}
    (ji : j<i) (low : ∀ e, Survives w gamma j e → g≤e+popcount j) :
    W (min w (facOrder i+g+1)) ∣ term scalar gamma i j := by
  by_cases there : ∃ e, Survives w gamma j e
  · match there with
    | ⟨e,he⟩ =>
      exact EffectiveDegree.div_weaken (Nat.min_le_right _ _)
        (offdiag_of_survival ji he (low e he))
  · exact EffectiveDegree.div_weaken (Nat.min_le_left _ _)
      (term_vanished (show j≤i by omega) (vanished there))

private theorem diagonal_clipping {w i g : Nat} {scalar : Bool} {gamma : Nat → Int}
    (higher : ∀ e, Survives w gamma i e → g<e+popcount i) :
    W (min w (facOrder i+g+1)) ∣ term scalar gamma i i := by
  rw [diagonal]
  by_cases there : ∃ e, Survives w gamma i e
  · match there with
    | ⟨e,he⟩ =>
      have ge := higher e he
      have e_i := fact_split i
      exact EffectiveDegree.div_weaken (show min w (facOrder i+g+1)≤i+e by
        have lo := Nat.min_le_right w (facOrder i+g+1)
        omega) (EffectiveDegree.exact_product (EffectiveDegree.exact_power i) he.1).1
  · exact EffectiveDegree.div_weaken (Nat.min_le_left _ _) (vanished there)

private theorem winner {w d k e : Nat} {scalar : Bool} {gamma : Nat → Int}
    (kd : k≤d) (live : Survives w gamma k e)
    (least : ∀ j r, j≤d → Survives w gamma j r → e+popcount k≤r+popcount j) :
    Exact (facOrder d+e+popcount k) (scaled (coefficient w scalar gamma) d k) := by
  have e_k := fact_split k
  have n_le : facOrder k+(e+popcount k)+1≤w := by
    have h := live.2
    omega
  have off := HasseCentre.sum_except (A := W (k+e+1)) (f := term scalar gamma k)
    (k+1) k (by omega) (fun j hj ne => by
      have h := offdiag_clipping (w := w) (g := e+popcount k) (scalar := scalar)
        (show j<k by omega) (fun r hr => least j r (by omega) hr)
      rwa [Nat.min_eq_right n_le,show facOrder k+(e+popcount k)+1=k+e+1 by omega] at h)
  have ex : Exact (k+e) (raw scalar gamma k) := by
    apply EffectiveDegree.exact_congruence (show k+e<k+e+1 by omega) _ off
    rw [diagonal]
    exact EffectiveDegree.exact_product (EffectiveDegree.exact_power k) live.1
  have scaledEx := EffectiveDegree.exact_product (EffectiveDegree.scale_order kd).2
    (word_exact live.2 ex)
  have diff := (EffectiveDegree.scale_order kd).1
  exact (show facOrder d-facOrder k+(k+e)=facOrder d+e+popcount k by omega) ▸ scaledEx

private theorem high_scaled {w d i g : Nat} {scalar : Bool} {gamma : Nat → Int}
    (id : i≤d)
    (least : ∀ j r, j<i → Survives w gamma j r → g≤r+popcount j)
    (higher : ∀ e, Survives w gamma i e → g<e+popcount i) :
    W (facOrder d+g+1) ∣ scaled (coefficient w scalar gamma) d i := by
  have raw_div : W (min w (facOrder i+g+1)) ∣ raw scalar gamma i := by
    apply HasseCentre.sum_dvd
    intro j hj
    by_cases eq : j=i
    · subst j
      exact diagonal_clipping higher
    · exact offdiag_clipping (show j<i by omega) (fun e he => least j e (by omega) he)
  by_cases high : w≤facOrder i+g+1
  · rw [Nat.min_eq_left high] at raw_div
    simp [scaled,coefficient,word_zero raw_div]
  · have lo : facOrder i+g+1≤w := by omega
    rw [Nat.min_eq_right lo] at raw_div
    have scaleInfo := EffectiveDegree.scale_order id
    have div := Int.mul_dvd_mul scaleInfo.2.1 (word_div lo raw_div)
    rw [←pow_shift,show facOrder d-facOrder i+(facOrder i+g+1)=facOrder d+g+1 by
      have h := scaleInfo.1
      omega] at div
    exact div

private theorem zero_prefix {w d : Nat} {scalar : Bool} {gamma : Nat → Int}
    (empty : ∀ j, j≤d → ¬ ∃ r, Survives w gamma j r) :
    ∀ i, i≤d → coefficient w scalar gamma i=0 := by
  intro i hi
  apply word_zero
  apply HasseCentre.sum_dvd
  intro j hj
  exact term_vanished (show j≤i by omega) (vanished (empty j (by omega)))


/-- First forbidden degree, including the rank-one constant case. -/
def firstForbidden (m : Nat) : Nat := max 1 (m*m.log2)

private theorem ranks_le_cutoff {m : Nat} (pos : 0<m) : m≤firstForbidden m := by
  by_cases one : m=1
  · subst m
    decide
  · have logarithm : 1≤m.log2 := (Nat.le_log2 (by omega)).mpr (by omega)
    exact Nat.le_trans (by simpa using Nat.mul_le_mul_left m logarithm)
      (Nat.le_max_right 1 _)

private theorem diagonal_above_cutoff {w m d i e k r : Nat} {gamma : Nat → Int}
    (pos : 0<m) (rec : EvenRecurrence m gamma)
    (id : i≤d) (cut : firstForbidden m≤i) (live : Survives w gamma i e)
    (least : ∀ j v, j≤d → Survives w gamma j v → r+popcount k≤v+popcount j) :
    r+popcount k < e+popcount i := by
  match EffectiveDegree.common_or_zero gamma m with
  | .inl zero =>
    have z := even_recurrence_growth (v := e+1) pos rec
      (fun j hj => (zero j hj).symm ▸ Int.dvd_zero _)
    exact (live.1.2 (EffectiveDegree.div_weaken (Nat.le_add_right (e+1) (i/m)) (z i))).elim
  | .inr ⟨v,j,jm,ex,initial⟩ =>
    have m_le_i := Nat.le_trans (ranks_le_cutoff pos) cut
    have growth := exact_ge live.1 (even_recurrence_growth pos rec initial i)
    have ve := Nat.le_trans (Nat.le_add_right v (i/m)) growth
    have jlive : Survives w gamma j v := ⟨ex,by have h := live.2; omega⟩
    have closest := least j v (by omega) jlive
    have digits_j := EffectiveDegree.popcount_bound jm
    have digits_i := EffectiveDegree.popcount_positive (show 0<i by omega)
    have prod := Nat.le_trans (Nat.le_max_right 1 (m*m.log2)) cut
    have rounds : m.log2≤i/m := (Nat.le_div_iff_mul_le pos).mpr (by
      simpa only [Nat.mul_comm] using prod)
    omega

/-- A finite prefix of the undoubled family has no primitive falling-factorial
    coefficient at or above the rank-dependent cutoff. -/
theorem undoubled_degree {w m : Nat} {gamma : Nat → Int}
    (scalar : Bool) (pos : 0<m) (rec : EvenRecurrence m gamma) (d : Nat) :
    BoundedPrimitive (scaled (coefficient w scalar gamma) d) d (firstForbidden m-1) := by
  match survivor_min w gamma (d+1) with
  | .inl empty =>
    exact .inl (fun i hi => by
      rw [scaled,zero_prefix (fun j hj => empty j (by omega)) i hi,Int.mul_zero])
  | .inr ⟨k,e,hk,he,least⟩ =>
    have lower : ∀ j v, j≤d → Survives w gamma j v → e+popcount k≤v+popcount j :=
      fun j v hj hv => least j v (by omega) hv
    apply EffectiveDegree.higher_than_witness_bound (show k≤d by omega)
      (winner (show k≤d by omega) he lower)
    intro i hi beyond
    have posF : 0<firstForbidden m := Nat.lt_of_lt_of_le (by decide) (Nat.le_max_left _ _)
    have cut : firstForbidden m≤i := by omega
    rw [Nat.add_assoc (facOrder d) e (popcount k)]
    apply high_scaled hi (fun j v ji hv => lower j v (by omega) hv)
    exact fun r hr => diagonal_above_cutoff pos rec hi cut hr lower

/-- This is the effective degree in the ordinary monomial basis. -/
theorem undoubled_monomial_degree {w m : Nat} {gamma : Nat → Int}
    (scalar : Bool) (pos : 0<m) (rec : EvenRecurrence m gamma) (d : Nat) :
    BoundedPrimitive (EffectiveDegree.monomial (scaled (coefficient w scalar gamma) d) d)
      d (firstForbidden m-1) :=
  EffectiveDegree.primitive_to_monomial (undoubled_degree scalar pos rec d)

theorem rank_one {w : Nat} {gamma : Nat → Int} (scalar : Bool)
    (rec : EvenRecurrence 1 gamma) (d : Nat) :
    BoundedPrimitive (EffectiveDegree.monomial (scaled (coefficient w scalar gamma) d) d) d 0 :=
  undoubled_monomial_degree scalar (by decide) rec d

theorem rank_at_least_two {w m : Nat} {gamma : Nat → Int} (scalar : Bool)
    (rank : 2≤m) (rec : EvenRecurrence m gamma) (d : Nat) :
    BoundedPrimitive (EffectiveDegree.monomial (scaled (coefficient w scalar gamma) d) d)
      d (m*m.log2-1) := by
  have mpos : 0<m := by omega
  have ml : 1≤m.log2 := (Nat.le_log2 (by omega)).mpr (by omega)
  have prod : 1≤m*m.log2 := by
    have mul := Nat.mul_le_mul_left m ml
    simp only [Nat.mul_one] at mul
    omega
  have h := undoubled_monomial_degree (w := w) scalar mpos rec d
  rwa [firstForbidden,Nat.max_eq_right prod] at h

/-- The nominal stride polynomial still truncates at w, irrespective of
    the sharper effective-degree bound. -/
theorem coefficient_truncates {w i : Nat} (scalar : Bool) (gamma : Nat → Int)
    (hi : w≤i) : coefficient w scalar gamma i=0 := by
  apply word_zero
  apply HasseCentre.sum_dvd
  intro j _
  exact Int.dvd_trans (EffectiveDegree.power_dvd hi)
    (Int.dvd_trans (Int.dvd_mul_right _ _) (Int.dvd_mul_right _ _))

#print axioms kummer
#print axioms even_recurrence_growth
#print axioms survivor_min
#print axioms undoubled_monomial_degree
#print axioms rank_one
#print axioms rank_at_least_two

end UndoubledCyclicBound


namespace UndoubledCyclicBound

open HasseCentre (W binom sum)
open EffectiveDegree (BoundedPrimitive scaled)

/-- Feed an integer characteristic recurrence with even lower coefficients
    into the scalar cutoff without selecting a division witness by hand. -/
theorem even_of_characteristic {m : Nat} {c gamma : Nat → Int}
    (rec : ∀ k, gamma (k+m)=sum (fun j => c j*gamma (k+j)) m)
    (even : ∀ j, j<m → (2:Int) ∣ c j) : EvenRecurrence m gamma := by
  refine ⟨fun j => c j/2, fun k => ?_⟩
  rw [Nat.add_comm m k,rec,←HasseCentre.sum_scale]
  apply HasseCentre.sum_congr_lt
  intro j hj
  have h := Int.emod_add_mul_ediv (c j) 2
  rw [Int.emod_eq_zero_of_dvd (even j hj),Int.zero_add] at h
  change c j*gamma (k+j)=2*(c j/2*gamma (k+j))
  rw [←Int.mul_assoc,h]

private theorem canonical_unique {w : Nat} {x y : Int}
    (hx : 0≤x ∧ x<W w) (hy : 0≤y ∧ y<W w) (eq : W w ∣ x-y) : x=y := by
  by_cases pos : y≤x
  · have h := EffectiveDegree.zero_of_word_div (x := x-y) (by omega : 0≤x-y ∧ x-y<W w) eq
    omega
  · have div : W w ∣ y-x := by
      rw [show y-x=-(x-y) by omega]
      exact Int.dvd_neg.mpr eq
    have h := EffectiveDegree.zero_of_word_div (x := y-x) (by omega : 0≤y-x ∧ y-x<W w) div
    omega

/-- Attach the scalar cutoff to any supplied array of canonical word
    coefficients, using only congruence to the integer binomial expansion. -/
theorem undoubled_from_lift {w m : Nat} {gamma coeff : Nat → Int}
    (scalar : Bool) (pos : 0<m) (rec : EvenRecurrence m gamma)
    (canonical : ∀ i, 0≤coeff i ∧ coeff i<W w)
    (expansion : ∀ i, W w ∣ coeff i-
      sum (fun j => W i*(if scalar then (binom i j : Int) else if j=i then 1 else 0)*gamma j) (i+1))
    (d : Nat) :
    BoundedPrimitive (EffectiveDegree.monomial (scaled coeff d) d) d (firstForbidden m-1) := by
  have eq : coeff=coefficient w scalar gamma := by
    funext i
    apply canonical_unique (canonical i)
    · exact ⟨Int.emod_nonneg _ (EffectiveDegree.power_ne _),
        Int.emod_lt_of_pos _ (EffectiveDegree.power_pos _)⟩
    · have h := Int.dvd_sub (expansion i) (word_congruence w (raw scalar gamma i))
      change W w ∣ coeff i-raw scalar gamma i-(word w (raw scalar gamma i)-raw scalar gamma i) at h
      rwa [show coeff i-raw scalar gamma i-(word w (raw scalar gamma i)-raw scalar gamma i) =
        coeff i-coefficient w scalar gamma i by unfold coefficient; omega] at h
  rw [eq]
  exact undoubled_monomial_degree scalar pos rec d

#print axioms even_of_characteristic
#print axioms undoubled_from_lift

end UndoubledCyclicBound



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






/-! # Integer lifts over a finite generator cover

The integral matrix is a choice of generator coordinates. The word
semantics see only its scaled action through evaluation, so relations
between generators need not be inverted, split, or even enumerated.
-/
namespace IntegerLift

open HasseCentre (W sum)

abbrev Vector := Nat → Int
abbrev Matrix := Nat → Vector

def dot (m : Nat) (c v : Vector) : Int :=
  sum (fun r => c r*v r) m

def act (m : Nat) (L : Matrix) (v : Vector) : Vector :=
  fun r => dot m (L r) v

def iterate {S : Type u} (C : S → S) (s : S) : Nat → S
  | 0 => s
  | i+1 => C (iterate C s i)

theorem iterate_add {S : Type u} (C : S → S) (s : S) (i j : Nat) :
    iterate C s (i+j)=iterate C (iterate C s j) i := by
  induction i with
  | zero => rw [Nat.zero_add,iterate]
  | succ i ih => rw [Nat.succ_add,iterate,iterate,ih]

def trajectory (m : Nat) (L : Matrix) (v : Vector) : Nat → Vector :=
  iterate (act m L) v

def Congruent (w : Nat) (x y : Int) : Prop := W w ∣ x-y

theorem congr_refl (w : Nat) (x : Int) : Congruent w x x := by
  simp [Congruent]

theorem congr_symm {w : Nat} {x y : Int} (h : Congruent w x y) :
    Congruent w y x := by
  have neg := Int.dvd_neg.mpr h
  change W w ∣ y-x
  rw [show y-x=-(x-y) by omega]
  exact neg

theorem congr_trans {w : Nat} {x y z : Int} (hxy : Congruent w x y)
    (hyz : Congruent w y z) : Congruent w x z := by
  change W w ∣ x-z
  rw [show x-z=(x-y)+(y-z) by omega]
  exact Int.dvd_add hxy hyz

theorem congr_scale {w : Nat} {x y : Int} (a : Int) (h : Congruent w x y) :
    Congruent w (a*x) (a*y) := by
  change W w ∣ a*x-a*y
  rw [←Int.mul_sub]
  exact Int.dvd_trans h (Int.dvd_mul_left _ _)

abbrev scale (a : Int) (v : Vector) : Vector := fun r => a*v r

def VectorCongruent (w m : Nat) (v z : Vector) : Prop :=
  ∀ r, r < m → Congruent w (v r) (z r)

theorem dot_scale (m : Nat) (c v : Vector) (a : Int) :
    dot m c (scale a v)=a*dot m c v := by
  unfold dot
  rw [←HasseCentre.sum_scale]
  apply HasseCentre.sum_congr_lt
  intro r _
  exact Int.mul_left_comm (c r) a (v r)

theorem dot_congr {w m : Nat} {v z : Vector} (c : Vector)
    (h : VectorCongruent w m v z) : Congruent w (dot m c v) (dot m c z) := by
  induction m with
  | zero => exact congr_refl w 0
  | succ m ih =>
    have left := ih (fun r hr => h r (Nat.lt_succ_of_lt hr))
    have right := congr_scale (c m) (h m (Nat.lt_succ_self m))
    change W w ∣
      (dot m c v+c m*v m)-(dot m c z+c m*z m)
    rw [show (dot m c v+c m*v m)-(dot m c z+c m*z m)=
          (dot m c v-dot m c z)+(c m*v m-c m*z m) by omega]
    exact Int.dvd_add left right

/-- The interpretation equation checks only the m chosen generators.
    The space they cover need not be free over the word ring. -/
structure Lift (S : Type u) (w m alpha : Nat) where
  C : S → S
  generators : S → Vector
  L : Matrix
  step : ∀ s, VectorCongruent w m (generators (C s)) (scale (W alpha) (act m L (generators s)))

/-- The commutative square persists for every natural iterate. -/
theorem trajectory_congr {S : Type u} {w m alpha : Nat} (p : Lift S w m alpha)
    (s : S) (i : Nat) :
    VectorCongruent w m (p.generators (iterate p.C s i))
      (scale (W (alpha*i)) (trajectory m p.L (p.generators s) i)) := by
  induction i with
  | zero =>
    intro r _
    simpa [iterate,trajectory,Nat.mul_zero,W] using congr_refl w (p.generators s r)
  | succ i ih =>
    intro r hr
    change Congruent w (p.generators (p.C (iterate p.C s i)) r)
      (W (alpha*(i+1))*act m p.L (trajectory m p.L (p.generators s) i) r)
    refine congr_trans (p.step (iterate p.C s i) r hr) ?_
    have h := congr_scale (W alpha) (dot_congr (p.L r) ih)
    rw [dot_scale] at h
    have pow : W (alpha*(i+1))=W alpha*W (alpha*i) := by
      rw [Nat.mul_succ,Nat.add_comm (alpha*i)]
      exact Int.pow_add 2 alpha (alpha*i)
    rw [pow,Int.mul_assoc]
    exact h

def integerLift {S : Type u} {w m alpha : Nat} (p : Lift S w m alpha) (s : S)
    (c : Vector) (i : Nat) : Int :=
  dot m c (trajectory m p.L (p.generators s) i)

def observation {S : Type u} {w m alpha : Nat} (p : Lift S w m alpha) (s : S)
    (c : Vector) (i : Nat) : Int :=
  dot m c (p.generators (iterate p.C s i))

/-- Any integral phase row, not just a generator, can be contracted. -/
theorem contract_congr {S : Type u} {w m alpha : Nat} (p : Lift S w m alpha)
    (s : S) (c : Vector) (i : Nat) :
    Congruent w (observation p s c i) (W (alpha*i)*integerLift p s c i) := by
  have h := dot_congr c (trajectory_congr p s i)
  rw [dot_scale] at h
  exact h

/-- The scaled trajectory respects every relation of the generator cover.
    This does not cancel 2^alpha or assert an action by L on the quotient. -/
theorem kernel_preserved {S : Type u} {w m alpha : Nat} (p : Lift S w m alpha)
    (c : Vector) (relation : ∀ s, Congruent w (dot m c (p.generators s)) 0)
    (s : S) (i : Nat) : Congruent w (W (alpha*i)*integerLift p s c i) 0 :=
  congr_trans (congr_symm (contract_congr p s c i)) (relation (iterate p.C s i))

def coefficients {S : Type u} {w m alpha : Nat} (p : Lift S w m alpha) (s : S)
    (c : Vector) (i : Nat) : Int :=
  observation p s c i % W w

theorem coefficients_range {S : Type u} {w m alpha : Nat} (p : Lift S w m alpha)
    (s : S) (c : Vector) (i : Nat) :
    0≤coefficients p s c i ∧ coefficients p s c i<W w := by
  have pos : 0<W w := Int.pow_pos (by decide)
  exact ⟨Int.emod_nonneg _ (Int.ne_of_gt pos),Int.emod_lt_of_pos _ pos⟩

theorem coefficients_congr {S : Type u} {w m alpha : Nat} (p : Lift S w m alpha)
    (s : S) (c : Vector) (i : Nat) :
    Congruent w (coefficients p s c i) (W (alpha*i)*integerLift p s c i) := by
  refine congr_trans ?_ (contract_congr p s c i)
  change W w ∣ coefficients p s c i-observation p s c i
  refine ⟨-(observation p s c i/W w),?_⟩
  have d := Int.emod_add_mul_ediv (observation p s c i) (W w)
  change coefficients p s c i+W w*(observation p s c i/W w)=observation p s c i at d
  rw [Int.mul_neg]
  omega

/-- The coordinate form of a monic annihilator of order m. -/
def Annihilator (m : Nat) (L : Matrix) (a : Vector) : Prop :=
  ∀ (v : Vector) r, r<m → trajectory m L v m r=sum (fun j => a j*trajectory m L v j r) m

theorem recurrence_of_annihilator {m : Nat} {L : Matrix} {a : Vector}
    (law : Annihilator m L a) (v c : Vector) :
    EffectiveDegree.Recurrence m (fun i => dot m c (trajectory m L v i)) := by
  refine ⟨a,fun k => ?_⟩
  calc
    dot m c (trajectory m L v (m+k))
        = sum (fun r => c r*sum (fun j => a j*trajectory m L v (k+j) r) m) m := by
      unfold dot
      apply HasseCentre.sum_congr_lt
      intro r hr
      rw [show trajectory m L v (m+k)=trajectory m L (trajectory m L v k) m from
            iterate_add _ _ m k,law (trajectory m L v k) r hr]
      congr 1
      apply HasseCentre.sum_congr_lt
      intro j _
      rw [Nat.add_comm k j,
        show trajectory m L v (j+k)=trajectory m L (trajectory m L v k) j from
          iterate_add _ _ j k]
    _ = sum (fun r => sum (fun j => a j*(c r*trajectory m L v (k+j) r)) m) m := by
      apply HasseCentre.sum_congr_lt
      intro r _
      rw [←HasseCentre.sum_scale]
      apply HasseCentre.sum_congr_lt
      intro j _
      exact Int.mul_left_comm _ _ _
    _ = sum (fun j => sum (fun r => a j*(c r*trajectory m L v (k+j) r)) m) m :=
      HasseCentre.sum_swap _ m m
    _ = sum (fun j => a j*dot m c (trajectory m L v (k+j))) m := by
      apply HasseCentre.sum_congr_lt
      intro j _
      apply HasseCentre.sum_scale

/-- Build the exact input used by the existing denominator-cleared bound. -/
def doubledPhase {S : Type u} {w m : Nat} (p : Lift S w m 2) (s : S)
    (c : Vector) {a : Vector} (law : Annihilator m p.L a) : EffectiveDegree.Phase w m where
  lift := integerLift p s c
  coeff := coefficients p s c
  recurrence := recurrence_of_annihilator law (p.generators s) c
  canonical := coefficients_range p s c
  congruent := coefficients_congr p s c

/-- A single phase has the same integer recurrence, but with only 2^i,
    so this bridge does not apply the doubled effective-degree theorem. -/
theorem undoubled_recurrence {S : Type u} {w m : Nat} (p : Lift S w m 1) (s : S)
    (c : Vector) {a : Vector} (law : Annihilator m p.L a) :
    EffectiveDegree.Recurrence m (integerLift p s c) ∧
      (∀ i, 0≤coefficients p s c i ∧ coefficients p s c i<W w) ∧
      (∀ i, Congruent w (coefficients p s c i) (W i*integerLift p s c i)) := by
  refine ⟨recurrence_of_annihilator law (p.generators s) c,coefficients_range p s c,?_⟩
  intro i
  simpa only [Nat.one_mul] using coefficients_congr p s c i

#print axioms trajectory_congr
#print axioms kernel_preserved
#print axioms recurrence_of_annihilator
#print axioms doubledPhase
#print axioms undoubled_recurrence

end IntegerLift






/-! ## Constructing the lift on the observation module

A word-valued evaluation is additive only modulo the word width. Its
pullback acts on evaluations, not on a presumed difference-closed set
of physical or affine-entry states.
-/
namespace IntegerLift

open HasseCentre (W sum)
open Lean.Grind

structure Evaluation (M : Type u) [IntModule M] (w : Nat) where
  value : M → Int
  zero : Congruent w (value 0) 0
  add : ∀ x y, Congruent w (value (x+y)) (value x+value y)
  scale : ∀ (a : Int) x, Congruent w (value (a • x)) (a*value x)

variable {M : Type u} [IntModule M]

def Evaluation.pullback {w : Nat} (F : DyadicReview.Linear M) (E : Evaluation M w) :
    Evaluation M w where
  value x := E.value (F x)
  zero := by rw [F.onZero]; exact E.zero
  add x y := by rw [F.onAdd]; exact E.add _ _
  scale a x := by rw [F.onScale]; exact E.scale _ _

def combination (m : Nat) (g : Nat → M) (c : Vector) : M :=
  DyadicReview.sumM (fun r => c r • g r) m

def Covers (m : Nat) (g : Nat → M) : Prop :=
  ∀ x, ∃ c, x=combination m g c

def IsCoordinateLift (m alpha : Nat) (F : DyadicReview.Linear M) (g : Nat → M)
    (L : Matrix) : Prop :=
  ∀ r, r<m → F (g r)=(W alpha) • combination m g (L r)

theorem coordinate_lift_exists {m alpha : Nat} {F : DyadicReview.Linear M} {g : Nat → M}
    (cover : Covers m g) (layer : ∀ x, DyadicReview.Layer (W alpha) (F x)) :
    ∃ L, IsCoordinateLift m alpha F g L := by
  have each : ∀ r, ∃ c, F (g r)=(W alpha) • combination m g c := by
    intro r
    cases layer (g r) with
    | intro x hx =>
      cases cover x with
      | intro c hc => exact ⟨c,hc ▸ hx⟩
  exact ⟨fun r => Classical.choose (each r),fun r _ => Classical.choose_spec (each r)⟩

private theorem congr_add {w : Nat} {a b x y : Int}
    (ha : Congruent w a x) (hb : Congruent w b y) : Congruent w (a+b) (x+y) := by
  change W w ∣ (a+b)-(x+y)
  rw [show (a+b)-(x+y)=(a-x)+(b-y) by omega]
  exact Int.dvd_add ha hb

theorem evaluate_combination {w : Nat} (E : Evaluation M w) (m : Nat) (g : Nat → M)
    (c : Vector) : Congruent w (E.value (combination m g c)) (dot m c (fun r => E.value (g r))) := by
  induction m with
  | zero => exact E.zero
  | succ m ih =>
    change Congruent w (E.value (combination m g c+c m • g m))
      (dot m c (fun r => E.value (g r))+c m*E.value (g m))
    exact congr_trans (E.add _ _) (congr_add ih (E.scale _ _))

def moduleLift {w m alpha : Nat} {F : DyadicReview.Linear M} {g : Nat → M} {L : Matrix}
    (certificate : IsCoordinateLift m alpha F g L) : Lift (Evaluation M w) w m alpha where
  C := Evaluation.pullback F
  generators E r := E.value (g r)
  L := L
  step E r hr := by
    change Congruent w (E.value (F (g r))) (W alpha*dot m (L r) (fun t => E.value (g t)))
    rw [certificate r hr]
    exact congr_trans (E.scale _ _) (congr_scale _ (evaluate_combination E m g (L r)))

private theorem pullback_iterate {w : Nat} (F : DyadicReview.Linear M) (E : Evaluation M w)
    (i : Nat) (x : M) : (iterate (Evaluation.pullback F) E i).value x=
      E.value (DyadicReview.power F i x) := by
  induction i generalizing x with
  | zero => rfl
  | succ i ih =>
    change (iterate (Evaluation.pullback F) E i).value (F x)=E.value (DyadicReview.power F (i+1) x)
    rw [ih, DyadicReview.power_add F i 1 x]
    rfl

theorem module_coefficients {w m alpha : Nat} {F : DyadicReview.Linear M} {g : Nat → M}
    {L : Matrix} (certificate : IsCoordinateLift m alpha F g L)
    (E : Evaluation M w) (c : Vector) (i : Nat) :
    coefficients (moduleLift certificate) E c i=
      E.value (DyadicReview.power F i (combination m g c)) % W w := by
  apply Int.emod_eq_emod_iff_emod_sub_eq_zero.mpr
  apply Int.dvd_iff_emod_eq_zero.mp
  have h := evaluate_combination (iterate (Evaluation.pullback F) E i) m g c
  rw [pullback_iterate] at h
  exact congr_symm h

theorem admitted_doubled_coordinates {D : DyadicReview.Linear M} {h : M} {m w : Nat}
    (word : DyadicReview.WordTorsion M w) (gen : DyadicReview.Generated D h m)
    (test : DyadicReview.power D (m*w) h=0) :
    let p := 2^DyadicReview.strideExponent m
    ∃ L, IsCoordinateLift m 2 (DyadicReview.phaseDiff (DyadicReview.advance D) (p+p))
      (fun r => DyadicReview.power D r h) L := by
  have half := DyadicReview.finite_to_internal_halving gen
    ((DyadicReview.membership_test word gen).mpr test)
  exact coordinate_lift_exists gen
    (DyadicReview.doubled_internal_layer _ _ (DyadicReview.dyadic_suffices
      (DyadicReview.dyadic_stride_enough m) half))

/-- Two identical generator functions over word width two.
    The chosen integral action does not respect their relation before scaling. -/
private def duplicateCover : Lift Int 2 2 1 where
  C s := 2*s
  generators s _ := s
  L r t := if r=t then if r=0 then 1 else 3 else 0
  step s r hr := by
    cases (show r=0 ∨ r=1 by omega) with
    | inl e =>
      subst r
      change (4:Int) ∣ 2*s-2*(0+1*s+0*s)
      exact ⟨0,by omega⟩
    | inr e =>
      subst r
      change (4:Int) ∣ 2*s-2*(0+0*s+3*s)
      exact ⟨-s,by omega⟩

private def duplicateRelation : Vector := fun j => if j=0 then 1 else -1

example : ¬ Congruent 2 (integerLift duplicateCover 1 duplicateRelation 1) 0 := by
  change ¬ (4:Int) ∣ -2
  decide

example (s : Int) (i : Nat) :
    Congruent 2 (W i*integerLift duplicateCover s duplicateRelation i) 0 := by
  simpa only [Nat.one_mul] using kernel_preserved duplicateCover duplicateRelation
    (fun x => by change (4:Int) ∣ (0+1*x+(-1)*x)-0; exact ⟨0,by omega⟩) s i

#print axioms coordinate_lift_exists
#print axioms module_coefficients
#print axioms admitted_doubled_coordinates

end IntegerLift






/-! ## A cyclic lift with a fixed mod-two shape

Use the actual cyclic generators, not a chosen basis of the word
module. Every row but the last shifts by one. Internal halving of the
last generator's image supplies its even integer coordinates.
-/
namespace IntegerLift

open HasseCentre (W sum)
open Lean.Grind

def companion (m : Nat) (tail : Vector) : Matrix := fun r t =>
  if r+1<m then (if t=r+1 then 1 else 0) else 2*tail t

def StrictUpperModTwo (m : Nat) (L : Matrix) : Prop :=
  ∀ r t, r<m → t≤r → (2:Int) ∣ L r t

theorem companion_upper (m : Nat) (tail : Vector) :
    StrictUpperModTwo m (companion m tail) := by
  intro r t hr ht
  change (2:Int) ∣ (if r+1<m then (if t=r+1 then 1 else 0) else 2*tail t)
  by_cases h : r+1<m
  · rw [if_pos h,if_neg (show t≠r+1 by omega)]
    exact Int.dvd_zero _
  · rw [if_neg h]
    exact Int.dvd_mul_right _ _

variable {M : Type u} [IntModule M]

private theorem combination_scale (m : Nat) (g : Nat → M) (c : Vector) (a : Int) :
    combination m g (scale a c)=a • combination m g c := by
  induction m with
  | zero => exact (IntModule.zsmul_zero a).symm
  | succ m ih =>
    change combination m g (scale a c)+(a*c m) • g m=a • (combination m g c+c m • g m)
    rw [ih,IntModule.mul_zsmul, IntModule.zsmul_add]

private theorem combination_marker (m t : Nat) (g : Nat → M) (inside : t<m) :
    combination m g (fun j => if j=t then 1 else 0)=g t := by
  induction m with
  | zero => omega
  | succ m ih =>
    by_cases same : m=t
    · subst t
      have z : combination m g (fun j => if j=m then 1 else 0)=0 := by
        apply DyadicReview.sumM_closed (P := fun x : M => x=0) rfl
        · intro a b ha hb
          rw [ha,hb,AddCommMonoid.add_zero]
        · intro j hj
          change (if j=m then (1:Int) else 0) • g j=0
          rw [if_neg (show j≠m by omega),IntModule.zero_zsmul]
      change combination m g (fun j => if j=m then 1 else 0)+
        (if m=m then (1:Int) else 0) • g m=g m
      rw [z,if_pos rfl,IntModule.one_zsmul,AddCommMonoid.zero_add]
    · change combination m g (fun j => if j=t then 1 else 0)+
        (if m=t then (1:Int) else 0) • g m=g t
      rw [ih (by omega),if_neg same,IntModule.zero_zsmul,AddCommMonoid.add_zero]

theorem companion_coordinates {D : DyadicReview.Linear M} {h : M} {m : Nat}
    (gen : DyadicReview.Generated D h m) (half : DyadicReview.Layer 2 (DyadicReview.power D m h)) :
    ∃ tail, IsCoordinateLift m 0 D (fun r => DyadicReview.power D r h) (companion m tail) := by
  cases half with
  | intro y hy =>
    cases gen y with
    | intro tail eq =>
      refine ⟨tail,fun r hr => ?_⟩
      let g := fun j => DyadicReview.power D j h
      change g (r+1)=(W 0) • combination m g ((companion m tail) r)
      have one : W 0=1 := rfl
      rw [one,IntModule.one_zsmul]
      by_cases h : r+1<m
      · have row : companion m tail r=(fun t => if t=r+1 then 1 else 0) := by
          funext t
          exact if_pos h
        rw [row,combination_marker m (r+1) g h]
      · have row : companion m tail r=scale 2 tail := by
          funext t
          exact if_neg h
        have last : r+1=m := by omega
        rw [last,row,combination_scale]
        exact hy.trans (congrArg (fun x : M => (2:Int) • x) eq)

theorem admitted_companion {D : DyadicReview.Linear M} {h : M} {m w : Nat}
    (word : DyadicReview.WordTorsion M w) (gen : DyadicReview.Generated D h m)
    (test : DyadicReview.power D (m*w) h=0) :
    ∃ tail, IsCoordinateLift m 0 D (fun r => DyadicReview.power D r h) (companion m tail) ∧
      StrictUpperModTwo m (companion m tail) := by
  have layer := DyadicReview.finite_to_internal_halving gen ((DyadicReview.membership_test word gen).mpr test)
  cases companion_coordinates gen (layer h) with
  | intro tail rows => exact ⟨tail,rows,companion_upper m tail⟩

#print axioms admitted_companion

end IntegerLift






/-! ## The exact doubled-phase polynomial bound -/

namespace IntegerLift

open HasseCentre (W)
open Lean.Grind

/-- A compatible integer recurrence bounds the actual word coefficients of
the doubled observation, not the unconstrained integer representatives. -/
theorem module_doubled_degree {M : Type u} [IntModule M] {w m : Nat}
    {F : DyadicReview.Linear M} {g : Nat → M} {L : Matrix}
    (certificate : IsCoordinateLift m 2 F g L) {a : Vector} (law : Annihilator m L a)
    (positive : 0<m) (E : Evaluation M w) (c : Vector) (d : Nat) :
    EffectiveDegree.BoundedPrimitive
      (EffectiveDegree.monomial
        (EffectiveDegree.scaled
          (fun i => E.value (DyadicReview.power F i (combination m g c)) % W w) d) d)
      d (EffectiveDegree.cutoff m) := by
  let p := doubledPhase (moduleLift certificate) E c law
  have eq : p.coeff=(fun i => E.value (DyadicReview.power F i (combination m g c)) % W w) :=
    funext (module_coefficients certificate E c)
  have bound := EffectiveDegree.doubled_phase_monomial_degree p positive d
  rw [eq] at bound
  exact bound

#print axioms module_doubled_degree

end IntegerLift






/-! ## From the integer matrix recurrence to the phase polynomial -/

namespace IntegerLift

open HasseCentre (W)
open Lean.Grind

private theorem integer_sum (f : Vector) (m : Nat) :
    CayleyHamilton.sum f m=HasseCentre.sum f m := by
  induction m with
  | zero => rfl
  | succ m ih =>
    rw [CayleyHamilton.sum,HasseCentre.sum,ih]

private theorem integer_orbit (m : Nat) (L : Matrix) (v : Vector) (i : Nat) :
    CayleyHamilton.orbit m L v i=trajectory m L v i := by
  induction i with
  | zero => rfl
  | succ i ih =>
    rw [CayleyHamilton.orbit,ih]
    apply funext
    intro r
    exact integer_sum (fun t => L r t*trajectory m L v i t) m

/-- No arithmetic or characteristic-polynomial premise is introduced by
    passing from the finite matrix orbit to the generator coordinates. -/
theorem annihilator_of_orbit_law {m : Nat} {L : Matrix} {a : Vector}
    (law : ∀ (v : Vector) (k r : Nat), r<m →
      CayleyHamilton.orbit m L v (k+m) r=
        CayleyHamilton.sum (fun j => a j*CayleyHamilton.orbit m L v (k+j) r) m) :
    Annihilator m L a := by
  intro v r hr
  have h := law v 0 r hr
  simp only [Nat.zero_add,integer_orbit,integer_sum] at h
  exact h

theorem admitted_doubled_degree_from_integer_recurrence {M : Type u} [IntModule M]
    {D : DyadicReview.Linear M} {h : M} {m w : Nat}
    (word : DyadicReview.WordTorsion M w) (gen : DyadicReview.Generated D h m)
    (test : DyadicReview.power D (m*w) h=0) (positive : 0<m)
    (integer_recurrence : ∀ L : Matrix, ∃ a, Annihilator m L a)
    (E : Evaluation M w) (x : M) (d : Nat) :
    let p := 2^DyadicReview.strideExponent m
    let F := DyadicReview.phaseDiff (DyadicReview.advance D) (p+p)
    let coeff := fun i => E.value (DyadicReview.power F i x) % W w
    EffectiveDegree.BoundedPrimitive
      (EffectiveDegree.monomial (EffectiveDegree.scaled coeff d) d) d (EffectiveDegree.cutoff m) := by
  cases admitted_doubled_coordinates word gen test with
  | intro L rows =>
    cases integer_recurrence L with
    | intro a law =>
      cases gen x with
      | intro c eq =>
        dsimp only
        rw [eq]
        exact module_doubled_degree rows law positive E c d

theorem integer_annihilator (m : Nat) (L : Matrix) :
    Annihilator m L (fun j => -(CayleyHamilton.characteristic m L).coeff j) :=
  annihilator_of_orbit_law (CayleyHamilton.characteristic_recurrence m L)

/-- With Cayley–Hamilton discharged, only the word-module hypotheses remain. -/
theorem admitted_doubled_degree {M : Type u} [IntModule M]
    {D : DyadicReview.Linear M} {h : M} {m w : Nat}
    (word : DyadicReview.WordTorsion M w) (gen : DyadicReview.Generated D h m)
    (test : DyadicReview.power D (m*w) h=0) (positive : 0<m)
    (E : Evaluation M w) (x : M) (d : Nat) :
    let p := 2^DyadicReview.strideExponent m
    let F := DyadicReview.phaseDiff (DyadicReview.advance D) (p+p)
    let coeff := fun i => E.value (DyadicReview.power F i x) % W w
    EffectiveDegree.BoundedPrimitive
      (EffectiveDegree.monomial (EffectiveDegree.scaled coeff d) d) d (EffectiveDegree.cutoff m) :=
  admitted_doubled_degree_from_integer_recurrence word gen test positive
    (fun L => ⟨_,integer_annihilator m L⟩) E x d

#print axioms annihilator_of_orbit_law
#print axioms admitted_doubled_degree_from_integer_recurrence
#print axioms integer_annihilator
#print axioms admitted_doubled_degree

end IntegerLift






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






/-! ## The undoubled bound for a shaped coordinate lift

A certificate supplies the literal equation F = 2(s I+N), with s in
{0,1}. The integer lift of N must be strictly upper triangular modulo
2. No such shape is inferred from an arbitrary matrix for F/2.
-/
namespace IntegerLift

open HasseCentre (W sum binom)
open Lean.Grind

theorem even_scalar_recurrence (m : Nat) (L : Matrix)
    (upper : StrictUpperModTwo m L) (v c : Vector) :
    UndoubledCyclicBound.EvenRecurrence m (fun i => dot m c (trajectory m L v i)) := by
  let gamma : Nat → Int := fun i => dot m c (trajectory m L v i)
  let a : Vector := fun j => -(CayleyHamilton.characteristic m L).coeff j
  refine ⟨fun j => a j/2,fun k => ?_⟩
  change gamma (m+k)=2*sum (fun j => (a j/2)*gamma (k+j)) m
  rw [←HasseCentre.sum_scale]
  calc
    gamma (m+k)=sum (fun j => a j*gamma (k+j)) m := by
      calc
        gamma (m+k)
            = sum (fun r => c r*sum (fun j => a j*trajectory m L v (k+j) r) m) m := by
          apply HasseCentre.sum_congr_lt
          intro r hr
          change c r*trajectory m L v (m+k) r=_
          have h := CayleyHamilton.characteristic_recurrence m L v k r hr
          simp only [integer_orbit,integer_sum] at h
          rw [Nat.add_comm m k,h]
        _ = sum (fun r => sum (fun j => a j*(c r*trajectory m L v (k+j) r)) m) m := by
          apply HasseCentre.sum_congr_lt
          intro r _
          rw [←HasseCentre.sum_scale]
          exact HasseCentre.sum_congr_lt m (fun j _ => Int.mul_left_comm (c r) (a j) _)
        _ = sum (fun j => a j*gamma (k+j)) m := by
          rw [HasseCentre.sum_swap]
          exact HasseCentre.sum_congr_lt m (fun j _ => HasseCentre.sum_scale _ _ _)
    _ = sum (fun j => 2*((a j/2)*gamma (k+j))) m := by
      apply HasseCentre.sum_congr_lt
      intro j hj
      have even : (2:Int) ∣ a j := Int.dvd_neg.mpr
        (CayleyHamilton.characteristic_even_of_upper m L upper j hj)
      rw [←Int.mul_assoc,Int.mul_ediv_cancel' even]

variable {M : Type u} [IntModule M]

private theorem newton_extend (c : Nat → M) (n : Nat) :
    DyadicReview.newtonM c (n+2) n=DyadicReview.newtonM c (n+1) n := by
  change DyadicReview.newtonM c (n+1) n+(binom n (n+1):Int) • c (n+1)=_
  rw [HasseCentre.binom_above (Nat.lt_succ_self n)]
  change DyadicReview.newtonM c (n+1) n+(0:Int) • c (n+1)=_
  rw [IntModule.zero_zsmul,AddCommMonoid.add_zero]

/-- Binomial expansion of the scalar part, over the word module itself. -/
theorem advance_binomial (N : DyadicReview.Linear M) (x : M) (i : Nat) :
    DyadicReview.power (DyadicReview.advance N) i x=
      DyadicReview.newtonM (fun j => DyadicReview.power N j x) (i+1) i := by
  let c := fun j => DyadicReview.power N j x
  induction i with
  | zero => exact (DyadicReview.newton_initial c 0).symm
  | succ i ih =>
    have dif := DyadicReview.newton_delta c (i+1) i
    change DyadicReview.newtonM c (i+2) (i+1)-DyadicReview.newtonM c (i+2) i=
      DyadicReview.newtonM (fun j => c (j+1)) (i+1) i at dif
    rw [newton_extend] at dif
    have mapped : N (DyadicReview.newtonM c (i+1) i)=
        DyadicReview.newtonM (fun j => c (j+1)) (i+1) i := by
      unfold DyadicReview.newtonM
      rw [DyadicReview.power_sum_map]
      exact DyadicReview.sumM_congr (i+1) (fun j _ => N.onScale _ (c j))
    change DyadicReview.power (DyadicReview.advance N) i x+
      N (DyadicReview.power (DyadicReview.advance N) i x)=_
    rw [ih,mapped]
    change DyadicReview.newtonM c (i+1) i+DyadicReview.newtonM (fun j => c (j+1)) (i+1) i=
      DyadicReview.newtonM c (i+2) (i+1)
    grind

def scalarAdvance (b : Bool) (N : DyadicReview.Linear M) : DyadicReview.Linear M :=
  if b then DyadicReview.advance N else N

private theorem twice_iterate {F B : DyadicReview.Linear M} (law : ∀ x, F x=(2:Int) • B x)
    (i : Nat) (x : M) :
    DyadicReview.power F i x=(W i) • DyadicReview.power B i x := by
  induction i with
  | zero =>
    change x=(1:Int) • x
    exact (IntModule.one_zsmul _).symm
  | succ i ih =>
    change F (DyadicReview.power F i x)=(W (i+1)) • B (DyadicReview.power B i x)
    have p : W (i+1)=2*W i := (Int.pow_succ 2 i).trans (Int.mul_comm _ _)
    rw [law,ih,B.onScale,←IntModule.mul_zsmul,p]

private theorem integer_observation {w m : Nat} {N : DyadicReview.Linear M} {g : Nat → M}
    {L : Matrix} (rows : IsCoordinateLift m 0 N g L) (E : Evaluation M w) (c : Vector) (i : Nat) :
    Congruent w (E.value (DyadicReview.power N i (combination m g c)))
      (dot m c (trajectory m L (fun r => E.value (g r)) i)) := by
  let p : Lift (Evaluation M w) w m 0 := moduleLift rows
  have h := evaluate_combination (iterate (Evaluation.pullback N) E i) m g c
  rw [pullback_iterate] at h
  have q := contract_congr p E c i
  simp only [Nat.zero_mul,show W 0=1 by rfl,Int.one_mul] at q
  exact congr_trans h q

theorem shaped_undoubled_coefficients {w m : Nat} {F N : DyadicReview.Linear M}
    {g : Nat → M} {L : Matrix} (b : Bool) (phase : ∀ x, F x=(2:Int) • scalarAdvance b N x)
    (rows : IsCoordinateLift m 0 N g L) (E : Evaluation M w) (c : Vector) (i : Nat) :
    E.value (DyadicReview.power F i (combination m g c)) % W w=
      UndoubledCyclicBound.coefficient w b (fun j => dot m c (trajectory m L (fun r => E.value (g r)) j)) i := by
  let x := combination m g c
  let gamma := fun j => dot m c (trajectory m L (fun r => E.value (g r)) j)
  unfold UndoubledCyclicBound.coefficient UndoubledCyclicBound.word
  apply Int.emod_eq_emod_iff_emod_sub_eq_zero.mpr
  apply Int.dvd_iff_emod_eq_zero.mp
  change Congruent w (E.value (DyadicReview.power F i x)) (UndoubledCyclicBound.raw b gamma i)
  rw [twice_iterate phase]
  refine congr_trans (E.scale _ _) ?_
  cases b with
  | false =>
    have q := integer_observation rows E c i
    change Congruent w (W i*E.value (DyadicReview.power N i x)) (UndoubledCyclicBound.raw false gamma i)
    have raw : UndoubledCyclicBound.raw false gamma i=W i*gamma i := by
      unfold UndoubledCyclicBound.raw
      rw [←integer_sum]
      calc
        _ = CayleyHamilton.sum (fun j => if j=i then W i*gamma j else 0) (i+1) := by
          apply CayleyHamilton.sum_ext
          intro j _
          by_cases same : j=i <;> simp [UndoubledCyclicBound.term,UndoubledCyclicBound.weight,same]
        _ = _ := CayleyHamilton.sum_single _ (i+1) i (Nat.lt_succ_self i)
    rw [raw]
    exact congr_scale _ q
  | true =>
    change Congruent w (W i*E.value (DyadicReview.power (DyadicReview.advance N) i x))
      (UndoubledCyclicBound.raw true gamma i)
    have raw : UndoubledCyclicBound.raw true gamma i=W i*dot (i+1) (fun j => (binom i j:Int)) gamma := by
      unfold UndoubledCyclicBound.raw dot
      rw [←HasseCentre.sum_scale]
      exact HasseCentre.sum_congr_lt (i+1)
        (fun j _ => Int.mul_assoc (W i) (binom i j:Int) (gamma j))
    rw [raw,advance_binomial]
    apply congr_scale
    have eval := evaluate_combination E (i+1) (fun j => DyadicReview.power N j x) (fun j => (binom i j:Int))
    refine congr_trans eval ?_
    apply dot_congr
    intro j _
    exact integer_observation rows E c j

theorem shaped_undoubled_degree {w m : Nat} {F N : DyadicReview.Linear M}
    {g : Nat → M} {L : Matrix} (b : Bool) (phase : ∀ x, F x=(2:Int) • scalarAdvance b N x)
    (rows : IsCoordinateLift m 0 N g L) (upper : StrictUpperModTwo m L) (positive : 0<m)
    (E : Evaluation M w) (c : Vector) (d : Nat) :
    EffectiveDegree.BoundedPrimitive
      (EffectiveDegree.monomial (EffectiveDegree.scaled
        (fun i => E.value (DyadicReview.power F i (combination m g c)) % W w) d) d)
      d (UndoubledCyclicBound.firstForbidden m-1) := by
  have eq := funext (shaped_undoubled_coefficients b phase rows E c)
  rw [eq]
  exact UndoubledCyclicBound.undoubled_monomial_degree b positive
    (even_scalar_recurrence m L upper (fun r => E.value (g r)) c) d

#print axioms even_scalar_recurrence
#print axioms advance_binomial
#print axioms shaped_undoubled_coefficients
#print axioms shaped_undoubled_degree

end IntegerLift






/-! ## Transporting polynomials through cyclic generator coordinates -/

namespace IntegerLift

open HasseCentre (sum)
open Lean.Grind

variable {M : Type u} [IntModule M]

private theorem module_sum_add (a b : Nat → M) (m : Nat) :
    DyadicReview.sumM (fun i => a i+b i) m=DyadicReview.sumM a m+DyadicReview.sumM b m := by
  induction m with
  | zero => exact (AddCommMonoid.add_zero _).symm
  | succ m ih =>
    rw [DyadicReview.sumM,DyadicReview.sumM,DyadicReview.sumM,ih]
    grind

private theorem module_sum_scale (a : Int) (b : Nat → M) (n : Nat) :
    DyadicReview.sumM (fun i => a • b i) n=a • DyadicReview.sumM b n := by
  induction n with
  | zero => exact (IntModule.zsmul_zero a).symm
  | succ n ih =>
    rw [DyadicReview.sumM,DyadicReview.sumM,ih,IntModule.zsmul_add]

private theorem module_sum_zero (n : Nat) :
    DyadicReview.sumM (fun _ => (0:M)) n=0 := by
  induction n with
  | zero => rfl
  | succ n ih => rw [DyadicReview.sumM,ih,AddCommMonoid.add_zero]

private theorem combination_add (m : Nat) (g : Nat → M) (a b : Vector) :
    combination m g (fun r => a r+b r)=combination m g a+combination m g b := by
  unfold combination
  rw [←module_sum_add]
  exact DyadicReview.sumM_congr m (fun i _ => IntModule.add_zsmul _ _ _)

private theorem combination_sum (m : Nat) (g : Nat → M) (a : Nat → Vector) (n : Nat) :
    combination m g (fun r => sum (fun j => a j r) n)=
      DyadicReview.sumM (fun j => combination m g (a j)) n := by
  induction n with
  | zero =>
    unfold combination
    change DyadicReview.sumM (fun i => (0:Int) • g i) m=0
    have z := DyadicReview.sumM_congr m (fun i _ => IntModule.zero_zsmul (g i))
    exact z.trans (module_sum_zero m)
  | succ n ih =>
    change combination m g (fun r => sum (fun j => a j r) n + a n r)=_
    rw [combination_add,ih,DyadicReview.sumM]

private theorem zero_scale {m : Nat} {D : DyadicReview.Linear M} {g : Nat → M}
    {J : Matrix} (rows : IsCoordinateLift m 0 D g J) {r : Nat} (hr : r<m) :
    D (g r)=combination m g (J r) := by
  have h := rows r hr
  rw [show HasseCentre.W 0=1 by rfl,IntModule.one_zsmul] at h
  exact h

private theorem push_combination {m : Nat} {D : DyadicReview.Linear M} {g : Nat → M}
    {J : Matrix} (rows : IsCoordinateLift m 0 D g J) (a : Vector) :
    D (combination m g a)=combination m g (fun t => sum (fun j => a j*J j t) m) := by
  rw [combination_sum]
  unfold combination at *
  rw [DyadicReview.power_sum_map]
  apply DyadicReview.sumM_congr
  intro j hj
  rw [D.onScale,zero_scale rows hj]
  exact (combination_scale m g (J j) (a j)).symm

def rowPower (m : Nat) (J : Matrix) (r : Nat) : Nat → Vector
  | 0 => fun t => if t=r then 1 else 0
  | k+1 => fun t => sum (fun j => rowPower m J r k j*J j t) m

theorem row_power_action {m : Nat} {D : DyadicReview.Linear M} {g : Nat → M} {J : Matrix}
    (rows : IsCoordinateLift m 0 D g J) (r : Nat) (hr : r<m) (k : Nat) :
    DyadicReview.power D k (g r)=combination m g (rowPower m J r k) := by
  induction k with
  | zero => exact (combination_marker m r g hr).symm
  | succ k ih =>
    change D (DyadicReview.power D k (g r))=_
    rw [ih,push_combination rows]
    rfl

theorem row_power_upper {m : Nat} {J : Matrix} (upper : StrictUpperModTwo m J)
    (r t : Nat) (hr : r<m) (ht : t≤r) (k : Nat) (hk : 0<k) :
    (2:Int) ∣ rowPower m J r k t := by
  induction k generalizing t with
  | zero => omega
  | succ k ih =>
    cases k with
    | zero =>
      have eq : rowPower m J r 1 t=J r t := by
        change sum (fun j => (if j=r then (1:Int) else 0)*J j t) m=J r t
        rw [←integer_sum]
        calc
          _ = CayleyHamilton.sum (fun j => if j=r then J j t else 0) m := by
            apply CayleyHamilton.sum_ext
            intro j _
            by_cases same : j=r <;> simp [same]
          _ = _ := CayleyHamilton.sum_single _ m r hr
      rw [eq]
      exact upper r t hr ht
    | succ k =>
      apply HasseCentre.sum_dvd
      intro j hj
      by_cases lo : j≤r
      · exact Int.dvd_trans (ih j lo (Nat.zero_lt_succ k)) (Int.dvd_mul_right _ _)
      · exact Int.dvd_trans (upper j t hj (by omega)) (Int.dvd_mul_left _ _)

def polynomialRows (m : Nat) (J : Matrix) (n : Nat) (a : Vector) (e : Nat → Nat) : Matrix :=
  fun r t => sum (fun j => a j*rowPower m J r (e j) t) n

def polynomialOperator (D : DyadicReview.Linear M) (n : Nat) (a : Vector) (e : Nat → Nat) :
    DyadicReview.Linear M where
  apply x := DyadicReview.sumM (fun j => a j • DyadicReview.power D (e j) x) n
  onZero := by
    change DyadicReview.sumM (fun j => a j • DyadicReview.power D (e j) 0) n=0
    refine (DyadicReview.sumM_congr n (fun j _ => ?_)).trans (module_sum_zero n)
    rw [(DyadicReview.power D (e j)).onZero,IntModule.zsmul_zero]
  onAdd x y := by
    change DyadicReview.sumM (fun j => a j • DyadicReview.power D (e j) (x+y)) n=
      DyadicReview.sumM (fun j => a j • DyadicReview.power D (e j) x) n+
        DyadicReview.sumM (fun j => a j • DyadicReview.power D (e j) y) n
    rw [←module_sum_add]
    apply DyadicReview.sumM_congr
    intro j _
    rw [(DyadicReview.power D (e j)).onAdd,IntModule.zsmul_add]
  onScale q x := by
    change DyadicReview.sumM (fun j => a j • DyadicReview.power D (e j) (q • x)) n=
      q • DyadicReview.sumM (fun j => a j • DyadicReview.power D (e j) x) n
    rw [←module_sum_scale]
    apply DyadicReview.sumM_congr
    intro j _
    rw [(DyadicReview.power D (e j)).onScale,←IntModule.mul_zsmul,←IntModule.mul_zsmul,Int.mul_comm q]

theorem polynomial_coordinates {m : Nat} {D : DyadicReview.Linear M} {g : Nat → M}
    {J : Matrix} (rows : IsCoordinateLift m 0 D g J) (n : Nat) (a : Vector) (e : Nat → Nat) :
    IsCoordinateLift m 0 (polynomialOperator D n a e) g (polynomialRows m J n a e) := by
  intro r hr
  change DyadicReview.sumM (fun j => a j • DyadicReview.power D (e j) (g r)) n=
    (1:Int) • combination m g (fun t => sum (fun j => a j*rowPower m J r (e j) t) n)
  rw [IntModule.one_zsmul,combination_sum]
  apply DyadicReview.sumM_congr
  intro j _
  rw [row_power_action rows r hr]
  exact (combination_scale m g (rowPower m J r (e j)) (a j)).symm

/-- The only contribution below or on the diagonal is the scalar term. -/
theorem polynomial_upper {m : Nat} {J : Matrix} (upper : StrictUpperModTwo m J)
    (n : Nat) (a : Vector) (e : Nat → Nat)
    (r t : Nat) (hr : r<m) (ht : t≤r) :
    (2:Int) ∣ polynomialRows m J n a e r t-
      (if t=r then sum (fun j => if e j=0 then a j else 0) n else 0) := by
  let v := fun j => a j*rowPower m J r (e j) t
  let u := fun j => if t=r then (if e j=0 then a j else 0) else 0
  have eq : sum u n=(if t=r then sum (fun j => if e j=0 then a j else 0) n else 0) := by
    by_cases same : t=r
    · simp [u,same]
    · simp only [u,if_neg same,HasseCentre.sum_zero_fun]
  rw [←eq]
  change Congruent 1 (sum v n) (sum u n)
  have h : VectorCongruent 1 n v u := by
    intro j _
    by_cases ej : e j=0
    · change (2:Int) ∣ v j-u j
      by_cases same : t=r <;> simp [v,u,ej,rowPower,same]
    · change (2:Int) ∣ v j-u j
      have ui : u j=0 := by simp [u,ej]
      rw [ui,Int.sub_zero]
      exact Int.dvd_trans (row_power_upper upper r t hr ht (e j) (Nat.pos_of_ne_zero ej))
        (Int.dvd_mul_left _ _)
  have dot_sum (z : Vector) : dot n (fun _ => 1) z=sum z n :=
    HasseCentre.sum_congr_lt n (fun _ _ => Int.one_mul _)
  have hd := dot_congr (fun _ => 1) h
  rwa [dot_sum,dot_sum] at hd

#print axioms polynomial_coordinates
#print axioms polynomial_upper

end IntegerLift






/-! ## Selecting the undoubled shape from admission

For p=2^r≥m, all interior coefficients of (1+X)^p are even.
The top power is halved by the chosen cyclic relation D^m=2R(D).
Only the exponent-zero coefficient can survive on the diagonal of the
integer coordinates modulo 2; remove its low bit to obtain N.
-/
namespace IntegerLift

open HasseCentre (W sum binom)
open Lean.Grind

variable {M : Type u} [IntModule M]

private theorem dyadic_binom_even (r j : Nat) (pos : 0<j) (inside : j<2^r) :
    (2:Int) ∣ (binom (2^r) j:Int) := by
  cases UndoubledCyclicBound.kummer (Nat.le_of_lt inside) with
  | intro e he =>
    have a := EffectiveDegree.popcount_positive pos
    have b := EffectiveDegree.popcount_positive (show 0<2^r-j by omega)
    have digits : DegreeWeight.popcount (2^r)=1 :=
      (EffectiveDegree.popcount_one_iff _).mpr
        ⟨Nat.two_pow_pos _,by rw [Nat.log2_two_pow]⟩
    have order := he.2
    rw [digits] at order
    exact EffectiveDegree.div_weaken (show 1≤e by omega) he.1.1

private theorem split_module_sum (f : Nat → M) (p m : Nat) :
    DyadicReview.sumM f (p+m)=DyadicReview.sumM f p+DyadicReview.sumM (fun j => f (p+j)) m := by
  induction m with
  | zero => rw [Nat.add_zero,DyadicReview.sumM,AddCommMonoid.add_zero]
  | succ m ih =>
    rw [Nat.add_succ,DyadicReview.sumM,DyadicReview.sumM,ih]
    grind

private theorem split_integer_sum (f : Vector) (p m : Nat) :
    sum f (p+m)=sum f p+sum (fun j => f (p+j)) m := by
  induction m with
  | zero => simp [sum]
  | succ m ih =>
    rw [Nat.add_succ,sum,sum,ih,Int.add_assoc]

private theorem phase_sum_shift (D : DyadicReview.Linear M) (x : M) (p : Nat) (pos : 0<p) :
    DyadicReview.phaseDiff (DyadicReview.advance D) p x=
      DyadicReview.sumM (fun j => (binom p (j+1):Int) • DyadicReview.power D (j+1) x) (p-1)+
        DyadicReview.power D p x := by
  have front : DyadicReview.sumM (fun j => (binom p j:Int) • DyadicReview.power D j x) p=
      x+DyadicReview.sumM (fun j => (binom p (j+1):Int) • DyadicReview.power D (j+1) x) (p-1) := by
    calc
      _ = DyadicReview.sumM (fun j => (binom p j:Int) • DyadicReview.power D j x) (p-1+1) :=
        congrArg _ (Nat.sub_add_cancel (show 1≤p by omega)).symm
      _ = _ := by
        rw [DyadicReview.mSum_head,show binom p 0=1 by cases p <;> rfl]
        exact congrArg (fun y : M => y+_) (IntModule.one_zsmul _)
  have h := advance_binomial D x p
  unfold DyadicReview.newtonM at h
  rw [DyadicReview.sumM,HasseCentre.binom_diag,front] at h
  change DyadicReview.power (DyadicReview.advance D) p x=x+
    DyadicReview.sumM (fun j => (binom p (j+1):Int) • DyadicReview.power D (j+1) x) (p-1)+
      (1:Int) • DyadicReview.power D p x at h
  rw [IntModule.one_zsmul] at h
  change DyadicReview.power (DyadicReview.advance D) p x-x=_
  rw [h]
  grind

private theorem polynomial_commutes (D : DyadicReview.Linear M) (m : Nat) (a : Vector)
    (e : Nat → Nat) (k : Nat) (x : M) :
    polynomialOperator D m a e (DyadicReview.power D k x)=
      DyadicReview.power D k (polynomialOperator D m a e x) := by
  change DyadicReview.sumM (fun j => a j • DyadicReview.power D (e j) (DyadicReview.power D k x)) m=
      DyadicReview.power D k (DyadicReview.sumM (fun j => a j • DyadicReview.power D (e j) x) m)
  rw [DyadicReview.power_sum_map]
  apply DyadicReview.sumM_congr
  intro j _
  rw [(DyadicReview.power D k).onScale,←DyadicReview.power_add,←DyadicReview.power_add,Nat.add_comm k]

private theorem cyclic_top_power {D : DyadicReview.Linear M} {h : M} {m : Nat}
    (gen : DyadicReview.Generated D h m) {tail : Vector}
    (last : DyadicReview.power D m h=(2:Int) • polynomialOperator D m tail id h) (x : M) :
    DyadicReview.power D m x=(2:Int) • polynomialOperator D m tail id x := by
  cases gen x with
  | intro a eq =>
    rw [eq,DyadicReview.power_sum_map,DyadicReview.power_sum_map,←module_sum_scale]
    apply DyadicReview.sumM_congr
    intro j _
    rw [(DyadicReview.power D m).onScale,(polynomialOperator D m tail id).onScale]
    rw [←DyadicReview.power_add,Nat.add_comm m, DyadicReview.power_add,last,
      (DyadicReview.power D j).onScale,←polynomial_commutes]
    rw [←IntModule.mul_zsmul,←IntModule.mul_zsmul,Int.mul_comm 2]

private theorem top_shifted {D : DyadicReview.Linear M} {h : M} {m : Nat}
    (gen : DyadicReview.Generated D h m) {tail : Vector}
    (last : DyadicReview.power D m h=(2:Int) • polynomialOperator D m tail id h)
    (p : Nat) (hp : m≤p) (x : M) :
    DyadicReview.power D p x=(2:Int) •
      DyadicReview.sumM (fun j => tail j • DyadicReview.power D (p-m+j) x) m := by
  have eq := Nat.sub_add_cancel hp
  calc
    DyadicReview.power D p x=DyadicReview.power D (p-m) (DyadicReview.power D m x) := by
      rw [←DyadicReview.power_add,eq]
    _ = (2:Int) • DyadicReview.power D (p-m) (polynomialOperator D m tail id x) := by
      rw [cyclic_top_power gen last,(DyadicReview.power D (p-m)).onScale]
    _ = _ := by
      change (2:Int) • DyadicReview.power D (p-m)
        (DyadicReview.sumM (fun j => tail j • DyadicReview.power D j x) m)=_
      rw [DyadicReview.power_sum_map]
      congr 1
      apply DyadicReview.sumM_congr
      intro j _
      rw [(DyadicReview.power D (p-m)).onScale,←DyadicReview.power_add]

private def residueBit (p m : Nat) (tail : Vector) : Bool :=
  decide (p=m ∧ tail 0 % 2=1)

private def bitInt (b : Bool) : Int := if b then 1 else 0

private def selectorWeight (p : Nat) (tail : Vector) (b : Bool) (j : Nat) : Int :=
  if j<p then (if j=0 then -bitInt b else (binom p j:Int)/2) else tail (j-p)

private def selectorPower (p m j : Nat) : Nat := if j<p then j else p-m+(j-p)

private theorem marked_sum (f : Vector) (m : Nat) (pos : 0<m) :
    sum (fun j => if j=0 then f j else 0) m=f 0 := by
  rw [←integer_sum]
  exact CayleyHamilton.sum_single _ _ _ pos

private theorem selector_constant (p m : Nat) (tail : Vector) (positive : 0<m) (le : m≤p) :
    (2:Int) ∣ sum (fun j =>
       if selectorPower p m j=0 then selectorWeight p tail (residueBit p m tail) j else 0) (p+m) := by
  rw [split_integer_sum]
  have front : sum (fun j => if selectorPower p m j=0 then
      selectorWeight p tail (residueBit p m tail) j else 0) p= -bitInt (residueBit p m tail) := by
    calc
      _ = sum (fun j => if j=0 then -bitInt (residueBit p m tail) else 0) p := by
        apply HasseCentre.sum_congr_lt
        intro j hj
        rw [selectorPower,selectorWeight,if_pos hj,if_pos hj]
        split <;> rfl
      _ = _ := marked_sum _ p (by omega)
  have back : sum (fun j => if selectorPower p m (p+j)=0 then
      selectorWeight p tail (residueBit p m tail) (p+j) else 0) m=
      (if p=m then tail 0 else 0) := by
    have exponent (j : Nat) : selectorPower p m (p+j)=p-m+j := by
      rw [selectorPower,if_neg (show ¬ p+j<p by omega),show p+j-p=j by omega]
    have weight (j : Nat) : selectorWeight p tail (residueBit p m tail) (p+j)=tail j := by
      rw [selectorWeight,if_neg (show ¬ p+j<p by omega),show p+j-p=j by omega]
    by_cases eq : p=m
    · rw [if_pos eq]
      calc
        _ = sum (fun j => if j=0 then tail j else 0) m := by
          apply HasseCentre.sum_congr_lt
          intro j _
          rw [exponent,weight,show p-m=0 by omega,Nat.zero_add]
        _ = _ := marked_sum tail m positive
    · rw [if_neg eq]
      calc
        _ = sum (fun _ => 0) m := by
          apply HasseCentre.sum_congr_lt
          intro j _
          rw [exponent,if_neg (show p-m+j≠0 by omega)]
        _ = _ := HasseCentre.sum_zero_fun m
  rw [front,back]
  by_cases eq : p=m
  · rw [if_pos eq]
    by_cases odd : tail 0 % 2=1
    · have b : residueBit p m tail=true := by simp [residueBit,eq,odd]
      rw [b]
      change (2:Int) ∣ -1+tail 0
      exact ⟨tail 0/2,by omega⟩
    · have b : residueBit p m tail=false := by simp [residueBit,odd]
      rw [b]
      change (2:Int) ∣ -0+tail 0
      exact ⟨tail 0/2,by omega⟩
  · have b : residueBit p m tail=false := by simp [residueBit,eq]
    rw [if_neg eq,b]
    decide

private theorem selector_action {D : DyadicReview.Linear M} {h : M} {m : Nat}
    (gen : DyadicReview.Generated D h m) {tail : Vector}
    (last : DyadicReview.power D m h=(2:Int) • polynomialOperator D m tail id h)
    (r : Nat) (hp : m≤2^r) (x : M) :
    let p := 2^r
    let b := residueBit p m tail
    DyadicReview.phaseDiff (DyadicReview.advance D) p x=(2:Int) •
      scalarAdvance b (polynomialOperator D (p+m) (selectorWeight p tail b) (selectorPower p m)) x := by
  let p := 2^r
  have pos : 0<p := Nat.two_pow_pos _
  let b := residueBit p m tail
  let f := fun j => selectorWeight p tail b j • DyadicReview.power D (selectorPower p m j) x
  let rest := DyadicReview.sumM (fun j => (binom p (j+1):Int) • DyadicReview.power D (j+1) x) (p-1)
  have front : (2:Int) • DyadicReview.sumM f p=(-(2*bitInt b)) • x+rest := by
    calc
      _ = (2:Int) • DyadicReview.sumM f (p-1+1) :=
        congrArg (fun n => (2:Int) • DyadicReview.sumM f n) (Nat.sub_add_cancel (show 1≤p by omega)).symm
      _ = _ := by
        rw [DyadicReview.mSum_head,IntModule.zsmul_add,←module_sum_scale]
        have left : (2:Int) • f 0=(-(2*bitInt b)) • x := by
          change (2:Int) • (selectorWeight p tail b 0 • DyadicReview.power D (selectorPower p m 0) x)=_
          rw [selectorWeight,selectorPower,if_pos pos,if_pos pos,if_pos rfl,←IntModule.mul_zsmul,Int.mul_neg]
          rfl
        rw [left]
        congr 1
        apply DyadicReview.sumM_congr
        intro j hj
        have lt : j+1<p := by omega
        change (2:Int) • (selectorWeight p tail b (j+1) • DyadicReview.power D (selectorPower p m (j+1)) x)=_
        rw [selectorWeight,selectorPower,if_pos lt,if_pos lt,if_neg (Nat.succ_ne_zero j),←IntModule.mul_zsmul,
          Int.mul_ediv_cancel' (dyadic_binom_even r (j+1) (by omega) lt)]
  have back : (2:Int) • DyadicReview.sumM (fun j => f (p+j)) m=DyadicReview.power D p x := by
    rw [top_shifted gen last p hp]
    congr 1
    apply DyadicReview.sumM_congr
    intro j _
    simp [f,selectorWeight,selectorPower,show ¬ p+j<p by omega]
  have both : (2:Int) • DyadicReview.sumM f (p+m)=(-(2*bitInt b)) • x+(rest+DyadicReview.power D p x) := by
    rw [split_module_sum,IntModule.zsmul_add,front,back,AddCommMonoid.add_assoc]
  have start := phase_sum_shift D x p pos
  cases hb : b with
  | false =>
    change DyadicReview.phaseDiff (DyadicReview.advance D) p x=
      (2:Int) • scalarAdvance b (polynomialOperator D (p+m)
        (selectorWeight p tail b) (selectorPower p m)) x
    have eq : (2:Int) • scalarAdvance b (polynomialOperator D (p+m)
        (selectorWeight p tail b) (selectorPower p m)) x=(2:Int) • DyadicReview.sumM f (p+m) := by
      rw [hb]
      simp only [scalarAdvance,Bool.false_eq_true,if_false]
      change (2:Int) • DyadicReview.sumM (fun j => selectorWeight p tail false j •
        DyadicReview.power D (selectorPower p m j) x) (p+m)=(2:Int) • DyadicReview.sumM f (p+m)
      simp only [f,hb]
    rw [eq,both,start,hb]
    change rest+DyadicReview.power D p x=(0:Int) • x+(rest+DyadicReview.power D p x)
    rw [IntModule.zero_zsmul,AddCommMonoid.zero_add]
  | true =>
    change DyadicReview.phaseDiff (DyadicReview.advance D) p x=
      (2:Int) • scalarAdvance b (polynomialOperator D (p+m)
        (selectorWeight p tail b) (selectorPower p m)) x
    have eq : (2:Int) • scalarAdvance b (polynomialOperator D (p+m)
        (selectorWeight p tail b) (selectorPower p m)) x=(2:Int) • (x+DyadicReview.sumM f (p+m)) := by
      rw [hb]
      change (2:Int) • (x+DyadicReview.sumM (fun j => selectorWeight p tail true j •
        DyadicReview.power D (selectorPower p m j) x) (p+m))=(2:Int) • (x+DyadicReview.sumM f (p+m))
      simp only [f,hb]
    rw [eq,IntModule.zsmul_add,both,start,hb]
    change rest+DyadicReview.power D p x=(2:Int) • x+((-2:Int) • x+(rest+DyadicReview.power D p x))
    rw [←AddCommMonoid.add_assoc,←IntModule.add_zsmul]
    change _=(0:Int) • x+_
    rw [IntModule.zero_zsmul,AddCommMonoid.zero_add]

/-- Synthesize the actual undoubled phase and integer coordinates from
    cyclic admission. An integral basis of W or an inverse is never used. -/
theorem admitted_undoubled_shape {D : DyadicReview.Linear M} {h : M} {m w : Nat}
    (word : DyadicReview.WordTorsion M w) (gen : DyadicReview.Generated D h m)
    (test : DyadicReview.power D (m*w) h=0) (positive : 0<m) :
    let p := 2^DyadicReview.strideExponent m
    let F := DyadicReview.phaseDiff (DyadicReview.advance D) p
    ∃ (b : Bool) (N : DyadicReview.Linear M) (L : Matrix),
      (∀ x, F x=(2:Int) • scalarAdvance b N x) ∧
      IsCoordinateLift m 0 N (fun j => DyadicReview.power D j h) L ∧ StrictUpperModTwo m L := by
  let p := 2^DyadicReview.strideExponent m
  have hp : m≤p := DyadicReview.dyadic_stride_enough m
  cases admitted_companion word gen test with
  | intro tail cert =>
    have last := zero_scale cert.1 (show m-1<m by omega)
    change DyadicReview.power D (m-1+1) h=
      combination m (fun j => DyadicReview.power D j h) (companion m tail (m-1)) at last
    rw [Nat.sub_add_cancel (show 1≤m by omega)] at last
    have row : companion m tail (m-1)=scale 2 tail := by
      funext j
      exact if_neg (by omega)
    rw [row,combination_scale] at last
    let b := residueBit p m tail
    let a := selectorWeight p tail b
    let e := selectorPower p m
    let N := polynomialOperator D (p+m) a e
    let L := polynomialRows m (companion m tail) (p+m) a e
    refine ⟨b,N,L,selector_action gen last (DyadicReview.strideExponent m) hp,
      polynomial_coordinates cert.1 (p+m) a e,?_⟩
    intro i j hi hj
    have lower := polynomial_upper cert.2 (p+m) a e i j hi hj
    have diag := selector_constant p m tail positive hp
    let s := sum (fun j => if e j=0 then a j else 0) (p+m)
    change (2:Int) ∣ L i j-(if j=i then s else 0) at lower
    have z : (2:Int) ∣ (if j=i then s else 0) := by
      by_cases eq : j=i
      · rw [if_pos eq]
        exact diag
      · rw [if_neg eq]
        exact Int.dvd_zero _
    have total := Int.dvd_add lower z
    simpa only [Int.sub_add_cancel] using total

theorem admitted_undoubled_degree {D : DyadicReview.Linear M} {h : M} {m w : Nat}
    (word : DyadicReview.WordTorsion M w) (gen : DyadicReview.Generated D h m)
    (test : DyadicReview.power D (m*w) h=0) (positive : 0<m)
    (E : Evaluation M w) (x : M) (d : Nat) :
    let p := 2^DyadicReview.strideExponent m
    let F := DyadicReview.phaseDiff (DyadicReview.advance D) p
    let coeff := fun i => E.value (DyadicReview.power F i x) % W w
    EffectiveDegree.BoundedPrimitive
      (EffectiveDegree.monomial (EffectiveDegree.scaled coeff d) d) d
      (UndoubledCyclicBound.firstForbidden m-1) := by
  cases admitted_undoubled_shape word gen test positive with
  | intro b hb =>
    cases hb with
    | intro N hN =>
      cases hN with
      | intro L conditions =>
        cases gen x with
        | intro c eq =>
          dsimp only
          rw [eq]
          exact shaped_undoubled_degree b conditions.1 conditions.2.1 conditions.2.2 positive E c d

example :
    let tail : Vector := fun j => if j=0 then 3 else 0
    let b := residueBit 2 2 tail
    let L := polynomialRows 2 (companion 2 tail) 4 (selectorWeight 2 tail b) (selectorPower 2 2)
    b=true ∧ L 0 0=2 ∧ L 0 1=1 ∧ L 1 0=6 ∧ L 1 1=2 := by decide

example :
    let tail : Vector := fun j => if j=0 then 3 else 0
    let b := residueBit 4 3 tail
    let L := polynomialRows 3 (companion 3 tail) 7 (selectorWeight 4 tail b) (selectorPower 4 3)
    b=false ∧ L 0 0=12 ∧ L 0 1=5 ∧ L 0 2=3 ∧ L 2 0=30 ∧ L 2 1=18 := by decide

#print axioms admitted_undoubled_shape
#print axioms admitted_undoubled_degree

end IntegerLift

/- An exact sequential interpreter of an observation stream. No skipping
   and no finite-difference premise. Only a verified monic recurrence. -/
namespace SodsObservationWindow
universe u

structure Window (V : Type u) (r : Nat) where
  data : Vector V (r+1)
  head : Fin (r+1)

namespace Window

def cell (b : Window V r) (i : Nat) : Nat :=
  (b.head.val + i) % (r+1)

theorem cell_lt (b : Window V r) (i : Nat) : b.cell i < r+1 :=
  Nat.mod_lt _ (by omega)

def read (b : Window V r) (i : Nat) : V := b.data[b.cell i]'(b.cell_lt i)

def seed (r : Nat) (obs : Nat → V) : Window V r :=
  ⟨Vector.ofFn (fun i => obs i.val), ⟨0, by omega⟩⟩

def enqueue (b : Window V r) (v : V) : Window V r :=
  ⟨b.data.set b.head.val v b.head.isLt, ⟨b.cell 1, b.cell_lt 1⟩⟩

theorem read_seed (r : Nat) (obs : Nat → V) {i : Nat} (hi : i < r+1) :
    (seed r obs).read i = obs i := by
  have ind : (seed r obs).cell i = i := by
    simp [cell, seed, Nat.mod_eq_of_lt hi]
  unfold read
  simp only [seed, Vector.getElem_ofFn]
  exact congrArg obs ind

private theorem enqueue_index (b : Window V r) (v : V) (i : Nat) :
    (enqueue b v).cell i = b.cell (i+1) := by
  unfold enqueue cell
  simp only [Nat.mod_add_mod]
  congr 1
  omega

private theorem cell_last (b : Window V r) : b.cell (r+1) = b.head.val := by
  unfold cell
  rw [Nat.add_mod, Nat.mod_self, Nat.add_zero, Nat.mod_mod, Nat.mod_eq_of_lt b.head.isLt]

private theorem cell_ne_head (b : Window V r) {i : Nat} (h0 : 0 < i) (hi : i < r+1) :
    b.cell i ≠ b.head.val := by
  have hhead := b.head.isLt
  unfold cell
  by_cases small : b.head.val + i < r+1
  · rw [Nat.mod_eq_of_lt small]
    omega
  · rw [Nat.mod_eq_sub_mod (by omega : r+1 ≤ b.head.val + i)]
    rw [Nat.mod_eq_of_lt (by omega : b.head.val + i - (r+1) < r+1)]
    omega

theorem read_enqueue (b : Window V r) (v : V) (i : Nat) (hi : i < r+1) :
    (enqueue b v).read i = if i = r then v else b.read (i+1) := by
  let j := (enqueue b v).cell i
  have jj : j < r+1 := (enqueue b v).cell_lt i
  have ien : j = b.cell (i+1) := enqueue_index b v i
  change (b.data.set b.head.val v b.head.isLt)[j]'jj = _
  by_cases islast : i = r
  · have idx : j = b.head.val := by rw [ien, islast, cell_last]
    rw [Vector.getElem_set, if_pos idx.symm, if_pos islast]
  · have idx : j ≠ b.head.val :=
      ien ▸ cell_ne_head b (by omega : 0 < i+1) (by omega : i+1 < r+1)
    rw [Vector.getElem_set_ne b.head.isLt jj (Ne.symm idx), if_neg islast]
    change b.data.get ⟨j, jj⟩ = b.data.get ⟨b.cell (i+1), b.cell_lt (i+1)⟩
    exact congrArg b.data.get (Fin.ext ien)

def Matches (b : Window V r) (obs : Nat → V) (k : Nat) : Prop :=
  ∀ i, i < r+1 → b.read i = obs (k+i)

end Window
open Window

def sum [Zero V] [Add V] (f : Nat → V) : Nat → V
  | 0 => 0
  | n+1 => sum f n + f n

theorem sum_congr [Zero V] [Add V] {f g : Nat → V} (n : Nat)
    (same : ∀ i, i < n → f i = g i) : sum f n = sum g n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [sum]
    rw [ih (fun i hi => same i (by omega)), same n (by omega)]

def advance [Zero V] [Add V] [HMul C V V] (c : Nat → C) (b : Window V r) : Window V r :=
  b.enqueue (sum (fun i => c i * b.read i) (r+1))

theorem advance_matches [Zero V] [Add V] [HMul C V V]
    {c : Nat → C} {b : Window V r} {obs : Nat → V} {k : Nat}
    (recurrence : ∀ j, obs (j+(r+1)) = sum (fun i => c i * obs (j+i)) (r+1))
    (ok : b.Matches obs k) : (advance c b).Matches obs (k+1) := by
  intro i hi
  have v : sum (fun i => c i * b.read i) (r+1) = obs (k+(r+1)) := by
    rw [recurrence k]
    apply sum_congr
    intro i hi'
    rw [ok i hi']
  rw [advance, read_enqueue _ _ i hi, v]
  by_cases last : i = r
  · rw [if_pos last]
    congr 1
    omega
  · rw [if_neg last, ok (i+1) (by omega)]
    congr 1
    omega

def iterate [Zero V] [Add V] [HMul C V V] (c : Nat → C) (b : Window V r) : Nat → Window V r
  | 0 => b
  | k+1 => advance c (iterate c b k)

theorem all_paid_cut_states [Zero V] [Add V] [HMul C V V]
    {c : Nat → C} {obs : Nat → V} (r : Nat)
    (recurrence : ∀ j, obs (j+(r+1)) = sum (fun i => c i * obs (j+i)) (r+1))
    (k : Nat) : (iterate c (seed r obs) k).Matches obs k := by
  induction k with
  | zero => intro i hi; simpa only [iterate, Nat.zero_add] using read_seed r obs hi
  | succ k ih => exact advance_matches recurrence ih

def firstWindow [Zero V] [Add V] [HMul C V V] (c : Nat → C) (hit : V → Bool) :
    Nat → Window V r → Option Nat
  | 0, _ => none
  | paid+1, b =>
    if hit (b.read 0) then some 0
    else (firstWindow c hit paid (advance c b)).map Nat.succ

def firstSpec (obs : Nat → V) (hit : V → Bool) : Nat → Nat → Option Nat
  | 0, _ => none
  | paid+1, k =>
    if hit (obs k) then some 0
    else (firstSpec obs hit paid (k+1)).map Nat.succ

/-- Earliest event agrees at every budget and any valid restart window.
    No projections of a nonobserved whole machine state are claimed. -/
theorem exact_first_event [Zero V] [Add V] [HMul C V V]
    {c : Nat → C} {obs : Nat → V} (b : Window V r) (k : Nat)
    (recurrence : ∀ j, obs (j+(r+1)) = sum (fun i => c i * obs (j+i)) (r+1))
    (matchAt : b.Matches obs k) (hit : V → Bool) (paid : Nat) :
    firstWindow c hit paid b = firstSpec obs hit paid k := by
  induction paid generalizing b k with
  | zero => rfl
  | succ paid ih =>
    have head := matchAt 0 (by omega)
    rw [Nat.add_zero] at head
    simp only [firstWindow, firstSpec, head]
    rw [ih _ _ (advance_matches recurrence matchAt)]

/-- If two observation sequences satisfy the same recurrence, the
    initial window is exactly their trace-equivalence key. -/
theorem windows_separate [Zero V] [Add V] [HMul C V V]
    {c : Nat → C} {obs other : Nat → V} (r : Nat)
    (recurrence : ∀ j, obs (j+(r+1)) = sum (fun i => c i * obs (j+i)) (r+1))
    (recurrence' : ∀ j, other (j+(r+1)) = sum (fun i => c i * other (j+i)) (r+1)) :
    (∀ i, i < r+1 → obs i = other i) ↔ (∀ k, obs k = other k) := by
  refine ⟨?_, fun all i _ => all i⟩
  intro initial
  have eq : seed r obs = seed r other := by
    unfold seed
    congr 1
    apply Vector.ext
    intro i hi
    simp only [Vector.getElem_ofFn]
    exact initial i hi
  intro k
  have e := all_paid_cut_states r recurrence k 0 (by omega)
  have e' := all_paid_cut_states r recurrence' k 0 (by omega)
  rw [eq] at e
  rw [Nat.add_zero] at e e'
  exact e.symm.trans e'

#print axioms SodsObservationWindow.all_paid_cut_states
#print axioms SodsObservationWindow.exact_first_event
#print axioms SodsObservationWindow.windows_separate

end SodsObservationWindow


namespace SodsComplement
open Lean.Grind
open DyadicReview
universe u v z

/-- A representation for testing a row on a set of generated states.
    No freeness or pointwise parity test is assumed. -/
structure RowEvaluation (M : Type u) (S : Type v) (V : Type z)
    [IntModule M] [IntModule S] [IntModule V] where
  eval : M → S → V
  zeroRow : ∀ s, eval 0 s = 0
  zeroInput : ∀ row, eval row 0 = 0
  addInput : ∀ row s t, eval row (s+t) = eval row s + eval row t
  scaleInput : ∀ row (c : Int) s, eval row (c • s) = c • eval row s
  faithful : ∀ row, (∀ s, eval row s = 0) → row = 0

def Covers [IntModule S] (g : Nat → S) (r : Nat) : Prop :=
  ∀ s, ∃ c : Nat → Int, s = sumM (fun i => c i • g i) r

theorem zero_on_generators_iff [IntModule M] [IntModule S] [IntModule V]
    (e : RowEvaluation M S V) {g : Nat → S} {r : Nat} (cover : Covers g r) (row : M) :
    (∀ j, j < r → e.eval row (g j) = 0) ↔ row = 0 := by
  constructor
  · intro zeros
    apply e.faithful
    intro s
    obtain ⟨c, hc⟩ := cover s
    rw [hc]
    suffices step : ∀ k, k ≤ r → e.eval row (sumM (fun i => c i • g i) k) = 0 from step r (Nat.le_refl _)
    intro k hk
    induction k with
    | zero => exact e.zeroInput row
    | succ k ih =>
      rw [sumM, e.addInput, e.scaleInput, ih (by omega), zeros k (by omega),
        IntModule.zsmul_zero, AddCommMonoid.add_zero]
  · intro zero j _
    rw [zero]
    exact e.zeroRow (g j)

def earliestNonzero [Zero V] [DecidableEq V] (v : Nat → V) : Nat → Option Nat
  | 0 => none
  | n+1 =>
    match earliestNonzero v n with
    | some j => some j
    | none => if v n = 0 then none else some n

theorem none_iff_all_zero [Zero V] [DecidableEq V] (v : Nat → V) (r : Nat) :
    earliestNonzero v r = none ↔ ∀ j, j < r → v j = 0 := by
  induction r with
  | zero => simp [earliestNonzero]
  | succ r ih =>
    cases found : earliestNonzero v r with
    | none =>
      have earlier := ih.mp found
      simp only [earliestNonzero, found]
      split
      · next eq =>
        refine ⟨fun _ j inside => ?_, fun _ => rfl⟩
        by_cases atEnd : j = r
        · rwa [atEnd]
        · exact earlier j (by omega)
      · next nonzero =>
        constructor
        · intro bad; contradiction
        · intro all; exact (nonzero (all r (by omega))).elim
    | some i =>
      simp only [earliestNonzero, found]
      constructor
      · intro bad; contradiction
      · intro all
        have bad := ih.mpr (fun j hj => all j (by omega))
        rw [found] at bad
        contradiction

theorem returned_is_counterexample [Zero V] [DecidableEq V] (v : Nat → V) (r j : Nat)
    (returned : earliestNonzero v r = some j) :
    j < r ∧ v j ≠ 0 ∧ ∀ i, i < j → v i = 0 := by
  induction r with
  | zero => simp [earliestNonzero] at returned
  | succ r ih =>
    cases found : earliestNonzero v r with
    | some i =>
      have same : i = j := Option.some.inj (by simpa only [earliestNonzero, found] using returned)
      subst i
      obtain ⟨inside, bad, prior⟩ := ih found
      exact ⟨by omega, bad, prior⟩
    | none =>
      have quiet := (none_iff_all_zero v r).mp found
      simp only [earliestNonzero, found] at returned
      split at returned
      · contradiction
      · next bad =>
        have same := Option.some.inj returned
        subst j
        exact ⟨by omega, bad, quiet⟩

def rejectAt [IntModule M] [IntModule S] [IntModule V] [DecidableEq V]
    (e : RowEvaluation M S V) (g : Nat → S) (r : Nat) (D : Linear M) (h : M)
    (n w : Nat) : Option Nat :=
  let row := power D (n*w) h
  earliestNonzero (fun j => e.eval row (g j)) r

/-- There is no third algebraic result on a certified affine input.
    Failure to extract such a model is not represented by this test. -/
theorem rejects_exactly_complement [IntModule M] [IntModule S] [IntModule V] [DecidableEq V]
    (e : RowEvaluation M S V) {g : Nat → S} {r : Nat} (cover : Covers g r)
    {D : Linear M} {h : M} {n w : Nat} (word : WordTorsion M w) (gen : Generated D h n) :
    (rejectAt e g r D h n w = none) ↔ ∃ d, power D d h = 0 := by
  unfold rejectAt
  exact (none_iff_all_zero _ _).trans ((zero_on_generators_iff e cover _).trans
    (membership_test word gen).symm)

theorem rejection_produces_witness [IntModule M] [IntModule S] [IntModule V] [DecidableEq V]
    (e : RowEvaluation M S V) {g : Nat → S} {r : Nat} (cover : Covers g r)
    {D : Linear M} {h : M} {n w : Nat} (word : WordTorsion M w) (gen : Generated D h n)
    {j : Nat} (found : rejectAt e g r D h n w = some j) :
    j < r ∧ e.eval (power D (n*w) h) (g j) ≠ 0 ∧ ¬ (∃ d, power D d h = 0) := by
  obtain ⟨inside, nonzero, _⟩ := returned_is_counterexample _ _ _ found
  exact ⟨inside, nonzero, fun closed => by
    have dead := (rejects_exactly_complement e cover word gen).mpr closed
    rw [found] at dead
    contradiction⟩

#print axioms SodsComplement.rejects_exactly_complement
#print axioms SodsComplement.rejection_produces_witness

end SodsComplement



namespace CayleyHamilton
open Lean.Grind
universe v
variable {R : Type v} [CommRing R]

def windowCoefficients (n : Nat) (A : Matrix R) (j : Nat) : R :=
  -(characteristic n A).coeff j

def windowObservation (n : Nat) (A : Matrix R) (h v : Vector R) (k : Nat) : R :=
  sum (fun j => h j * orbit n A v k j) n

private theorem sum_to_window (f : Nat → R) (n : Nat) :
    SodsObservationWindow.sum f n = sum f n := by
  induction n with
  | zero => rfl
  | succ n ih => simp only [SodsObservationWindow.sum, sum, ih]

theorem characteristic_window_recurrence (n : Nat) (A : Matrix R) (h v : Vector R) (k : Nat) :
    windowObservation n A h v (k+n) =
      SodsObservationWindow.sum (fun j => windowCoefficients n A j *
        windowObservation n A h v (k+j)) n := by
  rw [sum_to_window]
  unfold windowObservation
  let c := windowCoefficients n A
  calc
    _ = sum (fun j => sum (fun l => c l * (h j * orbit n A v (k+l) j)) n) n := by
      apply sum_ext
      intro j hj
      rw [characteristic_recurrence n A v k j hj, ← sum_mul_left]
      apply sum_ext
      intro l _
      change h j * (c l * orbit n A v (k+l) j) = c l * (h j * orbit n A v (k+l) j)
      grind
    _ = sum (fun l => sum (fun j => c l * (h j * orbit n A v (k+l) j)) n) n :=
      sum_swap_order _ n n
    _ = _ := by
      apply sum_ext
      intro l _
      exact sum_mul_left _ _ _

theorem characteristic_window_keeps_every_observation (r : Nat) (A : Matrix R) (h v : Vector R)
    (hit : R → Bool) (paid : Nat) :
    let n := r+1
    let obs := windowObservation n A h v
    SodsObservationWindow.firstWindow (windowCoefficients n A) hit paid
        (SodsObservationWindow.Window.seed r obs) =
      SodsObservationWindow.firstSpec obs hit paid 0 :=
  SodsObservationWindow.exact_first_event _ 0
    (characteristic_window_recurrence (r+1) A h v)
    (SodsObservationWindow.all_paid_cut_states r (characteristic_window_recurrence (r+1) A h v) 0)
    hit paid

#print axioms CayleyHamilton.characteristic_window_keeps_every_observation
end CayleyHamilton

namespace SodsComplementExample

def advance (s : BitVec 1 × BitVec 1) : BitVec 1 × BitVec 1 :=
  (s.2, s.1+s.2)
def difference (s : BitVec 1 × BitVec 1) : BitVec 1 × BitVec 1 :=
  let t := advance s
  (t.1-s.1, t.2-s.2)
def fib : Nat → BitVec 1 × BitVec 1
  | 0 => (1,1)
  | n+1 => advance (fib n)

-- Affine state dimension 2 and width 1. The witness fails the n*w
-- membership test, but the same exact interpretation works at every cut.
example :
    ((difference (difference (0,1))).1 ≠ 0) ∧
    SodsObservationWindow.firstWindow (fun _ => (1 : BitVec 1))
      (fun v => v == 0) 3 (SodsObservationWindow.Window.seed 1 (fun j => (fib j).1)) = some 2 := by
  decide

end SodsComplementExample



/- The semantic contract shared by a baseline interpreter and any verified
projection. Effect replies, authority, pending acknowledgements etc.
are part of the reference state if they matter to the transition. -/
namespace SodsPaidPrefix
universe u v w z

inductive Tick (S : Type u) (E : Type v) (Stop : Type w) where
  | next (state : S) (retired : Bool) (effects : List E)
  | stopped (state : S) (why : Stop) (charged retired : Bool) (effects : List E)

def Tick.map (f : S → P) : Tick S E W → Tick P E W
  | .next s r e => .next (f s) r e
  | .stopped s w c r e => .stopped (f s) w c r e

structure Cut (S : Type u) (E : Type v) (W : Type w) where
  state : S
  stop : Option W
  paid : Nat
  retired : Nat
  effects : List E

def Cut.map (f : S → P) (cut : Cut S E W) : Cut P E W :=
  ⟨f cut.state, cut.stop, cut.paid, cut.retired, cut.effects⟩

def Cut.empty (s : S) : Cut S E W := ⟨s, none, 0, 0, []⟩

def Cut.before (trace : List E) (paid retired : Nat) (afterCut : Cut S E W) : Cut S E W :=
  ⟨afterCut.state, afterCut.stop, paid + afterCut.paid,
    retired + afterCut.retired, trace ++ afterCut.effects⟩

def run (step : S → Tick S E W) : Nat → S → Cut S E W
  | 0, s => .empty s
  | fuel+1, s =>
    match step s with
    | .next t retired trace => (run step fuel t).before trace 1 retired.toNat
    | .stopped t why charged retired trace =>
      ⟨t, some why, charged.toNat, retired.toNat, trace⟩

theorem empty_budget (step : S → Tick S E W) (s : S) :
    run step 0 s = ⟨s, none, 0, 0, []⟩ := rfl

/-- An exact computation on a projection needs exactly a well-defined
single transfer on its fibers. If it fails, two equal projections have
different returned effects, stop/charge, retirement or projected state. -/
def Stable (step : S → Tick S E W) (project : S → P) : Prop :=
  ∀ s t, project s = project t → (step s).map project = (step t).map project

theorem backward_fiber_condition (step : S → Tick S E W) (project : S → P)
    (represent : P → S) (onFiber : ∀ p, project (represent p) = p) :
    Stable step project ↔
      ∃ interp : P → Tick P E W, ∀ s, interp (project s) = (step s).map project := by
  constructor
  · intro stable
    exact ⟨fun p => (step (represent p)).map project,
      fun s => stable (represent (project s)) s (onFiber (project s))⟩
  · intro existsInterp s t same
    obtain ⟨interp,law⟩ := existsInterp
    rw [← law s, ← law t, same]

theorem rejected_projection_has_pair (step : S → Tick S E W) (project : S → P) :
    ¬ Stable step project ↔ ∃ s t, project s = project t ∧
      (step s).map project ≠ (step t).map project := by
  classical
  unfold Stable
  constructor
  · intro rejected
    by_cases pair : ∃ s t, project s = project t ∧ (step s).map project ≠ (step t).map project
    · exact pair
    · apply False.elim
      apply rejected
      intro s t same
      by_cases eq : (step s).map project = (step t).map project
      · exact eq
      · exact (pair ⟨s,t,same,eq⟩).elim
  · intro pair stable
    obtain ⟨s,t,same,ne⟩ := pair
    exact ne (stable s t same)

theorem all_cuts_refine {step : S → Tick S E W} {project : S → P}
    {interp : P → Tick P E W}
    (law : ∀ s, interp (project s) = (step s).map project) (paid : Nat) (s : S) :
    run interp paid (project s) = (run step paid s).map project := by
  induction paid generalizing s with
  | zero => rfl
  | succ paid ih =>
    simp only [run, law s]
    cases step s with
    | next t retired trace =>
      simp only [Tick.map, ih]
      rfl
    | stopped t why charged retired trace => rfl

/-- Composition does not evaluate the second segment if the first one
encountered an FFI yield, a fault, or any other named stop. -/
def continuation (step : S → Tick S E W) (b : Nat) (a : Cut S E W) : Cut S E W :=
  match a.stop with
  | some _ => a
  | none => (run step b a.state).before a.effects a.paid a.retired

theorem restart_at_paid_cut (step : S → Tick S E W) (a b : Nat) (s : S) :
    run step (a+b) s = continuation step b (run step a s) := by
  induction a generalizing s with
  | zero => simp [run, continuation, Cut.empty, Cut.before, Nat.zero_add]
  | succ a ih =>
    rw [Nat.succ_add]
    simp only [run]
    cases step s with
    | stopped t why charged retired trace => rfl
    | next t retired trace =>
      change (run step (a+b) t).before trace 1 retired.toNat =
        continuation step b ((run step a t).before trace 1 retired.toNat)
      rw [ih]
      unfold continuation
      cases stop : (run step a t).stop with
      | none =>
        simp only [Cut.before, stop, Nat.add_assoc, List.append_assoc]
      | some why =>
        simp only [Cut.before, stop]

#print axioms SodsPaidPrefix.backward_fiber_condition
#print axioms SodsPaidPrefix.rejected_projection_has_pair
#print axioms SodsPaidPrefix.all_cuts_refine
#print axioms SodsPaidPrefix.restart_at_paid_cut
end SodsPaidPrefix

namespace SodsLazyFlags
universe u v z

inductive Cell (Recipe : Type u) (Value : Type v) where
  | known (value : Value)
  | pending (recipe : Recipe)

def decode (formula : R → V) : Cell R V → V
  | .known v => v
  | .pending r => formula r

def evaluatedNow : Cell R V → Nat
  | .known _ => 0
  | .pending _ => 1

def force (formula : R → V) (x : Cell R V) : V × Cell R V × Nat :=
  let v := decode formula x
  (v, .known v, evaluatedNow x)

theorem force_sound (formula : R → V) (x : Cell R V) :
    (force formula x).1 = decode formula x ∧
    decode formula (force formula x).2.1 = decode formula x ∧
    evaluatedNow (force formula x).2.1 = 0 := by
  cases x <;> exact ⟨rfl, rfl, rfl⟩

abbrev Bank (I : Type z) (R : Type u) (V : Type v) := I → Cell R V

def set [DecidableEq I] (b : I → V) (i : I) (v : V) : I → V :=
  fun j => if j = i then v else b j

def snap (formula : R → V) (b : Bank I R V) : I → V :=
  fun j => decode formula (b j)

theorem snap_set [DecidableEq I] (formula : R → V) (b : Bank I R V) (i : I) (x : Cell R V) :
    snap formula (set b i x) = set (snap formula b) i (decode formula x) := by
  funext j
  by_cases h : j = i <;> simp [snap, set, h]

-- Defined (or already chosen) values only; a reference rule supplies
-- reads, bits that really change, and any choice of undefined value.
inductive FlagOp (I : Type z) (R : Type u) (V : Type v) where
  | read (i : I)
  | define (i : I) (r : R)
  | putKnown (i : I) (v : V)

def eager [DecidableEq I] (formula : R → V) (b : I → V) :
    FlagOp I R V → (I → V) × Option V × Nat
  | .read i => (b, some (b i), 0)
  | .define i r => (set b i (formula r), none, 1)
  | .putKnown i v => (set b i v, none, 0)

def lazy [DecidableEq I] (formula : R → V) (b : Bank I R V) :
    FlagOp I R V → Bank I R V × Option V × Nat
  | .read i =>
    let answer := force formula (b i)
    (set b i answer.2.1, some answer.1, answer.2.2)
  | .define i r => (set b i (.pending r), none, 0)
  | .putKnown i v => (set b i (.known v), none, 0)

-- Every untouched bit keeps its old value. The observation of a read is
-- evaluated before any later writes in the same instruction.
theorem step_sound [DecidableEq I] (formula : R → V) (b : Bank I R V) (op : FlagOp I R V) :
    snap formula (lazy formula b op).1 = (eager formula (snap formula b) op).1 ∧
    (lazy formula b op).2.1 = (eager formula (snap formula b) op).2.1 := by
  cases op with
  | read i =>
    change snap formula (set b i (force formula (b i)).2.1) = snap formula b ∧
      some (force formula (b i)).1 = some (decode formula (b i))
    refine ⟨?_, congrArg some (force_sound formula (b i)).1⟩
    rw [snap_set, (force_sound formula (b i)).2.1]
    funext j
    by_cases h : j = i
    · subst j; simp [set, snap]
    · simp [set, h]
  | define i r =>
    exact ⟨snap_set formula b i (.pending r), rfl⟩
  | putKnown i v =>
    exact ⟨snap_set formula b i (.known v), rfl⟩

def replay (step : S → Op → S × Option V × Nat)
    (s : S) : List Op → S × List (Option V) × Nat
  | [] => (s, [], 0)
  | op :: tail =>
    let next := step s op
    let rest := replay step next.1 tail
    (rest.1, next.2.1 :: rest.2.1, next.2.2 + rest.2.2)

-- All trace prefixes, not merely a whole block. In particular each paid
-- instruction cut can publish the exact bank, even in mid-block.
theorem replay_sound [DecidableEq I] (formula : R → V) (b : Bank I R V)
    (ops : List (FlagOp I R V)) :
    snap formula (replay (lazy formula) b ops).1 = (replay (eager formula) (snap formula b) ops).1 ∧
    (replay (lazy formula) b ops).2.1 = (replay (eager formula) (snap formula b) ops).2.1 := by
  induction ops generalizing b with
  | nil => exact ⟨rfl, rfl⟩
  | cons op tail ih =>
    have next := step_sound formula b op
    have rest := ih (lazy formula b op).1
    simp only [replay]
    rw [← next.1, next.2]
    exact ⟨rest.1, congrArg (fun xs => (eager formula (snap formula b) op).2.1 :: xs) rest.2⟩

theorem exact_paid_cut [DecidableEq I] (formula : R → V) (b : Bank I R V)
    (ops : List (FlagOp I R V)) (paid : Nat) :
    snap formula (replay (lazy formula) b (ops.take paid)).1 =
      (replay (eager formula) (snap formula b) (ops.take paid)).1 ∧
    (replay (lazy formula) b (ops.take paid)).2.1 =
      (replay (eager formula) (snap formula b) (ops.take paid)).2.1 :=
  replay_sound formula b (ops.take paid)

-- Formula evaluations only: recipe creation, operand capture and
-- mandatory semantic steps are NOT included in this counter.
def definitions (i : I) : List R → List (FlagOp I R V)
  | [] => []
  | r :: rs => .define i r :: definitions i rs

theorem eager_redefinitions_cost [DecidableEq I] (formula : R → V) (b : I → V)
    (i : I) (rs : List R) :
    (replay (eager formula) b (definitions i rs ++ [.read i])).2.2 = rs.length := by
  induction rs generalizing b with
  | nil => rfl
  | cons r rs ih =>
    simp only [definitions, List.cons_append, replay, eager, List.length_cons]
    rw [ih]; omega

theorem lazy_redefinitions_cost [DecidableEq I] (formula : R → V) (b : Bank I R V)
    (i : I) (rs : List R) :
    (replay (lazy formula) b (definitions i rs ++ [.read i])).2.2 =
      if rs.isEmpty then evaluatedNow (b i) else 1 := by
  induction rs generalizing b with
  | nil => rfl
  | cons r rs ih =>
    simp only [definitions, List.cons_append, replay, lazy, Nat.zero_add]
    rw [ih]
    cases rs <;> simp [set, evaluatedNow]

theorem exact_observation_fewer_formula_calls [DecidableEq I] (formula : R → V)
    (b : Bank I R V) (i : I) (r : R) (rs : List R) :
    let ops := definitions (V := V) i (r :: rs) ++ [.read i]
    (replay (eager formula) (snap formula b) ops).2.2 = rs.length + 1 ∧
    (replay (lazy formula) b ops).2.2 = 1 ∧
    (replay (lazy formula) b ops).2.1 = (replay (eager formula) (snap formula b) ops).2.1 := by
  dsimp only
  exact ⟨eager_redefinitions_cost formula (snap formula b) i (r :: rs),
    lazy_redefinitions_cost formula b i (r :: rs),
    (replay_sound formula b _).2⟩

#print axioms exact_paid_cut
#print axioms exact_observation_fewer_formula_calls
end SodsLazyFlags


namespace SodsMinimalCyclic
open Lean.Grind
open DyadicReview
universe u
variable {M : Type u} [IntModule M]

/-- Exact generating prefix. No basis over the word ring is required. -/
structure Minimal (D : Linear M) (h : M) (r : Nat) : Prop where
  spans : Generated D h r
  shortest : ∀ j, j < r → ¬ Generated D h j

abbrev seq (D : Linear M) (h : M) : Nat → M := fun j => power D j h
abbrev comb (g : Nat → M) (r : Nat) (c : Nat → Int) : M := IntegerLift.combination r g c

private theorem comb_zero (g : Nat → M) (r : Nat) : comb g r (fun _ => 0) = 0 := by
  change sumM (fun i => (0:Int) • g i) r = 0
  rw [DyadicReview.sumM_congr r (fun i _ => IntModule.zero_zsmul (g i))]
  exact IntegerLift.module_sum_zero r

private theorem comb_sub (g : Nat → M) (r : Nat) (a b : Nat → Int) :
    comb g r (fun i => a i - b i) = comb g r a - comb g r b := by
  change sumM (fun i => (a i-b i) • g i) r = _
  rw [show comb g r a = sumM (fun i => a i • g i) r from rfl,
    show comb g r b = sumM (fun i => b i • g i) r from rfl, DyadicReview.mSum_sub]
  exact DyadicReview.sumM_congr r (fun i _ => IntModule.sub_zsmul _ _ _)

private def ResidueSpan (g : Nat → M) (r : Nat) (x : M) : Prop :=
  ∃ c : Nat → Int, ∃ y : M, x = comb g r c + (2:Int) • y

private theorem in_of_even (g : Nat → M) (r : Nat) {x : M} (even : Layer 2 x) :
    ResidueSpan g r x := by
  obtain ⟨y,hy⟩ := even
  refine ⟨fun _ => 0, y, ?_⟩
  rw [comb_zero, AddCommMonoid.zero_add]
  exact hy

private theorem in_zero (g : Nat → M) (r : Nat) : ResidueSpan g r 0 :=
  in_of_even g r (DyadicReview.layer_zero 2)

private theorem in_add {g : Nat → M} {r : Nat} {x y : M}
    (xIn : ResidueSpan g r x) (yIn : ResidueSpan g r y) : ResidueSpan g r (x+y) := by
  obtain ⟨a,z,ha⟩ := xIn
  obtain ⟨b,t,hb⟩ := yIn
  refine ⟨fun i => a i+b i, z+t, ?_⟩
  change x+y = IntegerLift.combination r g (fun i => a i+b i) + (2:Int) • (z+t)
  rw [IntegerLift.combination_add,IntModule.zsmul_add,ha,hb]
  grind

private theorem in_sub {g : Nat → M} {r : Nat} {x y : M}
    (xIn : ResidueSpan g r x) (yIn : ResidueSpan g r y) : ResidueSpan g r (x-y) := by
  obtain ⟨a,z,ha⟩ := xIn
  obtain ⟨b,t,hb⟩ := yIn
  refine ⟨fun i => a i-b i, z-t, ?_⟩
  rw [comb_sub,IntModule.zsmul_sub,ha,hb]
  grind

private theorem in_scale {g : Nat → M} {r : Nat} {x : M}
    (a : Int) (xIn : ResidueSpan g r x) : ResidueSpan g r (a • x) := by
  obtain ⟨b,t,hb⟩ := xIn
  refine ⟨IntegerLift.scale a b, a • t, ?_⟩
  change a • x = IntegerLift.combination r g (IntegerLift.scale a b) + (2:Int) • (a • t)
  rw [IntegerLift.combination_scale,hb,IntModule.zsmul_add,← IntModule.mul_zsmul,
    ← IntModule.mul_zsmul,Int.mul_comm 2 a]

private theorem in_marker (g : Nat → M) (r j : Nat) (inside : j < r) : ResidueSpan g r (g j) := by
  refine ⟨fun i => if i=j then 1 else 0, 0, ?_⟩
  change g j = IntegerLift.combination r g (fun i => if i=j then 1 else 0) + (2:Int) • 0
  rw [IntModule.zsmul_zero, AddCommMonoid.add_zero, IntegerLift.combination_marker r j g inside]

private theorem sum_except {g f : Nat → M} {j r : Nat} (n : Nat) (inside : j<n)
    (rest : ∀ i, i<n → i≠j → ResidueSpan g r (f i)) :
    ResidueSpan g r (sumM f n-f j) := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases last : n=j
    · subst n
      rw [sumM,show sumM f j + f j - f j = sumM f j by grind]
      exact DyadicReview.sumM_closed (in_zero g r) in_add f j
        (fun i hi => rest i (by omega) (by omega))
    · rw [sumM,show sumM f n + f n-f j=(sumM f n-f j)+f n by grind]
      exact in_add (ih (by omega) (fun i hi ne => rest i (by omega) ne)) (rest n (by omega) last)

private theorem shrink_mod_two {D : Linear M} {h : M} {r j : Nat} (gen : Generated D h r)
    (last : ResidueSpan (seq D h) j (seq D h j)) : ∀ x, ResidueSpan (seq D h) j x := by
  let g := seq D h
  have begin : ∀ i, i ≤ j → ResidueSpan g j (g i) := by
    intro i ineq
    by_cases e : i = j
    · rwa [e]
    · exact in_marker g j i (by omega)
  have invariant : ∀ x, ResidueSpan g j x → ResidueSpan g j (D x) := by
    intro x xIn
    obtain ⟨a,y,ha⟩ := xIn
    rw [ha,D.onAdd,D.onScale]
    apply in_add _ (in_of_even g j ⟨D y,rfl⟩)
    change ResidueSpan g j (D (sumM (fun i => a i • g i) j))
    rw [DyadicReview.power_sum_map]
    apply DyadicReview.sumM_closed (in_zero g j) in_add _ _
    intro i hi
    rw [D.onScale]
    exact in_scale _ (begin (i+1) (by omega))
  have powers : ∀ i, ResidueSpan g j (g i) := by
    intro i
    induction i with
    | zero => exact begin 0 (Nat.zero_le _)
    | succ i ih => exact invariant _ ih
  intro x
  obtain ⟨a,he⟩ := gen x
  rw [he]
  apply DyadicReview.sumM_closed (in_zero g j) in_add _ _
  intro i _
  exact in_scale _ (powers i)

/-- Nakayama for this special nilpotent ideal, proved by finite iteration.
    It works for a possibly nonfree module over the word ring. -/
private theorem lift_residue_span (g : Nat → M) (j w : Nat) (torsion : WordTorsion M w)
    (cover : ∀ x, ResidueSpan g j x) : ∀ x, ∃ a, x=comb g j a := by
  have lift : ∀ k x, ∃ a y, x=comb g j a + ((2:Int)^k) • y := by
    intro k
    induction k with
    | zero =>
      intro x
      refine ⟨fun _ => 0, x, ?_⟩
      rw [comb_zero,Int.pow_zero,IntModule.one_zsmul,AddCommMonoid.zero_add]
    | succ k ih =>
      intro x
      obtain ⟨a,y,hy⟩ := ih x
      obtain ⟨b,z,hz⟩ := cover y
      refine ⟨fun i => a i + ((2:Int)^k)*b i,z,?_⟩
      change x = IntegerLift.combination j g (fun i => a i + IntegerLift.scale ((2:Int)^k) b i) +
        ((2:Int)^(k+1)) • z
      rw [IntegerLift.combination_add, IntegerLift.combination_scale, hy, hz, IntModule.zsmul_add,
        ← IntModule.mul_zsmul, Int.pow_succ]
      grind
  intro x
  obtain ⟨a,y,hy⟩ := lift w x
  rw [torsion y,AddCommMonoid.add_zero] at hy
  exact ⟨a,hy⟩

private theorem last_odd (a : Nat → Int) (r : Nat)
    (hit : ∃ j, j<r ∧ ¬ (2:Int) ∣ a j) :
    ∃ j, j<r ∧ (¬ (2:Int) ∣ a j) ∧ ∀ i, j<i → i<r → (2:Int) ∣ a i := by
  induction r with
  | zero => obtain ⟨j,bad,_⟩ := hit; omega
  | succ r ih =>
    by_cases late : (2:Int) ∣ a r
    · obtain ⟨j,inside,odd⟩ := hit
      have lt : j<r := by
        by_cases same : j=r
        · subst j; exact (odd late).elim
        · omega
      obtain ⟨k,kr,ko,kafter⟩ := ih ⟨j,lt,odd⟩
      refine ⟨k,by omega,ko,fun i ki ir => ?_⟩
      by_cases same : i=r
      · rwa [same]
      · exact kafter i ki (by omega)
    · exact ⟨r,by omega,late,fun _ ki ir => False.elim (by omega)⟩

/-- Any exact leading relation gives a real generating prefix, provided
    the given ambient cyclic module is covered; it is not a one-input fit. -/
theorem generating_prefix_iff_monic_relation {D : Linear M} {h : M} {n w : Nat}
    (ambient : Generated D h n) (torsion : WordTorsion M w) (r : Nat) :
    Generated D h r ↔ ∃ c, power D r h = comb (seq D h) r c := by
  constructor
  · intro gen
    exact gen (power D r h)
  · intro rel
    obtain ⟨c,eq⟩ := rel
    have last : ResidueSpan (seq D h) r (seq D h r) := by
      refine ⟨c,0,?_⟩
      rw [IntModule.zsmul_zero, AddCommMonoid.add_zero]
      exact eq
    exact lift_residue_span (seq D h) r w torsion (shrink_mod_two ambient last)

theorem shortest_generating_prefix_iff {D : Linear M} {h : M} {n w : Nat}
    (ambient : Generated D h n) (torsion : WordTorsion M w) (r : Nat) :
    Minimal D h r ↔
      (∃ c, power D r h = comb (seq D h) r c) ∧
        ∀ j, j < r → ¬ (∃ c, power D j h = comb (seq D h) j c) := by
  refine ⟨?_,?_⟩
  · intro short
    exact ⟨(generating_prefix_iff_monic_relation ambient torsion r).mp short.spans,
      fun j small relation => short.shortest j small
        ((generating_prefix_iff_monic_relation ambient torsion j).mpr relation)⟩
  · intro smallest
    exact ⟨(generating_prefix_iff_monic_relation ambient torsion r).mpr smallest.1,
      fun j small covers => smallest.2 j small
        ((generating_prefix_iff_monic_relation ambient torsion j).mp covers)⟩

/-- A genuinely minimal cyclic generating prefix gives independent
coordinates modulo the INTERNAL image 2W, not modulo ambient words. -/
theorem minimal_coordinates_independent_mod_two {D : Linear M} {h : M} {r w : Nat}
    (minimal : Minimal D h r) (torsion : WordTorsion M w) (a : Nat → Int)
    (sumEven : Layer 2 (comb (seq D h) r a)) : ∀ i, i<r → (2:Int) ∣ a i := by
  classical
  by_cases any : ∃ j, j<r ∧ ¬ (2:Int) ∣ a j
  · obtain ⟨j,jr,bad,after⟩ := last_odd a r any
    let g := seq D h
    let f := fun i => a i • g i
    have other : ResidueSpan g j (sumM f r-f j) := sum_except r jr (by
      intro i ir ne
      by_cases before : i<j
      · exact in_scale _ (in_marker g j i before)
      · obtain ⟨half,hh⟩ := after i (by omega) ir
        exact in_of_even g j ⟨half • g i, by
          change a i • g i = _
          rw [hh,IntModule.mul_zsmul]⟩)
    have all : ResidueSpan g j (sumM f r) := in_of_even g j sumEven
    have single := in_sub all other
    rw [show sumM f r - (sumM f r - f j) = f j by grind] at single
    have remainder := Int.emod_nonneg (a j) (by decide : (2:Int) ≠ 0)
    have str := Int.emod_lt_of_pos (a j) (by decide : (0:Int) < 2)
    have mod0 : a j % 2 ≠ 0 := fun eq => bad (Int.dvd_iff_emod_eq_zero.mpr eq)
    have eq : a j=1+2*(a j/2) := by
      have div := Int.emod_add_mul_ediv (a j) 2
      omega
    change ResidueSpan g j (a j • g j) at single
    rw [eq,IntModule.add_zsmul,IntModule.one_zsmul] at single
    have even : ResidueSpan g j ((2*(a j/2)) • g j) :=
      in_of_even g j ⟨(a j/2) • g j, IntModule.mul_zsmul _ _ _⟩
    have head := in_sub single even
    rw [show g j + (2*(a j/2)) • g j - (2*(a j/2)) • g j = g j by grind] at head
    have generates : Generated D h j :=
      lift_residue_span g j w torsion (shrink_mod_two minimal.spans head)
    exact (minimal.shortest j jr generates).elim
  · intro i inside
    by_cases even : (2:Int) ∣ a i
    · exact even
    · exact (any ⟨i,inside,even⟩).elim

private theorem nilpotence_iff_top_even {D : Linear M} {h : M} {r w : Nat}
    (gen : Generated D h r) (torsion : WordTorsion M w) :
    (∃ d, power D d h = 0) ↔ Layer 2 (power D r h) := by
  constructor
  · intro yes
    exact finite_to_internal_halving gen yes h
  · intro topEven
    apply (membership_via_internal_layer torsion gen).mpr
    intro x
    obtain ⟨a,ha⟩ := gen x
    rw [ha,DyadicReview.power_sum_map]
    apply DyadicReview.sumM_closed (DyadicReview.layer_zero 2) DyadicReview.layer_add _ _
    intro i _
    rw [(power D r).onScale,← power_add D r i,Nat.add_comm r i,power_add D i r]
    apply DyadicReview.layer_scale
    obtain ⟨y,hy⟩ := topEven
    rw [hy,(power D i).onScale]
    exact ⟨_,rfl⟩

/-- The same smallest exact monic relation powers the sequential
coordinate interpreter AND supplies the present family admission test. -/
theorem parity_decides_existing_family {D : Linear M} {h : M} {r w : Nat}
    (minimal : Minimal D h r) (torsion : WordTorsion M w) (a : Nat → Int)
    (relation : power D r h = comb (seq D h) r a) :
    (∃ d, power D d h = 0) ↔ ∀ i, i<r → (2:Int) ∣ a i := by
  rw [nilpotence_iff_top_even minimal.spans torsion, relation]
  constructor
  · exact minimal_coordinates_independent_mod_two minimal torsion a
  · intro evens
    apply DyadicReview.sumM_closed (DyadicReview.layer_zero 2) DyadicReview.layer_add _ _
    intro i inside
    obtain ⟨b,eq⟩ := evens i inside
    refine ⟨b • power D i h,?_⟩
    rw [eq,IntModule.mul_zsmul]

/-- Zero-dimensional observation is simply the identically zero case. -/
theorem dimension_zero {D : Linear M} {h : M} (gen : Generated D h 0) : h=0 := by
  obtain ⟨_,eq⟩ := gen h
  exact eq

#print axioms SodsMinimalCyclic.shortest_generating_prefix_iff
#print axioms SodsMinimalCyclic.minimal_coordinates_independent_mod_two
#print axioms SodsMinimalCyclic.parity_decides_existing_family
end SodsMinimalCyclic



namespace SodsMinimalCyclic
open Lean.Grind
open DyadicReview
universe u v z
variable {M : Type u} [IntModule M]

/-- Observations are evaluated against the actual state, with extraction
    proving the one-lap action on rows. The act of acquiring an external
    effect is not modeled as an affine update. -/
structure RowAction (D : Linear M) (S : Type v) (V : Type z) [IntModule V] where
  eval : M → S → V
  advance : S → S
  zeroRow : ∀ s, eval 0 s = 0
  addRow : ∀ a b s, eval (a+b) s = eval a s + eval b s
  scaleRow : ∀ (c : Int) a s, eval (c • a) s = c • eval a s
  after : ∀ a s, eval a (advance s) = eval a s + eval (D a) s

private theorem eval_sum [IntModule V] {D : Linear M} (action : RowAction D S V)
    (f : Nat → M) (n : Nat) (s : S) :
    action.eval (sumM f n) s = sumM (fun i => action.eval (f i) s) n := by
  induction n with
  | zero => exact action.zeroRow s
  | succ n ih => rw [sumM,sumM,action.addRow,ih]

def coordinates [IntModule V] {D : Linear M} (action : RowAction D S V)
    (h : M) (r : Nat) (s : S) : Vector V r :=
  Vector.ofFn (fun i => action.eval (power D i.val h) s)

def indexed [Zero V] (arr : Vector V r) (i : Nat) : V :=
  if h : i<r then arr[i] else 0

private theorem indexed_coordinates [IntModule V] {D : Linear M} (action : RowAction D S V)
    (h : M) (s : S) (hi : i<r) :
    indexed (coordinates action h r s) i = action.eval (power D i h) s := by
  unfold indexed coordinates
  rw [dif_pos hi,Vector.getElem_ofFn]

def observationStep [IntModule V] (c : Nat → Int) (arr : Vector V r) : Vector V r :=
  let terminalDelta := sumM (fun i => c i • indexed arr i) r
  Vector.ofFn (fun i => arr.get i +
    if i.val+1<r then indexed arr (i.val+1) else terminalDelta)

theorem only_one_relation_needed_for_sequential_interpretation
    [IntModule V] {D : Linear M} (action : RowAction D S V) {h : M}
    {r : Nat} {c : Nat → Int} (relation : power D r h=comb (seq D h) r c) (s : S) :
    observationStep c (coordinates action h r s) = coordinates action h r (action.advance s) := by
  have terminal :
      sumM (fun i => c i • indexed (coordinates action h r s) i) r
        = action.eval (power D r h) s := by
    rw [relation]
    change sumM (fun i => c i • indexed (coordinates action h r s) i) r =
      action.eval (sumM (fun i => c i • power D i h) r) s
    rw [eval_sum]
    apply DyadicReview.sumM_congr
    intro i hi
    rw [indexed_coordinates action h s hi,action.scaleRow]
  apply Vector.ext
  intro i hi
  simp only [observationStep,Vector.getElem_ofFn,terminal]
  have current : (coordinates action h r s).get ⟨i,hi⟩ = action.eval (power D i h) s := by
    change (coordinates action h r s)[i] = _
    unfold coordinates
    rw [Vector.getElem_ofFn]
  rw [current]
  unfold coordinates
  rw [Vector.getElem_ofFn,action.after]
  change action.eval (power D i h) s +
      (if i+1<r then indexed (Vector.ofFn (fun j => action.eval (power D j.val h) s)) (i+1)
        else action.eval (power D r h) s) =
    action.eval (power D i h) s + action.eval (power D (i+1) h) s
  by_cases inner : i+1<r
  · rw [if_pos inner]
    exact congrArg (fun v => action.eval (power D i h) s + v)
      (indexed_coordinates action h s inner)
  · rw [if_neg inner,show r=i+1 by omega]

theorem exact_coordinates_at_every_paid_cut
    [IntModule V] {D : Linear M} (action : RowAction D S V) {h : M}
    {r : Nat} {c : Nat → Int} (relation : power D r h=comb (seq D h) r c) (s : S) (k : Nat) :
    IntegerLift.iterate (observationStep c) (coordinates action h r s) k =
      coordinates action h r (IntegerLift.iterate action.advance s k) := by
  induction k with
  | zero => rfl
  | succ k ih =>
    simp only [IntegerLift.iterate]
    rw [ih,only_one_relation_needed_for_sequential_interpretation action relation]

def oddWitness (r : Nat) (c : Nat → Int) : Option Nat :=
  SodsComplement.earliestNonzero (fun i => c i % 2) r

theorem reject_from_the_same_relation {D : Linear M} {h : M} {r w : Nat}
    (minimal : Minimal D h r) (torsion : WordTorsion M w) (c : Nat → Int)
    (relation : power D r h = comb (seq D h) r c) :
    (oddWitness r c = none) ↔ ∃ d, power D d h = 0 := by
  rw [parity_decides_existing_family minimal torsion c relation]
  unfold oddWitness
  rw [SodsComplement.none_iff_all_zero]
  exact ⟨fun mod i inside => Int.dvd_iff_emod_eq_zero.mpr (mod i inside),
    fun even i inside => Int.dvd_iff_emod_eq_zero.mp (even i inside)⟩

theorem rejected_family_still_interprets_at_every_paid_cut
    [IntModule V] {D : Linear M} (action : RowAction D S V) {h : M}
    {r w : Nat} {c : Nat → Int} (minimal : Minimal D h r) (torsion : WordTorsion M w)
    (relation : power D r h = comb (seq D h) r c) {j : Nat}
    (rejected : oddWitness r c = some j) (s : S) :
    (¬ ∃ d, power D d h = 0) ∧
      ∀ k, IntegerLift.iterate (observationStep c) (coordinates action h r s) k =
        coordinates action h r (IntegerLift.iterate action.advance s k) := by
  refine ⟨?_, exact_coordinates_at_every_paid_cut action relation s⟩
  intro admitted
  have none := (reject_from_the_same_relation minimal torsion c relation).mpr admitted
  rw [rejected] at none
  contradiction

#print axioms SodsMinimalCyclic.rejected_family_still_interprets_at_every_paid_cut
#print axioms SodsMinimalCyclic.only_one_relation_needed_for_sequential_interpretation
#print axioms SodsMinimalCyclic.exact_coordinates_at_every_paid_cut
#print axioms SodsMinimalCyclic.reject_from_the_same_relation
end SodsMinimalCyclic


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

open Lean.Grind

/-! # First nonzero, using only rows that enlarge the prior span.
The converse is expressly conditional on a certified separating state;
the scalar diagonal witness is checked, but the construction of a diagonal
form for an arbitrary module is not part of this proof. The cardinality
chain bound uses the supplied size bound for the final module. Membership
search (for example Howell reduction), x86 trace extraction, runtime effect
semantics, and measured implementation costs are outside this proof.
-/
namespace NonzeroPrefixLadder
universe u v z

structure RowEval (Row : Type u) (State : Type v) (Val : Type z)
    [IntModule Row] [IntModule Val] where
  eval : Row → State → Val
  zero : ∀ s, eval 0 s = 0
  add : ∀ x y s, eval (x+y) s = eval x s + eval y s
  scale : ∀ (a : Int) x s, eval (a • x) s = a • eval x s

def linearCombination [IntModule Row] : List (Int × Row) → Row
  | [] => 0
  | (a,x)::rest => a • x + linearCombination rest

def InSpan [IntModule Row] (gs : List Row) (x : Row) : Prop :=
  ∃ terms : List (Int × Row), x = linearCombination terms ∧
    ∀ term ∈ terms, term.2 ∈ gs

private theorem combination_zero [IntModule Row] [IntModule Val]
    (e : RowEval Row S Val) (s : S) (gs : List Row)
    (quiet : ∀ g ∈ gs, e.eval g s = 0) (terms : List (Int × Row))
    (each : ∀ term ∈ terms, term.2 ∈ gs) :
    e.eval (linearCombination terms) s = 0 := by
  induction terms with
  | nil => exact e.zero s
  | cons term rest ih =>
    obtain ⟨a,x⟩ := term
    rw [linearCombination,e.add,e.scale,quiet x (each (a,x) (List.mem_cons_self ..)),
      IntModule.zsmul_zero,ih (fun k hk => each k (List.mem_cons_of_mem _ hk)),
      AddCommMonoid.add_zero]

theorem span_can_skip [IntModule Row] [IntModule Val]
    (e : RowEval Row S Val) {gs : List Row} {x : Row} (linear : InSpan gs x) (s : S)
    (quiet : ∀ g ∈ gs, e.eval g s = 0) : e.eval x s = 0 := by
  obtain ⟨terms,eq,usingRows⟩ := linear
  rw [eq]
  exact combination_zero e s gs quiet terms usingRows

/-- A finite dual-pairing/separation contract. It is not supplied
    for an arbitrary restriction on legal initial states. -/
def Separates [IntModule Row] [IntModule Val]
    (e : RowEval Row S Val) (gs : List Row) (x : Row) : Prop :=
  ¬ InSpan gs x → ∃ s : S, (∀ g ∈ gs, e.eval g s = 0) ∧ e.eval x s ≠ 0

theorem iff_skip_with_certified_separation [IntModule Row] [IntModule Val]
    (e : RowEval Row S Val) {gs : List Row} {x : Row} (separation : Separates e gs x) :
    InSpan gs x ↔ ∀ s : S, (∀ g ∈ gs, e.eval g s = 0) → e.eval x s = 0 := by
  classical
  refine ⟨fun yes => span_can_skip e yes,?_⟩
  intro safe
  by_cases mem : InSpan gs x
  · exact mem
  · obtain ⟨s,quiet,bad⟩ := separation mem
    exact (bad (safe s quiet)).elim

structure Event (Row : Type u) where
  key : Nat
  row : Row

def firstHit (hits : Row → Bool) : List (Event Row) → Option Nat
  | [] => none
  | g::gs => if hits g.row then some g.key else firstHit hits gs

def keepLadder (alreadySpanned : List Row → Row → Bool) (prior : List Row) :
    List (Event Row) → List (Event Row)
  | [] => []
  | g::gs =>
    if alreadySpanned prior g.row then keepLadder alreadySpanned prior gs
    else g :: keepLadder alreadySpanned (g.row::prior) gs

theorem ladder_keeps_first_nonzero [IntModule Row] [IntModule Val] [DecidableEq Val]
    (e : RowEval Row S Val) (covered : List Row → Row → Bool)
    (sound : ∀ p x, covered p x = true → InSpan p x)
    (s : S) (events : List (Event Row)) (prior : List Row)
    (quiet : ∀ g ∈ prior, e.eval g s = 0) :
    firstHit (fun a => !decide (e.eval a s = 0)) (keepLadder covered prior events) =
      firstHit (fun a => !decide (e.eval a s = 0)) events := by
  induction events generalizing prior with
  | nil => rfl
  | cons g gs ih =>
    by_cases dependent : covered prior g.row = true
    · have gone : e.eval g.row s = 0 := span_can_skip e (sound prior g.row dependent) s quiet
      simp [keepLadder,dependent,firstHit,gone]
      exact ih prior quiet
    · by_cases live : e.eval g.row s = 0
      · have still : ∀ x ∈ g.row :: prior, e.eval x s = 0 := by
          intro x inList
          rcases List.mem_cons.mp inList with here | later
          · subst x; exact live
          · exact quiet x later
        simp [keepLadder,dependent,firstHit,live]
        exact ih (g.row::prior) still
      · simp [keepLadder,dependent,firstHit,live]

def firstUnder (hits : Row → Bool) (B : Nat) : List (Event Row) → Option Nat
  | [] => none
  | g::gs => if g.key < B then
      if hits g.row then some g.key else firstUnder hits B gs
    else none

def clip (B : Nat) : Option Nat → Option Nat
  | none => none
  | some k => if k < B then some k else none

private theorem hit_has_origin (hits : Row → Bool) (events : List (Event Row)) (k : Nat)
    (found : firstHit hits events = some k) : ∃ g ∈ events, g.key = k := by
  induction events with
  | nil => simp [firstHit] at found
  | cons g gs ih =>
    simp only [firstHit] at found
    split at found
    · exact ⟨g,List.mem_cons_self ..,Option.some.inj found⟩
    · obtain ⟨a,inTail,e⟩ := ih found
      exact ⟨a,List.mem_cons_of_mem _ inTail,e⟩

theorem clip_first_hit (hits : Row → Bool) (B : Nat) (events : List (Event Row))
    (ordered : events.Pairwise (fun x y => x.key ≤ y.key)) :
    firstUnder hits B events = clip B (firstHit hits events) := by
  induction events with
  | nil => rfl
  | cons g gs ih =>
    have consequent := List.pairwise_cons.mp ordered
    by_cases openCut : g.key < B
    · simp only [firstUnder,if_pos openCut,firstHit]
      split
      · simp [clip,openCut]
      · exact ih consequent.2
    · simp only [firstUnder,if_neg openCut,firstHit]
      split
      · simp [clip,openCut]
      · cases later : firstHit hits gs with
        | none => rfl
        | some k =>
          obtain ⟨a,inTail,eq⟩ := hit_has_origin hits gs k later
          have no : ¬ k < B := by have rel := consequent.1 a inTail; omega
          simp [clip,no]

theorem ladder_is_an_ordered_sublist (covered : List Row → Row → Bool)
    (prior : List Row) (events : List (Event Row)) :
    (keepLadder covered prior events).Sublist events := by
  induction events generalizing prior with
  | nil => exact List.Sublist.refl _
  | cons g gs ih =>
    unfold keepLadder
    split
    · exact List.Sublist.cons g (ih prior)
    · exact List.Sublist.cons₂ g (ih (g.row::prior))

theorem budgeted_ladder_is_exact [IntModule Row] [IntModule Val] [DecidableEq Val]
    (e : RowEval Row S Val) (covered : List Row → Row → Bool)
    (sound : ∀ p x, covered p x = true → InSpan p x) (s : S)
    (events : List (Event Row)) (prior : List Row) (B : Nat)
    (ordered : events.Pairwise (fun x y => x.key ≤ y.key))
    (quiet : ∀ g ∈ prior, e.eval g s = 0) :
    let hits := fun a => !decide (e.eval a s = 0)
    firstUnder hits B (keepLadder covered prior events) = firstUnder hits B events := by
  dsimp only
  have orderKept := List.Pairwise.sublist (ladder_is_an_ordered_sublist covered prior events) ordered
  rw [clip_first_hit _ B _ orderKept,clip_first_hit _ B events ordered,
    ladder_keeps_first_nonzero e covered sound s events prior quiet]

/-- For one diagonal coordinate 2^a R inside R=Z/(2^w), multiplication
    by 2^(w-a) kills exactly that coordinate ideal. This is the witness
    direction once a certified diagonalization/basis has been supplied. -/
theorem diagonal_test_exact (w a x : Nat) (inside : a ≤ w) :
    2^w ∣ x * 2^(w-a) ↔ 2^a ∣ x := by
  rw [show w=a+(w-a) by omega]
  -- Keep the right factor w-a fixed before cancellation.
  have restore : a + (w-a) - a = w-a := by omega
  rw [restore,Nat.pow_add]
  exact Nat.mul_dvd_mul_iff_right (Nat.two_pow_pos _)

private theorem subset_len [DecidableEq Row] (as bs : List Row) (nod : as.Nodup)
    (subset : ∀ x ∈ as, x ∈ bs) : as.length ≤ bs.length := by
  induction as generalizing bs with
  | nil => simp
  | cons a as ih =>
    have here := subset a (List.mem_cons_self ..)
    have tail := List.nodup_cons.mp nod
    have subErase : ∀ x ∈ as, x ∈ bs.erase a := by
      intro x inTail
      have ne : x ≠ a := by
        intro same; subst x; exact tail.1 inTail
      exact (List.mem_erase_of_ne ne).mpr (subset x (List.mem_cons_of_mem _ inTail))
    have shorter := ih (bs.erase a) tail.2 subErase
    rw [List.length_erase_of_mem here] at shorter
    have nonempty := List.length_pos_of_mem here
    simp only [List.length_cons]
    omega

/-- A row outside an additive subgroup contributes a disjoint coset.
    This compares actual finite lists of rows, not an assumed multiset
    cardinality. Enumeration is only for the proof, never a search plan. -/
theorem fresh_row_at_least_doubles [AddCommGroup Row] (old enlarged : List Row) (fresh : Row)
    (nod : old.Nodup) (notOld : fresh ∉ old)
    (subgroup : ∀ a ∈ old, ∀ b ∈ old, a-b ∈ old)
    (embed : ∀ x ∈ old, x ∈ enlarged)
    (added : ∀ x ∈ old, fresh+x ∈ enlarged) :
    2 * old.length ≤ enlarged.length := by
  classical
  let shift := old.map (fun x => fresh+x)
  have uniqueShift : shift.Nodup := by
    apply List.pairwise_map.mpr
    apply List.Pairwise.imp _ nod
    intro a b ne eq
    apply ne
    have simple := congrArg (fun y => y-fresh) eq
    change fresh+a-fresh=fresh+b-fresh at simple
    rw [AddCommMonoid.add_comm fresh a,AddCommMonoid.add_comm fresh b,
      AddCommGroup.add_sub_cancel,AddCommGroup.add_sub_cancel] at simple
    exact simple
  have disjoint : ∀ a ∈ old, ∀ b ∈ shift, a ≠ b := by
    intro a aOld b bShift eq
    obtain ⟨c,cOld,beq⟩ := List.mem_map.mp bShift
    have sub := subgroup a aOld c cOld
    have equals : a-c = fresh := by rw [eq,←beq,AddCommGroup.add_sub_cancel]
    exact notOld (equals ▸ sub)
  have unionUnique : (old ++ shift).Nodup :=
    List.nodup_append.mpr ⟨nod,uniqueShift,disjoint⟩
  have size := subset_len (old ++ shift) enlarged unionUnique (by
    intro x inUnion
    rcases List.mem_append.mp inUnion with inOld | inNew
    · exact embed x inOld
    · obtain ⟨c,cOld,rfl⟩ := List.mem_map.mp inNew
      exact added c cOld)
  simp only [List.length_append,shift,List.length_map] at size
  omega

/-- A module generated by r words of width w has at most 2^(w*r)
    values; the supplied final bound makes the growth conclusion explicit. -/
theorem at_most_word_width_times_rank (size : Nat → Nat) (k w r : Nat)
    (nonempty : 1 ≤ size 0) (grows : ∀ i, i<k → 2*size i ≤ size (i+1))
    (finiteBound : size k ≤ 2^(w*r)) : k ≤ w*r := by
  have expGrowth : ∀ i, i≤k → 2^i ≤ size i := by
    intro i
    induction i with
    | zero => exact fun _ => nonempty
    | succ i ih =>
      intro upto
      rw [Nat.pow_succ,Nat.mul_comm]
      exact Nat.le_trans (Nat.mul_le_mul_left 2 (ih (by omega))) (grows i (by omega))
  exact (Nat.pow_le_pow_iff_right (by decide : 1 < 2)).mp
    (Nat.le_trans (expGrowth k (Nat.le_refl _)) finiteBound)

#print axioms NonzeroPrefixLadder.span_can_skip
#print axioms NonzeroPrefixLadder.iff_skip_with_certified_separation
#print axioms NonzeroPrefixLadder.ladder_keeps_first_nonzero
#print axioms NonzeroPrefixLadder.clip_first_hit
#print axioms NonzeroPrefixLadder.diagonal_test_exact
#print axioms NonzeroPrefixLadder.fresh_row_at_least_doubles
#print axioms NonzeroPrefixLadder.at_most_word_width_times_rank
#print axioms NonzeroPrefixLadder.budgeted_ladder_is_exact
end NonzeroPrefixLadder


/-! ## Blocked exact first-nonzero observation search

Queries use only one child per level. Summaries are supplied with exact
span certificates on both sides, not guessed from a value at one entry.
A node's span test is pure arithmetic, never an actual guest effect.
-/
namespace BlockedNonzero
open Lean.Grind
open NonzeroPrefixLadder
universe u v z

inductive Tree (Row : Type u) where
  | leaf (rows : List (Event Row))
  | node (basisLeft : List Row) (left right : Tree Row)

def Tree.events : Tree Row → List (Event Row)
  | .leaf rows => rows
  | .node _ l r => l.events ++ r.events

def Tree.height : Tree Row → Nat
  | .leaf _ => 0
  | .node _ l r => 1 + max l.height r.height

def Tree.leafCount : Tree Row → Nat
  | .leaf _ => 1
  | .node _ l r => l.leafCount + r.leafCount

def Tree.innerCount : Tree Row → Nat
  | .leaf _ => 0
  | .node _ l r => 1 + l.innerCount + r.innerCount

def Tree.summaryRows : Tree Row → Nat
  | .leaf _ => 0
  | .node b l r => b.length + l.summaryRows + r.summaryRows

def countScan (hits : Row → Bool) : List (Event Row) → Option Nat × Nat
  | [] => (none,0)
  | row :: rest =>
    if hits row.row then (some row.key,1)
    else let tail := countScan hits rest; (tail.1,1+tail.2)

def countQuiet (hits : Row → Bool) : List Row → Bool × Nat
  | [] => (true,0)
  | row :: rest =>
    if hits row then (false,1)
    else let tail := countQuiet hits rest; (tail.1,1+tail.2)

theorem scan_answer (hits : Row → Bool) (events : List (Event Row)) :
    (countScan hits events).1 = firstHit hits events := by
  induction events with
  | nil => rfl
  | cons row rest ih =>
    simp only [countScan,firstHit]
    split
    · rfl
    · exact ih

theorem scan_tests (hits : Row → Bool) (events : List (Event Row)) :
    (countScan hits events).2 ≤ events.length := by
  induction events with
  | nil => exact Nat.le_refl _
  | cons row rest ih =>
    simp only [countScan,List.length_cons]
    split
    · change 1 ≤ rest.length+1; omega
    · change 1+(countScan hits rest).2 ≤ rest.length+1; omega

theorem quiet_tests (hits : Row → Bool) (rows : List Row) :
    (countQuiet hits rows).2 ≤ rows.length := by
  induction rows with
  | nil => exact Nat.le_refl _
  | cons row rest ih =>
    simp only [countQuiet,List.length_cons]
    split
    · change 1 ≤ rest.length+1; omega
    · change 1+(countQuiet hits rest).2 ≤ rest.length+1; omega

theorem quiet_answer (hits : Row → Bool) (rows : List Row) :
    (countQuiet hits rows).1 = true ↔ ∀ row ∈ rows, hits row = false := by
  induction rows with
  | nil => simp [countQuiet]
  | cons row rest ih =>
    cases hot : hits row with
    | false => simpa [countQuiet,hot,List.forall_mem_cons] using ih
    | true => simp [countQuiet,hot]

private theorem none_iff_quiet (hits : Row → Bool) (rows : List (Event Row)) :
    firstHit hits rows = none ↔ ∀ e ∈ rows, hits e.row = false := by
  induction rows with
  | nil => simp [firstHit]
  | cons row rest ih =>
    cases hot : hits row.row with
    | false => simpa [firstHit,hot,List.forall_mem_cons] using ih
    | true => simp [firstHit,hot]

private theorem first_append (hits : Row → Bool) (a b : List (Event Row)) :
    firstHit hits (a++b) = (firstHit hits a).or (firstHit hits b) := by
  induction a with
  | nil => rfl
  | cons e es ih =>
    cases hot : hits e.row with
    | false => simpa [firstHit,hot] using ih
    | true => simp [firstHit,hot,Option.or]

structure BasisCert [IntModule Row] (events : List (Event Row)) (basis : List Row) : Prop where
  everyEvent : ∀ g ∈ events, InSpan basis g.row
  eachBasisRow : ∀ row ∈ basis, InSpan (events.map Event.row) row

inductive WellFormed [IntModule Row] (cap : Nat) : Tree Row → Prop where
  | leaf (rows : List (Event Row)) (length : rows.length ≤ cap) : WellFormed cap (.leaf rows)
  | node (basis : List Row) (l r : Tree Row)
      (length : basis.length ≤ cap) (validBasis : BasisCert l.events basis)
      (leftChild : WellFormed cap l) (rightChild : WellFormed cap r) :
      WellFormed cap (.node basis l r)

private def nonzero [IntModule Row] [IntModule Val] [DecidableEq Val]
    (obs : RowEval Row S Val) (s : S) (x : Row) : Bool :=
  !decide (obs.eval x s = 0)

private theorem nonzero_false [IntModule Row] [IntModule Val] [DecidableEq Val]
    (obs : RowEval Row S Val) (s : S) (x : Row) :
    nonzero obs s x = false ↔ obs.eval x s = 0 := by
  simp [nonzero]

theorem summary_quiet_iff_left_has_no_hit [IntModule Row] [IntModule Val] [DecidableEq Val]
    (obs : RowEval Row S Val) (s : S) {events : List (Event Row)} {basis : List Row}
    (cert : BasisCert events basis) :
    (countQuiet (nonzero obs s) basis).1 = true ↔ firstHit (nonzero obs s) events = none := by
  rw [quiet_answer,none_iff_quiet]
  constructor
  · intro quiet g gIn
    apply (nonzero_false obs s g.row).mpr
    exact span_can_skip obs (cert.everyEvent g gIn) s
      (fun x xIn => (nonzero_false obs s x).mp (quiet x xIn))
  · intro quiet x xIn
    apply (nonzero_false obs s x).mpr
    apply span_can_skip obs (cert.eachBasisRow x xIn) s
    intro row rowIn
    obtain ⟨g,gIn,represented⟩ := List.mem_map.mp rowIn
    rw [← represented]
    exact (nonzero_false obs s g.row).mp (quiet g gIn)

def query (hits : Row → Bool) : Tree Row → Option Nat × Nat
  | .leaf rows => countScan hits rows
  | .node basis l r =>
    let tested := countQuiet hits basis
    let found := if tested.1 then query hits r else query hits l
    (found.1, tested.2 + found.2)

theorem exact_first_nonzero_and_all_zero [IntModule Row] [IntModule Val] [DecidableEq Val]
    (obs : RowEval Row S Val) (s : S) {cap : Nat} {t : Tree Row}
    (checked : WellFormed cap t) :
    (query (nonzero obs s) t).1 = firstHit (nonzero obs s) t.events := by
  induction checked with
  | leaf rows within => exact scan_answer _ rows
  | node basis l r within cert left right ihL ihR =>
    simp only [query,Tree.events,first_append]
    by_cases quiet : (countQuiet (nonzero obs s) basis).1 = true
    · rw [if_pos quiet,ihR,(summary_quiet_iff_left_has_no_hit obs s cert).mp quiet]
      rfl
    · rw [if_neg quiet,ihL]
      cases known : firstHit (nonzero obs s) l.events with
      | some k => rfl
      | none => exact (quiet ((summary_quiet_iff_left_has_no_hit obs s cert).mpr known)).elim

private theorem cost_parent_le (r summary reps h H : Nat)
    (bound : summary ≤ r) (recur : reps ≤ r*(h+1)) (lower : h ≤ H) :
    summary + reps ≤ r * (1+H+1) := by
  calc
    summary+reps ≤ r+r*(h+1) := Nat.add_le_add bound recur
    _ = r*(1+h+1) := by
      simp only [Nat.mul_add,Nat.mul_one]
      omega
    _ ≤ r*(1+H+1) := Nat.mul_le_mul_left r (by omega)

theorem query_dot_tests [IntModule Row] (hits : Row → Bool) {cap : Nat} {t : Tree Row}
    (checked : WellFormed cap t) : (query hits t).2 ≤ cap*(1+t.height) := by
  induction checked with
  | leaf rows within => simpa [query,Tree.height] using Nat.le_trans (scan_tests hits rows) within
  | node basis l r within cert left right ihL ihR =>
    simp only [query,Tree.height]
    have basisCost := Nat.le_trans (quiet_tests hits basis) within
    split
    · have cost := cost_parent_le cap _ _ r.height (max l.height r.height) basisCost
        (by simpa [Nat.add_comm] using ihR) (Nat.le_max_right _ _)
      simpa [Nat.add_assoc,Nat.add_comm,Nat.add_left_comm] using cost
    · have cost := cost_parent_le cap _ _ l.height (max l.height r.height) basisCost
        (by simpa [Nat.add_comm] using ihL) (Nat.le_max_left _ _)
      simpa [Nat.add_assoc,Nat.add_comm,Nat.add_left_comm] using cost

theorem inner_plus_one_eq_leaves (t : Tree Row) : t.innerCount+1 = t.leafCount := by
  induction t with
  | leaf rows => rfl
  | node basis l r ihL ihR =>
    simp only [Tree.innerCount,Tree.leafCount]
    omega

theorem stored_summary_rows [IntModule Row] {cap : Nat} {t : Tree Row}
    (checked : WellFormed cap t) : t.summaryRows ≤ cap*t.innerCount := by
  induction checked with
  | leaf rows within => simp [Tree.innerCount,Tree.summaryRows]
  | node basis l r within cert left right ihL ihR =>
    simp only [Tree.innerCount,Tree.summaryRows,Nat.mul_add,Nat.mul_one]
    omega

/-- Full blocks except possibly a boundary block give the supplied
    packing inequality. No assumption about an unimplemented builder. -/
theorem stored_word_bound [IntModule Row] {r : Nat} {tree : Tree Row}
    (checked : WellFormed r tree) (packed : r*(tree.leafCount-1) ≤ tree.events.length) :
    (tree.events.length + tree.summaryRows)*r ≤ 2*(tree.events.length*r) := by
  have inner := inner_plus_one_eq_leaves tree
  have storage := stored_summary_rows checked
  have packedInner : r*tree.innerCount ≤ tree.events.length := by
    have exactInner : tree.leafCount-1=tree.innerCount := by omega
    simpa only [exactInner] using packed
  have words := Nat.mul_le_mul_right r (Nat.add_le_add_left (Nat.le_trans storage packedInner) tree.events.length)
  rw [← Nat.two_mul tree.events.length,Nat.mul_assoc] at words
  exact words

/-! ## From the depth meter to the two cost regimes

A row dot product is charged r coordinate operations. Scalar comparisons
and per-node control add constant factors when r>=1. Basis preparation
and effect/state reconstruction are not included in this query model.
-/
def packedBlockCount (r k : Nat) : Nat := (k-1)/r+1

def ceilBinaryHeight (blocks : Nat) : Nat :=
  if blocks ≤ 1 then 0 else (blocks-1).log2+1

theorem blocks_fit_in_chosen_height (blocks : Nat) : blocks ≤ 2^(ceilBinaryHeight blocks) := by
  unfold ceilBinaryHeight
  split
  · next short => simpa using short
  · next longer =>
    have fits : blocks-1 < 2^((blocks-1).log2+1) := Nat.lt_log2_self
    omega

theorem half_split_fits_next_height (blocks height : Nat)
    (balanced : blocks ≤ 2^(height+1)) :
    blocks/2 ≤ 2^height ∧ blocks-blocks/2 ≤ 2^height := by
  rw [Nat.pow_succ] at balanced
  have divIdentity := Nat.mod_add_div blocks 2
  have small := Nat.mod_lt blocks (by decide : 0<2)
  omega

private theorem log_two_monotone {a b : Nat} (bound : a ≤ b) : a.log2 ≤ b.log2 := by
  by_cases az : a=0
  · subst a; simp
  · have height : a < 2^(b.log2+1) := Nat.lt_of_le_of_lt bound Nat.lt_log2_self
    have small := (Nat.log2_lt az).mpr height
    omega

theorem packed_height_bound (r k : Nat) :
    ceilBinaryHeight (packedBlockCount r k) ≤ 1+(k/r).log2 := by
  unfold ceilBinaryHeight packedBlockCount
  split
  · omega
  · have quot := Nat.div_le_div_right (c := r) (show k-1 ≤ k by omega)
    have cost := log_two_monotone quot
    simp only [Nat.add_sub_cancel]
    omega

theorem canonical_block_count_gives_packing (r k : Nat) :
    r*(packedBlockCount r k-1) ≤ k := by
  simp only [packedBlockCount,Nat.add_sub_cancel]
  exact Nat.le_trans
    (Nat.mul_comm r ((k-1)/r) ▸ Nat.div_mul_le_self (k-1) r)
    (Nat.sub_le _ _)

theorem balanced_query_word_budget [IntModule Row] (hits : Row → Bool) {r : Nat}
    {t : Tree Row} (checked : WellFormed r t)
    (balanced : t.height ≤ ceilBinaryHeight (packedBlockCount r t.events.length)) :
    r*(query hits t).2 ≤ r*r*(2+(t.events.length/r).log2) := by
  have h := Nat.le_trans balanced (packed_height_bound r t.events.length)
  have h' : 1+t.height ≤ 2+(t.events.length/r).log2 := by omega
  calc
    r*(query hits t).2 ≤ r*(r*(1+t.height)) := Nat.mul_le_mul_left r (query_dot_tests hits checked)
    _ = r*r*(1+t.height) := (Nat.mul_assoc _ _ _).symm
    _ ≤ r*r*(2+(t.events.length/r).log2) := Nat.mul_le_mul_left _ h'

theorem fitting_block_linear_word_budget (hits : Row → Bool) (events : List (Event Row)) (r : Nat) :
    r*(countScan hits events).2 ≤ events.length*r := by
  rw [Nat.mul_comm events.length r]
  exact Nat.mul_le_mul_left r (scan_tests hits events)

theorem packed_tree_word_budget [IntModule Row] {r : Nat} {t : Tree Row}
    (checked : WellFormed r t)
    (blocks : t.leafCount = packedBlockCount r t.events.length) :
    (t.events.length + t.summaryRows)*r ≤ 2*(t.events.length*r) := by
  apply stored_word_bound checked
  rw [blocks]
  exact canonical_block_count_gives_packing r t.events.length

structure LexKey where
  lap : Nat
  pos : Nat

def StrictlyEarlier (a b : LexKey) : Prop :=
  a.lap < b.lap ∨ a.lap = b.lap ∧ a.pos < b.pos

/-- A zero at an equal lap is eligible only at a strictly earlier position.
    b is the original *exclusive* lap bound for this guard. -/
def zeroBound (b : Nat) (nonzeroKey : LexKey) (pos : Nat) : Nat :=
  min b (nonzeroKey.lap + if pos < nonzeroKey.pos then 1 else 0)

theorem zero_bound_is_exact (b : Nat) (nonzeroKey : LexKey) (lap pos : Nat) :
    lap < zeroBound b nonzeroKey pos ↔
      lap < b ∧ StrictlyEarlier ⟨lap,pos⟩ nonzeroKey := by
  simp only [zeroBound,StrictlyEarlier, Nat.lt_min]
  split <;> omega

def zeroBoundOr (b : Nat) (nonzeroKey : Option LexKey) (pos : Nat) : Nat :=
  match nonzeroKey with
  | none => b
  | some key => zeroBound b key pos

theorem zero_bound_or_is_exact (b : Nat) (nonzeroKey : Option LexKey) (lap pos : Nat) :
    lap < zeroBoundOr b nonzeroKey pos ↔
      lap < b ∧ ∀ key, nonzeroKey = some key → StrictlyEarlier ⟨lap,pos⟩ key := by
  cases nonzeroKey with
  | none => simp [zeroBoundOr]
  | some key =>
    rw [zeroBoundOr,zero_bound_is_exact]
    refine ⟨fun both => ⟨both.1,?_⟩,fun both => ⟨both.1,both.2 key rfl⟩⟩
    intro value eq
    have same := Option.some.inj eq
    rw [← same]
    exact both.2

/-- Candidate search can keep the certified first nonzero plus only
    zeros that can beat it. An identical key keeps the nonzero result. -/
theorem discard_later_zeros {Z N : LexKey → Prop} (firstN : LexKey)
    (seen : N firstN) (earliest : ∀ q, StrictlyEarlier q firstN → ¬ N q)
    (event : LexKey) (isEvent : Z event ∨ N event) :
    ∃ kept, (kept = firstN ∨ Z kept ∧ StrictlyEarlier kept firstN) ∧
      (Z kept ∨ N kept) ∧ (kept = event ∨ StrictlyEarlier kept event) := by
  classical
  by_cases before : StrictlyEarlier event firstN
  · refine ⟨event,Or.inr ⟨?_,before⟩,isEvent,Or.inl rfl⟩
    exact isEvent.resolve_right (earliest event before)
  · refine ⟨firstN,Or.inl rfl,Or.inr seen,?_⟩
    by_cases same : firstN = event
    · exact Or.inl same
    · right
      have ne : ¬ (event.lap=firstN.lap ∧ event.pos=firstN.pos) := by
        intro sameFields
        apply same
        cases firstN
        cases event
        simp_all
      unfold StrictlyEarlier at *
      omega

-- A two-row left block is certified quiet; visit only the right leaf.
example : query (fun x : Nat => x == 1)
    (.node [0] (.leaf [⟨0,0⟩,⟨1,0⟩]) (.leaf [⟨2,0⟩,⟨3,1⟩])) =
    (some 3,3) := by decide

-- At the nonzero lap, an equal or later position cannot replace it.
example : zeroBound 10 ⟨4,3⟩ 2 = 5 ∧ zeroBound 10 ⟨4,3⟩ 3 = 4 ∧
    zeroBound 10 ⟨4,3⟩ 7 = 4 := by decide

#print axioms BlockedNonzero.summary_quiet_iff_left_has_no_hit
#print axioms BlockedNonzero.exact_first_nonzero_and_all_zero
#print axioms BlockedNonzero.query_dot_tests
#print axioms BlockedNonzero.stored_word_bound
#print axioms BlockedNonzero.balanced_query_word_budget
#print axioms BlockedNonzero.fitting_block_linear_word_budget
#print axioms BlockedNonzero.packed_tree_word_budget
#print axioms BlockedNonzero.zero_bound_is_exact
#print axioms BlockedNonzero.zero_bound_or_is_exact
#print axioms BlockedNonzero.discard_later_zeros
end BlockedNonzero



namespace SodsRankTwo

def pow2 (n : Nat) : Int := 2 ^ n

theorem pow2_ne_zero (n : Nat) : pow2 n ≠ 0 :=
  Int.ne_of_gt (Int.pow_pos (by decide : (0 : Int) < 2))

theorem pow2_succ (n : Nat) : pow2 (n+1) = pow2 n * 2 := Int.pow_succ 2 n

theorem pow2_add (i j : Nat) : pow2 (i+j) = pow2 i * pow2 j := Int.pow_add 2 i j

theorem pow2_dvd_pow2 {i j : Nat} (h : i ≤ j) : pow2 i ∣ pow2 j := by
  refine ⟨pow2 (j-i), ?_⟩
  have hsum : j = i + (j-i) := by omega
  calc
    pow2 j = pow2 (i + (j-i)) := congrArg pow2 hsum
    _ = pow2 i * pow2 (j-i) := pow2_add i (j-i)

theorem odd_cancel {u z : Int} (hu : u % 2 = 1) (b : Nat) :
    pow2 b ∣ u * z ↔ pow2 b ∣ z := by
  constructor
  · induction b generalizing z with
    | zero => intro _; exact Int.one_dvd _
    | succ b ih =>
      intro hz
      have h2 : (2:Int) ∣ u*z := Int.dvd_trans (pow2_dvd_pow2 (i:=1) (j:=b+1) (by omega)) hz
      have h2z : (2:Int) ∣ z := by
        rw [Int.dvd_iff_emod_eq_zero] at h2 ⊢
        rwa [Int.mul_emod, hu, Int.one_mul, Int.emod_emod] at h2
      obtain ⟨a, ha⟩ := h2z
      rw [ha, Int.mul_left_comm u 2, pow2_succ, Int.mul_comm (pow2 b) 2] at hz
      have hs : pow2 b ∣ u*a :=
        (Int.mul_dvd_mul_iff_left (by decide : (2 : Int) ≠ 0)).mp hz
      have hd := ih hs
      rw [ha, pow2_succ, Int.mul_comm (pow2 b) 2]
      exact Int.mul_dvd_mul_left 2 hd
  · exact Int.dvd_mul_of_dvd_right

theorem scale_to_effective_width (w b v : Nat) (hb : b ≤ w) (z : Int) :
    pow2 w ∣ pow2 (w-b) * (pow2 v * z) ↔ pow2 (b-v) ∣ z := by
  have hsum : w = (w-b)+b := by omega
  have houter : pow2 w = pow2 (w-b)*pow2 b := by
    calc
      pow2 w = pow2 ((w-b)+b) := congrArg pow2 hsum
      _ = _ := pow2_add (w-b) b
  rw [houter, Int.mul_dvd_mul_iff_left (pow2_ne_zero _)]
  by_cases h : v ≤ b
  · have binn : b = v+(b-v) := by omega
    have hin : pow2 b = pow2 v * pow2 (b-v) := by
      calc
        pow2 b = pow2 (v+(b-v)) := congrArg pow2 binn
        _ = _ := pow2_add v (b-v)
    rw [hin, Int.mul_dvd_mul_iff_left (pow2_ne_zero _)]
  · have hh : b-v = 0 := by omega
    rw [hh]
    exact ⟨fun _ => Int.one_dvd _, fun _ =>
      Int.dvd_mul_of_dvd_left (pow2_dvd_pow2 (by omega : b ≤ v))⟩

theorem slope_condition {a0 a1 s x y : Int} (v b : Nat)
    (hu : a1 % 2 = 1) (hs : pow2 b ∣ a0+a1*s) :
    pow2 (b-v) ∣ a0*x + a1*y ↔ pow2 (b-v) ∣ y - s*x := by
  have hlarge : pow2 (b-v) ∣ (a0+a1*s)*x :=
    Int.dvd_mul_of_dvd_left (Int.dvd_trans (pow2_dvd_pow2 (Nat.sub_le ..)) hs)
  have heq : (a0+a1*s)*x + a1*(y-s*x) = a0*x + a1*y := by
    simp only [Int.add_mul, Int.mul_sub, Int.mul_assoc]
    omega
  constructor
  · intro h
    have h' := Int.dvd_sub h hlarge
    have hh : a0*x + a1*y - (a0+a1*s)*x = a1*(y-s*x) := by omega
    rw [hh] at h'
    exact (odd_cancel hu _).mp h'
  · intro h
    rw [← heq]
    exact Int.dvd_add hlarge ((odd_cancel hu _).mpr h)

theorem impossible_slope {a0 a1 x y : Int} {p : Nat} (hp : 0 < p)
    (ha0 : a0 % 2 = 1) (ha1 : a1 % 2 = 0) (hx : x % 2 = 1) :
    ¬ pow2 p ∣ a0*x + a1*y := by
  intro h
  have h2 : (2:Int) ∣ a0*x + a1*y :=
    Int.dvd_trans (pow2_dvd_pow2 (i:=1) (by omega)) h
  rw [Int.dvd_iff_emod_eq_zero, Int.add_emod, Int.mul_emod a0 x,
    Int.mul_emod a1 y, ha0, ha1, hx] at h2
  simp at h2

/-- A constraint on the slope y/x. A zero-bit class contains every slope. -/
structure Class where
  bits : Nat
  center : Int
  deriving DecidableEq, Repr

def Class.Holds (c : Class) (x y : Int) : Prop := pow2 c.bits ∣ y-c.center*x

instance (c : Class) (x y : Int) : Decidable (c.Holds x y) :=
  inferInstanceAs (Decidable (pow2 c.bits ∣ y-c.center*x))

/-- The first class is contained in the second. -/
def Class.Refines (a b : Class) : Prop :=
  b.bits ≤ a.bits ∧ pow2 b.bits ∣ a.center-b.center

theorem Class.refines_refl (a : Class) : a.Refines a :=
  ⟨Nat.le_refl _, by simp⟩

theorem Class.refines_trans {a b c : Class} (h₁ : a.Refines b) (h₂ : b.Refines c) :
    a.Refines c := by
  refine ⟨Nat.le_trans h₂.1 h₁.1, ?_⟩
  have hd := Int.dvd_add (Int.dvd_trans (pow2_dvd_pow2 h₂.1) h₁.2) h₂.2
  have he : a.center-b.center + (b.center-c.center) = a.center-c.center := by omega
  rw [he] at hd
  exact hd

theorem Class.holds_lower {a b : Class} {x y : Int} (hr : a.Refines b) (h : a.Holds x y) :
    b.Holds x y := by
  have hd := Int.dvd_add (Int.dvd_trans (pow2_dvd_pow2 hr.1) h) (Int.dvd_mul_of_dvd_left hr.2 (c:=x))
  have he : (y-a.center*x) + (a.center-b.center)*x = y-b.center*x := by
    rw [Int.sub_mul]
    omega
  rw [he] at hd
  exact hd

def Class.Compatible (a b : Class) : Prop :=
  pow2 (min a.bits b.bits) ∣ b.center-a.center

instance (a b : Class) : Decidable (a.Compatible b) :=
  inferInstanceAs (Decidable (pow2 (min a.bits b.bits) ∣ b.center-a.center))

theorem Class.right_refines {a b : Class} (h : a.Compatible b) (hle : a.bits ≤ b.bits) :
    b.Refines a :=
  ⟨hle, by simpa only [Class.Compatible, Nat.min_eq_left hle] using h⟩

theorem Class.left_refines {a b : Class} (h : a.Compatible b) (hle : b.bits ≤ a.bits) :
    a.Refines b := by
  refine ⟨hle, ?_⟩
  have hh : pow2 b.bits ∣ b.center-a.center := by simpa only [Class.Compatible, Nat.min_eq_right hle] using h
  have hn := Int.dvd_neg.mpr hh
  have he : -(b.center-a.center) = a.center-b.center := by omega
  rwa [he] at hn

theorem Class.compatible_of_two_holds {a b : Class} {x y : Int} (hx : x % 2 = 1)
    (ha : a.Holds x y) (hb : b.Holds x y) : a.Compatible b := by
  have hd := Int.dvd_sub (Int.dvd_trans (pow2_dvd_pow2 (Nat.min_le_left ..)) ha)
    (Int.dvd_trans (pow2_dvd_pow2 (Nat.min_le_right ..)) hb)
  have he : (y-a.center*x) - (y-b.center*x) = x*(b.center-a.center) := by
    rw [Int.mul_sub, Int.mul_comm x b.center, Int.mul_comm x a.center]
    omega
  rw [he] at hd
  exact (odd_cancel hx _).mp hd

theorem Class.accept_agrees {a b : Class} (h : a.Refines b) (x y : Int) :
    pow2 b.bits ∣ y-a.center*x ↔ b.Holds x y := by
  constructor
  · intro hh
    exact (Class.holds_lower
      (a := ⟨b.bits,a.center⟩) (b:=b) ⟨Nat.le_refl _, h.2⟩ hh)
  · intro hh
    refine Class.holds_lower (a:=b) (b:=⟨b.bits,a.center⟩) ⟨Nat.le_refl _, ?_⟩ hh
    have hd := Int.dvd_neg.mpr h.2
    have he : -(a.center-b.center) = b.center-a.center := by omega
    rwa [he] at hd

inductive Constraint where
  | cls (c : Class)
  | impossible
  deriving Repr

def Constraint.Holds (t : Constraint) (x y : Int) : Prop :=
  match t with
  | .cls c => c.Holds x y
  | .impossible => False

instance (t : Constraint) (x y : Int) : Decidable (t.Holds x y) := by
  cases t with
  | cls c => exact inferInstanceAs (Decidable (c.Holds x y))
  | impossible => exact inferInstanceAs (Decidable False)

structure Event where
  rank : Nat
  constraint : Constraint
  deriving Repr

structure Breakpoint where
  rank : Nat
  bits : Nat
  deriving Repr

structure Summary where
  final : Class
  records : List Breakpoint
  terminal : Option Nat
  deriving Repr

def firstDirect (x y : Int) : List Event → Option Nat
  | [] => none
  | e :: es => if e.constraint.Holds x y then firstDirect x y es else some e.rank

/-- Offline summary for one valuation stratum. Prep here is the direct scan
    for this stratum; it is not the separate fused all-strata preprocessor. -/
def summarize (current : Class) : List Event → Summary
  | [] => ⟨current, [], none⟩
  | ⟨rank, .impossible⟩ :: _ => ⟨current, [], some rank⟩
  | ⟨rank, .cls c⟩ :: es =>
    if current.Compatible c then
      if current.bits < c.bits then
        let next := summarize c es
        { next with records := ⟨rank,c.bits⟩ :: next.records }
      else
        summarize current es
    else
      ⟨current, [], some rank⟩

def byResidue (z : Int) (terminal : Option Nat) : List Breakpoint → Option Nat
  | [] => terminal
  | p :: ps => if pow2 p.bits ∣ z then byResidue z terminal ps else some p.rank

def Summary.read (s : Summary) (x y : Int) : Option Nat :=
  byResidue (y-s.final.center*x) s.terminal s.records

theorem summarize_refines (current : Class) (es : List Event) :
    (summarize current es).final.Refines current := by
  induction es generalizing current with
  | nil => exact Class.refines_refl current
  | cons e es ih =>
    cases e with
    | mk rank constraint =>
      cases constraint with
      | impossible => exact Class.refines_refl current
      | cls c =>
        by_cases h : current.Compatible c
        · by_cases hh : current.bits < c.bits
          · simp only [summarize, h, hh, if_true]
            exact Class.refines_trans (ih c) (Class.right_refines h (Nat.le_of_lt hh))
          · simpa only [summarize, h, hh, if_true, if_false] using ih current
        · simpa only [summarize, h, if_false] using Class.refines_refl current

/-- Earlier rows are zero throughout the supplied current class. The compiler
    preserves the first nonzero row, including an incompatible terminal. -/
theorem summarize_first (x y : Int) (hx : x % 2 = 1)
    (current : Class) (es : List Event) (hc : current.Holds x y) :
    (summarize current es).read x y = firstDirect x y es := by
  induction es generalizing current with
  | nil => rfl
  | cons e es ih =>
    cases e with
    | mk rank constraint =>
      cases constraint with
      | impossible => simp [summarize, Summary.read, byResidue, firstDirect, Constraint.Holds]
      | cls c =>
        by_cases h : current.Compatible c
        · by_cases hh : current.bits < c.bits
          · have hag := Class.accept_agrees (summarize_refines c es) x y
            rw [firstDirect]
            change _ = (if c.Holds x y then firstDirect x y es else some rank)
            simp only [summarize, h, hh, if_true, Summary.read, byResidue]
            simp only [hag]
            by_cases he : c.Holds x y
            · simpa only [he, if_true] using ih c he
            · simp only [he, if_false]
          · have he := Class.holds_lower (Class.left_refines h (Nat.le_of_not_lt hh)) hc
            simpa only [summarize, h, hh, if_true, if_false, firstDirect, Constraint.Holds, he] using ih current hc
        · have he : ¬c.Holds x y := fun hb => h (Class.compatible_of_two_holds hx hc hb)
          simp only [summarize, h, if_false, Summary.read, byResidue, firstDirect, Constraint.Holds, he]

def rootClass : Class := ⟨0,0⟩

theorem compile_first_nonzero (x y : Int) (hx : x % 2 = 1) (es : List Event) :
    (summarize rootClass es).read x y = firstDirect x y es :=
  summarize_first x y hx rootClass es (Int.one_dvd _)

/-- Executable specification of saturating ctz, not a constant-time
    implementation. A word target can substitute its ctz and clamp to p. -/
def cappedOrder (z : Int) : Nat → Nat
  | 0 => 0
  | p+1 => if pow2 (p+1) ∣ z then p+1 else cappedOrder z p

theorem cappedOrder_le (z : Int) (p : Nat) : cappedOrder z p ≤ p := by
  induction p with
  | zero => exact Nat.le_refl _
  | succ p ih =>
    by_cases h : pow2 (p+1) ∣ z
    · simp [cappedOrder, h]
    · simp only [cappedOrder, h, if_false]
      omega

theorem cappedOrder_correct {z : Int} {b p : Nat} (hb : b ≤ p) :
    b ≤ cappedOrder z p ↔ pow2 b ∣ z := by
  induction p with
  | zero =>
    have hz : b = 0 := by omega
    subst b
    simp [cappedOrder, pow2]
  | succ p ih =>
    by_cases h : pow2 (p+1) ∣ z
    · simp only [cappedOrder, h, if_true]
      exact ⟨fun hle => Int.dvd_trans (pow2_dvd_pow2 hle) h, fun _ => hb⟩
    · simp only [cappedOrder, h, if_false]
      by_cases he : b ≤ p
      · exact ih he
      · have hbe : b = p+1 := by omega
        have hlt := cappedOrder_le z p
        subst b
        exact ⟨fun hf => False.elim (by omega), fun hd => False.elim (h hd)⟩

def byDepth (v : Nat) (terminal : Option Nat) : List Breakpoint → Option Nat
  | [] => terminal
  | b :: bs => if b.bits ≤ v then byDepth v terminal bs else some b.rank

theorem residue_to_depth {z : Int} (p : Nat) (terminal : Option Nat) (records : List Breakpoint)
    (h : ∀ r ∈ records, r.bits ≤ p) :
    byDepth (cappedOrder z p) terminal records = byResidue z terminal records := by
  induction records with
  | nil => rfl
  | cons r rs ih =>
    have hh := h r (List.mem_cons_self ..)
    have hrec := ih (fun t ht => h t (List.mem_cons_of_mem _ ht))
    simp only [byDepth, byResidue, cappedOrder_correct hh, hrec]

/-- An executable array for the hot table, built by the reference method.
    This construction uses a scan per table entry. A linear fill or fused
    conflict-threshold precomputation is a separate build optimization. -/
def Summary.table (s : Summary) (p : Nat) : Array (Option Nat) :=
  Array.ofFn (n:=p+1) (fun i => byDepth i.val s.terminal s.records)

/-- The only query-time work here is one indexed read. Compute z with the
    precomputed final center, then supply its capped valuation. -/
def readTable (table : Array (Option Nat)) (valuation : Nat) : Option Nat :=
  (table[valuation]?).join

theorem Summary.table_correct (s : Summary) (p : Nat) (x y : Int)
    (h : ∀ r ∈ s.records, r.bits ≤ p) :
    readTable (s.table p) (cappedOrder (y-s.final.center*x) p) = s.read x y := by
  have hlt : cappedOrder (y-s.final.center*x) p < p+1 :=
    Nat.lt_succ_of_le (cappedOrder_le _ _)
  rw [readTable, Summary.table, Array.getElem?_ofFn, dif_pos hlt]
  exact residue_to_depth p s.terminal s.records h

/-- This valuation contract permits substituting a word ctz for the
    reference evaluator. It does not assert a cost for unbounded integers. -/
theorem Summary.table_of_valuation (s : Summary) (p ν : Nat) (x y : Int)
    (h : ∀ r ∈ s.records, r.bits ≤ p) (hν : ν ≤ p)
    (certificate : ∀ b ≤ p, b ≤ ν ↔ pow2 b ∣ y-s.final.center*x) :
    readTable (s.table p) ν = s.read x y := by
  let z := y-s.final.center*x
  have hh : ν = cappedOrder z p := by
    apply Nat.le_antisymm
    · exact (cappedOrder_correct hν).mpr ((certificate ν hν).mp (Nat.le_refl _))
    · exact (certificate _ (cappedOrder_le z p)).mpr
        ((cappedOrder_correct (cappedOrder_le z p)).mp (Nat.le_refl _))
  rw [hh]
  exact s.table_correct p x y h

def Constraint.Within (t : Constraint) (p : Nat) : Prop :=
  match t with
  | .impossible => True
  | .cls c => c.bits ≤ p

theorem summarize_bounded (p : Nat) (current : Class) (es : List Event)
    (h : ∀ e ∈ es, e.constraint.Within p) :
    ∀ r ∈ (summarize current es).records, r.bits ≤ p := by
  induction es generalizing current with
  | nil => simp [summarize]
  | cons e es ih =>
    have hrest := fun e' he' => h e' (List.mem_cons_of_mem _ he')
    cases e with
    | mk rank constraint =>
      cases constraint with
      | impossible => simp [summarize]
      | cls c =>
        by_cases hc : current.Compatible c
        · by_cases hd : current.bits < c.bits
          · simp only [summarize, hc, hd, if_true]
            intro r hm
            cases List.mem_cons.mp hm with
            | inl hre =>
              subst r
              exact h ⟨rank,.cls c⟩ (List.mem_cons_self ..)
            | inr htail => exact ih c hrest r htail
          · simpa only [summarize, hc, hd, if_true, if_false] using ih current hrest
        · simp [summarize, hc]

/-- A row is 2^(w-width) times the primitive coefficients. The supplied slope
    is a checked modular inverse product, not a runtime divide. A missing
    slope certifies that the coefficient of the other axis is even. -/
structure NormalizedRow where
  rank : Nat
  width : Nat
  a₀ : Int
  a₁ : Int
  slope : Option Int
  deriving Repr

def NormalizedRow.Certified (e : NormalizedRow) : Prop :=
  match e.slope with
  | some s => e.a₁ % 2 = 1 ∧ pow2 e.width ∣ e.a₀ + e.a₁*s
  | none => e.a₀ % 2 = 1 ∧ e.a₁ % 2 = 0

def NormalizedRow.asEvent (e : NormalizedRow) (v : Nat) : Event :=
  ⟨e.rank, if e.width ≤ v then .cls rootClass else
    match e.slope with
    | some s => .cls ⟨e.width-v,s⟩
    | none => .impossible⟩

def NormalizedRow.fullValue (e : NormalizedRow) (w v : Nat) (x y : Int) : Int :=
  let qx := pow2 v*x
  let qy := pow2 v*y
  pow2 (w-e.width)*(e.a₀*qx + e.a₁*qy)

theorem NormalizedRow.exact (e : NormalizedRow) (w v : Nat) (x y : Int)
    (hx : x % 2 = 1) (hw : e.width ≤ w) (hc : e.Certified) :
    (e.asEvent v).constraint.Holds x y ↔ pow2 w ∣ e.fullValue w v x y := by
  have hassoc : e.a₀*(pow2 v*x) + e.a₁*(pow2 v*y) = pow2 v*(e.a₀*x+e.a₁*y) := by
    rw [Int.mul_left_comm e.a₀, Int.mul_left_comm e.a₁, Int.mul_add]
  simp only [NormalizedRow.fullValue, hassoc, scale_to_effective_width w e.width v hw]
  by_cases hh : e.width ≤ v
  · have hb : e.width-v = 0 := by omega
    simp [NormalizedRow.asEvent, Constraint.Holds, hh, rootClass, Class.Holds, pow2, hb]
  · cases hs : e.slope with
    | none =>
      have hc' : e.a₀ % 2 = 1 ∧ e.a₁ % 2 = 0 := by simpa [NormalizedRow.Certified, hs] using hc
      simp [NormalizedRow.asEvent, Constraint.Holds, hh, hs, impossible_slope (by omega : 0<e.width-v) hc'.1 hc'.2 hx]
    | some s =>
      have hc' : e.a₁ % 2 = 1 ∧ pow2 e.width ∣ e.a₀+e.a₁*s := by
        simpa [NormalizedRow.Certified, hs] using hc
      simpa [NormalizedRow.asEvent, Constraint.Holds, Class.Holds, hh, hs] using
        (slope_condition (x:=x) (y:=y) v e.width hc'.1 hc'.2).symm

theorem NormalizedRow.within (e : NormalizedRow) (w v : Nat) (hw : e.width ≤ w) :
    (e.asEvent v).constraint.Within (w-v) := by
  by_cases hv : e.width ≤ v
  · simp [NormalizedRow.asEvent, Constraint.Within, hv, rootClass]
  · cases hs : e.slope with
    | none => simp [NormalizedRow.asEvent, Constraint.Within, hv, hs]
    | some s =>
      simp only [NormalizedRow.asEvent, Constraint.Within, hv, if_false, hs]
      exact Nat.sub_le_sub_right hw v

def rowsDirect (w v : Nat) (x y : Int) : List NormalizedRow → Option Nat
  | [] => none
  | e :: es =>
    if pow2 w ∣ e.fullValue w v x y then rowsDirect w v x y es else some e.rank

theorem rowsDirect_eq (w v : Nat) (x y : Int) (hx : x % 2 = 1) (rows : List NormalizedRow)
    (hr : ∀ e ∈ rows, e.width ≤ w ∧ e.Certified) :
    firstDirect x y (rows.map (fun e => e.asEvent v)) = rowsDirect w v x y rows := by
  induction rows with
  | nil => rfl
  | cons e es ih =>
    have he := hr e (List.mem_cons_self ..)
    have ih' := ih (fun e' h' => hr e' (List.mem_cons_of_mem _ h'))
    simp only [List.map, firstDirect, rowsDirect, e.exact w v x y hx he.1 he.2, ih']
    rfl

/-- End-to-end query for one stratum, for a certified odd pivot x after
    removing the common power of two in the entry observation. -/
theorem rank_two_query (w v : Nat) (x y : Int) (hx : x % 2 = 1) (rows : List NormalizedRow)
    (hr : ∀ e ∈ rows, e.width ≤ w ∧ e.Certified) :
    let s := summarize rootClass (rows.map (fun e => e.asEvent v))
    readTable (s.table (w-v)) (cappedOrder (y-s.final.center*x) (w-v)) = rowsDirect w v x y rows := by
  dsimp only
  have hb : ∀ e ∈ rows.map (fun e => e.asEvent v), e.constraint.Within (w-v) := by
    intro e he
    obtain ⟨r, hmem, rfl⟩ := List.mem_map.mp he
    exact r.within w v (hr r hmem).1
  rw [Summary.table_correct _ _ x y (summarize_bounded _ _ _ hb),
    compile_first_nonzero x y hx, rowsDirect_eq w v x y hx rows hr]


/-- The active precision in a valuation stratum if a winning class has
    already been found. Inactive centers are canonicalized to zero. -/
def Class.trim (c : Class) (v : Nat) : Class :=
  if c.bits ≤ v then rootClass else ⟨c.bits-v,c.center⟩

theorem Class.trim_bits (c : Class) (v : Nat) : (c.trim v).bits = c.bits-v := by
  by_cases h : c.bits ≤ v
  · simp [Class.trim, h, Nat.sub_eq_zero_of_le h, rootClass]
  · simp [Class.trim, h]

/-- Earliest compatibility threshold, computed once at the untrimmed
    precision; for smaller input valuations the two active classes clash. -/
def Class.conflictBelow (a b : Class) : Nat :=
  let m := min a.bits b.bits
  m - cappedOrder (b.center-a.center) m

theorem min_sub_right (a b v : Nat) : min (a-v) (b-v) = min a b - v := by
  by_cases h : a ≤ b
  · rw [Nat.min_eq_left h, Nat.min_eq_left (Nat.sub_le_sub_right h v)]
  · have h' : b ≤ a := by omega
    rw [Nat.min_eq_right h', Nat.min_eq_right (Nat.sub_le_sub_right h' v)]

theorem Class.trim_compatible_iff (a b : Class) (v : Nat) :
    (a.trim v).Compatible (b.trim v) ↔ a.conflictBelow b ≤ v := by
  let m := min a.bits b.bits
  have hcm : a.conflictBelow b ≤ m := Nat.sub_le ..
  by_cases ha : a.bits ≤ v
  · have hm : m ≤ v := Nat.le_trans (Nat.min_le_left ..) ha
    have hzero : min (a.trim v).bits (b.trim v).bits = 0 := by
      simp [Class.trim, ha, rootClass]
    unfold Class.Compatible
    rw [hzero]
    exact ⟨fun _ => Nat.le_trans hcm hm, fun _ => Int.one_dvd _⟩
  · by_cases hb : b.bits ≤ v
    · have hm : m ≤ v := Nat.le_trans (Nat.min_le_right ..) hb
      have hzero : min (a.trim v).bits (b.trim v).bits = 0 := by
        simp [Class.trim, hb, rootClass]
      unfold Class.Compatible
      rw [hzero]
      exact ⟨fun _ => Nat.le_trans hcm hm, fun _ => Int.one_dvd _⟩
    · unfold Class.Compatible
      simp only [Class.trim, ha, hb, if_false, min_sub_right]
      rw [← cappedOrder_correct (z := b.center-a.center) (p := m) (b := m-v) (Nat.sub_le _ _)]
      change m-v ≤ cappedOrder (b.center-a.center) m ↔ m-cappedOrder (b.center-a.center) m ≤ v
      omega

private def shortExamples : List NormalizedRow := [
  ⟨0, 2, 0, 1, some 0⟩,
  ⟨1, 5, -4, 1, some 4⟩,
  ⟨2, 6, -3, 1, some 3⟩,
  ⟨3, 8, 1, 2, none⟩]

private def demo (w v : Nat) (x y : Int) (rows : List NormalizedRow) : Option Nat :=
  let s := summarize rootClass (rows.map (fun e => e.asEvent v))
  readTable (s.table (w-v)) (cappedOrder (y-s.final.center*x) (w-v))

example : demo 8 0 1 1 shortExamples = some 0 := by decide
example : demo 8 0 1 0 shortExamples = some 1 := by decide
example : demo 8 0 1 4 shortExamples = some 2 := by decide
example : demo 8 2 3 12 shortExamples = some 2 := by decide
example : demo 8 0 1 4 (shortExamples.take 2) = none := by decide
example : demo 8 7 1 4 (shortExamples.drop 3) = some 3 := by decide
example : demo 8 8 1 4 shortExamples = none := by decide

#print axioms rank_two_query
#print axioms Summary.table_of_valuation
#print axioms Class.trim_compatible_iff

/-- One event in an untrimmed offline scan. The chronological position is
    the order in the list; rank is an opaque identifier returned to the caller. -/
structure MasterEntry where
  rank : Nat
  conflictBelow : Nat
  prior : Class
  promoted : Option Class
  deriving Repr

structure Master where
  tail : Class
  entries : List MasterEntry
  deriving Repr

/-- Scan once, retaining only the strongest raw width as the current class.
    Even a row that is contradictory in some strata can become the strongest
    in the remaining strata. The first conflict in each stratum cuts it off. -/
def buildMaster (current : Class) : List NormalizedRow → Master
  | [] => ⟨current,[]⟩
  | e :: es =>
    match e.slope with
    | none =>
      let rest := buildMaster current es
      { rest with entries := ⟨e.rank,e.width,current,none⟩ :: rest.entries }
    | some slope =>
      let c : Class := ⟨e.width,slope⟩
      if current.bits < c.bits then
        let rest := buildMaster c es
        { rest with entries := ⟨e.rank,current.conflictBelow c,current,some c⟩ :: rest.entries }
      else
        let rest := buildMaster current es
        { rest with entries := ⟨e.rank,current.conflictBelow c,current,none⟩ :: rest.entries }

/-- Reference projection of the shared scan at valuation v. The thresholds
    do not depend on v. This list projection is not the suffix-min array
    that would make all conflict lookups constant-time. -/
def projectMaster (tail : Class) (v : Nat) : List MasterEntry → Summary
  | [] => ⟨tail.trim v,[],none⟩
  | e :: es =>
    if e.conflictBelow ≤ v then
      let rest := projectMaster tail v es
      match e.promoted with
      | none => rest
      | some c =>
        if v < c.bits then
          { rest with records := ⟨e.rank,c.bits-v⟩ :: rest.records }
        else rest
    else
      ⟨e.prior.trim v,[],some e.rank⟩

def Master.project (m : Master) (v : Nat) : Summary := projectMaster m.tail v m.entries

theorem project_buildMaster (current : Class) (v : Nat) (rows : List NormalizedRow) :
    (buildMaster current rows).project v =
      summarize (current.trim v) (rows.map (fun e => e.asEvent v)) := by
  induction rows generalizing current with
  | nil => rfl
  | cons e es ih =>
    cases hs : e.slope with
    | none =>
      by_cases hv : e.width ≤ v
      · have hcompat : (current.trim v).Compatible rootClass := by
          simp [Class.Compatible, rootClass, pow2]
        have hno : ¬(current.trim v).bits < rootClass.bits := Nat.not_lt_zero _
        have he : e.asEvent v = ⟨e.rank,.cls rootClass⟩ := by simp [NormalizedRow.asEvent, hv]
        simpa only [buildMaster, hs, Master.project, projectMaster, hv, if_true,
          List.map, he, summarize, hcompat, hno, if_false] using ih current
      · simp [buildMaster, hs, Master.project, projectMaster, hv, NormalizedRow.asEvent, summarize]
    | some s =>
      let c : Class := ⟨e.width,s⟩
      have he : e.asEvent v = ⟨e.rank,.cls (c.trim v)⟩ := by
        by_cases h : e.width ≤ v <;> simp [NormalizedRow.asEvent, hs, Class.trim, c, h]
      rw [List.map, he]
      have heq := Class.trim_compatible_iff current c v
      by_cases hr : current.bits < e.width
      · by_cases hf : current.conflictBelow c ≤ v
        · have hc := heq.mpr hf
          by_cases hv : v < e.width
          · have hmore : (current.trim v).bits < (c.trim v).bits := by
              rw [Class.trim_bits, Class.trim_bits]
              change current.bits-v < e.width-v
              omega
            have hi := ih c
            simp only [Master.project, c] at hi
            simp only [c] at hf
            simp only [buildMaster, hs, hr, if_true, Master.project, projectMaster, hf, hv]
            change _ = summarize (current.trim v) (⟨e.rank,.cls (c.trim v)⟩ :: _)
            rw [hi]
            simp only [summarize, hc, hmore, if_true]
            rw [Class.trim_bits]
          · have hv' : e.width ≤ v := by omega
            have ha' : current.bits ≤ v := by omega
            have hsame : c.trim v = current.trim v := by simp [Class.trim, c, hv', ha']
            have hmore : ¬(current.trim v).bits < (c.trim v).bits := by rw [hsame]; omega
            have hi := ih c
            simp only [Master.project, c] at hi
            simp only [c] at hf
            simp only [buildMaster, hs, hr, if_true, Master.project, projectMaster, hf, hv, if_false]
            change _ = summarize (current.trim v) (⟨e.rank,.cls (c.trim v)⟩ :: _)
            simp only [summarize, hc, hmore, if_true, if_false]
            simp only [c] at hsame
            simpa only [hsame] using hi
        · have hc : ¬(current.trim v).Compatible (c.trim v) := fun h => hf (heq.mp h)
          simp only [c] at hf
          simp only [buildMaster, hs, hr, if_true, Master.project, projectMaster, hf, if_false]
          change _ = summarize (current.trim v) (⟨e.rank,.cls (c.trim v)⟩ :: _)
          simp only [summarize, hc, if_false]
      · by_cases hf : current.conflictBelow c ≤ v
        · have hc := heq.mpr hf
          have hmore : ¬(current.trim v).bits < (c.trim v).bits := by
            rw [Class.trim_bits, Class.trim_bits]
            change ¬ (current.bits-v < e.width-v)
            omega
          simp only [c] at hf
          simp only [buildMaster, hs, hr, if_false, if_true, Master.project, projectMaster, hf]
          change _ = summarize (current.trim v) (⟨e.rank,.cls (c.trim v)⟩ :: _)
          simpa only [summarize, hc, hmore, if_true, if_false, Master.project] using ih current
        · have hc : ¬(current.trim v).Compatible (c.trim v) := fun h => hf (heq.mp h)
          simp only [c] at hf
          simp only [buildMaster, hs, hr, if_false, Master.project, projectMaster, hf]
          change _ = summarize (current.trim v) (⟨e.rank,.cls (c.trim v)⟩ :: _)
          simp only [summarize, hc, if_false]

theorem master_rank_two_query (w v : Nat) (x y : Int) (hx : x % 2 = 1) (rows : List NormalizedRow)
    (hr : ∀ e ∈ rows, e.width ≤ w ∧ e.Certified) :
    let s := (buildMaster rootClass rows).project v
    readTable (s.table (w-v)) (cappedOrder (y-s.final.center*x) (w-v)) = rowsDirect w v x y rows := by
  dsimp only
  rw [project_buildMaster]
  have hr0 : rootClass.trim v = rootClass := by simp [Class.trim, rootClass]
  rw [hr0]
  exact rank_two_query w v x y hx rows hr

#print axioms project_buildMaster
#print axioms master_rank_two_query

/-- Entries with threshold larger than the common valuation contradict the
    previous zero constraints. Retain their storage index separately from
    the external rank label. -/
def firstTagged (accept : MasterEntry → Bool) (i : Nat) :
    List MasterEntry → Option (Nat × MasterEntry)
  | [] => none
  | e :: es => if accept e then some (i,e) else firstTagged accept (i+1) es

def earlier (a b : Option (Nat × MasterEntry)) : Option (Nat × MasterEntry) :=
  match a,b with
  | none,b => b
  | a,none => a
  | some (i,e),some (j,f) => if i ≤ j then some (i,e) else some (j,f)

theorem firstTagged_lower (accept : MasterEntry → Bool) (i : Nat)
    (es : List MasterEntry) (got : Nat × MasterEntry)
    (h : firstTagged accept i es = some got) : i ≤ got.1 := by
  induction es generalizing i with
  | nil => simp [firstTagged] at h
  | cons e es ih =>
    by_cases hh : accept e = true
    · simp [firstTagged, hh] at h
      have he := congrArg Prod.fst h
      omega
    · simp only [firstTagged, hh] at h
      have hl := ih (i+1) h
      omega

theorem firstTagged_union (p q : MasterEntry → Bool) (i : Nat) (es : List MasterEntry) :
    firstTagged (fun e => p e || q e) i es =
      earlier (firstTagged p i es) (firstTagged q i es) := by
  induction es generalizing i with
  | nil => rfl
  | cons e es ih =>
    cases hp : p e <;> cases hq : q e
    · simpa [firstTagged,hp,hq] using ih (i+1)
    · cases hg : firstTagged p (i+1) es with
      | none => simp [firstTagged, hp, hq, hg, earlier]
      | some g =>
        cases g with
        | mk j f =>
          have hl := firstTagged_lower p (i+1) es (j,f) hg
          have hx : ¬j ≤ i := by omega
          simp [firstTagged, hp, hq, hg, earlier, hx]
    · cases hg : firstTagged q (i+1) es with
      | none => simp [firstTagged, hp, hq, hg, earlier]
      | some g =>
        cases g with
        | mk j f =>
          have hl := firstTagged_lower q (i+1) es (j,f) hg
          have hx : i ≤ j := by omega
          simp [firstTagged, hp, hq, hg, earlier, hx]
    · simp [firstTagged, hp, hq, earlier]

def conflictTest (v : Nat) (e : MasterEntry) : Bool := decide (v < e.conflictBelow)

def widthTest (h : Nat) (e : MasterEntry) : Bool :=
  match e.promoted with
  | none => false
  | some c => decide (h < c.bits)

def getCenter (tail : Class) (v : Nat) : List MasterEntry → Class
  | [] => tail.trim v
  | e :: es => if e.conflictBelow ≤ v then getCenter tail v es else e.prior.trim v

theorem center_projection (tail : Class) (v : Nat) (es : List MasterEntry) :
    (projectMaster tail v es).final = getCenter tail v es := by
  induction es with
  | nil => rfl
  | cons e es ih =>
    by_cases hc : e.conflictBelow ≤ v
    · cases hp : e.promoted with
      | none => simpa only [projectMaster, getCenter, hc, if_true, hp] using ih
      | some c =>
        by_cases hw : v < c.bits <;>
          simpa only [projectMaster, getCenter, hc, if_true, hp, hw, if_false] using ih
    · simp only [projectMaster, getCenter, hc, if_false]

def idOf (o : Option (Nat × MasterEntry)) : Option Nat :=
  o.map (fun hit => hit.2.rank)

theorem getCenter_from_conflicts (tail : Class) (v i : Nat) (es : List MasterEntry) :
    getCenter tail v es =
      match firstTagged (conflictTest v) i es with
      | none => tail.trim v
      | some hit => hit.2.prior.trim v := by
  induction es generalizing i with
  | nil => rfl
  | cons e es ih =>
    by_cases h : e.conflictBelow ≤ v
    · have hn : ¬v < e.conflictBelow := by omega
      simpa [getCenter, firstTagged, conflictTest, h, hn] using ih (i+1)
    · have hl : v < e.conflictBelow := by omega
      simp [getCenter, firstTagged, conflictTest, h, hl]

/-- Choosing a conflict or a width record separately gives exactly the same
    result as the compatible per-stratum scan. All comparisons here use
    chronological storage indices, not potentially unordered labels. -/
theorem project_lookup (tail : Class) (v ν i : Nat) (es : List MasterEntry) :
    let s := projectMaster tail v es
    byDepth ν s.terminal s.records =
      idOf (earlier (firstTagged (conflictTest v) i es) (firstTagged (widthTest (v+ν)) i es)) := by
  dsimp only
  rw [← firstTagged_union]
  induction es generalizing i with
  | nil => rfl
  | cons e es ih =>
    by_cases hc : e.conflictBelow ≤ v
    · have hn : ¬v < e.conflictBelow := by omega
      cases he : e.promoted with
      | none =>
        simpa only [projectMaster, hc, if_true, he, firstTagged, conflictTest, hn,
          decide_false, widthTest, Bool.false_or, Bool.false_eq_true, if_false] using ih (i+1)
      | some c =>
        by_cases hh : v < c.bits
        · by_cases hp : c.bits-v ≤ ν
          · have hwide : ¬v+ν < c.bits := by omega
            simpa only [projectMaster, hc, if_true, he, hh, byDepth, hp,
              firstTagged, conflictTest, hn, decide_false, widthTest, hwide,
              Bool.false_or, Bool.false_eq_true, if_false] using ih (i+1)
          · have hwide : v+ν < c.bits := by omega
            simp only [projectMaster, hc, if_true, he, hh, byDepth, hp, if_false,
              firstTagged, conflictTest, hn, decide_false, widthTest, hwide,
              decide_true, Bool.false_or, idOf, Option.map_some]
        · have hwide : ¬v+ν < c.bits := by omega
          simpa only [projectMaster, hc, if_true, he, hh, if_false,
            firstTagged, conflictTest, hn, decide_false, widthTest, hwide,
            Bool.false_or, Bool.false_eq_true] using ih (i+1)
    · have hl : v < e.conflictBelow := by omega
      simp [projectMaster, hc, byDepth, firstTagged, conflictTest, hl, idOf]

/-- Interface for the fused static arrays. The slow definitions in these
    two fields describe which table entries are to be materialized. -/
structure Lookups (m : Master) where
  conflicts : Nat → Option (Nat × MasterEntry)
  widths : Nat → Option (Nat × MasterEntry)
  conflictCorrect : ∀ v, conflicts v = firstTagged (conflictTest v) 0 m.entries
  widthCorrect : ∀ h, widths h = firstTagged (widthTest h) 0 m.entries

def LookupQuery {m : Master} (l : Lookups m) (w v : Nat) (x y : Int) : Option Nat :=
  let term := l.conflicts v
  let center := match term with
    | none => (m.tail.trim v).center
    | some hit => (hit.2.prior.trim v).center
  let ν := cappedOrder (y-center*x) (w-v)
  idOf (earlier term (l.widths (v+ν)))

theorem LookupQuery_correct {m : Master} (l : Lookups m) (w v : Nat) (x y : Int) :
    LookupQuery l w v x y =
      let s := m.project v
      byDepth (cappedOrder (y-s.final.center*x) (w-v)) s.terminal s.records := by
  simp only [LookupQuery, Master.project, l.conflictCorrect, l.widthCorrect, center_projection,
    getCenter_from_conflicts m.tail v 0 m.entries]
  cases h : firstTagged (conflictTest v) 0 m.entries
  · simpa only [h] using (project_lookup m.tail v
      (cappedOrder (y-(m.tail.trim v).center*x) (w-v)) 0 m.entries).symm
  · rename_i hit
    simpa only [h] using (project_lookup m.tail v
      (cappedOrder (y-(hit.2.prior.trim v).center*x) (w-v)) 0 m.entries).symm

#print axioms project_lookup
#print axioms LookupQuery_correct

end SodsRankTwo

/-! ## One maximum-width search for lower precision queries

A path describes the capped valuation, not just membership at the largest
modulus. This distinction matters when a branch rejected at the largest
width still contains roots at a smaller width. The proofs certify local
Hasse jump metadata and the interpreter of an already certified tree.
They do not construct a search tree or charge for emitting its classes.
-/
namespace MultiwidthDyadic

open HasseCentre (W ct Odd Expansion Jump Stair ceiling residual sum)
open EffectiveDegree (Exact)

private theorem cap_bound (x : Int) (n : Nat) : ct x n≤n :=
  ((HasseCentre.ct_iff x (ct x n) n).mp (Nat.le_refl _)).1

theorem threshold_iff {x : Int} {t n : Nat} (le : t≤n) :
    t≤ct x n ↔ W t ∣ x := by
  rw [HasseCentre.ct_iff]
  exact ⟨And.right,fun h => ⟨le,h⟩⟩

private theorem cap_full_iff (x : Int) (n : Nat) : ct x n=n ↔ W n ∣ x := by
  constructor
  · intro h
    exact (threshold_iff (Nat.le_refl n)).mp (Nat.le_of_eq h.symm)
  · intro h
    exact Nat.le_antisymm (cap_bound x n) ((threshold_iff (Nat.le_refl n)).mpr h)

private theorem cap_exact {x : Int} {e : Nat} (hx : Exact e x) (n : Nat) :
    ct x n=min n e := by
  apply Nat.le_antisymm
  · apply Nat.le_min.mpr ⟨cap_bound x n,?_⟩
    by_cases le : ct x n≤e
    · exact le
    · have bound : e+1≤ct x n := by omega
      exact (hx.2 ((HasseCentre.ct_iff x (e+1) n).mp bound).2).elim
  · exact (HasseCentre.ct_iff x (min n e) n).mpr
      ⟨Nat.min_le_left _ _,HasseCentre.weaken (Nat.min_le_right _ _) hx.1⟩

private theorem shell_exact {x : Int} {K : Nat} (outside : ct x K<K) :
    Exact (ct x K) x := by
  refine ⟨((HasseCentre.ct_iff x (ct x K) K).mp (Nat.le_refl _)).2,?_⟩
  intro h
  have tooFar := (HasseCentre.ct_iff x (ct x K+1) K).mpr ⟨by omega,h⟩
  omega

/-- An odd quotient discarded at the maximum precision preserves *all*
    shallower valuation levels, even if neither value is a maximum root. -/
theorem odd_factor_cap {p q u : Int} {n : Nat} (unit : Odd u)
    (same : W n ∣ p-q*u) : ct p n=ct q n := by
  rw [HasseCentre.ct_shadow same]
  apply Nat.le_antisymm
  · have h := (HasseCentre.ct_iff (q*u) (ct (q*u) n) n).mp (Nat.le_refl _)
    exact (HasseCentre.ct_iff q _ n).mpr ⟨h.1,HasseCentre.cancelOdd unit h.2⟩
  · have h := (HasseCentre.ct_iff q (ct q n) n).mp (Nat.le_refl _)
    exact (HasseCentre.ct_iff (q*u) _ n).mpr
      ⟨h.1,Int.dvd_trans h.2 (Int.dvd_mul_right _ _)⟩

/-- A required valuation paid by content can be reported before descending.
    Otherwise subtract exactly the content already paid. -/
theorem scaled_iff {q : Int} (s t : Nat) :
    W t ∣ W s*q ↔ t≤s ∨ W (t-s) ∣ q := by
  by_cases paid : t≤s
  · exact ⟨fun _ => .inl paid,fun _ =>
      HasseCentre.weaken paid (Int.dvd_mul_right _ _)⟩
  · have eq : W t=W s*W (t-s) := by
      rw [←HasseCentre.split,show s+(t-s)=t by omega]
    rw [eq,Int.mul_dvd_mul_iff_left (HasseCentre.nz s)]
    exact ⟨Or.inr,fun h => h.resolve_left paid⟩

theorem scale_cap (q : Int) (s n : Nat) :
    ct (W s*q) n=min n (s+ct q (n-s)) := by
  have cs := cap_bound (W s*q) n
  have cq := cap_bound q (n-s)
  apply Nat.le_antisymm
  · apply Nat.le_min.mpr ⟨cs,?_⟩
    have h := ((HasseCentre.ct_iff (W s*q) _ n).mp (Nat.le_refl _)).2
    cases (scaled_iff s (ct (W s*q) n)).mp h with
    | inl easy => omega
    | inr more =>
      have h' := (HasseCentre.ct_iff q _ (n-s)).mpr ⟨by omega,more⟩
      omega
  · apply (HasseCentre.ct_iff (W s*q) _ n).mpr
    refine ⟨Nat.min_le_left _ _,(scaled_iff s _).mpr ?_⟩
    by_cases paid : min n (s+ct q (n-s))≤s
    · exact .inl paid
    · have le := Nat.min_le_right n (s+ct q (n-s))
      have h := ((HasseCentre.ct_iff q _ (n-s)).mp (Nat.le_refl _)).2
      exact .inr (HasseCentre.weaken (show min n (s+ct q (n-s))-s≤ct q (n-s) by omega) h)

private theorem outside_shell {P : Int → Int} {p : Int → Nat → Int}
    {a x : Int} {d m j : Nat}
    (exp : Expansion P p d) (md : m≤d) (pivot : Odd (p a m))
    (dist : Exact j (x-a))
    (other : ∀ i, i≤d → i≠m → W (m*j+1) ∣ p a i*(x-a)^i) :
    Exact (m*j) (P x) := by
  let f := fun i : Nat => p a i*(x-a)^i
  have ev : P x=sum f (d+1) := by
    have h := exp.eval a (x-a)
    rwa [show a+(x-a)=x by omega] at h
  have sumOther : W (m*j+1) ∣ sum f (d+1)-f m :=
    HasseCentre.sum_except _ _ (by omega) (fun i hi ne => other i (by omega) ne)
  have lead : Exact (m*j) (f m) := by
    match EffectiveDegree.exact_iff_odd.mp dist with
    | ⟨u,hu,he⟩ =>
      apply EffectiveDegree.exact_iff_odd.mpr
      refine ⟨p a m*u^m,HasseCentre.oddMul pivot (HasseCentre.oddPow hu m),?_⟩
      dsimp [f]
      rw [he,Int.mul_pow,Nat.mul_comm m j]
      unfold W
      rw [Int.pow_mul]
      grind
  rw [ev]
  exact EffectiveDegree.exact_congruence (Nat.lt_succ_self _) lead sumOther

/-- A rejected maximum-width shell still has a known exact order. -/
theorem hasse_outside_exact {P : Int → Int} {p : Int → Nat → Int}
    {a x : Int} {d m K n j : Nat}
    (exp : Expansion P p d) (ok : Jump (p a) d m K n)
    (dist : Exact j (x-a)) (out : j<K) : Exact (m*j) (P x) :=
  outside_shell exp ok.degree ok.pivot dist (fun i hi ne => HasseCentre.outer ok dist.1 out i hi ne)

/-- The earlier outer content ν is added back before capping. The formula
    uses one shell distance, not a list of all eliminated shells. -/
theorem scaled_hasse_shell {P : Int → Int} {p : Int → Nat → Int}
    {a x : Int} {d m K n nu N : Nat}
    (exp : Expansion P p d) (ok : Jump (p a) d m K n)
    (out : ct (x-a) K<K) :
    ct (W nu*P x) N=min N (nu+m*ct (x-a) K) :=
  cap_exact (EffectiveDegree.exact_product (EffectiveDegree.exact_power nu)
    (hasse_outside_exact exp ok (shell_exact out) out)) N

def classRepresentative (a : Int) (K : Nat) : Int := a%W K

def childCoordinate (a : Int) (K : Nat) (x : Int) : Int :=
  (x-classRepresentative a K)/W K

private theorem representative_congruence (a : Int) (K : Nat) :
    W K ∣ a-classRepresentative a K := by
  refine ⟨a/W K,?_⟩
  unfold classRepresentative
  have eq := Int.emod_add_mul_ediv a (W K)
  omega

private theorem inside_rewrite {a x : Int} {K : Nat} (h : W K ∣ x-a) :
    x=classRepresentative a K+W K*childCoordinate a K x := by
  have div := Int.dvd_add h (representative_congruence a K)
  rw [show x-a+(a-classRepresentative a K)=x-classRepresentative a K by omega] at div
  have e := Int.emod_add_mul_ediv (x-classRepresentative a K) (W K)
  rw [Int.emod_eq_zero_of_dvd div,Int.zero_add] at e
  unfold childCoordinate
  omega

private theorem inside_div {P : Int → Int} {p : Int → Nat → Int}
    {a x : Int} {d m K : Nat}
    (exp : Expansion P p d) (lo : Stair (p a) m K) (h : W K ∣ x-a) :
    W (m*K) ∣ P x := by
  have ev := exp.eval a (x-a)
  rw [show a+(x-a)=x by omega] at ev
  rw [ev]
  exact HasseCentre.sum_dvd _ (fun i _ => HasseCentre.inner lo h i)

/-- Within the jump cylinder, the exact smaller problem determines all
    remaining bits of order, not merely the highest-width yes/no answer. -/
theorem hasse_inner_factor {P : Int → Int} {p : Int → Nat → Int}
    {a x : Int} {d m K n : Nat} (exp : Expansion P p d)
    (ok : Jump (p a) d m K n) (inside : W K ∣ x-a) :
    P x=W (m*K)*residual P (classRepresentative a K) m K (childCoordinate a K x) := by
  unfold residual
  rw [←inside_rewrite inside]
  have e := Int.emod_add_mul_ediv (P x) (W (m*K))
  rw [Int.emod_eq_zero_of_dvd (inside_div exp ok.lower inside),Int.zero_add] at e
  exact e.symm

private theorem depth_le_iff {t m j : Nat} (positive : 0<m) :
    ceiling t m≤j ↔ t≤m*j := by
  have iff_ := HasseCentre.cut_room_iff (n := t) (k := j) positive
  constructor
  · intro h
    by_cases fit : t≤m*j
    · exact fit
    · have bad := iff_.mpr (show m*j<t by omega)
      omega
  · intro h
    by_cases fit : ceiling t m≤j
    · exact fit
    · have bad := iff_.mp (show j<ceiling t m by omega)
      omega

theorem shallow_cap {P : Int → Int} {p : Int → Nat → Int}
    {a x : Int} {d m K n : Nat} (exp : Expansion P p d)
    (ok : Jump (p a) d m K n) :
    ct (P x) (m*K)=m*ct (x-a) K := by
  by_cases inside : ct (x-a) K=K
  · rw [inside]
    exact (cap_full_iff _ _).mpr (inside_div exp ok.lower ((cap_full_iff _ _).mp inside))
  · have out : ct (x-a) K<K := by
      have h := cap_bound (x-a) K
      omega
    rw [cap_exact (hasse_outside_exact exp ok (shell_exact out) out),
      Nat.min_eq_right (Nat.mul_le_mul_left m (Nat.le_of_lt out))]

/-- A lower threshold crossing inside a compressed jump emits the *larger*
    cylinder at ceil(t/m), not necessarily its deepest survivor. -/
theorem shallow_cylinder {P : Int → Int} {p : Int → Nat → Int}
    {a x : Int} {d m K n t : Nat} (exp : Expansion P p d)
    (ok : Jump (p a) d m K n) (positive : 0<m) (paid : t≤m*K) :
    W t ∣ P x ↔ W (ceiling t m) ∣ x-a := by
  rw [←threshold_iff paid,shallow_cap exp ok,←depth_le_iff positive,
    threshold_iff ((depth_le_iff positive).mpr paid)]

/-- The same cylinder when previous nodes have already contributed ν. -/
theorem shallow_cylinder_with_content {P : Int → Int} {p : Int → Nat → Int}
    {a x : Int} {d m K n t nu : Nat} (exp : Expansion P p d)
    (ok : Jump (p a) d m K n) (positive : 0<m) (paid : t≤nu+m*K) :
    W t ∣ W nu*P x ↔ W (ceiling (t-nu) m) ∣ x-a := by
  rw [scaled_iff,shallow_cylinder exp ok positive (show t-nu≤m*K by omega)]
  constructor
  · intro h
    cases h with
    | inr yes => exact yes
    | inl already =>
      have depth : ceiling (t-nu) m=0 := by
        have h := (depth_le_iff (t := t-nu) (j := 0) positive).mpr (by omega)
        omega
      rw [depth]
      simp [W]
  · exact Or.inr

/-- Large enough to saturate the target width inside, small enough that
    every outer shell has strictly lower order. The two separate
    lower-coefficient conditions also accept terminal jumps that do not
    satisfy the stronger uniform staircase at K. -/
structure TerminalJump (c : Nat → Int) (d m K n : Nat) : Prop where
  degree : m≤d
  positive : 0<K
  outerRoom : m*(K-1)<n
  innerRoom : n≤m*K
  lowerStrict : ∀ i, i<m → W ((m-i)*(K-1)+1) ∣ c i
  lowerInside : ∀ i, i<m → W (n-i*K) ∣ c i
  pivot : Odd (c m)
  upper : ∀ i, m<i → i≤d → (2:Int) ∣ c i

private theorem terminal_outer_term {c : Nat → Int} {d m K n j i : Nat}
    {z : Int} (ok : TerminalJump c d m K n) (out : j<K) (hd : W j ∣ z)
    (hi : i≤d) (other : i≠m) : W (m*j+1) ∣ c i*z^i := by
  by_cases low : i<m
  · have le := Nat.mul_le_mul_left (m-i) (show j≤K-1 by omega)
    have splitJ : (m-i)*j+i*j=m*j := by
      rw [←Nat.add_mul,Nat.sub_add_cancel (Nat.le_of_lt low)]
    have div := Int.mul_dvd_mul (ok.lowerStrict i low) (HasseCentre.power hd i)
    rw [←HasseCentre.split] at div
    exact HasseCentre.weaken (show m*j+1≤(m-i)*(K-1)+1+i*j by omega) div
  · have le := Nat.mul_le_mul_right j (show m≤i by omega)
    have div := Int.mul_dvd_mul (ok.upper i (by omega) hi) (HasseCentre.power hd i)
    change W 1*W (i*j) ∣ c i*z^i at div
    rw [←HasseCentre.split] at div
    exact HasseCentre.weaken (show m*j+1≤1+i*j by omega) div

theorem terminal_outside_exact {P : Int → Int} {p : Int → Nat → Int}
    {a x : Int} {d m K n j : Nat}
    (exp : Expansion P p d) (ok : TerminalJump (p a) d m K n)
    (dist : Exact j (x-a)) (out : j<K) : Exact (m*j) (P x) :=
  outside_shell exp ok.degree ok.pivot dist
    (fun _ hi ne => terminal_outer_term ok out dist.1 hi ne)

theorem terminal_inside {P : Int → Int} {p : Int → Nat → Int}
    {a x : Int} {d m K n : Nat}
    (exp : Expansion P p d) (ok : TerminalJump (p a) d m K n)
    (inside : W K ∣ x-a) : W n ∣ P x := by
  have ev := exp.eval a (x-a)
  rw [show a+(x-a)=x by omega] at ev
  rw [ev]
  apply HasseCentre.sum_dvd
  intro i _
  by_cases low : i<m
  · have div := Int.mul_dvd_mul (ok.lowerInside i low) (HasseCentre.power inside i)
    rw [←HasseCentre.split] at div
    exact HasseCentre.weaken (show n≤(n-i*K)+i*K by omega) div
  · have le := Nat.mul_le_mul_right K (show m≤i by omega)
    exact Int.dvd_mul_of_dvd_right
      (HasseCentre.weaken (Nat.le_trans ok.innerRoom le) (HasseCentre.power inside i))

theorem terminal_cap {P : Int → Int} {p : Int → Nat → Int}
    {a x : Int} {d m K n : Nat}
    (exp : Expansion P p d) (ok : TerminalJump (p a) d m K n) :
    ct (P x) n=if ct (x-a) K=K then n else m*ct (x-a) K := by
  by_cases inside : ct (x-a) K=K
  · rw [if_pos inside]
    exact (cap_full_iff _ _).mpr (terminal_inside exp ok ((cap_full_iff _ _).mp inside))
  · have out : ct (x-a) K<K := by
      have h := cap_bound (x-a) K
      omega
    have smaller := Nat.mul_le_mul_left m (show ct (x-a) K≤K-1 by omega)
    rw [if_neg inside,cap_exact (terminal_outside_exact exp ok (shell_exact out) out)]
    exact Nat.min_eq_right (Nat.le_trans smaller (Nat.le_of_lt ok.outerRoom))

theorem terminal_cylinder {P : Int → Int} {p : Int → Nat → Int}
    {a x : Int} {d m K n t : Nat}
    (exp : Expansion P p d) (ok : TerminalJump (p a) d m K n)
    (positive : 0<m) (paid : t≤n) :
    W t ∣ P x ↔ W (ceiling t m) ∣ x-a := by
  have fit := (depth_le_iff positive).mpr (Nat.le_trans paid ok.innerRoom)
  rw [←threshold_iff paid,terminal_cap exp ok,←threshold_iff fit,depth_le_iff positive]
  split
  · next inside =>
    rw [inside]
    exact ⟨fun _ => Nat.le_trans paid ok.innerRoom,fun _ => paid⟩
  · next _ => rfl

/-! ## Interpreter of a single annotated maximum-width tree -/

/-- No entry is a mere "no root at max" flag. Even an excluded piece
    carries the exact capped order. -/
inductive Tree where
  | constant (order : Nat)
  | content (gain : Nat) (child : Tree)
  | parity (even odd : Tree)
  | jump (centre : Int) (multiplicity depth : Nat) (child : Tree)
  | terminal (centre : Int) (multiplicity depth : Nat)

def Tree.orderAt : Tree → Nat → Int → Nat
  | .constant order,N,_ => min N order
  | .content gain child,N,x => min N (gain+child.orderAt (N-gain) x)
  | .parity even odd,N,x =>
    if x%2=0 then even.orderAt N (x/2) else odd.orderAt N (x/2)
  | .jump a m K child,N,x =>
    if W K ∣ x-a then
      min N (m*K+child.orderAt (N-m*K) (childCoordinate a K x))
    else min N (m*ct (x-a) K)
  | .terminal a m K,N,x =>
    if W K ∣ x-a then N else min N (m*ct (x-a) K)

/-- A verifier can accept a fully annotated tree compositionally.
    Factor removal does not consume a tree node: it preserves every
    threshold of the tree already certified for the monic factor. -/
inductive Certified : Nat → (Int → Int) → Tree → Prop where
  | constant {N e : Nat} {P : Int → Int}
      (annotation : ∀ x, ct (P x) N=min N e) : Certified N P (.constant e)
  | content {N gain : Nat} {P Q : Int → Int} {child : Tree}
      (identity : ∀ x, W N ∣ P x-W gain*Q x)
      (childProof : Certified (N-gain) Q child) : Certified N P (.content gain child)
  | parity {N : Nat} {P P₀ P₁ : Int → Int} {even odd : Tree}
      (evenIdentity : ∀ x, P (2*x)=P₀ x) (oddIdentity : ∀ x, P (2*x+1)=P₁ x)
      (evenProof : Certified N P₀ even) (oddProof : Certified N P₁ odd) :
      Certified N P (.parity even odd)
  | jump {N d m K : Nat} {a : Int} {P : Int → Int} {p : Int → Nat → Int} {child : Tree}
      (expansion : Expansion P p d) (metadata : Jump (p a) d m K N)
      (childProof : Certified (N-m*K) (residual P (classRepresentative a K) m K) child) :
      Certified N P (.jump a m K child)
  | terminal {N d m K : Nat} {a : Int} {P : Int → Int} {p : Int → Nat → Int}
      (expansion : Expansion P p d) (metadata : TerminalJump (p a) d m K N) :
      Certified N P (.terminal a m K)
  | oddFactor {N : Nat} {P Q U : Int → Int} {tree : Tree}
      (odd : ∀ x, Odd (U x)) (factor : ∀ x, W N ∣ P x-Q x*U x)
      (factorProof : Certified N Q tree) : Certified N P tree

private theorem outside_distance {z : Int} {K : Nat} (out : ¬ W K ∣ z) :
    ct z K<K := by
  have h := cap_bound z K
  by_cases less : ct z K<K
  · exact less
  · exact (out ((cap_full_iff _ _).mp (show ct z K=K by omega))).elim

theorem certified_orders {N : Nat} {P : Int → Int} {tree : Tree} (valid : Certified N P tree) :
    ∀ x, tree.orderAt N x=ct (P x) N := by
  induction valid with
  | constant annotation => intro x; exact (annotation x).symm
  | content identity _ ih =>
    intro x
    rw [Tree.orderAt,HasseCentre.ct_shadow (identity x),scale_cap,ih]
  | parity evenEq oddEq _ _ evenIH oddIH =>
    intro x
    have euclid := Int.emod_add_mul_ediv x 2
    by_cases even : x%2=0
    · have eq : x=2*(x/2) := by omega
      rw [Tree.orderAt,if_pos even,evenIH,←evenEq,←eq]
    · have bound₀ := Int.emod_nonneg x (by decide : (2:Int)≠0)
      have bound₁ := Int.emod_lt_of_pos x (by decide : 0<(2:Int))
      have eq : x=2*(x/2)+1 := by omega
      rw [Tree.orderAt,if_neg even,oddIH,←oddEq,←eq]
  | @jump cap d m K a Pnode p child exp jumpData _ ih =>
    intro x
    by_cases inside : W K ∣ x-a
    · rw [Tree.orderAt,if_pos inside,ih]
      have e := congrArg (fun z => ct z cap) (hasse_inner_factor exp jumpData inside)
      dsimp only at e
      rw [scale_cap] at e
      exact e.symm
    · have outside := outside_distance inside
      rw [Tree.orderAt,if_neg inside,
        cap_exact (hasse_outside_exact exp jumpData (shell_exact outside) outside)]
  | @terminal cap d m K a Pnode p exp jumpData =>
    intro x
    rw [Tree.orderAt,terminal_cap exp jumpData]
    by_cases yes : W K ∣ x-a
    · rw [if_pos yes,if_pos ((cap_full_iff _ _).mpr yes)]
    · have ne : ¬ ct (x-a) K=K := fun h => yes ((cap_full_iff _ _).mp h)
      rw [if_neg yes,if_neg ne]
      apply Nat.min_eq_right
      have bound := outside_distance yes
      have h := Nat.mul_le_mul_left m (show ct (x-a) K≤K-1 by omega)
      exact Nat.le_trans h (Nat.le_of_lt jumpData.outerRoom)
  | oddFactor odd factor _ ih =>
    intro x
    exact (ih x).trans (odd_factor_cap (odd x) (factor x)).symm

/-- An executable lower-width query. In a compressed node the already
    paid threshold is checked against the larger cylinder directly;
    only a query beyond the jump's order enters the residual subtree. -/
def Tree.query : Tree → Nat → Int → Bool
  | .constant order,t,_ => decide (t≤order)
  | .content gain child,t,x => if t≤gain then true else child.query (t-gain) x
  | .parity even odd,t,x => if x%2=0 then even.query t (x/2) else odd.query t (x/2)
  | .jump a m K child,t,x =>
    if t≤m*K then
      if 0<m then decide (W (ceiling t m) ∣ x-a) else true
    else if W K ∣ x-a then child.query (t-m*K) (childCoordinate a K x) else false
  | .terminal a m K,t,x =>
    if W K ∣ x-a then true else decide (t≤m*ct (x-a) K)

/-- The same one tree answers every lower-width query pointwise. A query
    above its certified cap is outside this API's promised range. -/
theorem certified_query {N t : Nat} {P : Int → Int} {tree : Tree} {x : Int}
    (valid : Certified N P tree) (paid : t≤N) :
    tree.query t x = true ↔ W t ∣ P x := by
  induction valid generalizing t x with
  | constant annotation =>
    rw [Tree.query,decide_eq_true_eq,←threshold_iff paid,annotation,Nat.le_min]
    exact ⟨fun h => ⟨paid,h⟩,And.right⟩
  | @content cap gain Pnode Q child identity _ ih =>
    rw [Tree.query,←threshold_iff paid,HasseCentre.ct_shadow (identity x),threshold_iff paid,
      scaled_iff]
    by_cases easy : t≤gain
    · rw [if_pos easy]
      exact ⟨fun _ => .inl easy,fun _ => rfl⟩
    · rw [if_neg easy,ih (Nat.sub_le_sub_right paid _)]
      exact ⟨Or.inr,fun h => h.resolve_left easy⟩
  | parity evenEq oddEq _ _ evenIH oddIH =>
    have euclid := Int.emod_add_mul_ediv x 2
    by_cases even : x%2=0
    · have eq : x=2*(x/2) := by omega
      rw [Tree.query,if_pos even,evenIH paid,←evenEq,←eq]
    · have bound₀ := Int.emod_nonneg x (by decide : (2:Int)≠0)
      have bound₁ := Int.emod_lt_of_pos x (by decide : 0<(2:Int))
      have eq : x=2*(x/2)+1 := by omega
      rw [Tree.query,if_neg even,oddIH paid,←oddEq,←eq]
  | @jump cap d m K a Pnode p child exp jumpData _ ih =>
    rw [Tree.query]
    split
    · next prior =>
      split
      · next positive =>
        rw [decide_eq_true_eq,shallow_cylinder exp jumpData positive prior]
      · next no =>
        have zero : m=0 := by omega
        have tzero : t=0 := by rw [zero,Nat.zero_mul] at prior; omega
        rw [tzero]
        simp [W]
    · next higher =>
      split
      · next inside =>
        rw [ih (Nat.sub_le_sub_right paid _),hasse_inner_factor exp jumpData inside,scaled_iff]
        exact ⟨Or.inr,fun h => h.resolve_left higher⟩
      · next outside =>
        have lt := outside_distance outside
        have ex := hasse_outside_exact exp jumpData (shell_exact lt) lt
        have bound := Nat.mul_le_mul_left m (Nat.le_of_lt lt)
        constructor
        · intro h
          contradiction
        · intro h
          exact (ex.2 (HasseCentre.weaken (show m*ct (x-a) K+1≤t by omega) h)).elim
  | @terminal cap d m K a Pnode p exp jumpData =>
    rw [Tree.query]
    split
    · next inside =>
      exact ⟨fun _ => HasseCentre.weaken paid (terminal_inside exp jumpData inside),fun _ => rfl⟩
    · next outside =>
      have ne : ¬ ct (x-a) K=K := fun h => outside ((cap_full_iff _ _).mp h)
      rw [decide_eq_true_eq,←threshold_iff paid,terminal_cap exp jumpData,if_neg ne]
  | @oddFactor cap Pnode Q U subtree odd factor _ ih =>
    rw [ih paid,←threshold_iff (x := Q x) paid,←threshold_iff (x := Pnode x) paid,
      odd_factor_cap (odd x) (factor x)]

/-- Bounded queries may emit a larger lower-depth cylinder or stop at
    the residual tree. No work bound on how many output classes or guard
    hits must be emitted is asserted by the order interpreter. -/
theorem subtree_crossing (a x : Int) (m K t : Nat) (child : Tree)
    (positive : 0<m) (paid : t≤m*K) :
    (Tree.jump a m K child).query t x=decide (W (ceiling t m) ∣ x-a) := by
  simp [Tree.query,paid,positive]


/-- Connect the annotations to the existing computed short-centre jump
    rather than requiring a second jump-length or centre selection. -/
theorem computed_metadata {p : Nat → Int} {d m N t : Nat}
    (degree : HasseCentre.Degree p d m) (e : Int) (precision : m*(t+1)<N) :
    let a := HasseCentre.shortCentre p d m N t e
    let K := HasseCentre.shortCut p d m N t e
    Jump (HasseCentre.hasse p d a) d m K N := by
  let a := HasseCentre.shortCentre p d m N t e
  let K := HasseCentre.shortCut p d m N t e
  have safe := HasseCentre.short_max (t := t) degree e precision
  exact ⟨degree.bounded,(HasseCentre.cut_room_iff degree.positive).mp safe.1,safe.2.1,
    HasseCentre.hasse_odd degree a,fun _ hi _ => HasseCentre.hasse_even degree a hi⟩

/-- For X², x=4 is a root at width 4 but not at width 5. Its rejected
    outer shell needs no second search to answer the lower query. -/
example :
    (Tree.terminal 0 2 3).query 4 4=true ∧
    (Tree.terminal 0 2 3).query 5 4=false ∧ ct ((4:Int)^2) 5=4 := by decide

#print axioms computed_metadata
#print axioms odd_factor_cap
#print axioms scaled_hasse_shell
#print axioms hasse_inner_factor
#print axioms shallow_cylinder_with_content
#print axioms terminal_cap
#print axioms certified_orders
#print axioms certified_query

end MultiwidthDyadic


/-! ## Amortized routing marks for a certified trace

A mark represents a structurally required dispatch at a landing in
execution order. Its presence does not predict whether a guarded route
will accept the current state. The authoritative entry table is one
immutable snapshot for each modeled operation. A stale mark is cleared
only when that table says that the structural requirement is absent.

Lists are the specification of finite bit masks. The cost theorem
charges each real dispatch, touched posting, and successful stale-mark
clear separately. It is not a cost claim about the list implementation,
the host's entry table, or concurrent snapshot publication.
-/
namespace TraceDispatchAmortized

abbrev Mask := List Bool

def getBit : Mask → Nat → Bool
  | [], _ => false
  | a :: _, 0 => a
  | _ :: as, i + 1 => getBit as i

def setBit : Mask → Nat → Bool → Mask
  | [], _, _ => []
  | _ :: as, 0, b => b :: as
  | a :: as, i + 1, b => a :: setBit as i b

def bitWeight (b : Bool) : Nat := if b then 1 else 0

def weight : Mask → Nat
  | [] => 0
  | b :: bs => bitWeight b + weight bs

theorem set_preserves_length (m : Mask) (i : Nat) (b : Bool) :
    (setBit m i b).length = m.length := by
  induction m generalizing i with
  | nil => simp [setBit]
  | cons a as ih =>
    cases i <;> simp [setBit,ih]

theorem get_outside (m : Mask) (i : Nat) (large : m.length ≤ i) :
    getBit m i = false := by
  induction m generalizing i with
  | nil => rfl
  | cons a as ih =>
    cases i with
    | zero => simp at large
    | succ i =>
      exact ih i (Nat.le_of_succ_le_succ large)

theorem get_set_same {m : Mask} {i : Nat} (b : Bool) (inside : i < m.length) :
    getBit (setBit m i b) i = b := by
  induction m generalizing i with
  | nil => simp at inside
  | cons a as ih =>
    cases i with
    | zero => rfl
    | succ i => exact ih (Nat.lt_of_succ_lt_succ inside)

theorem get_set_other (m : Mask) {i j : Nat} (b : Bool) (ne : i ≠ j) :
    getBit (setBit m i b) j = getBit m j := by
  induction m generalizing i j with
  | nil => rfl
  | cons a as ih =>
    cases i with
    | zero =>
      cases j with
      | zero => exact (ne rfl).elim
      | succ _ => rfl
    | succ i =>
      cases j with
      | zero => rfl
      | succ j => exact ih (fun eq => ne (congrArg Nat.succ eq))

/-- A single coordinate update preserves the total apart from that bit. -/
theorem set_weight (m : Mask) (i : Nat) (b : Bool) :
    weight (setBit m i b) + bitWeight (getBit m i) =
      weight m + bitWeight (getBit (setBit m i b) i) := by
  induction m generalizing i with
  | nil => rfl
  | cons a as ih =>
    cases i with
    | zero => simp [weight,getBit,setBit]; omega
    | succ i => simp only [weight,getBit,setBit]; have h := ih i; omega

private theorem inside_of_hit {m : Mask} {i : Nat} (hit : getBit m i = true) :
    i < m.length := by
  by_cases le : i < m.length
  · exact le
  · have outside : m.length ≤ i := by omega
    simp [get_outside m i outside] at hit

/-- Required entries form a subset of the marked ranks. Equality is not
    needed: an extra mark can only cause an extra entry-table check. -/
def Covers (required : Nat → Bool) (m : Mask) : Prop :=
  ∀ i, required i = true → getBit m i = true

theorem no_required_before_first_mark {required : Nat → Bool} {m : Mask}
    (covers : Covers required m) {start stop : Nat}
    (skipped : ∀ j, start ≤ j → j < stop → getBit m j = false) :
    ∀ j, start ≤ j → j < stop → required j = false := by
  intro j lower upper
  cases h : required j with
  | false => rfl
  | true =>
    have a := covers j h
    have b := skipped j lower upper
    simp [b] at a

theorem add_mark_covers {required : Nat → Bool} {m : Mask} {i : Nat}
    (covers : Covers required m) : Covers required (setBit m i true) := by
  intro j necessary
  by_cases h : i = j
  · subst j
    have old := covers i necessary
    exact get_set_same true (inside_of_hit old)
  · rw [get_set_other m true h]; exact covers j necessary

theorem clear_absent_covers {required : Nat → Bool} {m : Mask} {i : Nat}
    (covers : Covers required m) (absent : required i = false) :
    Covers required (setBit m i false) := by
  intro j necessary
  by_cases h : i = j
  · subst j; rw [absent] at necessary; contradiction
  · rw [get_set_other m false h]; exact covers j necessary

def applyAdds (initial : Mask) (indices : List Nat) : Mask :=
  indices.foldl (fun m i => setBit m i true) initial

theorem applyAdds_length (m : Mask) (indices : List Nat) :
    (applyAdds m indices).length = m.length := by
  induction indices generalizing m with
  | nil => rfl
  | cons i rest ih =>
    change (applyAdds (setBit m i true) rest).length = m.length
    rw [ih,set_preserves_length]

private theorem applyAdds_keeps_true {m : Mask} {i : Nat}
    (old : getBit m i = true) (indices : List Nat) :
    getBit (applyAdds m indices) i = true := by
  induction indices generalizing m with
  | nil => exact old
  | cons j rest ih =>
    apply ih
    by_cases eq : j=i
    · subst j
      exact get_set_same true (inside_of_hit old)
    · rw [get_set_other m true eq]
      exact old

private theorem applyAdds_sets {m : Mask} {i : Nat} {indices : List Nat}
    (inside : i < m.length) (added : i ∈ indices) :
    getBit (applyAdds m indices) i = true := by
  induction indices generalizing m with
  | nil => simp at added
  | cons j rest ih =>
    cases (List.mem_cons.mp added) with
    | inl same =>
      subst j
      exact applyAdds_keeps_true (get_set_same true inside) rest
    | inr later =>
      exact ih (by rwa [set_preserves_length]) later

/-- Install every newly required occurrence before exposing the new
    snapshot. Removing requirements need not touch any previous mark. -/
theorem publication_covers {old new : Nat → Bool} {m : Mask} {indices : List Nat}
    (covered : Covers old m)
    (change : ∀ i, new i = true → old i = true ∨ i ∈ indices ∧ i < m.length) :
    Covers new (applyAdds m indices) := by
  intro i needed
  cases change i needed with
  | inl before => exact applyAdds_keeps_true (covered i before) indices
  | inr now => exact applyAdds_sets now.2 now.1

inductive Edit where
  | add (i : Nat)
  | look (i : Nat) (structurallyRequired : Bool)

def Edit.index : Edit → Nat
  | .add i => i
  | .look i _ => i

def edit (m : Mask) : Edit → Mask
  | .add i => setBit m i true
  | .look i required => if required then m else setBit m i false

def added (before after : Bool) : Nat :=
  if !before && after then 1 else 0

def cleared (before after : Bool) : Nat :=
  if before && !after then 1 else 0

private theorem bit_delta (before after : Bool) :
    bitWeight after + cleared before after =
      bitWeight before + added before after := by
  cases before <;> cases after <;> decide

theorem edit_weight (m : Mask) (e : Edit) :
    weight (edit m e) + bitWeight (getBit m e.index) =
      weight m + bitWeight (getBit (edit m e) e.index) := by
  cases e with
  | add i => exact set_weight m i true
  | look i req =>
    cases req with
    | false => exact set_weight m i false
    | true => rfl

/-- The real gate is entered from a live mark. Looking up an unmarked
    rank is not a stale-mark dispatch and is charged elsewhere. -/
def ValidVisits (m : Mask) : List Edit → Prop
  | [] => True
  | (.add i) :: rest => ValidVisits (edit m (.add i)) rest
  | (.look i required) :: rest =>
    getBit m i = true ∧ ValidVisits (edit m (.look i required)) rest

def falseVisits : List Edit → Nat
  | [] => 0
  | (.add _) :: rest => falseVisits rest
  | (.look _ required) :: rest => bitWeight (!required) + falseVisits rest

def Counts := Mask × Nat × Nat

def run (m : Mask) : List Edit → Counts
  | [] => (m,0,0)
  | e :: es =>
    let m' := edit m e
    let before := getBit m e.index
    let after := getBit m' e.index
    let rest := run m' es
    (rest.1, added before after + rest.2.1, cleared before after + rest.2.2)

/-- A successful extra lookup consumes a mark. It must have been set
    initially or by one genuine zero-to-one transition since then. -/
theorem exact_potential (m : Mask) (es : List Edit) :
    weight (run m es).1 + (run m es).2.2 = weight m + (run m es).2.1 := by
  induction es generalizing m with
  | nil => simp [run]
  | cons e es ih =>
    have a := edit_weight m e
    have b := bit_delta (getBit m e.index) (getBit (edit m e) e.index)
    have c := ih (edit m e)
    simp only [run]
    omega

theorem stale_bound (m : Mask) (es : List Edit) :
    (run m es).2.2 ≤ weight m + (run m es).2.1 := by
  have e := exact_potential m es
  omega

theorem accounted_false_visits {m : Mask} {es : List Edit}
    (valid : ValidVisits m es) : falseVisits es = (run m es).2.2 := by
  induction es generalizing m with
  | nil => rfl
  | cons e es ih =>
    cases e with
    | add i =>
      have h := ih (m := edit m (.add i)) valid
      simp only [run,falseVisits,Edit.index,edit] at h ⊢
      rw [h]
      cases hit : getBit m i with
      | false => simp [cleared]
      | true => simp [cleared,get_set_same true (inside_of_hit hit)]
    | look i required =>
      have hit := valid.1
      have h := ih (m := edit m (.look i required)) valid.2
      cases required with
      | false =>
        change falseVisits es = (run (setBit m i false) es).2.2 at h
        change 1 + falseVisits es =
          cleared (getBit m i) (getBit (setBit m i false) i) + (run (setBit m i false) es).2.2
        rw [h,get_set_same false (inside_of_hit hit)]
        simp [cleared,hit]
      | true =>
        change falseVisits es = (run m es).2.2 at h
        change 0 + falseVisits es = cleared (getBit m i) (getBit m i) + (run m es).2.2
        rw [h]
        simp [cleared,hit]

theorem stale_visits_charged {m : Mask} {es : List Edit}
    (valid : ValidVisits m es) :
    falseVisits es ≤ weight m + (run m es).2.1 := by
  rw [accounted_false_visits valid]
  exact stale_bound m es

/-- The unit cost assumption concerns the packed runtime representation.
    In addition to real landings, the right side charges cold setup and
    every affected posting, not just the number of publication events. -/
theorem dispatch_charge {m : Mask} {es : List Edit}
    {cold realLandings postingSync c work : Nat}
    (meter : work ≤ c*(cold+realLandings+postingSync+(run m es).2.2)) :
    work ≤ c*(cold+realLandings+postingSync+weight m+(run m es).2.1) := by
  apply Nat.le_trans meter
  apply Nat.mul_le_mul_left
  have h := stale_bound m es
  omega

/-- For a packed representation with the stated meter, actual stale
    visits add no factor to the aggregate bound. An empty-budget call
    and a state-dependent decline may still be charged as real landings;
    they are not successful stale clears. -/
theorem certified_amortized_dispatch {m : Mask} {es : List Edit}
    (valid : ValidVisits m es) {cold realLandings postingSync c work : Nat}
    (meter : work ≤ c*(cold+realLandings+postingSync+falseVisits es)) :
    work ≤ c*(cold+realLandings+postingSync+weight m+(run m es).2.1) :=
  dispatch_charge (by rw [←accounted_false_visits valid]; exact meter)

/-- To charge an entire execution to its paid boundaries, additionally
    bound the cold and publication ledger by a constant times those
    boundaries. Without this hypothesis a single edit can touch many
    cached occurrences, so a bound in terms of boundary count alone
    does not follow. -/
theorem constant_per_counted_boundary {m : Mask} {es : List Edit}
    (valid : ValidVisits m es) {cold realLandings postingSync c work a boundaries : Nat}
    (meter : work ≤ c*(cold+realLandings+postingSync+falseVisits es))
    (charged : cold+realLandings+postingSync+weight m+(run m es).2.1 ≤ a*boundaries) :
    work ≤ (c*a)*boundaries := by
  calc
    work ≤ c*(cold+realLandings+postingSync+weight m+(run m es).2.1) :=
      certified_amortized_dispatch valid meter
    _ ≤ c*(a*boundaries) := Nat.mul_le_mul_left c charged
    _ = (c*a)*boundaries := (Nat.mul_assoc _ _ _).symm

/-- A serialized history ties each lookup to the actual snapshot
    rather than an unchecked Boolean supplied by a continuation.
    Deletions need no mask update. A required addition must be installed
    before the snapshot changes. A real publisher may batch postings
    using `publication_covers`; these steps specify the one-posting case. -/
inductive SnapshotHistory : (Nat → Bool) → Mask → List Edit → (Nat → Bool) → Prop where
  | done {required : Nat → Bool} {m : Mask} : SnapshotHistory required m [] required
  | remove {before after final : Nat → Bool} {m : Mask} {es : List Edit}
      (onlyDeletes : ∀ i, after i = true → before i = true)
      (rest : SnapshotHistory after m es final) : SnapshotHistory before m es final
  | add {before after final : Nat → Bool} {m : Mask} {i : Nat} {es : List Edit}
      (inside : i < m.length)
      (newRequirement : ∀ j, after j = true → before j = true ∨ i=j)
      (rest : SnapshotHistory after (setBit m i true) es final) :
      SnapshotHistory before m (.add i :: es) final
  | visit {required final : Nat → Bool} {m : Mask} {i : Nat} {es : List Edit}
      (hit : getBit m i = true)
      (rest : SnapshotHistory required (edit m (.look i (required i))) es final) :
      SnapshotHistory required m (.look i (required i) :: es) final

theorem history_preserves_coverage {required final : Nat → Bool} {m : Mask} {es : List Edit}
    (history : SnapshotHistory required m es final) (initial : Covers required m) :
    Covers final (run m es).1 ∧ ValidVisits m es := by
  induction history with
  | done => exact ⟨initial,True.intro⟩
  | remove onlyDeletes _ ih =>
    exact ih (fun i hit => initial i (onlyDeletes i hit))
  | @add before after final m i es inside newRequirement _ ih =>
    apply ih
    intro j required
    cases newRequirement j required with
    | inl was => exact add_mark_covers initial j was
    | inr newly =>
      subst j
      exact get_set_same true inside
  | @visit required final m i es hit _ ih =>
    have next : Covers required (edit m (.look i (required i))) := by
      cases h : required i with
      | false => simpa [edit,h] using clear_absent_covers (i := i) initial h
      | true => simpa [edit,h] using initial
    have h := ih next
    exact ⟨h.1,hit,h.2⟩

theorem snapshot_run_amortized {required final : Nat → Bool} {m : Mask} {es : List Edit}
    (history : SnapshotHistory required m es final) (initial : Covers required m)
    {cold realLandings postingSync c work a boundaries : Nat}
    (meter : work ≤ c*(cold+realLandings+postingSync+falseVisits es))
    (charged : cold+realLandings+postingSync+weight m+(run m es).2.1 ≤ a*boundaries) :
    Covers final (run m es).1 ∧ work ≤ (c*a)*boundaries := by
  have safe := history_preserves_coverage history initial
  exact ⟨safe.1,constant_per_counted_boundary safe.2 meter charged⟩

example : (run [true,false] [.look 0 false,.add 0,.look 0 false]).2 = (1,2) := by decide

#print axioms no_required_before_first_mark
#print axioms publication_covers
#print axioms exact_potential
#print axioms stale_visits_charged
#print axioms certified_amortized_dispatch
#print axioms constant_per_counted_boundary
#print axioms snapshot_run_amortized

end TraceDispatchAmortized

/-! ## Ordered stops and exact reconstruction at a paid cut

A candidate is the offset of the instruction to test, not the number of
instructions already charged. A stop is observable only if that offset
is inside the grant. Keep the stop test, the no-stop prefix and its one
terminal transfer separate. The reference interpreter specifies these
laws; the selector never searches by advancing the machine state.
-/
/-! ### From a carrier to a paid result

The proof of the interpreter relation is in SodsPaidPrefix. For the
observable carrier, the single-relation and exact-coordinate statements
are in SodsMinimalCyclic; the effective-degree and shadow assumptions are
made explicit in EffectiveDegree and IntegerLift. The results below define
the ordered cut once for all carriers.

The downstream SodsFundedPhases section connects these parts in the order
used at entry: clip the phases to paid ranks, compute only their funded
coefficients, select the first event, and restore/continue with this same
Tick. Its final bound keeps shared and mandatory work separate.
-/
namespace SodsOrderedCut

open SodsPaidPrefix

def First (hit : Nat → Prop) (fuel : Nat) : Option Nat → Prop
  | none => ∀ j, j < fuel → ¬ hit j
  | some i => i < fuel ∧ hit i ∧ ∀ j, j < i → ¬ hit j

def earlier (a b : Option Nat) : Option Nat :=
  match a, b with
  | none, other => other
  | some i, none => some i
  | some i, some j => some (min i j)

theorem earlier_is_first {f g : Nat → Prop} {fuel : Nat} {a b : Option Nat}
    (aOK : First f fuel a) (bOK : First g fuel b) :
    First (fun k => f k ∨ g k) fuel (earlier a b) := by
  cases a with
  | none =>
    cases b with
    | none =>
      intro k within h
      exact h.elim (aOK k within) (bOK k within)
    | some j =>
      refine ⟨bOK.1, Or.inr bOK.2.1, ?_⟩
      intro k low h
      exact h.elim (aOK k (Nat.lt_trans low bOK.1)) (bOK.2.2 k low)
  | some i =>
    cases b with
    | none =>
      refine ⟨aOK.1, Or.inl aOK.2.1, ?_⟩
      intro k low h
      exact h.elim (aOK.2.2 k low) (bOK k (Nat.lt_trans low aOK.1))
    | some j =>
      by_cases order : i ≤ j
      · simp only [earlier, Nat.min_eq_left order, First]
        refine ⟨aOK.1, Or.inl aOK.2.1, ?_⟩
        intro k low h
        exact h.elim (aOK.2.2 k low) (bOK.2.2 k (Nat.lt_of_lt_of_le low order))
      · have reverse : j ≤ i := by omega
        simp only [earlier, Nat.min_eq_right reverse, First]
        refine ⟨bOK.1, Or.inr bOK.2.1, ?_⟩
        intro k low h
        exact h.elim (aOK.2.2 k (Nat.lt_of_lt_of_le low reverse)) (bOK.2.2 k low)

def select (seek : G → Option Nat) : List G → Option Nat
  | [] => none
  | g :: rest => earlier (seek g) (select seek rest)

theorem select_is_first {fires : G → Nat → Prop} (gs : List G)
    (seek : G → Option Nat) (fuel : Nat)
    (check : ∀ g, g ∈ gs → First (fires g) fuel (seek g)) :
    First (fun k => ∃ g, g ∈ gs ∧ fires g k) fuel (select seek gs) := by
  induction gs with
  | nil => simp [select, First]
  | cons g rest ih =>
    have restOK := ih (fun h seen => check h (List.mem_cons_of_mem _ seen))
    have both := earlier_is_first (check g (List.mem_cons_self ..)) restOK
    have equivalent : (fun k => (∃ h, h ∈ g :: rest ∧ fires h k)) =
        (fun k => fires g k ∨ ∃ h, h ∈ rest ∧ fires h k) := by
      funext k
      apply propext
      constructor
      · intro h
        cases h with
        | intro h law =>
          cases List.mem_cons.mp law.1 with
          | inl same => exact Or.inl (same ▸ law.2)
          | inr present => exact Or.inr ⟨h, present, law.2⟩
      · intro h
        cases h with
        | inl here => exact ⟨g, List.mem_cons_self .., here⟩
        | inr there =>
          cases there with
          | intro h res => exact ⟨h, List.mem_cons_of_mem _ res.1, res.2⟩
    rw [select, equivalent]
    exact both

/-- Fixed-lap ranks preserve the original order, rather than the enumeration
order of guard solvers or phase tables. -/
theorem rank_lt_iff {span lap lap' pos pos' : Nat} (lo : pos < span)
    (hi : pos' < span) :
    lap*span + pos < lap'*span + pos' ↔ lap < lap' ∨ lap = lap' ∧ pos < pos' := by
  have across (a b p q : Nat) (early : a < b) (fits : p < span) :
      a*span+p < b*span+q := by
    have h := Nat.mul_le_mul_right span (Nat.succ_le_of_lt early)
    rw [Nat.succ_mul] at h
    omega
  constructor
  · intro ranked
    by_cases lower : lap < lap'
    · exact Or.inl lower
    · by_cases eq : lap = lap'
      · exact Or.inr ⟨eq, by rw [eq] at ranked; omega⟩
      · have opposite := across lap' lap pos' pos (by omega) hi
        omega
  · intro order
    cases order with
    | inl earlierLap => exact across lap lap' pos pos' earlierLap lo
    | inr same =>
      rw [same.1]
      exact Nat.add_lt_add_left same.2 _

structure Trace (S : Type u) (E : Type v) where
  state : Nat → S
  retires : Nat → Bool
  emitted : Nat → List E

def retired (t : Trace S E) (start : Nat) : Nat → Nat
  | 0 => 0
  | n+1 => (t.retires start).toNat + retired t (start+1) n

def effects (t : Trace S E) (start : Nat) : Nat → List E
  | 0 => []
  | n+1 => t.emitted start ++ effects t (start+1) n

def summarized (t : Trace S E) (start len : Nat) : Cut S E W :=
  ⟨t.state (start+len), none, len, retired t start len, effects t start len⟩

theorem run_quiet {step : S → Tick S E W} {t : Trace S E} {hit : Nat → Prop}
    (sound : ∀ j, ¬hit j → step (t.state j) = .next (t.state (j+1)) (t.retires j) (t.emitted j))
    (start len : Nat) (quiet : ∀ j, start ≤ j → j < start+len → ¬hit j) :
    run step len (t.state start) = (summarized t start len : Cut S E W) := by
  induction len generalizing start with
  | zero => rfl
  | succ len ih =>
    have next := sound start (quiet start (Nat.le_refl _) (by omega))
    have rest := ih (start+1) (fun j lower upper => quiet j (by omega) (by omega))
    rw [run, next]
    change (run step len (t.state (start+1))).before _ _ _ = _
    rw [rest]
    have idx : start+1+len = start+(len+1) := by omega
    simp [summarized, Cut.before, retired, effects, idx, Nat.add_comm 1 len]

/-- Reconstruct just the funded prefix, then compute a terminal tick only
when the least stop is funded. The tick preserves its actual effects,
retirement and charged/uncharged distinction. -/
def execute (step : S → Tick S E W) (recover : Nat → Cut S E W)
    (fuel : Nat) (candidate : Option Nat) : Cut S E W :=
  match candidate with
  | none => recover fuel
  | some k =>
    let pre := recover k
    (run step 1 pre.state).before pre.effects pre.paid pre.retired

theorem execute_exact {step : S → Tick S E W} {t : Trace S E} {hit : Nat → Prop}
    (sound : ∀ j, ¬hit j → step (t.state j) = .next (t.state (j+1)) (t.retires j) (t.emitted j))
    (stops : ∀ j, hit j → ∃ s w c r e, step (t.state j) = .stopped s w c r e)
    (recover : Nat → Cut S E W)
    (recovered : ∀ q, (∀ j, j < q → ¬hit j) → recover q = summarized t 0 q)
    (fuel : Nat) (candidate : Option Nat) (first : First hit fuel candidate) :
    execute step recover fuel candidate = run step fuel (t.state 0) := by
  cases candidate with
  | none =>
    rw [execute, recovered fuel first]
    exact (run_quiet sound 0 fuel (fun j _ hj => first j (by omega))).symm
  | some k =>
    have quiet : ∀ j, j < k → ¬hit j := first.2.2
    have cut := run_quiet sound 0 k (fun j _ hj => quiet j (by omega))
    have equation : fuel = k + (fuel-k) := by have funded := first.1; omega
    have positive : 1 ≤ fuel-k := by have funded := first.1; omega
    have here := stops k first.2.1
    cases here with
    | intro s h =>
      cases h with
      | intro w h =>
        cases h with
        | intro c h =>
          cases h with
          | intro r h =>
            cases h with
            | intro e tick =>
              have once : run step (fuel-k) (t.state k) = run step 1 (t.state k) := by
                have n : fuel-k = (fuel-k-1)+1 := by omega
                conv => lhs; rw [n]
                simp only [run, tick]
              rw [execute, recovered k quiet]
              conv => rhs; rw [equation, restart_at_paid_cut, cut]
              simp [continuation, summarized, once]

/-- The initial suffix uses the live incoming state, including flags.
It is not replaced by a guard at the next aligned lap. This is the
standalone executable definition; the suffix callback can itself be
a checked bounded reconstruction. -/
def enter (suffixCut : Nat → S → Cut S E W) (aligned : Nat → S → Cut S E W)
    (suffix fuel : Nat) (s : S) : Cut S E W :=
  let pre := suffixCut (min fuel suffix) s
  if fuel ≤ suffix then pre
  else match pre.stop with
    | some _ => pre
    | none => (aligned (fuel-suffix) pre.state).before pre.effects pre.paid pre.retired

theorem interrupted_initial_suffix {suffixCut aligned : Nat → S → Cut S E W}
    {suffix fuel : Nat} {s : S} (interrupted : fuel ≤ suffix) :
    enter suffixCut aligned suffix fuel s = suffixCut fuel s := by
  simp [enter, interrupted, Nat.min_eq_left interrupted]

theorem enter_exact {step : S → Tick S E W}
    {suffixCut aligned : Nat → S → Cut S E W} (suffix fuel : Nat) (s : S)
    (suffixOK : ∀ q, q ≤ suffix → suffixCut q s = run step q s)
    (alignedOK : (run step suffix s).stop = none →
      aligned (fuel-suffix) (run step suffix s).state =
        run step (fuel-suffix) (run step suffix s).state) :
    enter suffixCut aligned suffix fuel s = run step fuel s := by
  by_cases within : fuel ≤ suffix
  · rw [interrupted_initial_suffix within, suffixOK fuel within]
  · have small : suffix ≤ fuel := by omega
    have equation : fuel = suffix + (fuel-suffix) := by omega
    simp only [enter, within, if_false, Nat.min_eq_right small, suffixOK suffix (Nat.le_refl _)]
    conv => rhs; rw [equation, restart_at_paid_cut]
    unfold continuation
    cases h : (run step suffix s).stop with
    | none => rw [alignedOK h]
    | some _ => rfl

#print axioms select_is_first
#print axioms rank_lt_iff
#print axioms execute_exact
#print axioms enter_exact

end SodsOrderedCut

/-! ### Positive variable-length blocks and two cuts around an attempt -/

namespace SodsOrderedCut
open SodsPaidPrefix

/-- With strictly increasing cumulative cost, a within-block rank preserves
the lexicographic order even when adjacent blocks take different lengths. -/
theorem variable_rank_lt_iff {cost : Nat → Nat} (mono : ∀ i j, i < j → cost i < cost j)
    {a b p q : Nat} (withinA : cost a+p < cost (a+1)) (withinB : cost b+q < cost (b+1)) :
    cost a+p < cost b+q ↔ a < b ∨ a=b ∧ p<q := by
  have crosses (i j x y : Nat) (e : i < j) (inside : cost i+x < cost (i+1)) :
      cost i+x < cost j+y := by
    by_cases next : i+1=j
    · rw [next] at inside; omega
    · have h := mono (i+1) j (by omega)
      omega
  constructor
  · intro rank
    by_cases le : a<b
    · exact Or.inl le
    · by_cases eq : a=b
      · exact Or.inr ⟨eq,by rw [eq] at rank; omega⟩
      · have h := crosses b a q p (by omega) withinB
        omega
  · intro order
    cases order with
    | inl sooner => exact crosses a b p q sooner withinA
    | inr here =>
      rw [here.1]
      exact Nat.add_lt_add_left here.2 _

/-- Search a funded lower bound and an unfunded upper bound. The test is
evaluated once per midpoint; the function does not scan block indices. -/
def bisect (allowed : Nat → Bool) (lo hi : Nat) : Nat :=
  if hi ≤ lo+1 then lo
  else
    let mid := lo + (hi-lo)/2
    if allowed mid then bisect allowed mid hi else bisect allowed lo mid
termination_by hi-lo
decreasing_by all_goals simp_wf; all_goals omega

theorem bisect_brackets {allowed : Nat → Bool} {lo hi : Nat}
    (bounds : lo < hi) (left : allowed lo = true) (right : allowed hi = false) :
    let k := bisect allowed lo hi
    lo ≤ k ∧ k < hi ∧ allowed k = true ∧ allowed (k+1) = false := by
  rw [bisect.eq_def]
  by_cases done : hi ≤ lo+1
  · simp only [done, if_true]
    have id : hi=lo+1 := by omega
    exact ⟨Nat.le_refl _, bounds, left, id ▸ right⟩
  · simp only [done, if_false]
    let mid := lo+(hi-lo)/2
    have l : lo<mid := by dsimp [mid]; omega
    have r : mid<hi := by dsimp [mid]; omega
    change let k := if allowed mid=true then bisect allowed mid hi else bisect allowed lo mid
      lo ≤ k ∧ k < hi ∧ allowed k = true ∧ allowed (k+1) = false
    by_cases funded : allowed mid=true
    · rw [if_pos funded]
      have claim := bisect_brackets r funded right
      exact ⟨Nat.le_trans (Nat.le_of_lt l) claim.1, claim.2⟩
    · rw [if_neg funded]
      have empty : allowed mid=false := Bool.eq_false_iff.mpr funded
      have claim := bisect_brackets l left empty
      exact ⟨claim.1, Nat.lt_trans claim.2.1 r, claim.2.2⟩
termination_by hi-lo
decreasing_by all_goals simp_wf; all_goals omega

/-- The finite horizon is represented by a sentinel, not an assumed value
of the cost outside the available block certificate. -/
def affordable (cost : Nat → Nat) (horizon fuel : Nat) : Nat :=
  bisect (fun n => decide (n ≤ horizon ∧ cost n ≤ fuel)) 0 (horizon+1)

theorem affordable_brackets {cost : Nat → Nat} (entry : cost 0=0) (horizon fuel : Nat) :
    let k := affordable cost horizon fuel
    k ≤ horizon ∧ cost k ≤ fuel ∧ (k=horizon ∨ fuel < cost (k+1)) := by
  let allowed := fun n => decide (n ≤ horizon ∧ cost n ≤ fuel)
  have first : allowed 0 = true := by simp [allowed, entry]
  have beyond : allowed (horizon+1) = false := by
    simp [allowed, show ¬ horizon+1 ≤ horizon by omega]
  have law := bisect_brackets (by omega : 0 < horizon+1) first beyond
  let k := affordable cost horizon fuel
  change k ≤ horizon ∧ cost k ≤ fuel ∧ (k=horizon ∨ fuel < cost (k+1))
  change _ ∧ k < horizon+1 ∧ allowed k = true ∧ allowed (k+1)=false at law
  have yes : k ≤ horizon ∧ cost k ≤ fuel := of_decide_eq_true law.2.2.1
  have no : ¬ (k+1 ≤ horizon ∧ cost (k+1) ≤ fuel) := of_decide_eq_false law.2.2.2
  refine ⟨yes.1,yes.2,?_⟩
  by_cases endOfCertificate : k = horizon
  · exact Or.inl endOfCertificate
  · exact Or.inr (by omega)

theorem affordable_is_maximum {cost : Nat → Nat} (entry : cost 0=0)
    (mono : ∀ i j, i < j → cost i < cost j) (horizon fuel n : Nat)
    (within : n ≤ horizon) (funded : cost n ≤ fuel) :
    n ≤ affordable cost horizon fuel := by
  let k := affordable cost horizon fuel
  have bracket := affordable_brackets entry horizon fuel
  change k ≤ horizon ∧ cost k ≤ fuel ∧ (k=horizon ∨ fuel < cost (k+1)) at bracket
  by_cases early : n ≤ k
  · exact early
  · cases bracket.2.2 with
    | inl endReached => omega
    | inr stops =>
      by_cases next : k+1=n
      · rw [next] at stops; omega
      · have h := mono (k+1) n (by omega)
        omega

/-- Replay only the residual grant from the returned block boundary.
The continuation preserves an already-recorded stop, not just the state.
The interior proof must justify the actual charged/effectful prefix. -/
def finishBlocks (step : S → Tick S E W) (cost : Nat → Nat)
    (recover : Nat → Cut S E W) (horizon fuel : Nat) : Cut S E W :=
  let k := affordable cost horizon fuel
  continuation step (fuel-cost k) (recover k)

theorem finishBlocks_exact {step : S → Tick S E W} {cost : Nat → Nat}
    (entry : cost 0=0) (recover : Nat → Cut S E W) (horizon fuel : Nat) (s : S)
    (checked : ∀ i, i ≤ horizon → cost i ≤ fuel → recover i = run step (cost i) s) :
    finishBlocks step cost recover horizon fuel = run step fuel s := by
  let k := affordable cost horizon fuel
  have bracket := affordable_brackets entry horizon fuel
  change k ≤ horizon ∧ cost k ≤ fuel ∧ (k=horizon ∨ fuel < cost (k+1)) at bracket
  have eq : fuel = cost k + (fuel-cost k) := by have h := bracket.2.1; omega
  change continuation step (fuel-cost k) (recover k) = _
  rw [checked k bracket.1 bracket.2.1]
  conv => rhs; rw [eq, restart_at_paid_cut]

theorem finishBlocks_bounded_remainder {cost : Nat → Nat} (entry : cost 0=0)
    (horizon fuel : Nat) (nonfinal : affordable cost horizon fuel < horizon) :
    let k := affordable cost horizon fuel
    fuel-cost k < cost (k+1)-cost k := by
  let k := affordable cost horizon fuel
  have bracket := affordable_brackets entry horizon fuel
  change k ≤ horizon ∧ cost k ≤ fuel ∧ (k=horizon ∨ fuel < cost (k+1)) at bracket
  change fuel-cost k < cost (k+1)-cost k
  cases bracket.2.2 with
  | inl eq => omega
  | inr h => have funded := bracket.2.1; omega

/-- Both observations require an attempted tick. The even stamp is its
before-effect cut (a possible uncharged fault); the odd stamp is the
after-effect cut of that _same_ attempt (a paid exit can already be
visible at the full budget). The earlier stamp wins at equal offset. -/
def beforeStamp (k : Nat) : Nat := 2*k
def afterStamp (k : Nat) : Nat := 2*k+1

theorem stamp_funding (k fuel : Nat) :
    (beforeStamp k < 2*fuel ↔ k < fuel) ∧
    (afterStamp k < 2*fuel ↔ k+1 ≤ fuel) := by
  unfold beforeStamp afterStamp
  omega

theorem stamps_at_one_budget (k : Nat) :
    afterStamp k < 2*(k+1) ∧ 2*(k+1) ≤ beforeStamp (k+1) := by
  unfold beforeStamp afterStamp
  omega

def Attempt (event : Nat → Prop) (k : Nat) : Prop :=
  event (beforeStamp k) ∨ event (afterStamp k)

theorem first_stamp_picks_attempt {event : Nat → Prop} {fuel : Nat} {hit : Option Nat}
    (exactStamp : First event (2*fuel) hit) :
    First (Attempt event) fuel (hit.map (· / 2)) := by
  cases hit with
  | none =>
    intro i funded h
    have marks := stamp_funding i fuel
    exact h.elim (exactStamp _ (marks.1.mpr funded)) (exactStamp _ (marks.2.mpr (by omega)))
  | some p =>
    change p/2 < fuel ∧ Attempt event (p/2) ∧
      ∀ j, j < p/2 → ¬ Attempt event j
    have pays := exactStamp.1
    have order : p = beforeStamp (p/2) ∨ p = afterStamp (p/2) := by
      unfold beforeStamp afterStamp; omega
    refine ⟨by omega, ?_, ?_⟩
    · cases order with
      | inl before => exact Or.inl (before ▸ exactStamp.2.1)
      | inr after => exact Or.inr (after ▸ exactStamp.2.1)
    · intro i earlier h
      unfold Attempt beforeStamp afterStamp at h
      exact h.elim (exactStamp.2.2 _ (by omega)) (exactStamp.2.2 _ (by omega))

/-- Stop semantics and both budget fences compose with every guard's
independent exact candidate; no assumptions about affine arithmetic. -/
theorem execute_ordered_exact
    {step : S → Tick S E W} {t : Trace S E} {fires : G → Nat → Prop}
    (gs : List G) (seek : G → Option Nat) (recover : Nat → Cut S E W)
    (fuel : Nat)
    (each : ∀ g, g ∈ gs → First (fires g) (2*fuel) (seek g))
    (sound : ∀ j, ¬ Attempt (fun k => ∃ g, g ∈ gs ∧ fires g k) j →
      step (t.state j) = .next (t.state (j+1)) (t.retires j) (t.emitted j))
    (stops : ∀ j, Attempt (fun k => ∃ g, g ∈ gs ∧ fires g k) j →
      ∃ s w c r e, step (t.state j) = .stopped s w c r e)
    (recovered : ∀ q, (∀ j, j < q → ¬ Attempt (fun k => ∃ g, g ∈ gs ∧ fires g k) j) →
      recover q = summarized t 0 q) :
    execute step recover fuel ((select seek gs).map (· / 2)) = run step fuel (t.state 0) :=
  execute_exact sound stops recover recovered fuel _ (first_stamp_picks_attempt (select_is_first gs seek _ each))

#print axioms affordable_is_maximum
#print axioms finishBlocks_exact
#print axioms first_stamp_picks_attempt
#print axioms execute_ordered_exact

end SodsOrderedCut

namespace SodsCoarsestProjection
open SodsPaidPrefix
universe u v w a p

/-- The state actually saved by either kind of tick. Watching a later
receipt from a stopped saved state denotes a new permitted observation,
not continuation through the stop in `run`. -/
def saved : Tick S E W → S
  | .next s _ _ => s
  | .stopped s _ _ _ _ => s

/-- Exact metadata of the canonical tick, with only its saved state erased. -/
def label (t : Tick S E W) : Tick Unit E W := t.map (fun _ => ())

theorem tick_eq {project : S → P} {x y : Tick S E W}
    (hl : label x = label y) (hs : project (saved x) = project (saved y)) :
    x.map project = y.map project := by
  cases x <;> cases y <;> simp_all [label, saved, Tick.map]

theorem label_of_map {project : S → P} {x y : Tick S E W}
    (h : x.map project = y.map project) : label x = label y := by
  have e := congrArg label h
  cases x <;> cases y <;> simp_all [label, Tick.map]

theorem saved_of_map {project : S → P} {x y : Tick S E W}
    (h : x.map project = y.map project) : project (saved x) = project (saved y) := by
  have e := congrArg saved h
  cases x <;> cases y <;> simp_all [saved, Tick.map]

/-- All observations of a bounded unfolding. Depth zero observes the
required view. Further depth also retains each canonical tick's metadata. -/
def viewAt (step : S → Tick S E W) (observe : S → A) : Nat → S → List (A × Option (Tick Unit E W))
  | 0, s => [(observe s, none)]
  | n+1, s => (observe s, some (label (step s))) :: viewAt step observe n (saved (step s))

def Same (step : S → Tick S E W) (observe : S → A) (s t : S) : Prop :=
  ∀ n, viewAt step observe n s = viewAt step observe n t

def viewSetoid (step : S → Tick S E W) (observe : S → A) : Setoid S where
  r := Same step observe
  iseqv :=
    ⟨fun _ _ => rfl, fun h n => (h n).symm, fun h k n => (h n).trans (k n)⟩

def key (step : S → Tick S E W) (observe : S → A) (s : S) : Quotient (viewSetoid step observe) :=
  Quotient.mk _ s

theorem same_iff_key {step : S → Tick S E W} {observe : S → A} {s t : S} :
    Same step observe s t ↔ key step observe s = key step observe t := by
  constructor
  · intro h
    change Quotient.mk (viewSetoid step observe) s = Quotient.mk (viewSetoid step observe) t
    exact Quotient.sound h
  · intro h
    change Quotient.mk (viewSetoid step observe) s = Quotient.mk (viewSetoid step observe) t at h
    exact Quotient.exact h

theorem same_unfold {step : S → Tick S E W} {observe : S → A} {s t : S}
    (h : Same step observe s t) :
    observe s = observe t ∧ label (step s) = label (step t) ∧
      Same step observe (saved (step s)) (saved (step t)) := by
  have z := h 0
  have z' : observe s = observe t := by simpa [viewAt] using z
  have l : label (step s) = label (step t) := by
    have e := h 1
    simp only [viewAt, List.cons.injEq, Prod.mk.injEq, Option.some.injEq] at e
    exact e.1.2
  refine ⟨z', l, ?_⟩
  intro n
  have e := h (n+1)
  exact (List.cons.inj e).2

theorem key_stable (step : S → Tick S E W) (observe : S → A) :
    Stable step (key step observe) := by
  intro s t e
  obtain ⟨_, tags, next⟩ := same_unfold (same_iff_key.mpr e)
  exact tick_eq tags (same_iff_key.mp next)

theorem key_preserves_view {step : S → Tick S E W} {observe : S → A} {s t : S}
    (e : key step observe s = key step observe t) : observe s = observe t :=
  (same_unfold (same_iff_key.mpr e)).1

/-- Any stable view-preserving key is at least as discriminating as the
canonical quotient; no assumption about the arithmetic of `step`. -/
theorem no_coarser_stable_key {step : S → Tick S E W} {observe : S → A}
    {project : S → P} (stable : Stable step project)
    (visible : ∀ s t, project s = project t → observe s = observe t)
    {s t : S} (e : project s = project t) : key step observe s = key step observe t := by
  apply same_iff_key.mp
  intro n
  induction n generalizing s t with
  | zero => simp [viewAt, visible s t e]
  | succ n ih =>
    have h := stable s t e
    simp only [viewAt, visible s t e, label_of_map h, ih (saved_of_map h)]

/-- A pair that the canonical quotient separates has a finite, explicit
observation depth; this is a witness existential, not a search algorithm. -/
theorem finite_distinction {step : S → Tick S E W} {observe : S → A} {s t : S}
    (ne : key step observe s ≠ key step observe t) :
    ∃ n, viewAt step observe n s ≠ viewAt step observe n t := by
  classical
  by_cases h : ∃ n, viewAt step observe n s ≠ viewAt step observe n t
  · exact h
  · exact False.elim (ne (same_iff_key.mp (fun n => by
      by_cases eq : viewAt step observe n s = viewAt step observe n t
      · exact eq
      · exact False.elim (h ⟨n, eq⟩))))

/-- Any proposed further merge has an actual finite distinguishing view
and cannot preserve both the requested view and canonical tick semantics. -/
theorem rejected_merge {step : S → Tick S E W} {observe : S → A}
    {project : S → P} {s t : S} (e : project s = project t)
    (different : key step observe s ≠ key step observe t) :
    (∃ n, viewAt step observe n s ≠ viewAt step observe n t) ∧
    ¬ (Stable step project ∧ ∀ x y, project x = project y → observe x = observe y) := by
  exact ⟨finite_distinction different, fun h => different (no_coarser_stable_key h.1 h.2 e)⟩

def quotientTick (step : S → Tick S E W) (observe : S → A) :
    Quotient (viewSetoid step observe) → Tick (Quotient (viewSetoid step observe)) E W :=
  Quotient.lift (fun s => (step s).map (key step observe))
    (fun x y same => key_stable step observe x y (same_iff_key.mp same))

theorem quotient_all_cuts (step : S → Tick S E W) (observe : S → A) (fuel : Nat) (s : S) :
    run (quotientTick step observe) fuel (key step observe s) =
      (run step fuel s).map (key step observe) :=
  all_cuts_refine (step := step) (project := key step observe)
    (interp := quotientTick step observe) (fun _ => rfl) fuel s

#print axioms key_stable
#print axioms no_coarser_stable_key
#print axioms rejected_merge
#print axioms quotient_all_cuts
end SodsCoarsestProjection

/-! # Funded observation phases

One certified carrier supplies a Newton polynomial of nominal degree D for
each phase. The phases partition the paid ranks; they are not a second way
to execute a Tick. First clip the funded interval, then find its first event,
then use the existing ordered cut and exact restoration. The accounting at
the end charges the phase actually inspected, not a phase-count times a
full-width polynomial when the budget contains fewer ranks.
-/
namespace SodsFundedPhases

/-- Number of funded coordinates in phase rho, using a half-open paid grant.
The quotient supplies full rounds and the remainder supplies the last row. -/
def horizon (fuel stride rho : Nat) : Nat :=
  if rho < stride then fuel / stride + (if rho < fuel % stride then 1 else 0)
  else 0

def coefficientCount (fuel stride degree rho : Nat) : Nat :=
  min (degree+1) (horizon fuel stride rho)

def sumPhases (f : Nat → Nat) : Nat → Nat
  | 0 => 0
  | n+1 => sumPhases f n + f n

def coefficientTotal (fuel stride degree : Nat) : Nat :=
  sumPhases (coefficientCount fuel stride degree) stride

theorem horizon_exact {fuel stride rho j : Nat} (phase : rho < stride) :
    j < horizon fuel stride rho ↔ j*stride+rho < fuel := by
  have positive : 0 < stride := by omega
  let quotient := fuel / stride
  let remainder := fuel % stride
  have inside : remainder < stride := Nat.mod_lt fuel positive
  have decompose : quotient*stride+remainder=fuel := by
    dsimp [quotient, remainder]
    simpa [Nat.add_comm, Nat.mul_comm] using Nat.mod_add_div fuel stride
  have order : j*stride+rho < fuel ↔
      j < quotient ∨ j=quotient ∧ rho < remainder := by
    rw [← decompose]
    exact SodsOrderedCut.rank_lt_iff phase inside
  rw [order]
  simp only [horizon, if_pos phase]
  change j < quotient+(if rho<remainder then 1 else 0) ↔ _
  by_cases short : rho < remainder <;> simp [short] <;> omega

theorem coefficientCount_exact {fuel stride degree rho j : Nat}
    (phase : rho < stride) :
    j < coefficientCount fuel stride degree rho ↔ j ≤ degree ∧ j*stride+rho < fuel := by
  unfold coefficientCount
  rw [Nat.lt_min, horizon_exact phase]
  omega

private theorem sumPhases_congr {a b : Nat → Nat} (n : Nat)
    (equal : ∀ i, i<n → a i=b i) : sumPhases a n=sumPhases b n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    rw [sumPhases, sumPhases, ih (fun i hi => equal i (by omega)), equal n (by omega)]

private theorem sumPhases_le {a b : Nat → Nat} (n : Nat)
    (bound : ∀ i, i<n → a i≤b i) : sumPhases a n≤sumPhases b n := by
  induction n with
  | zero => exact Nat.le_refl _
  | succ n ih =>
    exact Nat.add_le_add (ih (fun i hi => bound i (by omega))) (bound n (by omega))

private theorem sumPhases_add (a b : Nat → Nat) (n : Nat) :
    sumPhases (fun i => a i+b i) n=sumPhases a n+sumPhases b n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [sumPhases, ih]
    omega

private theorem sumPhases_mul (a : Nat → Nat) (c n : Nat) :
    sumPhases (fun i => a i*c) n=sumPhases a n*c := by
  induction n with
  | zero => simp [sumPhases]
  | succ n ih => rw [sumPhases, sumPhases, ih, Nat.add_mul]

private theorem sum_round_and_remainder (n base remainder : Nat) :
    sumPhases (fun i => base + (if i<remainder then 1 else 0)) n =
      n*base+min n remainder := by
  induction n with
  | zero => simp [sumPhases]
  | succ n ih =>
    rw [sumPhases, ih, Nat.succ_mul]
    by_cases early : n < remainder
    · rw [if_pos early, Nat.min_eq_left (show n≤remainder by omega),
        Nat.min_eq_left (show n+1≤remainder by omega)]
      omega
    · rw [if_neg early, Nat.min_eq_right (show remainder≤n by omega),
        Nat.min_eq_right (show remainder≤n+1 by omega)]
      omega

/-- This is an exact count, not a worst-phase-times-all-phases estimate.
Equivalently, (round, phase) maps to round * stride + phase in the prefix
common to the funded ranks and the (D+1)-round coefficient rectangle. -/
theorem coefficientTotal_exact (fuel stride degree : Nat) (positive : 0<stride) :
    coefficientTotal fuel stride degree = min fuel (stride*(degree+1)) := by
  let quotient := fuel / stride
  let remainder := fuel % stride
  have inside : remainder < stride := Nat.mod_lt fuel positive
  have decompose : quotient*stride+remainder=fuel := by
    dsimp [quotient, remainder]
    simpa [Nat.add_comm, Nat.mul_comm] using Nat.mod_add_div fuel stride
  unfold coefficientTotal
  by_cases openRound : quotient < degree+1
  · have fits : fuel < (degree+1)*stride := by
      have rank := (SodsOrderedCut.rank_lt_iff (lap:=quotient) (lap':=degree+1)
        inside positive).mpr (Or.inl openRound)
      simpa [decompose] using rank
    rw [Nat.min_eq_left (by simpa [Nat.mul_comm] using Nat.le_of_lt fits)]
    calc
      _ = sumPhases (fun i => quotient+(if i<remainder then 1 else 0)) stride := by
        apply sumPhases_congr
        intro i phase
        simp only [coefficientCount, horizon, if_pos phase]
        change min (degree+1) (quotient+(if i<remainder then 1 else 0)) = _
        apply Nat.min_eq_right
        split <;> omega
      _ = fuel := by
        rw [sum_round_and_remainder, Nat.min_eq_right (Nat.le_of_lt inside), Nat.mul_comm]
        exact decompose
  · have full : degree+1 ≤ quotient := by omega
    have fits : (degree+1)*stride ≤ fuel := by
      rw [← decompose]
      exact Nat.le_trans (Nat.mul_le_mul_right stride full) (Nat.le_add_right _ _)
    rw [Nat.min_eq_right (by simpa [Nat.mul_comm] using fits)]
    calc
      _ = sumPhases (fun i => degree+1+(if i<(0:Nat) then 1 else 0)) stride := by
        apply sumPhases_congr
        intro i phase
        simp only [coefficientCount, horizon, if_pos phase, Nat.not_lt_zero, if_false, Nat.add_zero]
        apply Nat.min_eq_left
        change degree+1 ≤ quotient+(if i<remainder then 1 else 0)
        omega
      _ = stride*(degree+1) := by rw [sum_round_and_remainder]; simp

/-! ## Clip a representation without changing its funded observations -/

section Newton

open Lean.Grind

private theorem binom_past (k i : Nat) (late : k<i) :
    HasseCentre.binom k i=0 := by
  induction k generalizing i with
  | zero => cases i <;> first | omega | rfl
  | succ k ih =>
    cases i with
    | zero => omega
    | succ i =>
      rw [HasseCentre.binom, ih i (by omega), ih (i+1) (by omega)]

theorem newton_trim [IntModule M] (coeff : Nat → M) {small large index : Nat}
    (funded : index < small) (ordered : small ≤ large) :
    DyadicReview.newtonM coeff small index=DyadicReview.newtonM coeff large index := by
  induction large with
  | zero => omega
  | succ large ih =>
    by_cases exactLength : small=large+1
    · rw [exactLength]
    · unfold DyadicReview.newtonM at *
      rw [DyadicReview.sumM, binom_past index large (by omega)]
      simp only [Int.natCast_zero, IntModule.zero_zsmul, AddCommMonoid.add_zero]
      exact ih (by omega)

/-- Higher coefficients are optional only because all evaluated ranks are
    funded, not because they happen to vanish at the entry state. -/
theorem funded_newton_exact [IntModule M] (coeff : Nat → M)
    {fuel stride degree rho j : Nat} (phase : rho<stride)
    (funded : j*stride+rho<fuel) :
    DyadicReview.newtonM coeff (coefficientCount fuel stride degree rho) j =
      DyadicReview.newtonM coeff (degree+1) j := by
  by_cases enough : degree+1≤horizon fuel stride rho
  · rw [coefficientCount, Nat.min_eq_left enough]
  · rw [coefficientCount, Nat.min_eq_right (by omega)]
    exact newton_trim coeff ((horizon_exact phase).mpr funded) (by omega)

end Newton

/-- The old primitive-degree theorem applies to the funded truncation itself.
This cap is a reduction modulo 2 after stripping content, not a claim that
the higher integer coefficients vanish. Actual parity-root factors can be
smaller still. -/
theorem funded_primitive_degree {w m fuel stride degree rho : Nat}
    (wave : EffectiveDegree.Phase w m) (rank : 0<m) :
    let d := coefficientCount fuel stride degree rho - 1
    EffectiveDegree.BoundedPrimitive
      (EffectiveDegree.monomial (EffectiveDegree.scaled wave.coeff d) d)
      d (min d (EffectiveDegree.cutoff m)) := by
  let d := coefficientCount fuel stride degree rho - 1
  rcases EffectiveDegree.doubled_phase_monomial_degree wave rank d with zero | nonzero
  · exact Or.inl zero
  · obtain ⟨t,common,witness,tail⟩ := nonzero
    exact Or.inr ⟨t,common,witness,fun i inside upper => tail i inside (by omega)⟩

/-- The shadow modulus exponent is w + v2(d!). It stays within w + D
even after widening for the falling-factorial denominator. -/
theorem funded_shadow_precision (w fuel stride degree rho : Nat) :
    w+EffectiveDegree.facOrder (coefficientCount fuel stride degree rho-1) ≤ w+degree := by
  have count : coefficientCount fuel stride degree rho ≤ degree+1 :=
    Nat.min_le_left _ _
  unfold EffectiveDegree.facOrder
  omega


/-- Even the funded, clipped polynomial is the actual doubled orbit of the
certified carrier at that rank. The phase seed is a power of the same
operator, not an independent entry semantics. -/
theorem admitted_doubled_funded_observation
    {M : Type u} [Lean.Grind.IntModule M] {A : DyadicReview.Linear M} {p w : Nat}
    (word : DyadicReview.WordTorsion M w) (width : 0<w)
    (half : ∀ x, DyadicReview.Layer 2 (DyadicReview.phaseDiff A p x))
    (seed : M) {fuel rho j : Nat} (phase : rho<p+p) (paid : j*(p+p)+rho<fuel) :
    let phaseOrbit := fun k => DyadicReview.power (DyadicReview.power A (p+p)) k
      (DyadicReview.power A rho seed)
    let d := (w+1)/2-1
    DyadicReview.power A (j*(p+p)+rho) seed =
      DyadicReview.newtonM (fun i => DyadicReview.differences i phaseOrbit 0)
        (coefficientCount fuel (p+p) d rho) j := by
  let n := (w+1)/2
  let phaseSeed := DyadicReview.power A rho seed
  let orbit := fun k => DyadicReview.power (DyadicReview.power A (p+p)) k phaseSeed
  have powerLaw (k : Nat) :
      DyadicReview.power (DyadicReview.power A (p+p)) k phaseSeed =
        DyadicReview.power A (k*(p+p)) phaseSeed := by
    induction k with
    | zero => rw [Nat.zero_mul] <;> rfl
    | succ k ih =>
      change DyadicReview.power A (p+p) (orbit k) =
        DyadicReview.power A ((k+1)*(p+p)) phaseSeed
      rw [show orbit k=DyadicReview.power A (k*(p+p)) phaseSeed from ih,
        Nat.succ_mul, Nat.add_comm (k*(p+p)) (p+p)]
      exact (DyadicReview.power_add A (p+p) (k*(p+p)) phaseSeed).symm
  have halted : DyadicReview.power (DyadicReview.diff (DyadicReview.power A (p+p))) n phaseSeed=0 :=
    DyadicReview.doubled_phase_degree word half n (by dsimp [n]; omega) phaseSeed
  have zero : ∀ k, DyadicReview.differences n orbit k=0 := by
    intro k
    change DyadicReview.differences n
      (fun l => DyadicReview.power (DyadicReview.power A (p+p)) l phaseSeed) k=0
    rw [DyadicReview.orbit_difference, halted, (DyadicReview.power _ k).onZero]
  have clipped := funded_newton_exact (fun i => DyadicReview.differences i orbit 0)
    (degree:=n-1) phase paid
  rw [show n-1+1=n by dsimp [n]; omega] at clipped
  dsimp only
  change DyadicReview.power A (j*(p+p)+rho) seed =
    DyadicReview.newtonM (fun i => DyadicReview.differences i orbit 0)
      (coefficientCount fuel (p+p) (n-1) rho) j
  rw [DyadicReview.power_add]
  exact (powerLaw j).symm.trans ((DyadicReview.newton_representation n orbit zero j).trans clipped.symm)

/-! ### Use the available precision, not the final precision, on each lift

For a visible minimum-order lifted seed, the normalized shadow coefficient
at index i has order at least i + popcount(i) minus the seed witness weight.
This bounds the coefficients a precision-b stage needs before any Taylor
shift, without assuming that the full polynomial has that small degree.
-/

/-- Keep even the constant slot at low precision. -/
def precisionSlots (rank precision : Nat) : Nat :=
  max 1 (rank-1+rank.log2+precision-1)

theorem high_shadow_divisible_at_precision {w m d v j i content bits : Nat}
    (wave : EffectiveDegree.Phase w m)
    (minimum : ∀ k, k<m → HasseCentre.W v ∣ wave.lift k)
    (witness : EffectiveDegree.Exact v (wave.lift j)) (rank : j<m)
    (visible : v+2*j<w) (jIn : j≤d) (iIn : i≤d)
    (common : ∀ k, k≤d → HasseCentre.W content ∣ EffectiveDegree.scaled wave.coeff d k)
    (outside : precisionSlots m bits≤i) :
    HasseCentre.W (content+bits) ∣ EffectiveDegree.scaled wave.coeff d i := by
  have all := EffectiveDegree.recurrence_divisibility wave.recurrence minimum
  have atSeed : EffectiveDegree.Exact (v+2*j) (wave.coeff j) := by
    apply EffectiveDegree.exact_congruence visible _ (wave.congruent j)
    simpa [Nat.add_comm] using
      EffectiveDegree.exact_product (EffectiveDegree.exact_power (2*j)) witness
  have order := EffectiveDegree.exact_scaled jIn atSeed
  have bound : content ≤ EffectiveDegree.facOrder d+v+j+DegreeWeight.popcount j := by
    by_cases holds : content≤EffectiveDegree.facOrder d+v+j+DegreeWeight.popcount j
    · exact holds
    · exact (order.2 (EffectiveDegree.div_weaken (by omega) (common j jIn))).elim
  have popJ := EffectiveDegree.popcount_bound rank
  have iPositive : 0<i := by unfold precisionSlots at outside; omega
  have popI := EffectiveDegree.popcount_positive iPositive
  have fits : content+bits ≤ EffectiveDegree.facOrder d+v+i+DegreeWeight.popcount i := by
    unfold precisionSlots at outside
    omega
  by_cases alive : v+2*i≤w
  · exact EffectiveDegree.div_weaken fits (EffectiveDegree.low_scaled iIn
      (EffectiveDegree.coeff_div wave alive (all i)))
  · rw [EffectiveDegree.scaled, EffectiveDegree.coeff_zero wave (by omega) (all i), Int.mul_zero]
    exact Int.dvd_zero _

/-- No entrance parity is a membership condition. If the least integer
lift is clipped by the word modulus, every later index is already zero.
Otherwise the same visible witness bounds each finite-precision sweep. -/
theorem normalized_shadow_precision {w m d : Nat}
    (wave : EffectiveDegree.Phase w m) (rank : 0<m) :
    (∀ i, i≤d → EffectiveDegree.scaled wave.coeff d i=0) ∨
    ∃ t, (∀ i, i≤d → HasseCentre.W t ∣ EffectiveDegree.scaled wave.coeff d i) ∧
      (∃ j, j≤d ∧ EffectiveDegree.Exact t (EffectiveDegree.scaled wave.coeff d j)) ∧
      (∀ b i, i≤d → precisionSlots m b≤i →
        HasseCentre.W (t+b) ∣ EffectiveDegree.scaled wave.coeff d i) := by
  rcases EffectiveDegree.doubled_phase_degree wave rank d with zeros | ⟨t,common,witness,_⟩
  · exact Or.inl zeros
  · refine Or.inr ⟨t,common,witness,?_⟩
    intro bits i inside outside
    have lower : m-1≤i := by
      have degree := EffectiveDegree.cutoff_ge rank
      by_cases singleton : m=1
      · subst m
        omega
      · unfold EffectiveDegree.cutoff at degree
        unfold precisionSlots at outside
        omega
    rcases EffectiveDegree.common_or_zero wave.lift m with zeros | ⟨v,j,early,order,minSeed⟩
    · rw [EffectiveDegree.scaled, EffectiveDegree.all_coeff_zero wave zeros i, Int.mul_zero]
      exact Int.dvd_zero _
    · by_cases visible : v+2*j<w
      · exact high_shadow_divisible_at_precision wave minSeed order early visible (by omega)
          inside common outside
      · have all := EffectiveDegree.recurrence_divisibility wave.recurrence minSeed
        rw [EffectiveDegree.scaled, EffectiveDegree.coeff_zero wave (by omega) (all i), Int.mul_zero]
        exact Int.dvd_zero _

private theorem sweepSlots_le (degree rank : Nat) (widths : List Nat)
    (positive : ∀ b, b ∈ widths → 0<b) :
    (widths.map (fun b => min (degree+1) (precisionSlots rank b))).sum
      ≤ min ((degree+1)*widths.length)
        ((rank-1+rank.log2)*widths.length+widths.sum) := by
  induction widths with
  | nil => simp
  | cons b rest ih =>
    have old := ih (fun x hx => positive x (List.mem_cons_of_mem b hx))
    have p := positive b (List.mem_cons_self ..)
    have slot : precisionSlots rank b ≤ rank-1+rank.log2+b := by
      unfold precisionSlots
      omega
    apply Nat.le_min.mpr
    constructor
    · simp only [List.map_cons, List.sum_cons, List.length_cons, Nat.mul_succ]
      have sum := Nat.add_le_add (Nat.min_le_left (degree+1) (precisionSlots rank b))
        (Nat.le_trans old (Nat.min_le_left _ _))
      omega
    · simp only [List.map_cons, List.sum_cons, List.length_cons, Nat.mul_succ]
      have sum := Nat.add_le_add (Nat.le_trans (Nat.min_le_right (degree+1) (precisionSlots rank b)) slot)
        (Nat.le_trans old (Nat.min_le_right _ _))
      omega

/-- Geometric lifting pays the sum of the needed slots, capped both by
the full degree at each round and by the sum of its reached precisions. -/
theorem capped_precision_sweep (degree rank seed prec : Nat) :
    let widths := BitCost.liftScheduleFrom seed prec
    (widths.map (fun b => min (degree+1) (precisionSlots rank b))).sum
      ≤ min ((degree+1)*widths.length) ((rank-1+rank.log2)*widths.length+3*prec) := by
  dsimp only
  have step := sweepSlots_le degree rank (BitCost.liftScheduleFrom seed prec)
    (fun b hb => (BitCost.liftSchedule_member b seed prec hb).1)
  have total : (BitCost.liftScheduleFrom seed prec).sum≤3*prec := by
    by_cases active : 1≤seed ∧ seed<prec
    · have exactTotal := BitCost.liftSchedule_sum_add_lt seed prec active
      omega
    · simp [BitCost.liftScheduleFrom, active]
  apply Nat.le_min.mpr
  exact ⟨Nat.le_trans step (Nat.min_le_left _ _),
    Nat.le_trans step (Nat.le_trans (Nat.min_le_right _ _) (Nat.add_le_add_left total _))⟩

/-- Charge the factor sweep against the slots at each reached precision.
A concrete implementation must still justify its per-slot factor cost. -/
theorem counted_precision_factor (degree rank seed prec scale : Nat) (cost : Nat → Nat)
    (perStage : ∀ b ∈ BitCost.liftScheduleFrom seed prec,
      cost b ≤ scale*min (degree+1) (precisionSlots rank b)) :
    let widths := BitCost.liftScheduleFrom seed prec
    (widths.map cost).sum ≤
      scale*min ((degree+1)*widths.length) ((rank-1+rank.log2)*widths.length+3*prec) := by
  have added := BitCost.stage_sum_le cost (fun b => min (degree+1) (precisionSlots rank b))
    scale (BitCost.liftScheduleFrom seed prec) perStage
  exact Nat.le_trans added (Nat.mul_le_mul_left scale (capped_precision_sweep degree rank seed prec))

private theorem doubledExampleSchedule :
    BitCost.liftScheduleFrom 1 90 = [2,4,8,16,32,64,90] := by
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_pos (by decide)]
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_pos (by decide)]
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_pos (by decide)]
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_pos (by decide)]
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_pos (by decide)]
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_pos (by decide)]
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_neg (by decide)]

example :
    ((BitCost.liftScheduleFrom 1 90).map (fun b => min 32 (precisionSlots 3 b))).sum = 134 ∧
    ((BitCost.liftScheduleFrom 1 90).map (fun b => min 32 (precisionSlots 4 b))).sum = 142 := by
  rw [doubledExampleSchedule]
  decide


/-! ## Select one earliest paid cut, then use the original Tick -/

def PhaseHit (stride rho : Nat) (hit : Nat → Prop) (rank : Nat) : Prop :=
  ∃ j, rank=j*stride+rho ∧ hit j

def liftCandidate (stride rho : Nat) (candidate : Option Nat) : Option Nat :=
  candidate.map (fun j => j*stride+rho)

theorem lift_candidate_exact {fuel stride rho : Nat} {hit : Nat → Prop}
    {candidate : Option Nat} (phase : rho<stride)
    (checked : SodsOrderedCut.First hit (horizon fuel stride rho) candidate) :
    SodsOrderedCut.First (PhaseHit stride rho hit) fuel (liftCandidate stride rho candidate) := by
  cases candidate with
  | none =>
    intro k paid fires
    obtain ⟨j,rfl,hj⟩ := fires
    exact checked j ((horizon_exact phase).mpr paid) hj
  | some j =>
    refine ⟨(horizon_exact phase).mp checked.1, ⟨j,rfl,checked.2.1⟩, ?_⟩
    intro k before fires
    obtain ⟨i,rfl,hi⟩ := fires
    have earlier := (SodsOrderedCut.rank_lt_iff phase phase).mp before
    have lt : i<j := earlier.elim id (fun h => (Nat.lt_irrefl _ h.2).elim)
    exact checked.2.2 i lt hi

theorem first_congr_in_funding {f g : Nat → Prop} {fuel : Nat} {candidate : Option Nat}
    (same : ∀ j, j<fuel → (f j ↔ g j))
    (checked : SodsOrderedCut.First f fuel candidate) :
    SodsOrderedCut.First g fuel candidate := by
  cases candidate with
  | none => exact fun j paid fires => checked j paid ((same j paid).mpr fires)
  | some i =>
    refine ⟨checked.1,(same i checked.1).mp checked.2.1,?_⟩
    intro j early fires
    exact checked.2.2 j early ((same j (Nat.lt_trans early checked.1)).mpr fires)

section
open Lean.Grind

theorem select_funded_newton [IntModule M] (phases : List Nat) (coeff : Nat → Nat → M)
    (hit : Nat → M → Prop) (seek : Nat → Option Nat) (fuel stride degree : Nat)
    (valid : ∀ rho, rho ∈ phases → rho<stride)
    (exactLocal : ∀ rho, rho ∈ phases →
      SodsOrderedCut.First
        (fun j => hit rho (DyadicReview.newtonM (coeff rho)
          (coefficientCount fuel stride degree rho) j)) (horizon fuel stride rho) (seek rho)) :
    SodsOrderedCut.First
      (fun rank => ∃ rho, rho ∈ phases ∧ PhaseHit stride rho
        (fun j => hit rho (DyadicReview.newtonM (coeff rho) (degree+1) j)) rank)
      fuel (SodsOrderedCut.select (fun rho => liftCandidate stride rho (seek rho)) phases) := by
  apply SodsOrderedCut.select_is_first
  intro rho member
  have phase := valid rho member
  apply lift_candidate_exact phase
  apply first_congr_in_funding _ (exactLocal rho member)
  intro j paid
  rw [funded_newton_exact (coeff rho) phase ((horizon_exact phase).mp paid)]

end

/-- A local event can be a normal next Tick, not just a terminal stop.
The remaining budget is handled by the same interpreter. No optimized
continuation through a stopped cut is introduced here. -/
theorem resume_at_first_cut {step : S → SodsPaidPrefix.Tick S E W}
    {trace : SodsOrderedCut.Trace S E} {event : Nat → Prop}
    {fuel : Nat} {candidate : Option Nat}
    (first : SodsOrderedCut.First event fuel candidate)
    (sound : ∀ j, ¬event j →
      step (trace.state j) = .next (trace.state (j+1)) (trace.retires j) (trace.emitted j)) :
    let length := candidate.getD fuel
    SodsPaidPrefix.continuation step (fuel-length) (SodsOrderedCut.summarized trace 0 length) =
      SodsPaidPrefix.run step fuel (trace.state 0) := by
  have funded : candidate.getD fuel ≤ fuel := by
    cases candidate with
    | none => exact Nat.le_refl _
    | some _ => exact Nat.le_of_lt first.1
  have quiet : ∀ j, j<candidate.getD fuel → ¬event j := by
    cases candidate with
    | none => exact first
    | some _ => exact first.2.2
  have cut := SodsOrderedCut.run_quiet sound 0 (candidate.getD fuel)
    (fun j _ paid => quiet j (by omega))
  have resume := SodsPaidPrefix.restart_at_paid_cut step (candidate.getD fuel)
    (fuel-candidate.getD fuel) (trace.state 0)
  have total : candidate.getD fuel+(fuel-candidate.getD fuel)=fuel := by omega
  rw [total,cut] at resume
  exact resume.symm

/-- Restore the exact projected run through the existing Tick refinement;
    projection cannot erase a field the reference promises to return. -/
theorem resume_at_projected_first_cut {step : S → SodsPaidPrefix.Tick S E W}
    {project : S → V} {interp : V → SodsPaidPrefix.Tick V E W}
    {trace : SodsOrderedCut.Trace V E} {event : Nat → Prop} {fuel : Nat} {candidate : Option Nat}
    (law : ∀ s, interp (project s) = (step s).map project) (s : S)
    (entry : trace.state 0=project s) (first : SodsOrderedCut.First event fuel candidate)
    (sound : ∀ j, ¬event j →
      interp (trace.state j) = .next (trace.state (j+1)) (trace.retires j) (trace.emitted j)) :
    let length := candidate.getD fuel
    SodsPaidPrefix.continuation interp (fuel-length) (SodsOrderedCut.summarized trace 0 length) =
      (SodsPaidPrefix.run step fuel s).map project := by
  have resume := resume_at_first_cut first sound
  dsimp only at resume ⊢
  rw [resume,entry]
  exact SodsPaidPrefix.all_cuts_refine law fuel s

/-! ## Count only funded phase work

As in BitCost, the inputs are implementation charges to be justified by a
specific evaluator. Admission, binding, state restoration and mandatory
effects are separate; none are counted as skipped guest instructions.
-/

def phaseCharge (c : BitCost.StageCosts) : Nat := c.coefficients+c.factor+c.roots

structure PhaseBudget (mul : BitCost.MulModel) (weight : BitCost.StageCosts)
    (fuel stride degree w qCap seed precision : Nat) (q : Nat → Nat)
    (cost : Nat → BitCost.StageCosts) : Prop where
  empty : ∀ rho, rho<stride → coefficientCount fuel stride degree rho=0 → phaseCharge (cost rho)=0
  stages : ∀ rho, rho<stride → 0<coefficientCount fuel stride degree rho →
    BitCost.StageBounds mul weight fuel w (coefficientCount fuel stride degree rho-1)
      (q rho) seed precision (cost rho)
  coefficients : ∀ rho, rho<stride → 0<coefficientCount fuel stride degree rho →
    (cost rho).coefficients ≤ weight.coefficients *
      (coefficientCount fuel stride degree rho * mul.M w)
  rank : ∀ rho, rho<stride → 0<coefficientCount fuel stride degree rho →
    q rho < coefficientCount fuel stride degree rho ∧ q rho≤qCap

def unitPhaseCharge (mul : BitCost.MulModel) (weight : BitCost.StageCosts)
    (w qCap precision : Nat) : Nat :=
  weight.coefficients*mul.M w+
    3*weight.factor*(qCap+1)*mul.M precision+
    weight.roots*(qCap+1)^2*mul.M precision

theorem phase_charges_fit_rectangle (mul : BitCost.MulModel) (weight : BitCost.StageCosts)
    (fuel stride degree w qCap seed precision : Nat) (q : Nat → Nat)
    (cost : Nat → BitCost.StageCosts) (positive : 0<stride) (prec : 0<precision)
    (checked : PhaseBudget mul weight fuel stride degree w qCap seed precision q cost) :
    sumPhases (fun rho => phaseCharge (cost rho)) stride ≤
      min fuel (stride*(degree+1))*unitPhaseCharge mul weight w qCap precision := by
  rw [← coefficientTotal_exact fuel stride degree positive]
  unfold coefficientTotal
  rw [← sumPhases_mul]
  apply sumPhases_le
  intro rho phase
  let n := coefficientCount fuel stride degree rho
  change phaseCharge (cost rho)≤n*unitPhaseCharge mul weight w qCap precision
  by_cases enabled : 0<n
  · have stage := checked.stages rho phase enabled
    have rows := checked.rank rho phase enabled
    have qn : q rho+1≤n := by omega
    have cap : q rho+1≤qCap+1 := Nat.succ_le_succ rows.2
    have full : n-1+1=n := by omega
    have lifts := BitCost.liftWork_le_three mul seed precision prec
    have coeff : (cost rho).coefficients≤n*(weight.coefficients*mul.M w) := by
      simpa [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm] using
        checked.coefficients rho phase enabled
    have factor : (cost rho).factor≤n*(3*weight.factor*(qCap+1)*mul.M precision) := by
      calc
        _ ≤ weight.factor*((n-1+1)*(q rho+1)*BitCost.liftWork mul seed precision) := stage.factor
        _ ≤ weight.factor*(n*(qCap+1)*(3*mul.M precision)) := by
          rw [full]
          exact Nat.mul_le_mul_left _ (Nat.mul_le_mul (Nat.mul_le_mul_left n cap) lifts)
        _ = _ := by simp [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
    have cube : (q rho+1)^3≤n*(qCap+1)^2 := by
      rw [show (q rho+1)^3=(q rho+1)*(q rho+1)^2 by rw [Nat.pow_succ, Nat.mul_comm]]
      exact Nat.mul_le_mul qn (Nat.pow_le_pow_left cap 2)
    have roots : (cost rho).roots≤n*(weight.roots*(qCap+1)^2*mul.M precision) := by
      calc
        _ ≤ weight.roots*((q rho+1)^3*mul.M precision) := stage.roots
        _ ≤ weight.roots*(n*(qCap+1)^2*mul.M precision) :=
          Nat.mul_le_mul_left _ (Nat.mul_le_mul_right _ cube)
        _ = _ := by simp [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
    calc
      phaseCharge (cost rho) ≤
          n*(weight.coefficients*mul.M w)+
          n*(3*weight.factor*(qCap+1)*mul.M precision)+
          n*(weight.roots*(qCap+1)^2*mul.M precision) :=
        Nat.add_le_add (Nat.add_le_add coeff factor) roots
      _ = n*unitPhaseCharge mul weight w qCap precision := by
        simp [unitPhaseCharge, Nat.mul_add]
  · have zero : n=0 := by omega
    rw [checked.empty rho phase zero]
    exact Nat.zero_le _

/-! ## Worked trace: four phases, seven funded attempts

The two live values are x = rank and y = (x-5)^2 mod 64. At stride four
the phase polynomial is (rho + 4*j - 5)^2. In Newton order its three
integer coefficients are c0 = (rho-5)^2, c1 = (rho-1)^2-c0, c2 = 32.
All observed phase indices are 0 or 1, so binomial(j,2)=0 where we read:

    phase | funded ranks | (c0,c1,c2) | funded y
       0  | 0,4          | 25,-24,32 | 25,1
       1  | 1,5          | 16,-16,32 | 16,0
       2  | 2,6          |  9, -8,32 |  9,1
       3  | 3            |  4,  0,32 |  4

We inspect 2+2+2+1=7 coefficients, not four full degree-two
representations (12). The only first local hit is phase 1 at j=1,
which maps to paid attempt 1*4+1=5. A grant of five reaches state
(x,y)=(5,0) but does not attempt the terminal Tick. A grant of six
attempts it and reports the charged stop with that same saved state.
The little exhaustive local seeker below is just to work this example
by hand; the generic selector accepts any certified exact phase seeker.
-/

section
open Lean.Grind

private def squareGuard (k : Nat) : Int :=
  let x := (k:Int)-5
  (x*x)%64

private def squareCoeffs (rho : Nat) (i : Nat) : Int :=
  let a := (rho:Int)-5
  let b := (rho:Int)-1
  match i with
  | 0 => a*a
  | 1 => b*b-a*a
  | 2 => 32
  | _+3 => 0

private def squareObservation (fuel rho j : Nat) : Int :=
  (DyadicReview.newtonM (squareCoeffs rho) (coefficientCount fuel 4 2 rho) j)%64

private def squareLocal (fuel rho : Nat) : Option Nat :=
  (List.range (horizon fuel 4 rho)).find? (fun j => decide (squareObservation fuel rho j=0))

private def squareCandidate (fuel : Nat) : Option Nat :=
  SodsOrderedCut.select (fun rho => liftCandidate 4 rho (squareLocal fuel rho)) (List.range 4)

example : (List.range 4).map (coefficientCount 7 4 2) = [2,2,2,1] := by decide

example : coefficientTotal 7 4 2=7 := by decide

example : (List.range 4).map (fun rho =>
    (List.range (horizon 7 4 rho)).map (squareObservation 7 rho)) =
    [[25,1],[16,0],[9,1],[4]] := by decide

example : (List.range 4).map (squareLocal 7) = [none,some 1,none,none] := by decide

example : squareCandidate 7=some 5 ∧ squareCandidate 5=none := by decide

private theorem square_candidate_first :
    SodsOrderedCut.First (fun k => squareGuard k=0) 7 (squareCandidate 7) := by
  change SodsOrderedCut.First (fun k => squareGuard k=0) 7 (some 5)
  refine ⟨by decide,by decide,?_⟩
  intro j earlier
  have casesJ : j=0 ∨ j=1 ∨ j=2 ∨ j=3 ∨ j=4 := by omega
  rcases casesJ with e | e | e | e | e <;> subst j <;> decide

private def squareState (k : Nat) : Nat × Int := (k,squareGuard k)

private def squareTick (s : Nat × Int) : SodsPaidPrefix.Tick (Nat × Int) Unit Unit :=
  if s.2=0 then .stopped s () true true []
  else .next (squareState (s.1+1)) true []

private def squareTrace : SodsOrderedCut.Trace (Nat × Int) Unit :=
  ⟨squareState,fun _ => true,fun _ => []⟩

example : let cut := SodsPaidPrefix.run squareTick 5 (squareState 0)
    cut.state=(5,0) ∧ cut.stop=none ∧ cut.paid=5 ∧ cut.retired=5 := by decide

example : let cut := SodsPaidPrefix.run squareTick 6 (squareState 0)
    cut.state=(5,0) ∧ cut.stop=some () ∧ cut.paid=6 ∧ cut.retired=6 := by decide

example :
    let k := (squareCandidate 7).getD 7
    SodsPaidPrefix.continuation squareTick (7-k) (SodsOrderedCut.summarized squareTrace 0 k) =
      SodsPaidPrefix.run squareTick 7 (squareTrace.state 0) := by
  apply resume_at_first_cut square_candidate_first
  intro j notHit
  simp [squareTrace,squareTick,squareState,notHit]

end

#print axioms coefficientTotal_exact
#print axioms admitted_doubled_funded_observation
#print axioms high_shadow_divisible_at_precision
#print axioms normalized_shadow_precision
#print axioms capped_precision_sweep
#print axioms counted_precision_factor
#print axioms funded_newton_exact
#print axioms funded_primitive_degree
#print axioms select_funded_newton
#print axioms resume_at_projected_first_cut
#print axioms phase_charges_fit_rectangle

end SodsFundedPhases
