import DyadicRoots.Hasse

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

theorem div_weaken {i j : Nat} {z : Int} (ij : i ≤ j)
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

theorem exact_iff_odd {k : Nat} {x : Int} :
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

theorem exact_power (k : Nat) : Exact k (W k) := by
  apply exact_iff_odd.mpr
  exact ⟨1,⟨0,by decide⟩,by simp⟩

theorem exact_product {i j : Nat} {x y : Int}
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

theorem exact_congruence {k w : Nat} {x y : Int} (low : k<w)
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

theorem low_scaled {a : Nat → Int} {d j v : Nat} (inside : j≤d)
    (ha : W (v+2*j) ∣ a j) :
    W (facOrder d+v+j+popcount j) ∣ scaled a d j := by
  have hs := scale_order inside
  have h := Int.mul_dvd_mul hs.2.1 ha
  rw [←power_add] at h
  have jcount : popcount j≤j := by have eq := DegreeWeight.floor_sum_add_popcount j; omega
  exact (show facOrder d-facOrder j+(v+2*j)=facOrder d+v+j+popcount j by
    have hj : facOrder j=j-popcount j := rfl
    omega) ▸ h

theorem exact_scaled {a : Nat → Int} {d j v : Nat} (inside : j≤d)
    (ha : Exact (v+2*j) (a j)) :
    Exact (facOrder d+v+j+popcount j) (scaled a d j) := by
  have hs := scale_order inside
  have h := exact_product hs.2 ha
  have jcount : popcount j≤j := by have eq := DegreeWeight.floor_sum_add_popcount j; omega
  exact (show facOrder d-facOrder j+(v+2*j)=facOrder d+v+j+popcount j by
    have hj : facOrder j=j-popcount j := rfl
    omega) ▸ h

/-- The first m integers either vanish, or one attains their least finite order. -/
theorem common_or_zero (a : Nat → Int) (m : Nat) :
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

theorem coeff_div {w m i v : Nat} (p : Phase w m)
    (le : v+2*i≤w) (div : W v ∣ p.lift i) : W (v+2*i) ∣ p.coeff i := by
  have h := Int.dvd_add (div_weaken le (p.congruent i)) (lifted_div (i := i) div)
  rwa [show p.coeff i-W (2*i)*p.lift i+W (2*i)*p.lift i=p.coeff i by omega] at h

theorem coeff_zero {w m i v : Nat} (p : Phase w m)
    (high : w≤v+2*i) (div : W v ∣ p.lift i) : p.coeff i=0 := by
  have h := Int.dvd_add (p.congruent i) (div_weaken high (lifted_div (i := i) div))
  rw [show p.coeff i-W (2*i)*p.lift i+W (2*i)*p.lift i=p.coeff i by omega] at h
  exact zero_of_word_div (p.canonical i) h

theorem all_coeff_zero {w m : Nat} (p : Phase w m)
    (initial : ∀ j, j<m → p.lift j=0) : ∀ i, p.coeff i=0 := by
  have zero := recurrence_divisibility (z := 0) p.recurrence
    (fun j hj => (initial j hj).symm ▸ Int.dvd_zero 0)
  intro i
  have zi : p.lift i=0 := by obtain ⟨k,h⟩ := zero i; simpa using h
  apply zero_of_word_div (p.canonical i)
  have cong := p.congruent i
  rwa [zi,Int.mul_zero,Int.sub_zero] at cong

def cutoff (m : Nat) : Nat := m-2+m.log2

theorem cutoff_ge {m : Nat} (pos : 0<m) : m-1≤cutoff m := by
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

def word (w : Nat) (x : Int) : Int := x % W w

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
def weight (scalar : Bool) (i j : Nat) : Int :=
  if scalar then (binom i j : Int) else if j=i then 1 else 0

def term (scalar : Bool) (gamma : Nat → Int) (i j : Nat) : Int :=
  W i * weight scalar i j * gamma j

def raw (scalar : Bool) (gamma : Nat → Int) (i : Nat) : Int :=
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
