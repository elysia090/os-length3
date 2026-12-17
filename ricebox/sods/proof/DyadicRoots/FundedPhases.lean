import DyadicRoots.BitCost
import DyadicRoots.DyadicAlgebra
import DyadicRoots.EffectiveDegree
import DyadicRoots.Hasse
import DyadicRoots.PaidExecution

/-! # Funded observation phases

One certified carrier supplies a Newton polynomial of nominal degree D for
each phase. The phases partition the paid ranks; they are not a second way
to execute a Tick. First clip the funded interval, then find its first event,
then use the existing ordered cut and exact restoration. The accounting at
the end charges the phase actually inspected, not a phase-count times a
full-width polynomial when the budget contains fewer ranks.
-/
namespace SodsFundedPhases

/-- Number of funded coordinates in phase rho, using a half-open paid grant.
The quotient supplies full rounds and the remainder supplies the last row. -/
def horizon (fuel stride rho : Nat) : Nat :=
  if rho < stride then fuel / stride + (if rho < fuel % stride then 1 else 0)
  else 0

def coefficientCount (fuel stride degree rho : Nat) : Nat :=
  min (degree+1) (horizon fuel stride rho)

def sumPhases (f : Nat → Nat) : Nat → Nat
  | 0 => 0
  | n+1 => sumPhases f n + f n

def coefficientTotal (fuel stride degree : Nat) : Nat :=
  sumPhases (coefficientCount fuel stride degree) stride

theorem horizon_exact {fuel stride rho j : Nat} (phase : rho < stride) :
    j < horizon fuel stride rho ↔ j*stride+rho < fuel := by
  have positive : 0 < stride := by omega
  let quotient := fuel / stride
  let remainder := fuel % stride
  have inside : remainder < stride := Nat.mod_lt fuel positive
  have decompose : quotient*stride+remainder=fuel := by
    dsimp [quotient, remainder]
    simpa [Nat.add_comm, Nat.mul_comm] using Nat.mod_add_div fuel stride
  have order : j*stride+rho < fuel ↔
      j < quotient ∨ j=quotient ∧ rho < remainder := by
    rw [← decompose]
    exact SodsOrderedCut.rank_lt_iff phase inside
  rw [order]
  simp only [horizon, if_pos phase]
  change j < quotient+(if rho<remainder then 1 else 0) ↔ _
  by_cases short : rho < remainder <;> simp [short] <;> omega

theorem coefficientCount_exact {fuel stride degree rho j : Nat}
    (phase : rho < stride) :
    j < coefficientCount fuel stride degree rho ↔ j ≤ degree ∧ j*stride+rho < fuel := by
  unfold coefficientCount
  rw [Nat.lt_min, horizon_exact phase]
  omega

private theorem sumPhases_congr {a b : Nat → Nat} (n : Nat)
    (equal : ∀ i, i<n → a i=b i) : sumPhases a n=sumPhases b n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    rw [sumPhases, sumPhases, ih (fun i hi => equal i (by omega)), equal n (by omega)]

private theorem sumPhases_le {a b : Nat → Nat} (n : Nat)
    (bound : ∀ i, i<n → a i≤b i) : sumPhases a n≤sumPhases b n := by
  induction n with
  | zero => exact Nat.le_refl _
  | succ n ih =>
    exact Nat.add_le_add (ih (fun i hi => bound i (by omega))) (bound n (by omega))

private theorem sumPhases_add (a b : Nat → Nat) (n : Nat) :
    sumPhases (fun i => a i+b i) n=sumPhases a n+sumPhases b n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [sumPhases, ih]
    omega

private theorem sumPhases_mul (a : Nat → Nat) (c n : Nat) :
    sumPhases (fun i => a i*c) n=sumPhases a n*c := by
  induction n with
  | zero => simp [sumPhases]
  | succ n ih => rw [sumPhases, sumPhases, ih, Nat.add_mul]

private theorem sum_round_and_remainder (n base remainder : Nat) :
    sumPhases (fun i => base + (if i<remainder then 1 else 0)) n =
      n*base+min n remainder := by
  induction n with
  | zero => simp [sumPhases]
  | succ n ih =>
    rw [sumPhases, ih, Nat.succ_mul]
    by_cases early : n < remainder
    · rw [if_pos early, Nat.min_eq_left (show n≤remainder by omega),
        Nat.min_eq_left (show n+1≤remainder by omega)]
      omega
    · rw [if_neg early, Nat.min_eq_right (show remainder≤n by omega),
        Nat.min_eq_right (show remainder≤n+1 by omega)]
      omega

