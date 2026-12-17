import DyadicRoots.DyadicAlgebra
import DyadicRoots.SymbolicTick

/-!
# Sparse certificates for full-word register observations

The extractor in `verifieder/polynomial.rs` uses sorted pairs of
register indices, with 16 denoting the multiplicative unit. These
operations check the same algebra before calling the existing symbolic
tick/cut model. They do not implement instruction fetch, flags or
dispatch again. List insertion specifies the mathematical effect of
updating at a sorted search position, not Rust's buffer or search code.
-/

namespace SodsSparseForm

open SodsSymbolicTick (Word Register Registers)
open Lean.Grind

/-! ## Pair keys and their ordered representation -/

abbrev Slot := Fin 17

def unit : Slot := 16

structure Key where
  a : Slot
  b : Slot
  ordered : a.val ≤ b.val
  deriving DecidableEq

def Key.code (key : Key) : Nat := 17*key.a.val+key.b.val

theorem Key.code_injective {p q : Key} (same : p.code = q.code) : p = q := by
  have pBound := p.b.isLt
  have qBound := q.b.isLt
  unfold Key.code at same
  have a : p.a = q.a := Fin.ext (by omega)
  have b : p.b = q.b := Fin.ext (by omega)
  cases p
  cases q
  simp_all

/-- Numeric code order is the lexicographic `(u8,u8)` order Rust uses. -/
theorem Key.code_lt (p q : Key) :
    p.code < q.code ↔ p.a.val < q.a.val ∨ p.a = q.a ∧ p.b.val < q.b.val := by
  have pBound := p.b.isLt
  have qBound := q.b.isLt
  rw [Fin.ext_iff]
  unfold Key.code
  omega

def registerSlot (r : Register) : Slot := ⟨r.val,Nat.lt_succ_of_lt r.isLt⟩

def unitKey : Key := ⟨unit,unit,Nat.le_refl _⟩

def variableKey (r : Register) : Key := ⟨registerSlot r,unit,by
  have bound := r.isLt
  change r.val ≤ 16
  omega⟩

def pair (a b : Slot) : Key :=
  if h : a.val ≤ b.val then ⟨a,b,h⟩ else ⟨b,a,by omega⟩

def coord (state : Registers) (s : Slot) : Word :=
  if h : s.val < 16 then state ⟨s.val,h⟩ else 1

@[simp] theorem coord_unit (state : Registers) : coord state unit = 1 := by
  unfold coord
  rw [dif_neg (by decide : ¬ unit.val < 16)]

@[simp] theorem coord_register (state : Registers) (r : Register) :
    coord state (registerSlot r) = state r := by simp [coord,registerSlot,r.isLt]

theorem Key.unit_right {k : Key} (left : k.a = unit) : k.b = unit := by
  have bound := k.b.isLt
  have sorted := k.ordered
  rw [left] at sorted
  change 16 ≤ k.b.val at sorted
  exact Fin.ext (by change k.b.val = 16; omega)

theorem slot_is_reg {s : Slot} (nonUnit : s ≠ unit) : s.val < 16 := by
  have bound := s.isLt
  by_cases ok : s.val < 16
  · exact ok
  · exact False.elim (nonUnit (Fin.ext (by change s.val = 16; omega)))

def Key.value (key : Key) (state : Registers) : Word := coord state key.a * coord state key.b

theorem pair_value (a b : Slot) (state : Registers) :
    (pair a b).value state = coord state a * coord state b := by
  by_cases h : a.val ≤ b.val
  · simp [pair,h,Key.value]
  · simp [pair,h,Key.value,BitVec.mul_comm]

def Key.degree (k : Key) : Nat :=
  if k.a = unit then 0 else if k.b = unit then 1 else 2

/-- The asymmetric tests are the Rust pair product: two at-most-linear
keys multiply by sorting the non-unit slots; a quadratic otherwise needs
a constant partner. Nonzero degree overflow is handled by the caller. -/
def Key.product (p q : Key) : Option Key :=
  if p.b = unit ∧ q.b = unit then some (pair p.a q.a)
  else if p.a = unit then some q
  else if q.a = unit then some p
  else none

theorem Key.product_none_iff (p q : Key) : p.product q = none ↔ 2 < p.degree+q.degree := by
  by_cases pa : p.a = unit
  · simp [Key.product,Key.degree,pa,unit_right pa]
    by_cases qb : q.b = unit <;> by_cases qa : q.a = unit <;> simp_all
  · by_cases qa : q.a = unit
    · simp [Key.product,Key.degree,qa,pa,unit_right qa]
      by_cases pb : p.b = unit <;> simp_all
    · by_cases pb : p.b = unit <;> by_cases qb : q.b = unit <;>
        simp [Key.product,Key.degree,pa,qa,pb,qb]

theorem Key.product_value {p q k : Key} (found : p.product q = some k) (state : Registers) :
    k.value state = p.value state * q.value state := by
  by_cases low : p.b = unit ∧ q.b = unit
  · have eq : pair p.a q.a = k := Option.some.inj (by simpa [Key.product,low] using found)
    rw [← eq,pair_value,Key.value,Key.value,low.1,low.2,coord_unit]
    simp
  · by_cases pa : p.a = unit
    · have eq : q = k := Option.some.inj (by simpa [Key.product,low,pa] using found)
      simp [← eq,Key.value,pa,unit_right pa]
    · by_cases qa : q.a = unit
      · have eq : p = k := Option.some.inj (by simpa [Key.product,low,pa,qa] using found)
        simp [← eq,Key.value,qa,unit_right qa]
      · simp [Key.product,low,pa,qa] at found

/-! ## Sparse insertion, wrapping arithmetic, and normalization -/

abbrev Term := Key × Word
abbrev Form := List Term

def Term.value (term : Term) (state : Registers) : Word := term.2 * term.1.value state

def Form.value : Form → Registers → Word
  | [], _ => 0
  | term :: rest, state => term.value state + Form.value rest state

def Form.normal (form : Form) : Prop :=
  form.Pairwise (fun p q => p.1.code < q.1.code) ∧ ∀ t ∈ form, t.2 ≠ 0

theorem Form.normal_empty : Form.normal [] := by simp [Form.normal]

