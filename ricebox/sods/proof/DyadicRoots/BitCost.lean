import Init

namespace BitCost

/-- The bit cost of one arithmetic operation at the stated precision.
    Uniform per-stage constants account for the operations counted in a stage. -/
structure MulModel where
  M : Nat → Nat
  mono : ∀ {a b : Nat}, a ≤ b → M a ≤ M b
  superlin : ∀ {a b : Nat}, 0 < a → a ≤ b → b * M a ≤ a * M b

/-- Precisions paid by the lifts after the seed. The last lift is capped. -/
def liftScheduleFrom (k prec : Nat) : List Nat :=
  if h : 1 ≤ k ∧ k < prec then
    if h₂ : 2 * k < prec then
      2 * k :: liftScheduleFrom (2 * k) prec
    else [prec]
  else []
termination_by prec - k
decreasing_by omega

theorem liftSchedule_sum_add_lt (k prec : Nat) (h : 1 ≤ k ∧ k < prec) :
    (liftScheduleFrom k prec).sum + 2 * k < 3 * prec := by
  rw [liftScheduleFrom, dif_pos h]
  by_cases hd : 2 * k < prec
  · rw [dif_pos hd, List.sum_cons]
    have ih := liftSchedule_sum_add_lt (2 * k) prec ⟨by omega, hd⟩
    omega
  · rw [dif_neg hd, List.sum_cons, List.sum_nil]
    omega
termination_by prec - k
decreasing_by omega

theorem liftSchedule_member (b k prec : Nat) (hb : b ∈ liftScheduleFrom k prec) :
    0 < b ∧ b ≤ prec := by
  by_cases h : 1 ≤ k ∧ k < prec
  · rw [liftScheduleFrom, dif_pos h] at hb
    by_cases hd : 2 * k < prec
    · rw [dif_pos hd, List.mem_cons] at hb
      cases hb with
      | inl hb => omega
      | inr hb => exact liftSchedule_member b (2 * k) prec hb
    · rw [dif_neg hd, List.mem_singleton] at hb
      omega
  · rw [liftScheduleFrom, dif_neg h] at hb
    simp at hb
termination_by prec - k
decreasing_by omega

private theorem scaled_sum (mul : MulModel) (prec : Nat) (xs : List Nat)
    (h : ∀ b ∈ xs, 0 < b ∧ b ≤ prec) :
    prec * (xs.map mul.M).sum ≤ xs.sum * mul.M prec := by
  induction xs with
  | nil => simp
  | cons b xs ih =>
    have hb := h b (List.mem_cons_self ..)
    have hrs := ih (fun x hx => h x (List.mem_cons_of_mem b hx))
    simp only [List.map_cons, List.sum_cons, Nat.mul_add, Nat.add_mul]
    exact Nat.add_le_add (mul.superlin hb.1 hb.2) hrs

/-- The multiplication bill for all refinements, excluding the seed. -/
def liftWork (mul : MulModel) (k prec : Nat) : Nat :=
  ((liftScheduleFrom k prec).map mul.M).sum

theorem liftWork_le_three (mul : MulModel) (k prec : Nat) (hp : 0 < prec) :
    liftWork mul k prec ≤ 3 * mul.M prec := by
  have hwidth : (liftScheduleFrom k prec).sum ≤ 3 * prec := by
    by_cases h : 1 ≤ k ∧ k < prec
    · have hs := liftSchedule_sum_add_lt k prec h
      omega
    · rw [liftScheduleFrom, dif_neg h, List.sum_nil]
      omega
  apply Nat.le_of_mul_le_mul_left _ hp
  calc
    prec * liftWork mul k prec
        ≤ (liftScheduleFrom k prec).sum * mul.M prec :=
          scaled_sum mul prec _ (fun b hb => liftSchedule_member b k prec hb)
    _ ≤ (3 * prec) * mul.M prec := Nat.mul_le_mul_right _ hwidth
    _ = prec * (3 * mul.M prec) := by simp only [Nat.mul_assoc, Nat.mul_left_comm]