/-- This is an exact count, not a worst-phase-times-all-phases estimate.
Equivalently, (round, phase) maps to round * stride + phase in the prefix
common to the funded ranks and the (D+1)-round coefficient rectangle. -/
theorem coefficientTotal_exact (fuel stride degree : Nat) (positive : 0<stride) :
    coefficientTotal fuel stride degree = min fuel (stride*(degree+1)) := by
  let quotient := fuel / stride
  let remainder := fuel % stride
  have inside : remainder < stride := Nat.mod_lt fuel positive
  have decompose : quotient*stride+remainder=fuel := by
    dsimp [quotient, remainder]
    simpa [Nat.add_comm, Nat.mul_comm] using Nat.mod_add_div fuel stride
  unfold coefficientTotal
  by_cases openRound : quotient < degree+1
  · have fits : fuel < (degree+1)*stride := by
      have rank := (SodsOrderedCut.rank_lt_iff (lap:=quotient) (lap':=degree+1)
        inside positive).mpr (Or.inl openRound)
      simpa [decompose] using rank
    rw [Nat.min_eq_left (by simpa [Nat.mul_comm] using Nat.le_of_lt fits)]
    calc
      _ = sumPhases (fun i => quotient+(if i<remainder then 1 else 0)) stride := by
        apply sumPhases_congr
        intro i phase
        simp only [coefficientCount, horizon, if_pos phase]
        change min (degree+1) (quotient+(if i<remainder then 1 else 0)) = _
        apply Nat.min_eq_right
        split <;> omega
      _ = fuel := by
        rw [sum_round_and_remainder, Nat.min_eq_right (Nat.le_of_lt inside), Nat.mul_comm]
        exact decompose
  · have full : degree+1 ≤ quotient := by omega
    have fits : (degree+1)*stride ≤ fuel := by
      rw [← decompose]
      exact Nat.le_trans (Nat.mul_le_mul_right stride full) (Nat.le_add_right _ _)
    rw [Nat.min_eq_right (by simpa [Nat.mul_comm] using fits)]
    calc
      _ = sumPhases (fun i => degree+1+(if i<(0:Nat) then 1 else 0)) stride := by
        apply sumPhases_congr
        intro i phase
        simp only [coefficientCount, horizon, if_pos phase, Nat.not_lt_zero, if_false, Nat.add_zero]
        apply Nat.min_eq_left
        change degree+1 ≤ quotient+(if i<remainder then 1 else 0)
        omega
      _ = stride*(degree+1) := by rw [sum_round_and_remainder]; simp

/-! ## Clip a representation without changing its funded observations -/

section Newton

open Lean.Grind

private theorem binom_past (k i : Nat) (late : k<i) :
    HasseCentre.binom k i=0 := by
  induction k generalizing i with
  | zero => cases i <;> first | omega | rfl
  | succ k ih =>
    cases i with
    | zero => omega
    | succ i =>
      rw [HasseCentre.binom, ih i (by omega), ih (i+1) (by omega)]

theorem newton_trim [IntModule M] (coeff : Nat → M) {small large index : Nat}
    (funded : index < small) (ordered : small ≤ large) :
    DyadicReview.newtonM coeff small index=DyadicReview.newtonM coeff large index := by
  induction large with
  | zero => omega
  | succ large ih =>
    by_cases exactLength : small=large+1
    · rw [exactLength]
    · unfold DyadicReview.newtonM at *
      rw [DyadicReview.sumM, binom_past index large (by omega)]
      simp only [Int.natCast_zero, IntModule.zero_zsmul, AddCommMonoid.add_zero]
      exact ih (by omega)

/-- Higher coefficients are optional only because all evaluated ranks are
    funded, not because they happen to vanish at the entry state. -/
theorem funded_newton_exact [IntModule M] (coeff : Nat → M)
    {fuel stride degree rho j : Nat} (phase : rho<stride)
    (funded : j*stride+rho<fuel) :
    DyadicReview.newtonM coeff (coefficientCount fuel stride degree rho) j =
      DyadicReview.newtonM coeff (degree+1) j := by
  by_cases enough : degree+1≤horizon fuel stride rho
  · rw [coefficientCount, Nat.min_eq_left enough]
  · rw [coefficientCount, Nat.min_eq_right (by omega)]
    exact newton_trim coeff ((horizon_exact phase).mpr funded) (by omega)

end Newton

/-- The old primitive-degree theorem applies to the funded truncation itself.
This cap is a reduction modulo 2 after stripping content, not a claim that
the higher integer coefficients vanish. Actual parity-root factors can be
smaller still. -/
theorem funded_primitive_degree {w m fuel stride degree rho : Nat}
    (wave : EffectiveDegree.Phase w m) (rank : 0<m) :
    let d := coefficientCount fuel stride degree rho - 1
    EffectiveDegree.BoundedPrimitive
      (EffectiveDegree.monomial (EffectiveDegree.scaled wave.coeff d) d)
      d (min d (EffectiveDegree.cutoff m)) := by
  let d := coefficientCount fuel stride degree rho - 1
  rcases EffectiveDegree.doubled_phase_monomial_degree wave rank d with zero | nonzero
  · exact Or.inl zero
  · obtain ⟨t,common,witness,tail⟩ := nonzero
    exact Or.inr ⟨t,common,witness,fun i inside upper => tail i inside (by omega)⟩

/-- The shadow modulus exponent is w + v2(d!). It stays within w + D
even after widening for the falling-factorial denominator. -/
theorem funded_shadow_precision (w fuel stride degree rho : Nat) :
    w+EffectiveDegree.facOrder (coefficientCount fuel stride degree rho-1) ≤ w+degree := by
  have count : coefficientCount fuel stride degree rho ≤ degree+1 :=
    Nat.min_le_left _ _
  unfold EffectiveDegree.facOrder
  omega


/-- Even the funded, clipped polynomial is the actual doubled orbit of the
certified carrier at that rank. The phase seed is a power of the same
operator, not an independent entry semantics. -/
theorem admitted_doubled_funded_observation
    {M : Type u} [Lean.Grind.IntModule M] {A : DyadicReview.Linear M} {p w : Nat}
    (word : DyadicReview.WordTorsion M w) (width : 0<w)
    (half : ∀ x, DyadicReview.Layer 2 (DyadicReview.phaseDiff A p x))
    (seed : M) {fuel rho j : Nat} (phase : rho<p+p) (paid : j*(p+p)+rho<fuel) :
    let phaseOrbit := fun k => DyadicReview.power (DyadicReview.power A (p+p)) k
      (DyadicReview.power A rho seed)
    let d := (w+1)/2-1
    DyadicReview.power A (j*(p+p)+rho) seed =
      DyadicReview.newtonM (fun i => DyadicReview.differences i phaseOrbit 0)
        (coefficientCount fuel (p+p) d rho) j := by
  let n := (w+1)/2
  let phaseSeed := DyadicReview.power A rho seed
  let orbit := fun k => DyadicReview.power (DyadicReview.power A (p+p)) k phaseSeed
  have powerLaw (k : Nat) :
      DyadicReview.power (DyadicReview.power A (p+p)) k phaseSeed =
        DyadicReview.power A (k*(p+p)) phaseSeed := by
    induction k with
    | zero => rw [Nat.zero_mul] <;> rfl
    | succ k ih =>
      change DyadicReview.power A (p+p) (orbit k) =
        DyadicReview.power A ((k+1)*(p+p)) phaseSeed
      rw [show orbit k=DyadicReview.power A (k*(p+p)) phaseSeed from ih,
        Nat.succ_mul, Nat.add_comm (k*(p+p)) (p+p)]
      exact (DyadicReview.power_add A (p+p) (k*(p+p)) phaseSeed).symm
  have halted : DyadicReview.power (DyadicReview.diff (DyadicReview.power A (p+p))) n phaseSeed=0 :=
    DyadicReview.doubled_phase_degree word half n (by dsimp [n]; omega) phaseSeed
  have zero : ∀ k, DyadicReview.differences n orbit k=0 := by
    intro k
    change DyadicReview.differences n
      (fun l => DyadicReview.power (DyadicReview.power A (p+p)) l phaseSeed) k=0
    rw [DyadicReview.orbit_difference, halted, (DyadicReview.power _ k).onZero]
  have clipped := funded_newton_exact (fun i => DyadicReview.differences i orbit 0)
    (degree:=n-1) phase paid
  rw [show n-1+1=n by dsimp [n]; omega] at clipped
  dsimp only
  change DyadicReview.power A (j*(p+p)+rho) seed =
    DyadicReview.newtonM (fun i => DyadicReview.differences i orbit 0)
      (coefficientCount fuel (p+p) (n-1) rho) j
  rw [DyadicReview.power_add]
  exact (powerLaw j).symm.trans ((DyadicReview.newton_representation n orbit zero j).trans clipped.symm)

/-! ### Use the available precision, not the final precision, on each lift

For a visible minimum-order lifted seed, the normalized shadow coefficient
at index i has order at least i + popcount(i) minus the seed witness weight.
This bounds the coefficients a precision-b stage needs before any Taylor
shift, without assuming that the full polynomial has that small degree.
-/

/-- Keep even the constant slot at low precision. -/
def precisionSlots (rank precision : Nat) : Nat :=
  max 1 (rank-1+rank.log2+precision-1)

theorem high_shadow_divisible_at_precision {w m d v j i content bits : Nat}
    (wave : EffectiveDegree.Phase w m)
    (minimum : ∀ k, k<m → HasseCentre.W v ∣ wave.lift k)
    (witness : EffectiveDegree.Exact v (wave.lift j)) (rank : j<m)
    (visible : v+2*j<w) (jIn : j≤d) (iIn : i≤d)
    (common : ∀ k, k≤d → HasseCentre.W content ∣ EffectiveDegree.scaled wave.coeff d k)
    (outside : precisionSlots m bits≤i) :
    HasseCentre.W (content+bits) ∣ EffectiveDegree.scaled wave.coeff d i := by
  have all := EffectiveDegree.recurrence_divisibility wave.recurrence minimum
  have atSeed : EffectiveDegree.Exact (v+2*j) (wave.coeff j) := by
    apply EffectiveDegree.exact_congruence visible _ (wave.congruent j)
    simpa [Nat.add_comm] using
      EffectiveDegree.exact_product (EffectiveDegree.exact_power (2*j)) witness
  have order := EffectiveDegree.exact_scaled jIn atSeed
  have bound : content ≤ EffectiveDegree.facOrder d+v+j+DegreeWeight.popcount j := by
    by_cases holds : content≤EffectiveDegree.facOrder d+v+j+DegreeWeight.popcount j
    · exact holds
    · exact (order.2 (EffectiveDegree.div_weaken (by omega) (common j jIn))).elim
  have popJ := EffectiveDegree.popcount_bound rank
  have iPositive : 0<i := by unfold precisionSlots at outside; omega
  have popI := EffectiveDegree.popcount_positive iPositive
  have fits : content+bits ≤ EffectiveDegree.facOrder d+v+i+DegreeWeight.popcount i := by
    unfold precisionSlots at outside
    omega
  by_cases alive : v+2*i≤w
  · exact EffectiveDegree.div_weaken fits (EffectiveDegree.low_scaled iIn
      (EffectiveDegree.coeff_div wave alive (all i)))
  · rw [EffectiveDegree.scaled, EffectiveDegree.coeff_zero wave (by omega) (all i), Int.mul_zero]
    exact Int.dvd_zero _

/-- No entrance parity is a membership condition. If the least integer
lift is clipped by the word modulus, every later index is already zero.
Otherwise the same visible witness bounds each finite-precision sweep. -/
theorem normalized_shadow_precision {w m d : Nat}
    (wave : EffectiveDegree.Phase w m) (rank : 0<m) :
    (∀ i, i≤d → EffectiveDegree.scaled wave.coeff d i=0) ∨
    ∃ t, (∀ i, i≤d → HasseCentre.W t ∣ EffectiveDegree.scaled wave.coeff d i) ∧
      (∃ j, j≤d ∧ EffectiveDegree.Exact t (EffectiveDegree.scaled wave.coeff d j)) ∧
      (∀ b i, i≤d → precisionSlots m b≤i →
        HasseCentre.W (t+b) ∣ EffectiveDegree.scaled wave.coeff d i) := by
  rcases EffectiveDegree.doubled_phase_degree wave rank d with zeros | ⟨t,common,witness,_⟩
  · exact Or.inl zeros
  · refine Or.inr ⟨t,common,witness,?_⟩
    intro bits i inside outside
    have lower : m-1≤i := by
      have degree := EffectiveDegree.cutoff_ge rank
      by_cases singleton : m=1
      · subst m
        omega
      · unfold EffectiveDegree.cutoff at degree
        unfold precisionSlots at outside
        omega
    rcases EffectiveDegree.common_or_zero wave.lift m with zeros | ⟨v,j,early,order,minSeed⟩
    · rw [EffectiveDegree.scaled, EffectiveDegree.all_coeff_zero wave zeros i, Int.mul_zero]
      exact Int.dvd_zero _
    · by_cases visible : v+2*j<w
      · exact high_shadow_divisible_at_precision wave minSeed order early visible (by omega)
          inside common outside
      · have all := EffectiveDegree.recurrence_divisibility wave.recurrence minSeed
        rw [EffectiveDegree.scaled, EffectiveDegree.coeff_zero wave (by omega) (all i), Int.mul_zero]
        exact Int.dvd_zero _

private theorem sweepSlots_le (degree rank : Nat) (widths : List Nat)
    (positive : ∀ b, b ∈ widths → 0<b) :
    (widths.map (fun b => min (degree+1) (precisionSlots rank b))).sum
      ≤ min ((degree+1)*widths.length)
        ((rank-1+rank.log2)*widths.length+widths.sum) := by
  induction widths with
  | nil => simp
  | cons b rest ih =>
    have old := ih (fun x hx => positive x (List.mem_cons_of_mem b hx))
    have p := positive b (List.mem_cons_self ..)
    have slot : precisionSlots rank b ≤ rank-1+rank.log2+b := by
      unfold precisionSlots
      omega
    apply Nat.le_min.mpr
    constructor
    · simp only [List.map_cons, List.sum_cons, List.length_cons, Nat.mul_succ]
      have sum := Nat.add_le_add (Nat.min_le_left (degree+1) (precisionSlots rank b))
        (Nat.le_trans old (Nat.min_le_left _ _))
      omega
    · simp only [List.map_cons, List.sum_cons, List.length_cons, Nat.mul_succ]
      have sum := Nat.add_le_add (Nat.le_trans (Nat.min_le_right (degree+1) (precisionSlots rank b)) slot)
        (Nat.le_trans old (Nat.min_le_right _ _))
      omega

/-- Geometric lifting pays the sum of the needed slots, capped both by
the full degree at each round and by the sum of its reached precisions. -/
theorem capped_precision_sweep (degree rank seed prec : Nat) :
    let widths := BitCost.liftScheduleFrom seed prec
    (widths.map (fun b => min (degree+1) (precisionSlots rank b))).sum
      ≤ min ((degree+1)*widths.length) ((rank-1+rank.log2)*widths.length+3*prec) := by
  dsimp only
  have step := sweepSlots_le degree rank (BitCost.liftScheduleFrom seed prec)
    (fun b hb => (BitCost.liftSchedule_member b seed prec hb).1)
  have total : (BitCost.liftScheduleFrom seed prec).sum≤3*prec := by
    by_cases active : 1≤seed ∧ seed<prec
    · have exactTotal := BitCost.liftSchedule_sum_add_lt seed prec active
      omega
    · simp [BitCost.liftScheduleFrom, active]
  apply Nat.le_min.mpr
  exact ⟨Nat.le_trans step (Nat.min_le_left _ _),
    Nat.le_trans step (Nat.le_trans (Nat.min_le_right _ _) (Nat.add_le_add_left total _))⟩

/-- Charge the factor sweep against the slots at each reached precision.
A concrete implementation must still justify its per-slot factor cost. -/
theorem counted_precision_factor (degree rank seed prec scale : Nat) (cost : Nat → Nat)
    (perStage : ∀ b ∈ BitCost.liftScheduleFrom seed prec,
      cost b ≤ scale*min (degree+1) (precisionSlots rank b)) :
    let widths := BitCost.liftScheduleFrom seed prec
    (widths.map cost).sum ≤
      scale*min ((degree+1)*widths.length) ((rank-1+rank.log2)*widths.length+3*prec) := by
  have added := BitCost.stage_sum_le cost (fun b => min (degree+1) (precisionSlots rank b))
    scale (BitCost.liftScheduleFrom seed prec) perStage
  exact Nat.le_trans added (Nat.mul_le_mul_left scale (capped_precision_sweep degree rank seed prec))

private theorem doubledExampleSchedule :
    BitCost.liftScheduleFrom 1 90 = [2,4,8,16,32,64,90] := by
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_pos (by decide)]
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_pos (by decide)]
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_pos (by decide)]
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_pos (by decide)]
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_pos (by decide)]
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_pos (by decide)]
  rw [BitCost.liftScheduleFrom, dif_pos (by decide), dif_neg (by decide)]

