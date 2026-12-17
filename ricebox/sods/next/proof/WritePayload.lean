import Std.Tactic

/-!
# A write stripe may be input-dependent

Only the bits written by each store are observable. The entry coordinates
below are independent unsigned words; necessity is stated over that
carrier, not an arbitrary smaller owner predicate. The old affine
checker supplies the composed head row. Memory authority and the cutoff
before a denied whole store remain the separate WriteSeries theorem.
-/

namespace Sods.WritePayload
abbrev Inputs (w : Nat) : Nat → Type
  | 0 => Unit
  | n+1 => BitVec w × Inputs w n

inductive Row (w : Nat) : Nat → Type
  | bias : BitVec w → Row w 0
  | term : BitVec w → Row w n → Row w (n+1)

variable {wide low n : Nat}

def zero (w : Nat) : (n : Nat) → Inputs w n
  | 0 => ()
  | k+1 => (0,zero w k)

def eval : {d : Nat} → Row wide d → Inputs wide d → BitVec wide
  | _,.bias b,_ => b
  | _,.term a r,(x,xs) => a*x + eval r xs

def lowRow (w : Nat) : {d : Nat} → Row wide d → Row w d
  | _,.bias b => .bias (b.setWidth w)
  | _,.term a r => .term (a.setWidth w) (lowRow w r)

def lowInput (w : Nat) : {n : Nat} → Inputs wide n → Inputs w n
  | 0,_ => ()
  | _+1,(a,r) => (a.setWidth w,lowInput w r)

theorem project_eval (le : low ≤ wide) (r : Row wide n) (x : Inputs wide n) :
    (eval r x).setWidth low = eval (lowRow low r) (lowInput low x) := by
  induction r with
  | bias b => cases x; rfl
  | term a r ih =>
      obtain ⟨x,xs⟩ := x
      simp only [eval,lowRow,lowInput]
      rw [BitVec.setWidth_add _ _ le, BitVec.setWidth_mul _ _ le,ih]

private theorem narrow_lift (le : low ≤ wide) (x : Inputs low n) :
    lowInput low (lowInput wide x) = x := by
  induction n with
  | zero => cases x; rfl
  | succ k ih =>
      obtain ⟨a,r⟩ := x
      simp [lowInput,BitVec.setWidth_setWidth_of_le _ le,ih]

/-- The constant and each coefficient are uniquely determined by the
zero entry and entries with one coordinate set to one. -/
theorem extensional (a b : Row wide n) (h : ∀ x, eval a x = eval b x) : a = b := by
  induction a with
  | bias a =>
      cases b with
      | bias b => exact congrArg Row.bias (h ())
  | @term k a r ih =>
      cases b with
      | term b s =>
          have tail : r = s := ih s (fun x => by simpa [eval] using h (0,x))
          subst s
          have e : a = b := by
            have measured := congrArg (fun z => z-eval r (zero wide k)) (h (1,zero wide k))
            simpa [eval,BitVec.add_sub_cancel] using measured
          rw [e]

/-- A row comparison on only the observed coefficients is both sufficient
and necessary; no observation of the unwritten bits is required. -/
theorem identical_written_bits (le : low ≤ wide) (a b : Row wide n) :
    lowRow low a = lowRow low b ↔
      ∀ x : Inputs wide n, (eval a x).setWidth low = (eval b x).setWidth low := by
  constructor
  · intro eq x
    simp only [project_eval le,eq]
  · intro eq
    apply extensional
    intro x
    have atLift := eq (lowInput wide x)
    simpa only [project_eval le,narrow_lift le] using atLift

/-- The subtraction/mask check uses the same low-word equality. -/
theorem zero_low_residual_iff (le : low ≤ wide) (a b : BitVec wide) :
    (b-a).setWidth low = 0 ↔ a.setWidth low = b.setWidth low := by
  have law := BitVec.setWidth_add (b-a) a le
  rw [BitVec.sub_add_cancel] at law
  constructor
  · intro z
    simpa [z] using law.symm
  · intro eq
    have same := law.symm.trans eq.symm
    simpa [BitVec.add_sub_cancel] using congrArg (fun v => v - a.setWidth low) same

def laps (T : S → S) : Nat → S → S
  | 0,s => s
  | k+1,s => T (laps T k s)

theorem lap_invariant_iff (le : low ≤ wide) (a after : Row wide n)
    (T : Inputs wide n → Inputs wide n) (composed : ∀ x, eval after x = eval a (T x)) :
    lowRow low a = lowRow low after ↔
      ∀ k x, (eval a (laps T k x)).setWidth low = (eval a x).setWidth low := by
  constructor
  · intro rows k x
    have step := (identical_written_bits le a after).mp rows
    induction k with
    | zero => rfl
    | succ k ih =>
        rw [laps,←composed]
        exact (step _).symm.trans ih
  · intro every
    apply (identical_written_bits le a after).mpr
    intro x
    rw [composed]
    exact (every 1 x).symm

/-- Same low byte despite actual full-word drift; a one-bit residual rejects. -/
example : (BitVec.ofNat 64 256).setWidth 8 = 0 := by decide
example : (BitVec.ofNat 64 257).setWidth 8 ≠ 0 := by decide
example (x : BitVec 64) : (x+65536).setWidth 16 = x.setWidth 16 := by
  rw [BitVec.setWidth_add _ _ (by decide)]
  simp

#print axioms project_eval
#print axioms extensional
#print axioms identical_written_bits
#print axioms zero_low_residual_iff
#print axioms lap_invariant_iff

end Sods.WritePayload
