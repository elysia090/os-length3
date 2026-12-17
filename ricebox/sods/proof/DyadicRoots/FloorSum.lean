import Init

namespace DyadicFloorSum

/-- Sum the floors on the half-open interval [0,n). -/
def spec : Nat → Nat → Nat → Nat → Nat
  | 0, _, _, _ => 0
  | n+1, m, a, b => spec n m a b + (a*n+b)/m

def triangle (n : Nat) : Nat := n*(n-1)/2

theorem triangle_succ (n : Nat) : triangle (n+1) = triangle n + n := by
  cases n with
  | zero => decide
  | succ k =>
    have h : (k+1+1)*(k+1) = (k+1)*k + (k+1)*2 := by
      rw [Nat.mul_comm (k+1+1), show k+1+1 = k+2 by omega, Nat.mul_add]
    simp only [triangle, Nat.add_sub_cancel]
    rw [h, Nat.add_mul_div_right _ _ (by decide)]

private theorem prepend (n m a b : Nat) :
    spec (n+1) m a b = b/m + spec n m a (b+a) := by
  induction n with
  | zero => simp [spec]
  | succ n ih =>
    rw [spec, ih, spec]
    rw [Nat.mul_succ]
    ac_rfl

private theorem addIntercept (n a b m : Nat) (hm : 0 < m) :
    spec n m a (b+m) = spec n m a b + n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    rw [spec, spec, ih, ← Nat.add_assoc (a*n) b m, Nat.add_div_right _ hm]
    omega

private theorem stripTerm (m a b i : Nat) (hm : 0 < m) :
    (a*i+b)/m = ((a%m)*i + b%m)/m + (a/m)*i + b/m := by
  have h : a*i+b = ((a%m)*i+b%m) + ((a/m)*i+b/m)*m := calc
    a*i+b = (a%m+(a/m)*m)*i+(b%m+(b/m)*m) := by
      rw [Nat.mod_add_div' a m, Nat.mod_add_div' b m]
    _ = _ := by
      simp only [Nat.add_mul]
      ac_rfl
  rw [h, Nat.add_mul_div_right _ _ hm, Nat.add_assoc]

theorem strip (n m a b : Nat) (hm : 0 < m) :
    spec n m a b = triangle n * (a/m) + n*(b/m) + spec n m (a%m) (b%m) := by
  induction n with
  | zero => simp [spec, triangle]
  | succ n ih =>
    simp only [spec, ih, triangle_succ, Nat.add_mul, Nat.succ_mul]
    rw [stripTerm m a b n hm, Nat.mul_comm (a/m) n]
    ac_rfl

/-- The normalized lattice rectangle transposes. The one-step proof
compares quotient and remainder before/after extending the input by one. -/
theorem transpose (n m a b : Nat) (hm : 0 < m) (ha : a < m) (hb : b < m) :
    spec n m a b = spec ((a*n+b)/m) a m ((a*n+b)%m) := by
  by_cases az : a = 0
  · subst a
    simp only [Nat.zero_mul, Nat.zero_add, Nat.div_eq_of_lt hb]
    induction n with
    | zero => rfl
    | succ n ih =>
      simp [spec, Nat.div_eq_of_lt hb, ih]
  have ap : 0 < a := by omega
  induction n with
  | zero => simp [spec, Nat.div_eq_of_lt hb]
  | succ n ih =>
    let t := a*n+b
    let q := t/m
    let r := t%m
    have decomp : r + m*q = t := Nat.mod_add_div t m
    have rlt : r < m := Nat.mod_lt t hm
    have tnext : a*(n+1)+b = (r+a)+m*q := by
      rw [Nat.mul_succ]
      have decomp' : r + m*q = a*n+b := decomp
      omega
    have qnext : (a*(n+1)+b)/m = (r+a)/m+q := by
      rw [tnext, Nat.add_mul_div_left _ _ hm]
    have rnext : (a*(n+1)+b)%m = (r+a)%m := by
      rw [tnext, Nat.add_mul_mod_self_left]
    change spec n m a b + q = spec ((a*(n+1)+b)/m) a m ((a*(n+1)+b)%m)
    rw [ih, qnext, rnext]
    change spec q a m r + q = spec ((r+a)/m+q) a m ((r+a)%m)
    by_cases h : r+a < m
    · rw [Nat.div_eq_of_lt h, Nat.mod_eq_of_lt h, Nat.zero_add, addIntercept q m r a ap]
    · have le : m ≤ r+a := by omega
      have lt : r+a-m < m := by omega
      have lt' : r+a-m < a := by omega
      have dq : (r+a)/m = 1 := by
        rw [Nat.div_eq_sub_div hm le, Nat.div_eq_of_lt lt]
      have mr : (r+a)%m = r+a-m := by
        rw [Nat.mod_eq_sub_mul_div, dq, Nat.mul_one]
      rw [dq, mr, Nat.add_comm 1 q, prepend, Nat.div_eq_of_lt lt', Nat.zero_add]
      have same : r+a-m+m = r+a := by omega
      rw [same, addIntercept q m r a ap]

/-- Two surviving Euclidean rounds at least halve the starting modulus. -/
theorem two_steps_half {m a : Nat} (positive : 0 < a) (smaller : a < m) :
    m % a ≤ m/2 := by
  by_cases small : a ≤ m/2
  · exact Nat.le_trans (Nat.le_of_lt (Nat.mod_lt m positive)) small
  · have le : a ≤ m := Nat.le_of_lt smaller
    have residue : m-a < a := by omega
    rw [Nat.mod_eq_sub_mod le, Nat.mod_eq_of_lt residue]
    omega

/-- Quotient stripping followed by transposition, with decreasing modulus. -/
def euclid (n m a b : Nat) : Nat :=
  if 0 < m then
    let a0 := a%m
    let b0 := b%m
    let base := triangle n * (a/m) + n*(b/m)
    let t := a0*n+b0
    if t < m then base else base+euclid (t/m) a0 m (t%m)
  else 0
termination_by m
decreasing_by exact Nat.mod_lt a ‹0 < m›

private theorem below (n m a b : Nat) (h : a*n+b < m) : spec n m a b = 0 := by
  induction n with
  | zero => rfl
  | succ n ih =>
    have hs : a*n+b < m := by rw [Nat.mul_succ] at h; omega
    rw [spec, ih hs, Nat.div_eq_of_lt hs]

theorem exact (n m a b : Nat) (hm : 0 < m) : euclid n m a b = spec n m a b := by
  rw [euclid]
  simp only [if_pos hm]
  rw [strip n m a b hm]
  split
  · rename_i h
    rw [below _ _ _ _ h, Nat.add_zero]
  · rename_i h
    have ap : 0 < a%m := by
      by_cases az : a%m = 0
      · have rb := Nat.mod_lt b hm
        simp only [az, Nat.zero_mul, Nat.zero_add] at h
        contradiction
      · omega
    rw [exact _ _ _ _ ap, transpose n m (a%m) (b%m) hm (Nat.mod_lt a hm) (Nat.mod_lt b hm)]
termination_by m
decreasing_by exact Nat.mod_lt a hm

end DyadicFloorSum

#print axioms DyadicFloorSum.exact