private def insertLive (key : Key) (c : Word) : Form → Form
  | [] => [(key,c)]
  | t :: rest =>
    if key.code < t.1.code then (key,c) :: t :: rest
    else if t.1.code < key.code then t :: insertLive key c rest
    else if t.2+c = 0 then rest else (t.1,t.2+c) :: rest

def Form.add (form : Form) (key : Key) (c : Word) : Form :=
  if c = 0 then form else insertLive key c form

private theorem insertLive_mem {f : Form} {k : Key} {c : Word} {t : Term}
    (h : t ∈ insertLive k c f) : t.1 = k ∨ t ∈ f := by
  induction f with
  | nil =>
    simp [insertLive] at h
    subst t
    exact Or.inl rfl
  | cons a rest ih =>
    by_cases early : k.code < a.1.code
    · simp only [insertLive,if_pos early,List.mem_cons] at h
      rcases h with eq | eq | later
      · subst t
        exact Or.inl rfl
      · exact Or.inr (List.mem_cons.mpr (Or.inl eq))
      · exact Or.inr (List.mem_cons.mpr (Or.inr later))
    · by_cases late : a.1.code < k.code
      · simp only [insertLive,if_neg early,if_pos late,List.mem_cons] at h
        rcases h with eq | inside
        · exact Or.inr (List.mem_cons.mpr (Or.inl eq))
        · exact (ih inside).imp id (fun m => List.mem_cons.mpr (Or.inr m))
      · have same := Key.code_injective (p := a.1) (q := k) (by omega)
        by_cases cancel : a.2+c = 0
        · exact Or.inr (List.mem_cons.mpr (Or.inr (by
            simpa only [insertLive,if_neg early,if_neg late,if_pos cancel] using h)))
        · simp only [insertLive,if_neg early,if_neg late,if_neg cancel,List.mem_cons] at h
          rcases h with eq | inside
          · exact Or.inl ((congrArg Prod.fst eq).trans same)
          · exact Or.inr (List.mem_cons.mpr (Or.inr inside))

private theorem normal_cons {a : Term} {rest : Form} :
    Form.normal (a::rest) ↔ rest.normal ∧ a.2 ≠ 0 ∧ ∀ t ∈ rest, a.1.code < t.1.code := by
  constructor
  · intro h
    obtain ⟨order, later⟩ := List.pairwise_cons.mp h.1
    exact ⟨⟨later,fun t m => h.2 t (List.mem_cons_of_mem a m)⟩,h.2 a (by simp),order⟩
  · rintro ⟨later,live,order⟩
    refine ⟨List.pairwise_cons.mpr ⟨order,later.1⟩,?_⟩
    intro t m
    rcases List.mem_cons.mp m with eq | inner
    · subst t
      exact live
    · exact later.2 t inner

theorem Form.add_normal {f : Form} (normal : f.normal) (key : Key) (c : Word) :
    (f.add key c).normal := by
  by_cases zero : c = 0
  · simpa [Form.add,zero] using normal
  simp only [Form.add,if_neg zero]
  induction f with
  | nil => exact normal_cons.mpr ⟨Form.normal_empty,zero,by simp⟩
  | cons a rest ih =>
    obtain ⟨later,live,order⟩ := normal_cons.mp normal
    by_cases early : key.code < a.1.code
    · simp only [insertLive,if_pos early]
      refine normal_cons.mpr ⟨normal,zero,?_⟩
      intro t inside
      rcases List.mem_cons.mp inside with eq | inner
      · simpa [eq] using early
      · exact Nat.lt_trans early (order t inner)
    · by_cases late : a.1.code < key.code
      · simp only [insertLive,if_neg early,if_pos late]
        refine normal_cons.mpr ⟨ih later,live,?_⟩
        intro t inside
        rcases insertLive_mem inside with same | inner
        · simpa [same] using late
        · exact order t inner
      · by_cases cancel : a.2+c = 0
        · simpa only [insertLive,if_neg early,if_neg late,if_pos cancel] using later
        · simp only [insertLive,if_neg early,if_neg late,if_neg cancel]
          exact normal_cons.mpr ⟨later,cancel,order⟩

private theorem insert_prefix (before after : Form) (key : Key) (c : Word)
    (earlier : ∀ t ∈ before, t.1.code < key.code) :
    insertLive key c (before++after) = before++insertLive key c after := by
  induction before with
  | nil => rfl
  | cons t rest ih =>
    have left := earlier t (List.mem_cons_self)
    have no : ¬ key.code < t.1.code := by omega
    simp only [List.cons_append,insertLive,if_neg no,if_pos left]
    rw [ih]
    intro a m
    exact earlier a (List.mem_cons_of_mem _ m)

/-- Exact insertion at the gap returned by a sorted search. The
source's successful search instead uses `add_at_found` below. -/
theorem Form.add_at_gap (before after : Form) (key : Key) (c : Word)
    (live : c ≠ 0) (earlier : ∀ t ∈ before, t.1.code < key.code)
    (later : ∀ t ∈ after, key.code < t.1.code) :
    Form.add (before++after) key c = before++(key,c)::after := by
  rw [Form.add,if_neg live,insert_prefix before after key c earlier]
  cases after with
  | nil => rfl
  | cons t rest => simp only [insertLive,if_pos (later t List.mem_cons_self)]

/-- Exact replacement or deletion at the found sorted position. -/
theorem Form.add_at_found (before after : Form) (key : Key) (c old : Word)
    (live : c ≠ 0) (earlier : ∀ t ∈ before, t.1.code < key.code) :
    Form.add (before++(key,old)::after) key c =
      before++(if old+c = 0 then after else (key,old+c)::after) := by
  rw [Form.add,if_neg live,insert_prefix before ((key,old)::after) key c earlier]
  simp only [insertLive,if_neg (Nat.lt_irrefl key.code)]

