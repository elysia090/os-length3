import Std.Tactic

/-!
# A checked transfer, not an opcode pattern

A coordinate vector is a family of fixed-width words. A linear transfer
preserves addition and scaling by natural numbers, interpreted modulo the
word width. The difference is not a separate semantics: it is `T - I`.

The certificate checks when powers of `T - I` vanish. The theorem evaluates
any number of laps, including zero. No division is needed in the word ring.
-/
namespace Sods.Affine

abbrev Vector (width : Nat) (Coordinate : Type) := Coordinate → BitVec width

variable {w : Nat} {I : Type}

def zero : Vector w I := fun _ => 0
def add (x y : Vector w I) : Vector w I := fun i => x i + y i
def sub (x y : Vector w I) : Vector w I := fun i => x i - y i
def scale (n : Nat) (x : Vector w I) : Vector w I := fun i => BitVec.ofNat w n * x i

private theorem add_comm (x y : Vector w I) : add x y = add y x := by
  funext i
  exact BitVec.add_comm _ _

private theorem add_assoc (x y z : Vector w I) :
    add (add x y) z = add x (add y z) := by
  funext i
  exact BitVec.add_assoc _ _ _

@[simp] private theorem zero_add (x : Vector w I) : add zero x = x := by
  funext i
  simp [add, zero]

@[simp] private theorem add_zero (x : Vector w I) : add x zero = x := by
  funext i
  simp [add, zero]

private theorem add_shuffle (a b c d : Vector w I) :
    add (add a b) (add c d) = add (add a c) (add b d) := by
  rw [add_assoc, add_assoc, ← add_assoc b c d, add_comm b c, add_assoc]

@[simp] private theorem scale_zero (n : Nat) : scale n (zero : Vector w I) = zero := by
  funext i
  simp [scale, zero]

@[simp] private theorem zero_scale (x : Vector w I) : scale 0 x = zero := by
  funext i
  change 0#w * x i = 0#w
  simp

@[simp] private theorem one_scale (x : Vector w I) : scale 1 x = x := by
  funext i
  change 1#w * x i = x i
  simp

private theorem scale_add_coeff (m n : Nat) (x : Vector w I) :
    scale (m + n) x = add (scale m x) (scale n x) := by
  funext i
  simp only [scale, add, BitVec.ofNat_add, BitVec.add_mul]

theorem scale_product (m n : Nat) (x : Vector w I) :
    scale m (scale n x) = scale (m * n) x := by
  funext i
  simp only [scale, BitVec.ofNat_mul, BitVec.mul_assoc]

private theorem sub_add_sub (a b c d : Vector w I) :
    sub (add a b) (add c d) = add (sub a c) (sub b d) := by
  funext i
  simp only [sub, add, BitVec.sub_eq_add_neg, BitVec.neg_add]
  rw [BitVec.add_assoc, BitVec.add_assoc, ← BitVec.add_assoc (b i) _ _,
    BitVec.add_comm (b i), BitVec.add_assoc]

private theorem scale_sub (n : Nat) (x y : Vector w I) :
    scale n (sub x y) = sub (scale n x) (scale n y) := by
  funext i
  simp only [scale, sub, BitVec.mul_sub]

structure Transfer (w : Nat) (I : Type) where
  apply : Vector w I → Vector w I
  preservesAdd : ∀ x y, apply (add x y) = add (apply x) (apply y)
  preservesScale : ∀ n x, apply (scale n x) = scale n (apply x)

theorem Transfer.preservesZero (t : Transfer w I) : t.apply zero = zero := by
  simpa using t.preservesScale 0 zero

def Transfer.identity : Transfer w I := ⟨id, by intros; rfl, by intros; rfl⟩

/-- Apply the earlier transfer first, then the later transfer. -/
def Transfer.after (later earlier : Transfer w I) : Transfer w I where
  apply x := later.apply (earlier.apply x)
  preservesAdd x y := by rw [earlier.preservesAdd, later.preservesAdd]
  preservesScale n x := by rw [earlier.preservesScale, later.preservesScale]