example :
    ((BitCost.liftScheduleFrom 1 90).map (fun b => min 32 (precisionSlots 3 b))).sum = 134 ∧
    ((BitCost.liftScheduleFrom 1 90).map (fun b => min 32 (precisionSlots 4 b))).sum = 142 := by
  rw [doubledExampleSchedule]
  decide


/-! ## Select one earliest paid cut, then use the original Tick -/

def PhaseHit (stride rho : Nat) (hit : Nat → Prop) (rank : Nat) : Prop :=
  ∃ j, rank=j*stride+rho ∧ hit j

def liftCandidate (stride rho : Nat) (candidate : Option Nat) : Option Nat :=
  candidate.map (fun j => j*stride+rho)

theorem lift_candidate_exact {fuel stride rho : Nat} {hit : Nat → Prop}
    {candidate : Option Nat} (phase : rho<stride)
    (checked : SodsOrderedCut.First hit (horizon fuel stride rho) candidate) :
    SodsOrderedCut.First (PhaseHit stride rho hit) fuel (liftCandidate stride rho candidate) := by
  cases candidate with
  | none =>
    intro k paid fires
    obtain ⟨j,rfl,hj⟩ := fires
    exact checked j ((horizon_exact phase).mpr paid) hj
  | some j =>
    refine ⟨(horizon_exact phase).mp checked.1, ⟨j,rfl,checked.2.1⟩, ?_⟩
    intro k before fires
    obtain ⟨i,rfl,hi⟩ := fires
    have earlier := (SodsOrderedCut.rank_lt_iff phase phase).mp before
    have lt : i<j := earlier.elim id (fun h => (Nat.lt_irrefl _ h.2).elim)
    exact checked.2.2 i lt hi

