import Init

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