def Transfer.difference (t : Transfer w I) : Transfer w I where
  apply x := sub (t.apply x) x
  preservesAdd x y := by rw [t.preservesAdd, sub_add_sub]
  preservesScale n x := by rw [t.preservesScale, scale_sub]

private theorem Transfer.as_identity_plus_difference (t : Transfer w I) :
    t.apply = fun x => add x (t.difference.apply x) := by
  funext x i
  change t.apply x i = x i + (t.apply x i - x i)
  rw [BitVec.add_comm (x i), BitVec.sub_add_cancel]

def iterate {S : Type} (step : S → S) : Nat → S → S
  | 0, x => x
  | n + 1, x => step (iterate step n x)

-- Pascal's recurrence, over exact natural numbers before reduction.
def choose : Nat → Nat → Nat
  | 0, 0 => 1
  | 0, _ + 1 => 0
  | _ + 1, 0 => 1
  | n + 1, j + 1 => choose n j + choose n (j + 1)

private def sum (f : Nat → Vector w I) : Nat → Vector w I
  | 0 => zero
  | k + 1 => add (sum f k) (f k)

private theorem sum_add (f g : Nat → Vector w I) (k : Nat) :
    sum (fun i => add (f i) (g i)) k = add (sum f k) (sum g k) := by
  induction k with
  | zero => simp [sum]
  | succ k ih =>
    simp only [sum, ih]
    exact add_shuffle ..

private theorem Transfer.preservesSum (t : Transfer w I) (f : Nat → Vector w I) (k : Nat) :
    t.apply (sum f k) = sum (fun i => t.apply (f i)) k := by
  induction k with
  | zero => simpa only [sum] using t.preservesZero
  | succ k ih => simp only [sum, t.preservesAdd, ih]

private def shifted (f : Nat → Vector w I) : Nat → Vector w I
  | 0 => zero
  | i + 1 => f i

private theorem sum_shifted (f : Nat → Vector w I) (k : Nat) :
    sum (shifted f) (k + 1) = sum f k := by
  induction k with
  | zero => simp [sum, shifted]
  | succ k ih =>
    change add (sum (shifted f) (k + 1)) (f k) = add (sum f k) (f k)
    rw [ih]

private def term (d : Transfer w I) (n : Nat) (x : Vector w I) (j : Nat) : Vector w I :=
  scale (choose n j) (iterate d.apply j x)

/-- Add `k` terms: `Σ_{j<k} choose(n,j) * D^j x`. -/
def newton (d : Transfer w I) (n k : Nat) (x : Vector w I) : Vector w I :=
  sum (term d n x) k

private theorem term_pascal (d : Transfer w I) (n : Nat) (x : Vector w I) :
    term d (n + 1) x = fun j =>
      add (term d n x j) (shifted (fun i => d.apply (term d n x i)) j) := by
  funext j
  cases j with
  | zero =>
    cases n <;> simp [term, choose, shifted, iterate]
  | succ j =>
    simp only [term, choose, shifted, iterate, d.preservesScale, scale_add_coeff]
    exact add_comm _ _

private theorem newton_initial (d : Transfer w I) (degree : Nat) (x : Vector w I) :
    newton d 0 (degree + 1) x = x := by
  induction degree with
  | zero => simp [newton, sum, term, iterate, choose]
  | succ degree ih =>
    change add (newton d 0 (degree + 1) x) (term d 0 x (degree + 1)) = x
    rw [ih]
    simp [term, choose]

private theorem newton_step (d : Transfer w I) (n degree : Nat) (x : Vector w I)
    (vanishes : iterate d.apply (degree + 1) x = zero) :
    newton d (n + 1) (degree + 1) x =
      add (newton d n (degree + 1) x) (d.apply (newton d n (degree + 1) x)) := by
  change d.apply (iterate d.apply degree x) = zero at vanishes
  have last : d.apply (term d n x degree) = zero := by
    rw [term, d.preservesScale, vanishes, scale_zero]
  unfold newton
  rw [term_pascal, sum_add, sum_shifted, d.preservesSum]
  change add _ (sum (fun i => d.apply (term d n x i)) degree) =
    add _ (add (sum (fun i => d.apply (term d n x i)) degree)
      (d.apply (term d n x degree)))
  rw [last, add_zero]