theorem first_congr_in_funding {f g : Nat → Prop} {fuel : Nat} {candidate : Option Nat}
    (same : ∀ j, j<fuel → (f j ↔ g j))
    (checked : SodsOrderedCut.First f fuel candidate) :
    SodsOrderedCut.First g fuel candidate := by
  cases candidate with
  | none => exact fun j paid fires => checked j paid ((same j paid).mpr fires)
  | some i =>
    refine ⟨checked.1,(same i checked.1).mp checked.2.1,?_⟩
    intro j early fires
    exact checked.2.2 j early ((same j (Nat.lt_trans early checked.1)).mpr fires)

section
open Lean.Grind

theorem select_funded_newton [IntModule M] (phases : List Nat) (coeff : Nat → Nat → M)
    (hit : Nat → M → Prop) (seek : Nat → Option Nat) (fuel stride degree : Nat)
    (valid : ∀ rho, rho ∈ phases → rho<stride)
    (exactLocal : ∀ rho, rho ∈ phases →
      SodsOrderedCut.First
        (fun j => hit rho (DyadicReview.newtonM (coeff rho)
          (coefficientCount fuel stride degree rho) j)) (horizon fuel stride rho) (seek rho)) :
    SodsOrderedCut.First
      (fun rank => ∃ rho, rho ∈ phases ∧ PhaseHit stride rho
        (fun j => hit rho (DyadicReview.newtonM (coeff rho) (degree+1) j)) rank)
      fuel (SodsOrderedCut.select (fun rho => liftCandidate stride rho (seek rho)) phases) := by
  apply SodsOrderedCut.select_is_first
  intro rho member
  have phase := valid rho member
  apply lift_candidate_exact phase
  apply first_congr_in_funding _ (exactLocal rho member)
  intro j paid
  rw [funded_newton_exact (coeff rho) phase ((horizon_exact phase).mp paid)]

