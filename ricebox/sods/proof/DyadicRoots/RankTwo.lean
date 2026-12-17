import Init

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