theorem Form.add_value (f : Form) (key : Key) (c : Word) (state : Registers) :
    (f.add key c).value state = f.value state + c*key.value state := by
  by_cases zero : c = 0
  · simp [Form.add,zero]
  simp only [Form.add,if_neg zero]
  induction f with
  | nil => simp [insertLive,Form.value,Term.value]
  | cons a rest ih =>
    by_cases early : key.code < a.1.code
    · simp only [insertLive,if_pos early,Form.value,Term.value]
      grind only
    · by_cases late : a.1.code < key.code
      · simp only [insertLive,if_neg early,if_pos late,Form.value,ih,Term.value]
        grind only
      · have same := Key.code_injective (p := a.1) (q := key) (by omega)
        by_cases cancel : a.2+c = 0
        · simp only [insertLive,if_pos cancel,Form.value,Term.value,same,if_neg (Nat.lt_irrefl key.code)]
          calc
            Form.value rest state = (a.2+c)*key.value state+Form.value rest state := by simp [cancel]
            _ = a.2*key.value state+Form.value rest state+c*key.value state := by grind only
        · simp only [insertLive,if_neg cancel,Form.value,Term.value,same,if_neg (Nat.lt_irrefl key.code)]
          grind only

def Form.single (key : Key) (c : Word) : Form := Form.add [] key c

theorem Form.single_value (key : Key) (c : Word) (state : Registers) :
    (Form.single key c).value state = c*key.value state := by
  rw [Form.single,Form.add_value]
  simp [Form.value]

def Form.constant (c : Word) : Form := Form.single unitKey c

def Form.variable (r : Register) : Form := Form.single (variableKey r) 1

@[simp] theorem Form.constant_value (c : Word) (state : Registers) :
    (Form.constant c).value state = c := by
  rw [Form.constant,Form.single_value]
  simp [Key.value,unitKey]

@[simp] theorem Form.variable_value (r : Register) (state : Registers) :
    (Form.variable r).value state = state r := by
  rw [Form.variable,Form.single_value]
  simp [Key.value,variableKey]

/-- This is the source's ordered update, with addition or wrapping
negation of each coefficient before insertion. -/
def Form.update (subtract : Bool) (out rhs : Form) : Form :=
  match rhs with
  | [] => out
  | t::rest => Form.update subtract (out.add t.1 (if subtract then -t.2 else t.2)) rest

theorem Form.update_normal {out rhs : Form} (h : out.normal) (subtract : Bool) :
    (Form.update subtract out rhs).normal := by
  induction rhs generalizing out with
  | nil => exact h
  | cons a rest ih => exact ih (Form.add_normal h _ _)

theorem Form.update_value (subtract : Bool) (out rhs : Form) (state : Registers) :
    (Form.update subtract out rhs).value state =
      if subtract then out.value state-rhs.value state else out.value state+rhs.value state := by
  cases subtract <;> induction rhs generalizing out with
  | nil => simp [Form.update,Form.value]
  | cons a rest ih =>
    simp only [Form.update, Bool.false_eq_true, if_false, if_true, ih, Form.add_value,
      Form.value, Term.value, BitVec.neg_mul]
    grind only

def Form.addScaled (out : Form) (scale : Word) : Form → Form
  | [] => out
  | t::rest => Form.addScaled (out.add t.1 (scale*t.2)) scale rest

theorem Form.addScaled_normal {out rhs : Form} (h : out.normal) (scale : Word) :
    (out.addScaled scale rhs).normal := by
  induction rhs generalizing out with
  | nil => exact h
  | cons a rest ih => exact ih (Form.add_normal h _ _)

theorem Form.addScaled_value (out rhs : Form) (scale : Word) (state : Registers) :
    (out.addScaled scale rhs).value state = out.value state+scale*rhs.value state := by
  induction rhs generalizing out with
  | nil => simp [Form.addScaled,Form.value,BitVec.mul_zero]
  | cons a rest ih =>
    simp only [Form.addScaled,ih,Form.add_value,Form.value,Term.value]
    grind only

/-! ## Polynomial product and substitution

A high-degree *monomial pair* with nonzero effective coefficient is a
representation failure. It is not a theorem about sequentiality or
semantic degree; the pair may otherwise cancel later. Zero divisors
matter: the actual `c*d*scale` is reduced before the degree test.
-/

def pairWeight (a b : Term) (scale : Word) : Word := a.2*b.2*scale

structure TooWide where
  left : Term
  right : Term
  scale : Word
  live : pairWeight left right scale ≠ 0
  tooWide : 2 < left.1.degree+right.1.degree

def Form.addPair (out : Form) (a b : Term) (scale : Word) : Except TooWide Form :=
  if h : pairWeight a b scale = 0 then .ok out
  else match product : a.1.product b.1 with
  | some key => .ok (out.add key (pairWeight a b scale))
  | none => .error ⟨a,b,scale,h,(Key.product_none_iff a.1 b.1).mp product⟩

theorem Form.addPair_refuses (out : Form) (a b : Term) (scale : Word) :
    (∃ why, out.addPair a b scale = .error why) ↔
      pairWeight a b scale ≠ 0 ∧ 2 < a.1.degree+b.1.degree := by
  unfold Form.addPair
  by_cases h : pairWeight a b scale = 0
  · rw [dif_pos h]
    simp [h]
  · rw [dif_neg h]
    split
    next key product =>
      have fits : ¬ 2 < a.1.degree+b.1.degree := by
        intro bad
        have exclude := (Key.product_none_iff a.1 b.1).mpr bad
        simp [product] at exclude
      simp [fits]
    next product =>
      have overflow := (Key.product_none_iff a.1 b.1).mp product
      exact ⟨fun _ => ⟨h,overflow⟩,fun _ => ⟨_,rfl⟩⟩

theorem Form.addPair_sound {out result : Form} {a b : Term} {scale : Word}
    (h : out.addPair a b scale = .ok result) (normal : out.normal) :
    result.normal ∧ ∀ state, result.value state = out.value state + scale*a.value state*b.value state := by
  unfold Form.addPair at h
  by_cases zero : pairWeight a b scale = 0
  · rw [dif_pos zero] at h
    have eq : out = result := Except.ok.inj h
    subst result
    refine ⟨normal,fun state => ?_⟩
    have z : scale*a.value state*b.value state = pairWeight a b scale*a.1.value state*b.1.value state := by
      simp only [Term.value,pairWeight]
      grind only
    rw [z,zero]
    grind only
  · rw [dif_neg zero] at h
    split at h
    next key product =>
      have eq : out.add key (pairWeight a b scale) = result := Except.ok.inj h
      subst result
      refine ⟨Form.add_normal normal _ _,fun state => ?_⟩
      rw [Form.add_value,Key.product_value product]
      simp only [Term.value,pairWeight]
      grind only
    next _ => contradiction