end

/-- A local event can be a normal next Tick, not just a terminal stop.
The remaining budget is handled by the same interpreter. No optimized
continuation through a stopped cut is introduced here. -/
theorem resume_at_first_cut {step : S → SodsPaidPrefix.Tick S E W}
    {trace : SodsOrderedCut.Trace S E} {event : Nat → Prop}
    {fuel : Nat} {candidate : Option Nat}
    (first : SodsOrderedCut.First event fuel candidate)
    (sound : ∀ j, ¬event j →
      step (trace.state j) = .next (trace.state (j+1)) (trace.retires j) (trace.emitted j)) :
    let length := candidate.getD fuel
    SodsPaidPrefix.continuation step (fuel-length) (SodsOrderedCut.summarized trace 0 length) =
      SodsPaidPrefix.run step fuel (trace.state 0) := by
  have funded : candidate.getD fuel ≤ fuel := by
    cases candidate with
    | none => exact Nat.le_refl _
    | some _ => exact Nat.le_of_lt first.1
  have quiet : ∀ j, j<candidate.getD fuel → ¬event j := by
    cases candidate with
    | none => exact first
    | some _ => exact first.2.2
  have cut := SodsOrderedCut.run_quiet sound 0 (candidate.getD fuel)
    (fun j _ paid => quiet j (by omega))
  have resume := SodsPaidPrefix.restart_at_paid_cut step (candidate.getD fuel)
    (fuel-candidate.getD fuel) (trace.state 0)
  have total : candidate.getD fuel+(fuel-candidate.getD fuel)=fuel := by omega
  rw [total,cut] at resume
  exact resume.symm

