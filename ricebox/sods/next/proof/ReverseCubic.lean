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