/-- If the first absent difference at the initial state is `D^(degree + 1)`,
the truncated Newton expression is exact for every number of laps. A basis
certificate below is sufficient to make the premise hold for all states. -/
theorem certified_power (t : Transfer w I) (degree n : Nat) (x : Vector w I)
    (vanishes : iterate t.difference.apply (degree + 1) x = zero) :
    iterate t.apply n x = newton t.difference n (degree + 1) x := by
  rw [t.as_identity_plus_difference]
  induction n with
  | zero => exact (newton_initial ..).symm
  | succ n ih =>
    rw [iterate, ih, newton_step t.difference n degree x vanishes]

/-- One ordered ADD/SUB effect, on homogeneous coordinates. The source
is the old coordinate, even when source and destination are the same.
The homogeneous unit can be used as source for an immediate. -/
def rowUpdate [DecidableEq I] (dst src : I) (coefficient : BitVec w) : Transfer w I where
  apply x i := if i = dst then x i + coefficient * x src else x i
  preservesAdd x y := by
    funext i
    by_cases h : i = dst
    · simp only [h, if_pos, add, BitVec.mul_add]
      rw [BitVec.add_assoc, BitVec.add_assoc, ← BitVec.add_assoc (y dst) _ _,
        BitVec.add_comm (y dst), BitVec.add_assoc]
    · simp [h, add]
  preservesScale n x := by
    funext i
    by_cases h : i = dst
    · simp only [h, if_pos, scale, BitVec.mul_add]
      rw [← BitVec.mul_assoc, BitVec.mul_comm coefficient, BitVec.mul_assoc]
    · simp [h, scale]

/-- Compose in program order. Reordering the list changes the claim. -/
def ordered : List (Transfer w I) → Transfer w I
  | [] => Transfer.identity
  | first :: rest => (ordered rest).after first

theorem ordered_correct (program : List (Transfer w I)) (x : Vector w I) :
    (ordered program).apply x = program.foldl (fun s op => op.apply s) x := by
  induction program generalizing x with
  | nil => rfl
  | cons first rest ih => exact ih (first.apply x)

def Transfer.power (t : Transfer w I) : Nat → Transfer w I
  | 0 => Transfer.identity
  | n + 1 => t.after (t.power n)

theorem Transfer.power_correct (t : Transfer w I) (n : Nat) (x : Vector w I) :
    (t.power n).apply x = iterate t.apply n x := by
  induction n with
  | zero => rfl
  | succ n ih =>
    change t.apply ((t.power n).apply x) = t.apply (iterate t.apply n x)
    rw [ih]

/-- A standard test vector: one in coordinate `i`, zero elsewhere. -/
def basis [DecidableEq I] (i : I) : Vector w I := fun j => if j = i then 1 else 0

private def sumOn {K : Type} (f : K → Vector w I) : List K → Vector w I
  | [] => zero
  | k :: rest => add (f k) (sumOn f rest)

private theorem Transfer.preservesSumOn {K : Type} (f : K → Vector w I)
    (t : Transfer w I) (keys : List K) :
    t.apply (sumOn f keys) = sumOn (fun i => t.apply (f i)) keys := by
  induction keys with
  | nil => simpa only [sumOn] using t.preservesZero
  | cons first rest ih => simp only [sumOn, t.preservesAdd, ih]

private theorem coordinates_component [DecidableEq I] (x : Vector w I) (keys : List I)
    (once : keys.Nodup) (i : I) :
    sumOn (fun j => scale (x j).toNat (basis j)) keys i = if i ∈ keys then x i else 0 := by
  induction keys with
  | nil => simp [sumOn, zero]
  | cons j rest ih =>
    obtain ⟨fresh, tail⟩ := List.nodup_cons.mp once
    have recurse := ih tail
    by_cases here : i = j
    · subst j
      simp [sumOn, add, scale, basis, recurse, fresh, BitVec.ofNat_toNat]
    · simp [sumOn, add, scale, basis, List.mem_cons, here, recurse]

