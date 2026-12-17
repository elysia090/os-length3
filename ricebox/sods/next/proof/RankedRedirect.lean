import Std

/-! In the synthetic example, local miss recurrence is independent of
the guarded redirect. The phase grade may stay fixed around such a miss
cycle; only a true internal redirect spends grade. The checked graph
produces these grades; this proof does not extract its SCC algorithm. -/
namespace Sods.RankedRedirect

variable {P : Type}

inductive Route (grade : P → Nat) : P → Nat → P → Prop where
  | here (p : P) : Route grade p 0 p
  | miss {p q finish : P} {n : Nat} :
      grade q ≤ grade p → Route grade q n finish → Route grade p n finish
  | redirect {p q finish : P} {n : Nat} :
      grade q < grade p → Route grade q n finish → Route grade p (n+1) finish

theorem redirects_bounded {grade : P → Nat} {p q : P} {n : Nat} (r : Route grade p n q) :
    n + grade q ≤ grade p := by
  induction r with
  | here p => omega
  | miss _ _ tail => omega
  | redirect _ _ tail => omega

theorem nontrivial_redirect_cycle_impossible (grade : P → Nat) (p : P) (n : Nat) :
    ¬ Route grade p (n+1) p := by
  intro cycle
  have bound := redirects_bounded cycle
  omega

/-- The reset to -1 in the Word64 implementation, followed by +2,
corresponds to the first odd term 1. -/
theorem first_delta : ((2^64-1)+2 : Nat) % 2^64 = 1 := by decide

/-- After visit n+1 the odd delta is 2*(n+1)-1 and the accumulator
is (n+1)^2. The next delta adds the next odd number to that square. -/
theorem next_square (n : Nat) :
    (n+1)*(n+1) + (2*(n+1)+1) = (n+2)*(n+2) := by
  simp [Nat.add_mul,Nat.mul_add] <;> omega

private theorem strict_square (n m : Nat) (less : n<m) : n*n < m*m := by
  have pos : 0<m := by omega
  exact Nat.lt_of_le_of_lt (Nat.mul_le_mul_right n (Nat.le_of_lt less))
    (Nat.mul_lt_mul_of_pos_left less pos)

/-- All smaller visits in this admitted chart have a smaller, unwrapped
square. Therefore no earlier modular equality can select the departure. -/
theorem no_early_modular_equality (n m : Nat) (less : n<m) (fits : m*m < 2^64) :
    n*n % 2^64 ≠ m*m % 2^64 := by
  have smaller := strict_square n m less
  rw [Nat.mod_eq_of_lt (Nat.lt_trans smaller fits), Nat.mod_eq_of_lt fits]
  exact Nat.ne_of_lt smaller

def M : Nat := 2^30+3

/-- A visit is indexed from zero after the two quiet writes. -/
theorem synthetic_first_square :
    (∀ k < M-1, (k+1)*(k+1) % 2^64 ≠ M*M % 2^64)
    ∧ ((M-1+1)*(M-1+1) % 2^64 = M*M % 2^64) := by
  have fits : M*M < 2^64 := by decide
  have pos : 0<M := by decide
  constructor
  · intro k early
    exact no_early_modular_equality (k+1) M (by omega) fits
  · have last : M-1+1=M := by omega
    rw [last]

end Sods.RankedRedirect

#print axioms Sods.RankedRedirect.redirects_bounded
#print axioms Sods.RankedRedirect.nontrivial_redirect_cycle_impossible
#print axioms Sods.RankedRedirect.first_delta
#print axioms Sods.RankedRedirect.next_square
#print axioms Sods.RankedRedirect.no_early_modular_equality
#print axioms Sods.RankedRedirect.synthetic_first_square