def Form.addRow (out : Form) (a : Term) (scale : Word) : Form → Except TooWide Form
  | [] => .ok out
  | b::rest => (out.addPair a b scale).bind (fun mid => Form.addRow mid a scale rest)

def Form.addProduct (out : Form) (rhs : Form) (scale : Word) : Form → Except TooWide Form
  | [] => .ok out
  | a::rest => (out.addRow a scale rhs).bind (fun mid => Form.addProduct mid rhs scale rest)

private theorem addRow_sound {out result : Form} {a : Term} {rhs : Form} {scale : Word}
    (h : out.addRow a scale rhs = .ok result) (normal : out.normal) :
    result.normal ∧ ∀ state, result.value state = out.value state + scale*a.value state*rhs.value state := by
  induction rhs generalizing out with
  | nil =>
    have eq : out = result := Except.ok.inj h
    subst result
    exact ⟨normal,fun state => by simp [Form.value,BitVec.mul_zero]⟩
  | cons b rest ih =>
    cases pairResult : out.addPair a b scale with
    | error why => simp [Form.addRow,pairResult,Except.bind] at h
    | ok mid =>
      have pairLaw := Form.addPair_sound pairResult normal
      have closed := ih (by simpa [Form.addRow,pairResult,Except.bind] using h) pairLaw.1
      refine ⟨closed.1,fun state => ?_⟩
      rw [closed.2,pairLaw.2,Form.value]
      grind only

theorem Form.addProduct_sound {out result lhs rhs : Form} {scale : Word}
    (h : out.addProduct rhs scale lhs = .ok result) (normal : out.normal) :
    result.normal ∧ ∀ state, result.value state = out.value state + scale*lhs.value state*rhs.value state := by
  induction lhs generalizing out with
  | nil =>
    have eq : out = result := Except.ok.inj h
    subst result
    exact ⟨normal,fun state => by simp [Form.value,BitVec.mul_zero,BitVec.zero_mul]⟩
  | cons a rest ih =>
    cases row : out.addRow a scale rhs with
    | error why => simp [Form.addProduct,row,Except.bind] at h
    | ok mid =>
      have rowLaw := addRow_sound row normal
      have closed := ih (by simpa [Form.addProduct,row,Except.bind] using h) rowLaw.1
      refine ⟨closed.1,fun state => ?_⟩
      rw [closed.2,rowLaw.2,Form.value]
      grind only

def Form.multiply (lhs rhs : Form) : Except TooWide Form := Form.addProduct [] rhs 1 lhs

theorem Form.multiply_sound {result lhs rhs : Form}
    (h : lhs.multiply rhs = .ok result) :
    result.normal ∧ ∀ state, result.value state = lhs.value state*rhs.value state := by
  have law := Form.addProduct_sound h Form.normal_empty
  exact ⟨law.1,fun state => by simpa [Form.value] using law.2 state⟩

abbrev Transfer := Register → Form

def step (transfer : Transfer) (state : Registers) : Registers :=
  fun r => (transfer r).value state

def Form.addSubstitution (out : Form) (transfer : Transfer) (t : Term) : Except TooWide Form :=
  if ha : t.1.a = unit then .ok (out.add unitKey t.2)
  else
    let a : Register := ⟨t.1.a.val,slot_is_reg ha⟩
    if hb : t.1.b = unit then .ok (out.addScaled t.2 (transfer a))
    else
      let b : Register := ⟨t.1.b.val,slot_is_reg hb⟩
      out.addProduct (transfer b) t.2 (transfer a)

def Form.substituteInto (out : Form) (transfer : Transfer) : Form → Except TooWide Form
  | [] => .ok out
  | t::rest => (out.addSubstitution transfer t).bind (fun mid => Form.substituteInto mid transfer rest)

def Form.after (form : Form) (transfer : Transfer) : Except TooWide Form :=
  Form.substituteInto [] transfer form

private theorem coord_step {s : Slot} (h : s ≠ unit) (transfer : Transfer) (state : Registers) :
    coord (step transfer state) s = (transfer ⟨s.val,slot_is_reg h⟩).value state := by
  simp [coord,step,slot_is_reg h]

private theorem addSubstitution_sound {out result : Form} {transfer : Transfer} {t : Term}
    (h : out.addSubstitution transfer t = .ok result) (normal : out.normal) :
    result.normal ∧ ∀ state, result.value state = out.value state + t.value (step transfer state) := by
  by_cases ha : t.1.a = unit
  · have eq : out.add unitKey t.2 = result := by simpa [Form.addSubstitution,ha] using h
    subst result
    refine ⟨Form.add_normal normal _ _,fun state => ?_⟩
    simp [Form.add_value,Key.value,Term.value,unitKey,ha,Key.unit_right ha]
  · by_cases hb : t.1.b = unit
    · have eq : out.addScaled t.2 (transfer ⟨t.1.a.val,slot_is_reg ha⟩) = result :=
        Except.ok.inj (by simpa only [Form.addSubstitution,dif_neg ha,dif_pos hb] using h)
      subst result
      refine ⟨Form.addScaled_normal normal _,fun state => ?_⟩
      simp [Form.addScaled_value,Term.value,Key.value,hb,coord_step ha]
    · have prod : out.addProduct (transfer ⟨t.1.b.val,slot_is_reg hb⟩) t.2
          (transfer ⟨t.1.a.val,slot_is_reg ha⟩) = .ok result := by
        simpa only [Form.addSubstitution,dif_neg ha,dif_neg hb] using h
      obtain ⟨clean,value⟩ := Form.addProduct_sound prod normal
      refine ⟨clean,fun state => ?_⟩
      rw [value]
      simp [Term.value,Key.value,coord_step ha,coord_step hb,BitVec.mul_assoc]

theorem Form.substituteInto_sound {form out result : Form} {transfer : Transfer}
    (h : out.substituteInto transfer form = .ok result) (normal : out.normal) :
    result.normal ∧ ∀ state, result.value state = out.value state + form.value (step transfer state) := by
  induction form generalizing out with
  | nil =>
    have eq : out = result := Except.ok.inj h
    subst result
    exact ⟨normal,fun state => by simp [Form.value]⟩
  | cons t rest ih =>
    cases localResult : out.addSubstitution transfer t with
    | error why => simp [Form.substituteInto,localResult,Except.bind] at h
    | ok mid =>
      have one := addSubstitution_sound localResult normal
      have closed := ih (by simpa [Form.substituteInto,localResult,Except.bind] using h) one.1
      refine ⟨closed.1,fun state => ?_⟩
      rw [closed.2,one.2,Form.value,BitVec.add_assoc]