private theorem coordinates_expand [DecidableEq I] (x : Vector w I) (keys : List I)
    (once : keys.Nodup) (all : ∀ i, i ∈ keys) :
    sumOn (fun j => scale (x j).toNat (basis j)) keys = x := by
  funext i
  simp [coordinates_component x keys once i, all i]

private theorem zero_sumOn {K : Type} (keys : List K) (f : K → Vector w I)
    (vanishes : ∀ i ∈ keys, f i = zero) : sumOn f keys = zero := by
  induction keys with
  | nil => rfl
  | cons k keys ih =>
    simp only [sumOn, vanishes k List.mem_cons_self, zero_add]
    exact ih (fun i h => vanishes i (List.mem_cons_of_mem k h))

/-- Inspecting a complete coordinate basis, not a few live values, is enough
to prove that the difference really vanishes on every initial state. This
direction is valid over wrapping words, despite their zero divisors. -/
theorem basis_certificate [DecidableEq I] (d : Transfer w I) (keys : List I)
    (once : keys.Nodup) (all : ∀ i, i ∈ keys) (n : Nat)
    (columns : ∀ i ∈ keys, iterate d.apply n (basis i) = zero) (x : Vector w I) :
    iterate d.apply n x = zero := by
  let p := d.power n
  have same (v : Vector w I) : p.apply v = iterate d.apply n v := d.power_correct n v
  rw [← same x, ← coordinates_expand x keys once all, p.preservesSumOn]
  apply zero_sumOn
  intro i member
  rw [p.preservesScale, same, columns i member, scale_zero]

/-- A nonzero column yields a concrete separating pair for this linear
observation, without enumerating all word assignments. -/
theorem nonzero_column_produces_pair [DecidableEq I] (t : Transfer w I) (i : I)
    (nonzero : t.apply (basis i) ≠ zero) : t.apply zero ≠ t.apply (basis i) := by
  rw [t.preservesZero]
  exact fun equal => nonzero equal.symm

/-- This is the authorization rule: a list of ordered effects and a complete
vanishing-column certificate imply the exact summary for every initial
coordinate vector and every number of full laps. -/
theorem checked_ordered_laps [DecidableEq I]
    (program : List (Transfer w I)) (keys : List I)
    (once : keys.Nodup) (all : ∀ i, i ∈ keys) (degree n : Nat) (x : Vector w I)
    (certificate : ∀ i ∈ keys,
      iterate (ordered program).difference.apply (degree + 1) (basis i) = zero) :
    iterate (fun s => program.foldl (fun v op => op.apply v) s) n x =
      newton (ordered program).difference n (degree + 1) x := by
  have agrees : (fun s => program.foldl (fun v op => op.apply v) s) =
      (ordered program).apply := funext (fun s => (ordered_correct program s).symm)
  rw [agrees]
  exact certified_power _ _ _ _ (basis_certificate _ keys once all _ certificate x)

/-- Counterexample: the same whole-lap coordinate is not evidence about an
interior cut. The two sequences cannot share their one-operation result. -/
theorem whole_lap_not_interior_cut :
    let x : Vector 8 Bool := fun i => if i then 1 else 0
    let up := rowUpdate false true (1 : BitVec 8)
    let down := rowUpdate false true (-1 : BitVec 8)
    (ordered [up, down]).apply x false = (ordered [down, up]).apply x false ∧
      up.apply x false ≠ down.apply x false := by
  decide

theorem iterate_add {S : Type} (step : S → S) (a b : Nat) (x : S) :
    iterate step (a + b) x = iterate step b (iterate step a x) := by
  induction b with
  | zero => rfl
  | succ b ih => rw [Nat.add_succ, iterate, ih, iterate]

theorem iterate_blocks {S : Type} (step : S → S) (length count : Nat) (x : S) :
    iterate (iterate step length) count x = iterate step (count * length) x := by
  induction count with
  | zero => simp [iterate]
  | succ count ih => rw [iterate, ih, Nat.succ_mul, iterate_add]

end Sods.Affine

#print axioms Sods.Affine.certified_power
#print axioms Sods.Affine.checked_ordered_laps
#print axioms Sods.Affine.whole_lap_not_interior_cut
#print axioms Sods.Affine.nonzero_column_produces_pair
