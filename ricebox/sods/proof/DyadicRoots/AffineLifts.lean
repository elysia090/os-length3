import DyadicRoots.Characteristic
import DyadicRoots.DyadicAlgebra
import DyadicRoots.EffectiveDegree
import DyadicRoots.Hasse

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

theorem combination_scale (m : Nat) (g : Nat → M) (c : Vector) (a : Int) :
    combination m g (scale a c)=a • combination m g c := by
  induction m with
  | zero => exact (IntModule.zsmul_zero a).symm
  | succ m ih =>
    change combination m g (scale a c)+(a*c m) • g m=a • (combination m g c+c m • g m)
    rw [ih,IntModule.mul_zsmul, IntModule.zsmul_add]

theorem combination_marker (m t : Nat) (g : Nat → M) (inside : t<m) :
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

theorem module_sum_zero (n : Nat) :
    DyadicReview.sumM (fun _ => (0:M)) n=0 := by
  induction n with
  | zero => rfl
  | succ n ih => rw [DyadicReview.sumM,ih,AddCommMonoid.add_zero]

theorem combination_add (m : Nat) (g : Nat → M) (a b : Vector) :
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