/-- Restore the exact projected run through the existing Tick refinement;
    projection cannot erase a field the reference promises to return. -/
theorem resume_at_projected_first_cut {step : S → SodsPaidPrefix.Tick S E W}
    {project : S → V} {interp : V → SodsPaidPrefix.Tick V E W}
    {trace : SodsOrderedCut.Trace V E} {event : Nat → Prop} {fuel : Nat} {candidate : Option Nat}
    (law : ∀ s, interp (project s) = (step s).map project) (s : S)
    (entry : trace.state 0=project s) (first : SodsOrderedCut.First event fuel candidate)
    (sound : ∀ j, ¬event j →
      interp (trace.state j) = .next (trace.state (j+1)) (trace.retires j) (trace.emitted j)) :
    let length := candidate.getD fuel
    SodsPaidPrefix.continuation interp (fuel-length) (SodsOrderedCut.summarized trace 0 length) =
      (SodsPaidPrefix.run step fuel s).map project := by
  have resume := resume_at_first_cut first sound
  dsimp only at resume ⊢
  rw [resume,entry]
  exact SodsPaidPrefix.all_cuts_refine law fuel s

/-! ## Count only funded phase work

As in BitCost, the inputs are implementation charges to be justified by a
specific evaluator. Admission, binding, state restoration and mandatory
effects are separate; none are counted as skipped guest instructions.
-/