theorem stage_sum_le (cost budget : Nat → Nat) (scale : Nat) (xs : List Nat)
    (h : ∀ b ∈ xs, cost b ≤ scale * budget b) :
    (xs.map cost).sum ≤ scale * (xs.map budget).sum := by
  induction xs with
  | nil => simp
  | cons b xs ih =>
    simp only [List.map_cons, List.sum_cons, Nat.mul_add]
    exact Nat.add_le_add (h b (List.mem_cons_self ..))
      (ih (fun t ht => h t (List.mem_cons_of_mem b ht)))

/-- If each stage is billed by the same multiplier of its own precision cost,
    the total stage bill is at most three final-precision bills. -/
theorem lift_charge_le (mul : MulModel) (cost : Nat → Nat) (scale k prec : Nat)
    (hp : 0 < prec) (h : ∀ b ∈ liftScheduleFrom k prec, cost b ≤ scale * mul.M b) :
    ((liftScheduleFrom k prec).map cost).sum ≤ scale * (3 * mul.M prec) := by
  exact Nat.le_trans (stage_sum_le cost mul.M scale _ h)
    (Nat.mul_le_mul_left scale (liftWork_le_three mul k prec hp))

/-- The rank encoding length used to make logarithmic surfaces explicit. -/
def rankWidth (N : Nat) : Nat := (N + 2).log2 + 1

theorem rankWidth_bounds (N : Nat) :
    2 ^ (rankWidth N - 1) ≤ N + 2 ∧ N + 2 < 2 ^ rankWidth N := by
  have h := @Nat.le_log2 (N + 2) ((N + 2).log2) (by omega)
  constructor
  · simpa [rankWidth] using h.mp (Nat.le_refl _)
  · by_cases ht : 2 ^ rankWidth N ≤ N + 2
    · have ht' := (@Nat.le_log2 (N + 2) (rankWidth N) (by omega)).mpr ht
      simp [rankWidth] at ht'
      omega
    · omega

/-- If a rank must fit in a fixed bounded encoding, the admissible horizon is
    bounded too. This does not constrain an external unbounded horizon. -/
theorem bounded_rank_of_fixed_capacity {N capacity : Nat} (h : rankWidth N ≤ capacity) :
    N + 2 < 2 ^ capacity := by
  exact Nat.lt_of_lt_of_le (rankWidth_bounds N).2
    (Nat.pow_le_pow_right (by decide) h)

private theorem log2_add_one_le (n : Nat) (hn : 0 < n) : n.log2 + 1 ≤ n := by
  by_cases h : n ≤ n.log2
  · have hp := (@Nat.le_log2 n n (by omega)).mp h
    have ht : n < 2 ^ n := Nat.lt_two_pow_self
    omega
  · omega

private theorem fourth_step (n : Nat) (hn : 6 ≤ n) :
    (n + 1) ^ 4 ≤ n ^ 4 * 2 := by
  have hratio : 6 * (n + 1) ≤ 7 * n := by omega
  have hpow := Nat.pow_le_pow_left hratio 4
  rw [Nat.mul_pow, Nat.mul_pow] at hpow
  apply Nat.le_of_mul_le_mul_left _ (show 0 < 6 ^ 4 by decide)
  calc
    6 ^ 4 * (n + 1) ^ 4 ≤ 7 ^ 4 * n ^ 4 := hpow
    _ ≤ (6 ^ 4 * 2) * n ^ 4 :=
      Nat.mul_le_mul_right _ (show 7 ^ 4 ≤ 6 ^ 4 * 2 by decide)
    _ = 6 ^ 4 * (n ^ 4 * 2) := by simp only [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]

private theorem fourth_le_pow_two (n : Nat) (hn : 16 ≤ n) : n ^ 4 ≤ 2 ^ n := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases h : 16 ≤ n
    · rw [Nat.pow_succ]
      exact Nat.le_trans (fourth_step n (by omega)) (Nat.mul_le_mul_right 2 (ih h))
    · have he : n = 15 := by omega
      subst n
      decide

/-- An explicit polylogarithmic majorant is eventually smaller than N even
    after multiplying it by any fixed natural scale A. -/