theorem Form.after_sound {form result : Form} {transfer : Transfer}
    (h : form.after transfer = .ok result) :
    result.normal ∧ ∀ state, result.value state = form.value (step transfer state) := by
  have pass := Form.substituteInto_sound h Form.normal_empty
  exact ⟨pass.1,fun state => by simpa [Form.value] using pass.2 state⟩

/-! ## Finite-difference extraction over the same transfer

The rest of the extractor knows no opcodes. Each new row is
`h(T(s)) - h(s)` computed by the checked operations above. The list
must become syntactically empty before the term limit, or exactly at
it. Admission for a tail tries the same test once on `h ∘ T`, without
pretending the incoming rank zero already belongs to that tail.
-/

def Form.difference (form : Form) (transfer : Transfer) : Except TooWide Form :=
  (form.after transfer).map (fun advanced => advanced.update true form)

theorem Form.difference_sound {form next : Form} {transfer : Transfer}
    (found : form.difference transfer = .ok next) :
    next.normal ∧ ∀ state, next.value state = form.value (step transfer state)-form.value state := by
  cases computed : form.after transfer with
  | error msg => simp [Form.difference,computed,Except.map] at found
  | ok advanced =>
    have eq : advanced.update true form = next := by simpa [Form.difference,computed,Except.map] using found
    subst next
    have law := Form.after_sound computed
    exact ⟨Form.update_normal law.1 true,fun state => by rw [Form.update_value,law.2]; rfl⟩

inductive DifferenceRefusal where
  | degree (witness : TooWide)
  | termLimit (remainingHead : Term) (remainingTail : Form)

def differences : Nat → Form → Transfer → Except DifferenceRefusal (List Form)
  | _, [], _ => .ok []
  | 0, t::rest, _ => .error (.termLimit t rest)
  | n+1, t::rest, transfer =>
    let form := t::rest
    match Form.difference form transfer with
    | .error refusal => .error (.degree refusal)
    | .ok next => (differences n next transfer).map (fun terms => form::terms)

def orbit (form : Form) (transfer : Transfer) (entry : Registers) (n : Nat) : Word :=
  form.value (SodsWeightedPaid.iterate (step transfer) entry n)

private theorem orbit_empty (transfer : Transfer) (entry : Registers) :
    orbit [] transfer entry = (fun _ => 0) := rfl

private theorem delta_at_orbit {form next : Form} {transfer : Transfer}
    (found : form.difference transfer = .ok next) (entry : Registers) :
    orbit next transfer entry = DyadicReview.delta (orbit form transfer entry) := by
  funext k
  exact (Form.difference_sound found).2 _

private theorem difference_commutes (sequence : Nat → Word) (i k : Nat) :
    DyadicReview.differences i (DyadicReview.delta sequence) k =
      DyadicReview.differences (i+1) sequence k := by
  induction i generalizing k with
  | zero => rfl
  | succ i ih =>
    change DyadicReview.differences i (DyadicReview.delta sequence) (k+1) -
      DyadicReview.differences i (DyadicReview.delta sequence) k = _
    rw [ih (k+1),ih k]
    rfl

private theorem differences_zero (i k : Nat) :
    DyadicReview.differences i (fun _ => (0:Word)) k = 0 := by
  induction i generalizing k with
  | zero => rfl
  | succ i ih =>
    change DyadicReview.differences i (fun _ => (0:Word)) (k+1) -
      DyadicReview.differences i (fun _ => (0:Word)) k = 0
    rw [ih (k+1),ih k]
    grind only

abbrev Terms := List Form

def Terms.coefficient (forms : Terms) (i : Nat) : Form := forms.getD i []

/-- Success proves the literal difference sequence at every quiet
orbit rank for arbitrary entry registers. Out-of-bounds coefficients
are exactly zero, not merely assumed absent at the sampled entry. -/
theorem differences_checked {limit : Nat} {row : Form} {transfer : Transfer} {terms : Terms}
    (accepted : differences limit row transfer = .ok terms) :
    terms.length ≤ limit ∧ ∀ entry i k,
      orbit (Terms.coefficient terms i) transfer entry k =
        DyadicReview.differences i (orbit row transfer entry) k := by
  have empty {n : Nat} {ts : Terms} (same : ([] : Terms) = ts) :
      ts.length ≤ n ∧ ∀ entry i k, orbit (Terms.coefficient ts i) transfer entry k =
        DyadicReview.differences i (orbit [] transfer entry) k := by
    subst ts
    refine ⟨Nat.zero_le n,fun entry i k => ?_⟩
    simpa [Terms.coefficient,orbit_empty,Form.value] using (differences_zero i k).symm
  induction limit generalizing row terms with
  | zero =>
    cases row with
    | nil => exact empty (Except.ok.inj accepted)
    | cons t rest => contradiction
  | succ n ih =>
    cases row with
    | nil => exact empty (Except.ok.inj accepted)
    | cons t rest =>
      simp only [differences] at accepted
      cases derived : Form.difference (t::rest) transfer with
      | error refusal => simp [derived] at accepted
      | ok next =>
        cases continued : differences n next transfer with
        | error refusal => simp [derived,continued,Except.map] at accepted
        | ok suffix =>
          have eq : (t::rest)::suffix = terms := by simpa [derived,continued,Except.map] using accepted
          subst terms
          have checked := ih continued
          refine ⟨Nat.succ_le_succ checked.1,fun entry i k => ?_⟩
          cases i with
          | zero => rfl
          | succ i =>
            change orbit (Terms.coefficient suffix i) transfer entry k =
              DyadicReview.differences (i+1) (orbit (t::rest) transfer entry) k
            rw [checked.2,delta_at_orbit derived,difference_commutes]

