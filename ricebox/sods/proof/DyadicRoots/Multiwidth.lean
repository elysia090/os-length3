import DyadicRoots.EffectiveDegree
import DyadicRoots.Hasse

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