def phaseCharge (c : BitCost.StageCosts) : Nat := c.coefficients+c.factor+c.roots

structure PhaseBudget (mul : BitCost.MulModel) (weight : BitCost.StageCosts)
    (fuel stride degree w qCap seed precision : Nat) (q : Nat → Nat)
    (cost : Nat → BitCost.StageCosts) : Prop where
  empty : ∀ rho, rho<stride → coefficientCount fuel stride degree rho=0 → phaseCharge (cost rho)=0
  stages : ∀ rho, rho<stride → 0<coefficientCount fuel stride degree rho →
    BitCost.StageBounds mul weight fuel w (coefficientCount fuel stride degree rho-1)
      (q rho) seed precision (cost rho)
  coefficients : ∀ rho, rho<stride → 0<coefficientCount fuel stride degree rho →
    (cost rho).coefficients ≤ weight.coefficients *
      (coefficientCount fuel stride degree rho * mul.M w)
  rank : ∀ rho, rho<stride → 0<coefficientCount fuel stride degree rho →
    q rho < coefficientCount fuel stride degree rho ∧ q rho≤qCap

def unitPhaseCharge (mul : BitCost.MulModel) (weight : BitCost.StageCosts)
    (w qCap precision : Nat) : Nat :=
  weight.coefficients*mul.M w+
    3*weight.factor*(qCap+1)*mul.M precision+
    weight.roots*(qCap+1)^2*mul.M precision