/-- A term-limit refusal names the exact n-th residual. It is
syntactically nonempty, but need not be a nonzero function. -/
theorem difference_limit_witness {n : Nat} {row : Form} {transfer : Transfer} {t : Term} {rest : Form}
    (refused : differences n row transfer = .error (.termLimit t rest))
    (normal : row.normal) :
    Form.normal (t::rest) ∧ ∀ entry k,
      orbit (t::rest) transfer entry k = DyadicReview.differences n (orbit row transfer entry) k := by
  induction n generalizing row with
  | zero =>
    cases row with
    | nil => contradiction
    | cons a tail =>
      have eq : DifferenceRefusal.termLimit a tail = .termLimit t rest := Except.error.inj refused
      cases eq
      exact ⟨normal,fun _ _ => rfl⟩
  | succ n ih =>
    cases row with
    | nil => contradiction
    | cons a tail =>
      simp only [differences] at refused
      cases derived : Form.difference (a::tail) transfer with
      | error why => simp [derived] at refused
      | ok next =>
        cases continued : differences n next transfer with
        | ok terms => simp [derived,continued,Except.map] at refused
        | error why =>
          have eq : why = .termLimit t rest := by simpa [derived,continued,Except.map] using refused
          subst why
          have law := ih continued (Form.difference_sound derived).1
          refine ⟨law.1,fun entry k => ?_⟩
          rw [law.2,delta_at_orbit derived,difference_commutes]

structure Series where
  tail : Bool
  terms : Terms

def Series.origin (series : Series) : Nat := if series.tail then 1 else 0

theorem Series.origin_le_one (series : Series) : series.origin ≤ 1 := by
  cases series with | mk tail terms => cases tail <;> simp [Series.origin]

inductive BoundedRefusal where
  | noTail (direct : DifferenceRefusal) (substitution : TooWide)
  | both (direct tail : DifferenceRefusal)

def bounded (row : Form) (transfer : Transfer) (limit : Nat) : Except BoundedRefusal Series :=
  match differences limit row transfer with
  | .ok terms => .ok ⟨false,terms⟩
  | .error direct =>
    match row.after transfer with
    | .error why => .error (.noTail direct why)
    | .ok advanced =>
      match differences limit advanced transfer with
      | .ok terms => .ok ⟨true,terms⟩
      | .error why => .error (.both direct why)

theorem after_shifts_orbit {row advance : Form} {transfer : Transfer}
    (computed : row.after transfer = .ok advance) (entry : Registers) :
    orbit advance transfer entry = fun k => orbit row transfer entry (1+k) := by
  funext k
  rw [Nat.add_comm 1 k]
  exact (Form.after_sound computed).2 _

theorem bounded_checked {limit : Nat} {row : Form} {transfer : Transfer} {series : Series}
    (accepted : bounded row transfer limit = .ok series) :
    series.terms.length ≤ limit ∧ ∀ entry i k,
      orbit (series.terms.coefficient i) transfer entry k =
        DyadicReview.differences i (fun j => orbit row transfer entry (series.origin+j)) k := by
  cases direct : differences limit row transfer with
  | ok terms =>
    have eq : Series.mk false terms = series := by simpa [bounded,direct] using accepted
    subst series
    simpa [Series.origin] using differences_checked direct
  | error refusal =>
    cases moved : row.after transfer with
    | error why => simp [bounded,direct,moved] at accepted
    | ok advance =>
      cases tail : differences limit advance transfer with
      | error why => simp [bounded,direct,moved,tail] at accepted
      | ok terms =>
        have eq : Series.mk true terms = series := by simpa [bounded,direct,moved,tail] using accepted
        subst series
        have proof := differences_checked tail
        refine ⟨proof.1,fun entry i k => ?_⟩
        rw [proof.2,after_shifts_orbit moved]
        rfl

/-- Source bound: four terms for an equality/live-out; ordered operand
rows use two. The proof above is independent of this implementation cap. -/
def verify (row : Form) (transfer : Transfer) : Except BoundedRefusal Series :=
  bounded row transfer 4

def verifyOrder (row : Form) (transfer : Transfer) : Except BoundedRefusal Series :=
  bounded row transfer 2

/-- A missing coefficient is the empty form. Shifting by one adds the
next coefficient before evaluation, just as the funded consumer does. -/
def Series.coefficient (series : Series) (i : Nat) (shiftOne : Bool) : Form :=
  if shiftOne then (series.terms.coefficient i).update false (series.terms.coefficient (i+1))
  else series.terms.coefficient i

theorem coefficient_exact {limit : Nat} {row : Form} {transfer : Transfer} {series : Series}
    (accepted : bounded row transfer limit = .ok series)
    (entry : Registers) (i : Nat) (shiftOne : Bool) :
    (series.coefficient i shiftOne).value entry =
      DyadicReview.differences i (fun j => orbit row transfer entry (series.origin+j))
        (if shiftOne then 1 else 0) := by
  let sequence := fun j => orbit row transfer entry (series.origin+j)
  have proof := (bounded_checked accepted).2 entry
  have coeff (j : Nat) :
      (series.terms.coefficient j).value entry = DyadicReview.differences j sequence 0 := proof j 0
  cases shiftOne
  · exact coeff i
  · simp only [Series.coefficient,if_true,Form.update_value,coeff]
    change DyadicReview.differences i sequence 0 +
      (DyadicReview.differences i sequence 1-DyadicReview.differences i sequence 0) =
      DyadicReview.differences i sequence 1
    grind only

/-- Only the proved tail uses the Newton evaluator; rank zero for
origin 1 still sees the live entry. The summation is the already
verified Newton semantics, not a new root/event solver. -/
def Series.evaluate (series : Series) (row : Form) (entry : Registers) (rank : Nat) : Word :=
  if rank < series.origin then row.value entry
  else DyadicReview.newtonM (fun i => (series.terms.coefficient i).value entry)
    series.terms.length (rank-series.origin)

