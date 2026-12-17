import Init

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
theorem nz (n : Nat) : W n ≠ 0 := Int.ne_of_gt (pos n)
theorem split (a b : Nat) : W (a+b) = W a*W b := Int.pow_add 2 a b

theorem weaken {i j : Nat} {z : Int} (h : i ≤ j) (hz : W j ∣ z) : W i ∣ z := by
  obtain ⟨k, rfl⟩ := Nat.le.dest h
  exact Int.dvd_trans (by rw [split]; exact Int.dvd_mul_right _ _) hz

def Odd (x : Int) : Prop := ∃ k : Int, x = 1+2*k

theorem oddMul {x y : Int} (hx : Odd x) (hy : Odd y) : Odd (x*y) := by
  obtain ⟨a,rfl⟩ := hx
  obtain ⟨b,rfl⟩ := hy
  exact ⟨a+b+2*a*b, by grind⟩

theorem notEven {x : Int} (hx : Odd x) (h : (2:Int) ∣ x) : False := by
  obtain ⟨a,ha⟩ := hx
  obtain ⟨b,hb⟩ := h
  omega

theorem shell (x : Int) (k : Nat) :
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

theorem cancelOdd {x u : Int} {k : Nat} (ho : Odd u) (h : W k ∣ x*u) :
    W k ∣ x := by
  rcases shell x k with ok | ⟨j,hj,v,hv,rfl⟩
  · exact ok
  have low := weaken (show j+1 ≤ k by omega) h
  rw [split j 1, Int.mul_assoc] at low
  exact (notEven (oddMul hv ho) ((Int.mul_dvd_mul_iff_left (nz j)).mp low)).elim

theorem index_lt (i : Nat) : (i:Int) < W i := by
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

theorem sum_dvd {A : Int} {f : Nat → Int} (n : Nat)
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

theorem binom_above {n k : Nat} (h : n<k) : binom n k=0 := by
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

theorem binom_diag (n : Nat) : binom n n=1 := by
  induction n with
  | zero => rfl
  | succ n ih => rw [binom,ih,binom_above (Nat.lt_succ_self _)]

def fac : Nat → Nat
  | 0 => 1
  | n+1 => (n+1)*fac n

theorem fac_pos (n : Nat) : 0<fac n := by
  induction n with
  | zero => decide
  | succ n ih => exact Nat.mul_pos (by omega) ih

private theorem fac_next (n : Nat) : fac (n+1)=(n+1)*fac n := rfl

theorem binom_factor {n k : Nat} (le : k≤n) :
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

theorem sum_zero_fun (n : Nat) : sum (fun _ => 0) n=0 := by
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

theorem sum_congr_lt {f g : Nat → Int} (n : Nat) (h : ∀ i, i<n → f i=g i) :
    sum f n=sum g n := by
  induction n with
  | zero => rfl
  | succ n ih => rw [sum,sum,ih (fun i hi => h i (by omega)),h n (by omega)]

theorem sum_scale (a : Int) (f : Nat → Int) (n : Nat) :
    sum (fun i => a*f i) n=a*sum f n := by
  induction n with
  | zero => simp [sum]
  | succ n ih => simp only [sum,Int.mul_add,ih]

private theorem sum_lin (a b : Int) (f g : Nat → Int) (n : Nat) :
    sum (fun i => a*f i+b*g i) n=a*sum f n+b*sum g n := by
  induction n with
  | zero => simp [sum]
  | succ n ih => simp only [sum,Int.mul_add,ih]; omega

theorem sum_swap (f : Nat → Nat → Int) (a b : Nat) :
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

theorem hasse_even {c d m} (deg : Degree c d m) (a : Int) {i : Nat} (hi : m<i) :
    (2:Int) ∣ hasse c d a i := by
  unfold hasse
  apply sum_dvd
  intro j small
  by_cases low : j<i
  · simp [binom_above low]
  · exact Int.dvd_mul_of_dvd_left (deg.upper j (by omega) (by omega))

theorem hasse_odd {c d m} (deg : Degree c d m) (a : Int) :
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

theorem power {k : Nat} {x : Int} (h : W k ∣ x) (j : Nat) :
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

theorem oddPow {x : Int} (h : Odd x) (i : Nat) : Odd (x^i) := by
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