theorem phase_charges_fit_rectangle (mul : BitCost.MulModel) (weight : BitCost.StageCosts)
    (fuel stride degree w qCap seed precision : Nat) (q : Nat → Nat)
    (cost : Nat → BitCost.StageCosts) (positive : 0<stride) (prec : 0<precision)
    (checked : PhaseBudget mul weight fuel stride degree w qCap seed precision q cost) :
    sumPhases (fun rho => phaseCharge (cost rho)) stride ≤
      min fuel (stride*(degree+1))*unitPhaseCharge mul weight w qCap precision := by
  rw [← coefficientTotal_exact fuel stride degree positive]
  unfold coefficientTotal
  rw [← sumPhases_mul]
  apply sumPhases_le
  intro rho phase
  let n := coefficientCount fuel stride degree rho
  change phaseCharge (cost rho)≤n*unitPhaseCharge mul weight w qCap precision
  by_cases enabled : 0<n
  · have stage := checked.stages rho phase enabled
    have rows := checked.rank rho phase enabled
    have qn : q rho+1≤n := by omega
    have cap : q rho+1≤qCap+1 := Nat.succ_le_succ rows.2
    have full : n-1+1=n := by omega
    have lifts := BitCost.liftWork_le_three mul seed precision prec
    have coeff : (cost rho).coefficients≤n*(weight.coefficients*mul.M w) := by
      simpa [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm] using
        checked.coefficients rho phase enabled
    have factor : (cost rho).factor≤n*(3*weight.factor*(qCap+1)*mul.M precision) := by
      calc
        _ ≤ weight.factor*((n-1+1)*(q rho+1)*BitCost.liftWork mul seed precision) := stage.factor
        _ ≤ weight.factor*(n*(qCap+1)*(3*mul.M precision)) := by
          rw [full]
          exact Nat.mul_le_mul_left _ (Nat.mul_le_mul (Nat.mul_le_mul_left n cap) lifts)
        _ = _ := by simp [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
    have cube : (q rho+1)^3≤n*(qCap+1)^2 := by
      rw [show (q rho+1)^3=(q rho+1)*(q rho+1)^2 by rw [Nat.pow_succ, Nat.mul_comm]]
      exact Nat.mul_le_mul qn (Nat.pow_le_pow_left cap 2)
    have roots : (cost rho).roots≤n*(weight.roots*(qCap+1)^2*mul.M precision) := by
      calc
        _ ≤ weight.roots*((q rho+1)^3*mul.M precision) := stage.roots
        _ ≤ weight.roots*(n*(qCap+1)^2*mul.M precision) :=
          Nat.mul_le_mul_left _ (Nat.mul_le_mul_right _ cube)
        _ = _ := by simp [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
    calc
      phaseCharge (cost rho) ≤
          n*(weight.coefficients*mul.M w)+
          n*(3*weight.factor*(qCap+1)*mul.M precision)+
          n*(weight.roots*(qCap+1)^2*mul.M precision) :=
        Nat.add_le_add (Nat.add_le_add coeff factor) roots
      _ = n*unitPhaseCharge mul weight w qCap precision := by
        simp [unitPhaseCharge, Nat.mul_add]
  · have zero : n=0 := by omega
    rw [checked.empty rho phase zero]
    exact Nat.zero_le _

/-! ## Worked trace: four phases, seven funded attempts

The two live values are x = rank and y = (x-5)^2 mod 64. At stride four
the phase polynomial is (rho + 4*j - 5)^2. In Newton order its three
integer coefficients are c0 = (rho-5)^2, c1 = (rho-1)^2-c0, c2 = 32.
All observed phase indices are 0 or 1, so binomial(j,2)=0 where we read:

    phase | funded ranks | (c0,c1,c2) | funded y
       0  | 0,4          | 25,-24,32 | 25,1
       1  | 1,5          | 16,-16,32 | 16,0
       2  | 2,6          |  9, -8,32 |  9,1
       3  | 3            |  4,  0,32 |  4

We inspect 2+2+2+1=7 coefficients, not four full degree-two
representations (12). The only first local hit is phase 1 at j=1,
which maps to paid attempt 1*4+1=5. A grant of five reaches state
(x,y)=(5,0) but does not attempt the terminal Tick. A grant of six
attempts it and reports the charged stop with that same saved state.
The little exhaustive local seeker below is just to work this example
by hand; the generic selector accepts any certified exact phase seeker.
-/

section
open Lean.Grind

private def squareGuard (k : Nat) : Int :=
  let x := (k:Int)-5
  (x*x)%64

private def squareCoeffs (rho : Nat) (i : Nat) : Int :=
  let a := (rho:Int)-5
  let b := (rho:Int)-1
  match i with
  | 0 => a*a
  | 1 => b*b-a*a
  | 2 => 32
  | _+3 => 0

private def squareObservation (fuel rho j : Nat) : Int :=
  (DyadicReview.newtonM (squareCoeffs rho) (coefficientCount fuel 4 2 rho) j)%64

private def squareLocal (fuel rho : Nat) : Option Nat :=
  (List.range (horizon fuel 4 rho)).find? (fun j => decide (squareObservation fuel rho j=0))

private def squareCandidate (fuel : Nat) : Option Nat :=
  SodsOrderedCut.select (fun rho => liftCandidate 4 rho (squareLocal fuel rho)) (List.range 4)

example : (List.range 4).map (coefficientCount 7 4 2) = [2,2,2,1] := by decide

example : coefficientTotal 7 4 2=7 := by decide

example : (List.range 4).map (fun rho =>
    (List.range (horizon 7 4 rho)).map (squareObservation 7 rho)) =
    [[25,1],[16,0],[9,1],[4]] := by decide

example : (List.range 4).map (squareLocal 7) = [none,some 1,none,none] := by decide

example : squareCandidate 7=some 5 ∧ squareCandidate 5=none := by decide

private theorem square_candidate_first :
    SodsOrderedCut.First (fun k => squareGuard k=0) 7 (squareCandidate 7) := by
  change SodsOrderedCut.First (fun k => squareGuard k=0) 7 (some 5)
  refine ⟨by decide,by decide,?_⟩
  intro j earlier
  have casesJ : j=0 ∨ j=1 ∨ j=2 ∨ j=3 ∨ j=4 := by omega
  rcases casesJ with e | e | e | e | e <;> subst j <;> decide

private def squareState (k : Nat) : Nat × Int := (k,squareGuard k)

private def squareTick (s : Nat × Int) : SodsPaidPrefix.Tick (Nat × Int) Unit Unit :=
  if s.2=0 then .stopped s () true true []
  else .next (squareState (s.1+1)) true []

private def squareTrace : SodsOrderedCut.Trace (Nat × Int) Unit :=
  ⟨squareState,fun _ => true,fun _ => []⟩

example : let cut := SodsPaidPrefix.run squareTick 5 (squareState 0)
    cut.state=(5,0) ∧ cut.stop=none ∧ cut.paid=5 ∧ cut.retired=5 := by decide

example : let cut := SodsPaidPrefix.run squareTick 6 (squareState 0)
    cut.state=(5,0) ∧ cut.stop=some () ∧ cut.paid=6 ∧ cut.retired=6 := by decide

example :
    let k := (squareCandidate 7).getD 7
    SodsPaidPrefix.continuation squareTick (7-k) (SodsOrderedCut.summarized squareTrace 0 k) =
      SodsPaidPrefix.run squareTick 7 (squareTrace.state 0) := by
  apply resume_at_first_cut square_candidate_first
  intro j notHit
  simp [squareTrace,squareTick,squareState,notHit]

end

#print axioms coefficientTotal_exact
#print axioms admitted_doubled_funded_observation
#print axioms high_shadow_divisible_at_precision
#print axioms normalized_shadow_precision
#print axioms capped_precision_sweep
#print axioms counted_precision_factor
#print axioms funded_newton_exact
#print axioms funded_primitive_degree
#print axioms select_funded_newton
#print axioms resume_at_projected_first_cut
#print axioms phase_charges_fit_rectangle

end SodsFundedPhases