theorem evaluate_exact {limit : Nat} {row : Form} {transfer : Transfer} {series : Series}
    (accepted : bounded row transfer limit = .ok series) (entry : Registers) (rank : Nat) :
    series.evaluate row entry rank = orbit row transfer entry rank := by
  by_cases low : rank < series.origin
  · have small := series.origin_le_one
    have zero : rank = 0 := by omega
    rw [Series.evaluate,if_pos low,zero]
    rfl
  · rw [Series.evaluate,if_neg low]
    let sequence := fun j => orbit row transfer entry (series.origin+j)
    have source := (bounded_checked accepted).2 entry
    have finish : ∀ k, DyadicReview.differences series.terms.length sequence k = 0 := by
      intro k
      have zero : series.terms[series.terms.length]? = none := by simp
      simpa [Terms.coefficient,List.getD,zero,orbit,Form.value] using
        (source series.terms.length k).symm
    have inputs : (fun i => (series.terms.coefficient i).value entry) =
        (fun i => DyadicReview.differences i sequence 0) := funext fun i => source i 0
    rw [inputs]
    rw [← DyadicReview.newton_representation _ _ finish]
    change orbit row transfer entry (series.origin+(rank-series.origin)) = _
    have eq : series.origin+(rank-series.origin) = rank := by omega
    rw [eq]

/-! ## Connect the admitted effects to the existing canonical tick

This layer interprets only `SymbolicTick.Effect`, not x86 encodings.
It builds sparse registers and records the same guard producers.
The denotation theorem makes the existing flag and outgoing-PC proof
apply directly; no new semantics for these fields are introduced.
-/

open SodsSymbolicTick (Alu Operand Effect Flag State Symbols)

def Form.read (source : Operand) (forms : Transfer) : Form :=
  source.readAs Form.constant forms

private theorem read_meaning (source : Operand) (forms : Transfer) :
    Form.value (Form.read source forms) =
      source.readAs (fun w _ => w) (fun i => Form.value (forms i)) := by
  cases source with
  | register => rfl
  | immediate w => exact funext (Form.constant_value w)

private theorem meaning_put (forms : Transfer) (dst : Register) (next : Form) :
    (fun r => Form.value (SodsSymbolicTick.put forms dst next r)) =
      SodsSymbolicTick.put (fun r => Form.value (forms r)) dst (Form.value next) :=
  funext (SodsSymbolicTick.put_pointwise Form.value forms dst next)

private theorem alu_value (op : Alu) (lhs rhs : Form) :
    Form.value (lhs.update (!op.adding) rhs) = fun entry => op.value (lhs.value entry) (rhs.value entry) := by
  funext entry
  cases op <;> simp [Form.update_value,Alu.value,Alu.adding]

structure SourceForms where
  registers : Transfer
  lastZero : Option Form
  lastOrder : Option (Form × Form)
  killed : Flag → Bool
  usesOrder : Bool

def SourceForms.start (usesOrder : Bool) : SourceForms :=
  ⟨Form.variable,none,none,fun _ => false,usesOrder⟩

def SourceForms.meaning (forms : SourceForms) : Symbols :=
  ⟨fun r => Form.value (forms.registers r),
    forms.lastZero.map Form.value,
    forms.lastOrder.map (fun p => (Form.value p.1,Form.value p.2)),
    forms.killed,forms.usesOrder⟩

theorem SourceForms.start_meaning (usesOrder : Bool) :
    (SourceForms.start usesOrder).meaning = Symbols.start usesOrder := by
  change Symbols.mk (fun r => Form.value (Form.variable r)) none none (fun _ => false) usesOrder =
    Symbols.mk (fun r state => state r) none none (fun _ => false) usesOrder
  have law : (fun r => Form.value (Form.variable r)) = (fun r state => state r) :=
    funext fun r => funext fun state => Form.variable_value r state
  rw [law]

def SourceForms.advance (source : SourceForms) (effect : Effect) : Except TooWide SourceForms :=
  let old := source.registers
  let write := SodsSymbolicTick.put old
  let killed := fun f => source.killed f || effect.arithmeticMask.testBit f.position
  match effect with
  | .move dst operand => .ok {source with registers := write dst (Form.read operand old)}
  | .alu op dst =>
    let lhs := old dst
    let rhs := Form.read op.source old
    let result := lhs.update (!op.adding) rhs
    .ok { source with registers := if op.writesDestination then write dst result else old
                      lastZero := some result
                      lastOrder := if source.usesOrder && op.producesOrder then some (lhs,rhs) else none
                      killed := killed }
  | .product dst left right =>
    ((Form.read left old).multiply (Form.read right old)).map fun result =>
      {source with registers := write dst result, lastOrder := none, killed := killed}
  | .branch .. => .ok source

theorem SourceForms.advance_meaning {source result : SourceForms} {effect : Effect}
    (accepted : source.advance effect = .ok result) :
    result.meaning = source.meaning.advance effect := by
  cases effect with
  | move dst src =>
    have eq : {source with registers := SodsSymbolicTick.put source.registers dst (Form.read src source.registers)} = result :=
      Except.ok.inj accepted
    subst result
    simp [SourceForms.meaning,Symbols.advance,Effect.transferAs,meaning_put,read_meaning]
  | branch cond disp =>
    have eq : source = result := Except.ok.inj accepted
    subst result
    rfl
  | product dst left right =>
    cases product : (Form.read left source.registers).multiply (Form.read right source.registers) with
    | error why => simp [SourceForms.advance,product,Except.map] at accepted
    | ok form =>
      let updated : SourceForms := { source with
        registers := SodsSymbolicTick.put source.registers dst form
        lastOrder := none
        killed := fun f => source.killed f || (Effect.product dst left right).arithmeticMask.testBit f.position }
      have eq : updated = result := by simpa [SourceForms.advance,product,Except.map,updated] using accepted
      rw [← eq]
      have value : Form.value form = (fun seed =>
          (Form.read left source.registers).value seed * (Form.read right source.registers).value seed) :=
        funext (Form.multiply_sound product).2
      simp only [updated,SourceForms.meaning,Symbols.advance,Effect.transferAs,meaning_put,value]
      rw [read_meaning,read_meaning]
      rfl
  | alu op dst =>
    simp only [SourceForms.advance,Except.ok.injEq] at accepted
    subst result
    by_cases write : op.writesDestination = true
    · simp [SourceForms.meaning,Symbols.advance,Effect.transferAs,write,meaning_put,alu_value,read_meaning]
    · simp [SourceForms.meaning,Symbols.advance,Effect.transferAs,write,alu_value,read_meaning]