theorem polylog_little_o_linear (A : Nat) :
    ∃ N₀, ∀ N, N₀ ≤ N → A * ((N + 2).log2 + 1) ^ 3 < N := by
  let t := max 16 (8 * A + 3)
  refine ⟨2 ^ t, ?_⟩
  intro N hN
  let n := (N + 2).log2
  have htn : t ≤ n := (@Nat.le_log2 (N + 2) t (by omega)).mpr (by omega)
  have h16 : 16 ≤ n := Nat.le_trans (Nat.le_max_left _ _) htn
  have hA : 8 * A + 3 ≤ n := Nat.le_trans (Nat.le_max_right _ _) htn
  have hcube : (n + 1) ^ 3 ≤ 8 * n ^ 3 := by
    have h := Nat.pow_le_pow_left (show n + 1 ≤ 2 * n by omega) 3
    simpa only [Nat.mul_pow] using h
  have hnp : 1 ≤ n ^ 3 := Nat.pow_pos (by omega)
  have h₃ : 3 ≤ 3 * n ^ 3 := by
    simpa only [Nat.mul_one] using Nat.mul_le_mul_left 3 hnp
  have hlimit : A * (n + 1) ^ 3 + 3 ≤ n ^ 4 := by
    calc
      A * (n + 1) ^ 3 + 3 ≤ A * (8 * n ^ 3) + 3 * n ^ 3 :=
        Nat.add_le_add (Nat.mul_le_mul_left A hcube) h₃
      _ = (8 * A + 3) * n ^ 3 := by
        rw [Nat.add_mul, Nat.mul_comm 8 A, Nat.mul_assoc A 8]
      _ ≤ n * n ^ 3 := Nat.mul_le_mul_right _ hA
      _ = n ^ 4 := by rw [show n ^ 4 = n ^ 3 * n from Nat.pow_succ n 3, Nat.mul_comm]
  have hpow := fourth_le_pow_two n h16
  have hfloor : 2 ^ n ≤ N + 2 :=
    (@Nat.le_log2 (N + 2) n (by omega)).mp (Nat.le_refl _)
  change A * (n + 1) ^ 3 < N
  omega

/-- Genuine little-o: every fixed multiple of the modeled cost is eventually
    below the linear reference, not just one fixed comparison. -/
theorem every_scale_eventually (A : Nat) (cost : Nat → Nat)
    (h : ∀ N, cost N ≤ A * rankWidth N ^ 3) :
    ∀ K : Nat, ∃ N₀, ∀ N, N₀ ≤ N → K * cost N < N := by
  intro K
  cases polylog_little_o_linear (K * A) with
  | intro N₀ hN₀ =>
    refine ⟨N₀, ?_⟩
    intro N hN
    exact Nat.lt_of_le_of_lt (Nat.mul_le_mul_left K (h N))
      (by simpa only [rankWidth, Nat.mul_assoc] using hN₀ N hN)

/-- Six nonnegative charges. External observations are not included. -/
structure StageCosts where
  admission : Nat
  nonzero : Nat
  coefficients : Nat
  factor : Nat
  roots : Nat
  state : Nat

def StageCosts.total (cost : StageCosts) : Nat :=
  cost.admission + cost.nonzero + cost.coefficients + cost.factor + cost.roots + cost.state

/-- Interface between the algorithms' operation counts and this bit model.
    Each weight is independent of the varying horizon and arithmetic width.
    This structure is not an accounting theorem about particular machine code. -/
structure StageBounds (mul : MulModel) (weight : StageCosts)
    (N w d q seed prec : Nat) (cost : StageCosts) : Prop where
  admission : cost.admission ≤ weight.admission * (((w + 1).log2 + 1) * mul.M w)
  nonzero : cost.nonzero ≤ weight.nonzero * mul.M w
  coefficients : cost.coefficients ≤ weight.coefficients * (w * mul.M w)
  factor : cost.factor ≤ weight.factor * ((d + 1) * (q + 1) * liftWork mul seed prec)
  roots : cost.roots ≤ weight.roots * ((q + 1) ^ 3 * mul.M prec)
  state : cost.state ≤ weight.state * (rankWidth N * mul.M w)

/-- One precision dominating the data, shadow arithmetic, and rank widths. -/
def workWidth (N w prec : Nat) : Nat := max w (max prec (rankWidth N))

/-- Constants left once all terms are charged against the same width. -/
def workConstant (weight : StageCosts) (q : Nat) : Nat :=
  2 * weight.admission + weight.nonzero + weight.coefficients +
    weight.factor * (3 * (q + 1)) + weight.roots * (q + 1) ^ 3 + weight.state

