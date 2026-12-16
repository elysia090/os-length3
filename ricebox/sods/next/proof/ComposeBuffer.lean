import Std

namespace ComposeBuffer

/-- No law about combine is needed. The two evaluators consume the same
coefficient stream in the same order. Caller supplies the exact machine
operations (wrapping multiply/add, AND/OR, or AND/XOR). -/
structure Ops (W : Type) where
  zero : W
  isZero : W → Bool
  combine : W → W → W
  term : W → W → W

abbrev Matrix (n : Nat) (W : Type) := Fin n → Fin n → W

variable {W : Type} {d : Nat}

def updateColumn (ops : Ops W) (lower : Matrix d W)
    (row : Fin d → W) (c : Fin d) (acc : W) (k : Fin d) : W :=
  if ops.isZero (row k) then acc else ops.combine acc (ops.term (row k) (lower k c))

def updateRow (ops : Ops W) (lower : Matrix d W)
    (row before : Fin d → W) (k : Fin d) : Fin d → W :=
  fun c => updateColumn ops lower row c (before c) k

/-- Reading any column commutes with every iteration of writing a row,
including skipped zero coefficients. -/
theorem lookup_after_fold (ops : Ops W) (lower : Matrix d W)
    (row : Fin d → W) (terms : List (Fin d)) (seed : Fin d → W) (c : Fin d) :
    (terms.foldl (updateRow ops lower row) seed) c =
    terms.foldl (updateColumn ops lower row c) (seed c) := by
  induction terms generalizing seed with
  | nil => rfl
  | cons k rest ih =>
    simp only [List.foldl_cons]
    rw [ih]
    rfl

def materialized (ops : Ops W) (higher lower : Matrix d W) : Matrix d W :=
  fun r => (List.finRange d).foldl (updateRow ops lower (higher r)) (fun _ => ops.zero)

def direct (ops : Ops W) (higher lower : Matrix d W) : Matrix d W :=
  fun r c => (List.finRange d).foldl (updateColumn ops lower (higher r) c) ops.zero

theorem exact_compose (ops : Ops W) (higher lower : Matrix d W) :
    materialized ops higher lower = direct ops higher lower := by
  funext r c
  exact lookup_after_fold ops lower (higher r) (List.finRange d) (fun _ => ops.zero) c

/-- Writing through a current row's dense buffer cannot modify any cell
of the next or a later row. This is about storage, not trusted coefficients. -/
theorem nonoverlapping_rows (d : Nat) (r s c e : Nat)
    (prior : r < s) (inside : c < d) :
    r*d+c < s*d+e := by
  have step : r*d+c < (r+1)*d := by
    rw [Nat.add_mul, Nat.one_mul]
    omega
  have order : (r+1)*d ≤ s*d := Nat.mul_le_mul_right d prior
  omega

theorem in_final_buffer (d r c : Nat) (row : r < d) (col : c < d) :
    r*d+c < d*d := by
  exact Nat.lt_of_lt_of_eq (nonoverlapping_rows d r d c 0 row col) (Nat.add_zero _)

#print axioms lookup_after_fold
#print axioms exact_compose
#print axioms nonoverlapping_rows
#print axioms in_final_buffer

end ComposeBuffer
