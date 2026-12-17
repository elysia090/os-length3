import DyadicRoots.Hasse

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

theorem sumM_closed {P : M → Prop} (zero : P 0)
    (add : ∀ {a b}, P a → P b → P (a+b)) (v : Nat → M) (n : Nat)
    (each : ∀ i, i<n → P (v i)) : P (sumM v n) := by
  induction n with
  | zero => exact zero
  | succ n ih => exact add (ih fun i hi => each i (by omega)) (each n (by omega))

theorem sumM_congr {v z : Nat → M} (n : Nat) (h : ∀ i, i<n → v i=z i) :
    sumM v n=sumM z n := by
  induction n with
  | zero => rfl
  | succ n ih => rw [sumM,sumM,ih (fun i hi => h i (by omega)),h n (by omega)]

theorem power_sum_map (f : Linear M) (v : Nat → M) (n : Nat) :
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

theorem layer_zero (a : Int) : Layer a (0:M) :=
  ⟨0,(IntModule.zsmul_zero a).symm⟩

theorem layer_add {a : Int} {x y : M} (hx : Layer a x) (hy : Layer a y) : Layer a (x+y) := by
  obtain ⟨u,hu⟩ := hx
  obtain ⟨v,hv⟩ := hy
  exact ⟨u+v,by rw [hu,hv,IntModule.zsmul_add]⟩

private theorem layer_sub {a : Int} {x y : M} (hx : Layer a x) (hy : Layer a y) : Layer a (x-y) := by
  obtain ⟨u,hu⟩ := hx
  obtain ⟨v,hv⟩ := hy
  exact ⟨u-v,by rw [hu,hv,IntModule.zsmul_sub]⟩

theorem layer_scale {a : Int} (b : Int) {x : M} (hx : Layer a x) : Layer a (b • x) := by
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

theorem mSum_head (f : Nat → M) (n : Nat) :
    sumM f (n+1)=f 0+sumM (fun i => f (i+1)) n := by
  induction n with
  | zero =>
    change (0:M)+f 0=f 0+0
    grind
  | succ n ih =>
    change sumM f (n+1)+f (n+1)=f 0+(sumM (fun i => f (i+1)) n+f (n+1))
    rw [ih]
    grind

theorem mSum_sub (f g : Nat → M) (n : Nat) :
    sumM f n-sumM g n=sumM (fun i => f i-g i) n := by
  induction n with
  | zero => exact AddCommGroup.sub_self _
  | succ n ih =>
    change sumM f n+f n-(sumM g n+g n)=sumM (fun i => f i-g i) n+(f n-g n)
    rw [← ih]
    grind

def newtonM (c : Nat → M) (len k : Nat) : M :=
  sumM (fun i => (HasseCentre.binom k i:Int) • c i) len

theorem newton_initial (c : Nat → M) (n : Nat) :
    newtonM c (n+1) 0=c 0 := by
  unfold newtonM
  rw [mSum_head]
  change (1:Int) • c 0+sumM (fun i => (0:Int) • c (i+1)) n=c 0
  have rest : sumM (fun i => (0:Int) • c (i+1)) n=0 :=
    sumM_closed (P := fun x : M => x=0) rfl
      (by intro a b ha hb; change a+b=0; rw [ha,hb,AddCommMonoid.add_zero])
      (fun i => (0:Int) • c (i+1)) n (fun i _ => IntModule.zero_zsmul (c (i+1)))
  rw [IntModule.one_zsmul,rest,AddCommMonoid.add_zero]

theorem newton_delta (c : Nat → M) (n k : Nat) :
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