/-- The existing actual charged/retired tick yields the sparse GPR
projection and the existing checked successor. Effects are empty as
in the admitted register-only tick; dispatch remains a premise. -/
theorem projected_sparse_tick {C E W : Type} {source result : SourceForms}
    {entry : Registers} {actual : State C}
    (sync : source.meaning.Sound entry actual) (effect : Effect) (next : Word) {out : Word}
    (accepted : source.advance effect = .ok result)
    (known : source.meaning.predictPC effect next entry = some out) :
    (SodsSymbolicTick.trustedTick effect next actual : SodsPaidPrefix.Tick (State C) E W).map
        SodsSymbolicTick.projectState = .next ⟨step result.registers entry,out,actual.preserved⟩ true [] := by
  have proof := SodsSymbolicTick.projected_tick_exact (E := E) (W := W) sync effect next known
  rw [← SourceForms.advance_meaning accepted] at proof
  exact proof

/-- Accumulate the prescribed normalized effects. The list supplies
already decoded operations and successor evidence elsewhere;
compilation here does not choose which path the CPU actually takes. -/
def compile : SourceForms → List (Effect × Word) → Except TooWide SourceForms
  | source, [] => .ok source
  | source, instruction::tail =>
    (source.advance instruction.1).bind (fun next => compile next tail)

theorem compile_sound {C : Type u} {source result : SourceForms} {entry : Registers} {actual : State C}
    {trace : List (Effect × Word)}
    (sync : source.meaning.Sound entry actual) (compiled : compile source trace = .ok result) :
    result.meaning.Sound entry (trace.foldl (fun s op => SodsSymbolicTick.apply op.1 op.2 s) actual) := by
  induction trace generalizing source actual with
  | nil =>
    have eq : source = result := Except.ok.inj compiled
    subst result
    exact sync
  | cons op tail ih =>
    cases next : source.advance op.1 with
    | error why => simp [compile,next,Except.bind] at compiled
    | ok advanced =>
      have advancedSync := Symbols.advance_sound sync op.1 op.2
      rw [← SourceForms.advance_meaning next] at advancedSync
      exact ih advancedSync (by simpa [compile,next,Except.bind] using compiled)

/-! ## Reading the construction by hand

Let one quiet lap send `x ↦ x+1`, `z ↦ z+1`, and `y ↦ y+x*z`.
The four sparse forms for the y row are `y`, `xz`, `x+z+1`, and
`2`. Applying the same substitution and subtraction to `2` yields
the empty form. At `(x,z,y)=(2,5,7)` these coefficients are
`(7,10,8,2)`. The third lap gives `7+3*10+3*8+2=63`, with no
per-entry coefficient parity test. A cap of three cannot certify
this row; neither can the single-lap tail rescue its cubic term.
-/

private def demoX : Register := 0
private def demoY : Register := 1
private def demoZ : Register := 2
private def demoPairXP (r : Register) := pair (registerSlot demoX) (registerSlot r)

private def demoTransfer : Transfer :=
  fun r => if r = demoX ∨ r = demoZ then (Form.variable r).add unitKey 1
    else if r = demoY then (Form.variable r).add (demoPairXP demoZ) 1
    else Form.variable r

private def demoEntry : Registers := fun r =>
  if r = demoX then 2 else if r = demoZ then 5 else if r = demoY then 7 else 0

example :
    (match verify (Form.variable demoY) demoTransfer with
    | .ok s => decide (s.origin = 0 ∧ s.terms.length = 4 ∧
        (List.range 4).map (fun i => (s.coefficient i false).value demoEntry) = [7,10,8,2] ∧
        s.evaluate (Form.variable demoY) demoEntry 3 = 63)
    | .error _ => false) = true := by decide

example :
    (match bounded (Form.variable demoY) demoTransfer 3 with
    | .error (.both (.termLimit ..) (.termLimit ..)) => true
    | _ => false) = true := by decide

private def overwritten : Transfer := fun r =>
  if r = demoX then Form.constant 1 else Form.variable r

/-- A lost incoming scratch value may create a live rank-zero
exception; the later clock is nevertheless exactly constant. -/
example :
    (match bounded (Form.variable demoX) overwritten 1 with
    | .ok s => decide (s.origin = 1 ∧ s.terms.length = 1 ∧
        s.evaluate (Form.variable demoX) demoEntry 0 = 2 ∧
        s.evaluate (Form.variable demoX) demoEntry 1 = 1)
    | .error _ => false) = true := by decide

/-- Eliminate a wrapped zero before considering the degree-three key. -/
example :
    Form.addPair [] (demoPairXP demoX,0x8000000000000000) (variableKey demoZ,2) 1 = .ok [] := by
  rfl

example : ((Form.constant 0xffffffffffffffff).add unitKey 1) = [] := by decide

private def cancelRow : Form :=
  (Form.single (demoPairXP demoY) 1).add (demoPairXP demoZ) (-1)

private def copiedSquare : Transfer := fun r =>
  if r = demoX then Form.variable demoX else Form.single (demoPairXP demoX) 1

/-- A concrete false negative of the representation gate, not a
counterexample to soundness. Both substituted cubic terms cancel,
but the pairwise degree test has already refused the first one. -/
private theorem cancelled_substitution (state : Registers) :
    cancelRow.value (step copiedSquare state) = 0 := by
  have sq : (step copiedSquare state) demoY = (step copiedSquare state) demoZ := by rfl
  rw [cancelRow,Form.add_value,Form.single_value]
  have t (r : Register) : (demoPairXP r).value (step copiedSquare state) =
      (step copiedSquare state) demoX * (step copiedSquare state) r := by
    simp [demoPairXP,pair_value]
  rw [t,t,sq]
  grind only

theorem refused_row_has_constant_tail (entry : Registers) (k : Nat) :
    orbit cancelRow copiedSquare entry (k+1) = 0 :=
  cancelled_substitution (SodsWeightedPaid.iterate (step copiedSquare) entry k)

example :
    (match bounded cancelRow copiedSquare 4 with
    | .error (.noTail (.degree ..) _) => true
    | _ => false) = true := by decide

#print axioms Form.add_normal
#print axioms Form.add_value
#print axioms Form.add_at_gap
#print axioms Form.add_at_found
#print axioms Form.after_sound
#print axioms Form.addPair_refuses
#print axioms differences_checked
#print axioms difference_limit_witness
#print axioms bounded_checked
#print axioms coefficient_exact
#print axioms evaluate_exact
#print axioms projected_sparse_tick
#print axioms compile_sound
#print axioms refused_row_has_constant_tail

end SodsSparseForm