theorem total_le_width (mul : MulModel) (weight cost : StageCosts)
    (N w d q seed prec : Nat) (hd : d + 1 ≤ w) (hp : 0 < prec)
    (bounds : StageBounds mul weight N w d q seed prec cost) :
    cost.total ≤ workConstant weight q * (workWidth N w prec * mul.M (workWidth N w prec)) := by
  let W := workWidth N w prec
  let B := W * mul.M W
  have hw : w ≤ W := Nat.le_max_left _ _
  have hpW : prec ≤ W := Nat.le_trans (Nat.le_max_left _ _) (Nat.le_max_right w _)
  have hr : rankWidth N ≤ W := Nat.le_trans (Nat.le_max_right _ _) (Nat.le_max_right w _)
  have hP : 0 < W := by omega
  have hMw : mul.M w ≤ mul.M W := mul.mono hw
  have hMp : mul.M prec ≤ mul.M W := mul.mono hpW
  have hLog := log2_add_one_le (w + 1) (by omega)
  have hAdmission : cost.admission ≤ (2 * weight.admission) * B := by
    calc
      cost.admission ≤ weight.admission * (((w + 1).log2 + 1) * mul.M w) :=
        bounds.admission
      _ ≤ weight.admission * ((2 * W) * mul.M W) :=
        Nat.mul_le_mul_left _ (Nat.mul_le_mul (by omega) hMw)
      _ = (2 * weight.admission) * B := by
        simp only [B, Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
  have hNonzero : cost.nonzero ≤ weight.nonzero * B :=
    Nat.le_trans bounds.nonzero
      (Nat.mul_le_mul_left _ (Nat.le_trans hMw (Nat.le_mul_of_pos_left _ hP)))
  have hCoefficients : cost.coefficients ≤ weight.coefficients * B :=
    Nat.le_trans bounds.coefficients (Nat.mul_le_mul_left _ (Nat.mul_le_mul hw hMw))
  have hFactor : cost.factor ≤ (weight.factor * (3 * (q + 1))) * B := by
    have hLift := Nat.le_trans (liftWork_le_three mul seed prec hp)
      (Nat.mul_le_mul_left 3 hMp)
    calc
      cost.factor ≤ weight.factor * ((d + 1) * (q + 1) * liftWork mul seed prec) :=
        bounds.factor
      _ ≤ weight.factor * (W * (q + 1) * (3 * mul.M W)) :=
        Nat.mul_le_mul_left _ (Nat.mul_le_mul
          (Nat.mul_le_mul_right _ (Nat.le_trans hd hw)) hLift)
      _ = (weight.factor * (3 * (q + 1))) * B := by
        simp only [B, Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
  have hRoots : cost.roots ≤ (weight.roots * (q + 1) ^ 3) * B := by
    calc
      cost.roots ≤ weight.roots * ((q + 1) ^ 3 * mul.M prec) := bounds.roots
      _ ≤ weight.roots * ((q + 1) ^ 3 * B) :=
        Nat.mul_le_mul_left _ (Nat.mul_le_mul_left _
          (Nat.le_trans hMp (Nat.le_mul_of_pos_left _ hP)))
      _ = (weight.roots * (q + 1) ^ 3) * B := (Nat.mul_assoc _ _ _).symm
  have hState : cost.state ≤ weight.state * B :=
    Nat.le_trans bounds.state (Nat.mul_le_mul_left _ (Nat.mul_le_mul hr hMw))
  change cost.total ≤ workConstant weight q * B
  simp only [StageCosts.total, workConstant, Nat.add_mul]
  omega

theorem workWidth_bounds (N w prec widthScale : Nat)
    (hw : w ≤ widthScale * rankWidth N) (hp : prec ≤ 2 * w) :
    rankWidth N ≤ workWidth N w prec ∧
      workWidth N w prec ≤ (2 * widthScale + 1) * rankWidth N := by
  constructor
  · exact Nat.le_trans (Nat.le_max_right _ _) (Nat.le_max_right w _)
  · have hwidth : widthScale * rankWidth N ≤ (2 * widthScale + 1) * rankWidth N :=
      Nat.mul_le_mul_right _ (by omega)
    have hshadow : 2 * w ≤ (2 * widthScale + 1) * rankWidth N := by
      calc
        2 * w ≤ 2 * (widthScale * rankWidth N) := Nat.mul_le_mul_left 2 hw
        _ = (2 * widthScale) * rankWidth N := (Nat.mul_assoc ..).symm
        _ ≤ _ := Nat.mul_le_mul_right _ (by omega)
    have hRank : rankWidth N ≤ (2 * widthScale + 1) * rankWidth N :=
      Nat.le_mul_of_pos_left _ (by omega)
    exact Nat.max_le.mpr ⟨Nat.le_trans hw hwidth,
      Nat.max_le.mpr ⟨Nat.le_trans hp hshadow, hRank⟩⟩

/-- A concrete regular cost model for schoolbook multiplication. -/
def schoolbook : MulModel where
  M n := n ^ 2
  mono := fun h => Nat.pow_le_pow_left h 2
  superlin := by
    intro a b _hab h
    rw [show a ^ 2 = a * a by simp [Nat.pow_succ],
      show b ^ 2 = b * b by simp [Nat.pow_succ]]
    calc
      b * (a * a) = (a * b) * a := by
        rw [Nat.mul_comm a b, Nat.mul_assoc]
      _ ≤ (a * b) * b := Nat.mul_le_mul_left _ h
      _ = a * (b * b) := Nat.mul_assoc ..

theorem total_le_polylog_cube (mul : MulModel) (weight cost : StageCosts)
    (N w d q seed prec widthScale mulScale : Nat)
    (hd : d + 1 ≤ w) (hp : 0 < prec) (hw : w ≤ widthScale * rankWidth N)
    (hshadow : prec ≤ 2 * w) (hM : ∀ n, mul.M n ≤ mulScale * n ^ 2)
    (bounds : StageBounds mul weight N w d q seed prec cost) :
    cost.total ≤
      (workConstant weight q * mulScale * (2 * widthScale + 1) ^ 3) * rankWidth N ^ 3 := by
  let W := workWidth N w prec
  let C := workConstant weight q
  let S := 2 * widthScale + 1
  have hW : W ≤ S * rankWidth N := (workWidth_bounds N w prec widthScale hw hshadow).2
  calc
    cost.total ≤ C * (W * mul.M W) := total_le_width mul weight cost N w d q seed prec hd hp bounds
    _ ≤ C * (W * (mulScale * W ^ 2)) := Nat.mul_le_mul_left _ (Nat.mul_le_mul_left _ (hM W))
    _ = (C * mulScale) * W ^ 3 := by
      rw [show W ^ 3 = W ^ 2 * W from Nat.pow_succ W 2]
      simp only [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
    _ ≤ (C * mulScale) * (S * rankWidth N) ^ 3 :=
      Nat.mul_le_mul_left _ (Nat.pow_le_pow_left hW 3)
    _ = (C * mulScale * S ^ 3) * rankWidth N ^ 3 := by
      simp only [Nat.mul_pow, Nat.mul_assoc]

/-- Overall little-o with the modeled six charges and bounded degree after
    factor extraction. The width scales with the rank and the constants do not.
    Mandatory I/O or observation charges require their own separate bound. -/
theorem total_little_o_linear (mul : MulModel) (weight : StageCosts)
    (w d seed prec : Nat → Nat) (cost : Nat → StageCosts) (q widthScale mulScale : Nat)
    (hd : ∀ N, d N + 1 ≤ w N) (hp : ∀ N, 0 < prec N)
    (hw : ∀ N, w N ≤ widthScale * rankWidth N) (hshadow : ∀ N, prec N ≤ 2 * w N)
    (hM : ∀ n, mul.M n ≤ mulScale * n ^ 2)
    (bounds : ∀ N, StageBounds mul weight N (w N) (d N) q (seed N) (prec N) (cost N)) :
    ∀ K : Nat, ∃ N₀, ∀ N, N₀ ≤ N → K * (cost N).total < N := by
  apply every_scale_eventually
    (workConstant weight q * mulScale * (2 * widthScale + 1) ^ 3)
  intro N
  exact total_le_polylog_cube mul weight (cost N) N (w N) (d N) q (seed N) (prec N)
    widthScale mulScale (hd N) (hp N) (hw N) (hshadow N) hM (bounds N)

end BitCost
