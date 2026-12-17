import Init

/-! ## Amortized routing marks for a certified trace

A mark represents a structurally required dispatch at a landing in
execution order. Its presence does not predict whether a guarded route
will accept the current state. The authoritative entry table is one
immutable snapshot for each modeled operation. A stale mark is cleared
only when that table says that the structural requirement is absent.

Lists are the specification of finite bit masks. The cost theorem
charges each real dispatch, touched posting, and successful stale-mark
clear separately. It is not a cost claim about the list implementation,
the host's entry table, or concurrent snapshot publication.
-/
namespace TraceDispatchAmortized

abbrev Mask := List Bool

def getBit : Mask → Nat → Bool
  | [], _ => false
  | a :: _, 0 => a
  | _ :: as, i + 1 => getBit as i

def setBit : Mask → Nat → Bool → Mask
  | [], _, _ => []
  | _ :: as, 0, b => b :: as
  | a :: as, i + 1, b => a :: setBit as i b

def bitWeight (b : Bool) : Nat := if b then 1 else 0

def weight : Mask → Nat
  | [] => 0
  | b :: bs => bitWeight b + weight bs

theorem set_preserves_length (m : Mask) (i : Nat) (b : Bool) :
    (setBit m i b).length = m.length := by
  induction m generalizing i with
  | nil => simp [setBit]
  | cons a as ih =>
    cases i <;> simp [setBit,ih]

theorem get_outside (m : Mask) (i : Nat) (large : m.length ≤ i) :
    getBit m i = false := by
  induction m generalizing i with
  | nil => rfl
  | cons a as ih =>
    cases i with
    | zero => simp at large
    | succ i =>
      exact ih i (Nat.le_of_succ_le_succ large)

theorem get_set_same {m : Mask} {i : Nat} (b : Bool) (inside : i < m.length) :
    getBit (setBit m i b) i = b := by
  induction m generalizing i with
  | nil => simp at inside
  | cons a as ih =>
    cases i with
    | zero => rfl
    | succ i => exact ih (Nat.lt_of_succ_lt_succ inside)

theorem get_set_other (m : Mask) {i j : Nat} (b : Bool) (ne : i ≠ j) :
    getBit (setBit m i b) j = getBit m j := by
  induction m generalizing i j with
  | nil => rfl
  | cons a as ih =>
    cases i with
    | zero =>
      cases j with
      | zero => exact (ne rfl).elim
      | succ _ => rfl
    | succ i =>
      cases j with
      | zero => rfl
      | succ j => exact ih (fun eq => ne (congrArg Nat.succ eq))

/-- A single coordinate update preserves the total apart from that bit. -/
theorem set_weight (m : Mask) (i : Nat) (b : Bool) :
    weight (setBit m i b) + bitWeight (getBit m i) =
      weight m + bitWeight (getBit (setBit m i b) i) := by
  induction m generalizing i with
  | nil => rfl
  | cons a as ih =>
    cases i with
    | zero => simp [weight,getBit,setBit]; omega
    | succ i => simp only [weight,getBit,setBit]; have h := ih i; omega

private theorem inside_of_hit {m : Mask} {i : Nat} (hit : getBit m i = true) :
    i < m.length := by
  by_cases le : i < m.length
  · exact le
  · have outside : m.length ≤ i := by omega
    simp [get_outside m i outside] at hit

/-- Required entries form a subset of the marked ranks. Equality is not
    needed: an extra mark can only cause an extra entry-table check. -/
def Covers (required : Nat → Bool) (m : Mask) : Prop :=
  ∀ i, required i = true → getBit m i = true

theorem no_required_before_first_mark {required : Nat → Bool} {m : Mask}
    (covers : Covers required m) {start stop : Nat}
    (skipped : ∀ j, start ≤ j → j < stop → getBit m j = false) :
    ∀ j, start ≤ j → j < stop → required j = false := by
  intro j lower upper
  cases h : required j with
  | false => rfl
  | true =>
    have a := covers j h
    have b := skipped j lower upper
    simp [b] at a

theorem add_mark_covers {required : Nat → Bool} {m : Mask} {i : Nat}
    (covers : Covers required m) : Covers required (setBit m i true) := by
  intro j necessary
  by_cases h : i = j
  · subst j
    have old := covers i necessary
    exact get_set_same true (inside_of_hit old)
  · rw [get_set_other m true h]; exact covers j necessary

theorem clear_absent_covers {required : Nat → Bool} {m : Mask} {i : Nat}
    (covers : Covers required m) (absent : required i = false) :
    Covers required (setBit m i false) := by
  intro j necessary
  by_cases h : i = j
  · subst j; rw [absent] at necessary; contradiction
  · rw [get_set_other m false h]; exact covers j necessary

def applyAdds (initial : Mask) (indices : List Nat) : Mask :=
  indices.foldl (fun m i => setBit m i true) initial

theorem applyAdds_length (m : Mask) (indices : List Nat) :
    (applyAdds m indices).length = m.length := by
  induction indices generalizing m with
  | nil => rfl
  | cons i rest ih =>
    change (applyAdds (setBit m i true) rest).length = m.length
    rw [ih,set_preserves_length]

private theorem applyAdds_keeps_true {m : Mask} {i : Nat}
    (old : getBit m i = true) (indices : List Nat) :
    getBit (applyAdds m indices) i = true := by
  induction indices generalizing m with
  | nil => exact old
  | cons j rest ih =>
    apply ih
    by_cases eq : j=i
    · subst j
      exact get_set_same true (inside_of_hit old)
    · rw [get_set_other m true eq]
      exact old

private theorem applyAdds_sets {m : Mask} {i : Nat} {indices : List Nat}
    (inside : i < m.length) (added : i ∈ indices) :
    getBit (applyAdds m indices) i = true := by
  induction indices generalizing m with
  | nil => simp at added
  | cons j rest ih =>
    cases (List.mem_cons.mp added) with
    | inl same =>
      subst j
      exact applyAdds_keeps_true (get_set_same true inside) rest
    | inr later =>
      exact ih (by rwa [set_preserves_length]) later

/-- Install every newly required occurrence before exposing the new
    snapshot. Removing requirements need not touch any previous mark. -/
theorem publication_covers {old new : Nat → Bool} {m : Mask} {indices : List Nat}
    (covered : Covers old m)
    (change : ∀ i, new i = true → old i = true ∨ i ∈ indices ∧ i < m.length) :
    Covers new (applyAdds m indices) := by
  intro i needed
  cases change i needed with
  | inl before => exact applyAdds_keeps_true (covered i before) indices
  | inr now => exact applyAdds_sets now.2 now.1

inductive Edit where
  | add (i : Nat)
  | look (i : Nat) (structurallyRequired : Bool)

def Edit.index : Edit → Nat
  | .add i => i
  | .look i _ => i

def edit (m : Mask) : Edit → Mask
  | .add i => setBit m i true
  | .look i required => if required then m else setBit m i false

def added (before after : Bool) : Nat :=
  if !before && after then 1 else 0

def cleared (before after : Bool) : Nat :=
  if before && !after then 1 else 0

private theorem bit_delta (before after : Bool) :
    bitWeight after + cleared before after =
      bitWeight before + added before after := by
  cases before <;> cases after <;> decide

theorem edit_weight (m : Mask) (e : Edit) :
    weight (edit m e) + bitWeight (getBit m e.index) =
      weight m + bitWeight (getBit (edit m e) e.index) := by
  cases e with
  | add i => exact set_weight m i true
  | look i req =>
    cases req with
    | false => exact set_weight m i false
    | true => rfl

/-- The real gate is entered from a live mark. Looking up an unmarked
    rank is not a stale-mark dispatch and is charged elsewhere. -/
def ValidVisits (m : Mask) : List Edit → Prop
  | [] => True
  | (.add i) :: rest => ValidVisits (edit m (.add i)) rest
  | (.look i required) :: rest =>
    getBit m i = true ∧ ValidVisits (edit m (.look i required)) rest

def falseVisits : List Edit → Nat
  | [] => 0
  | (.add _) :: rest => falseVisits rest
  | (.look _ required) :: rest => bitWeight (!required) + falseVisits rest

def Counts := Mask × Nat × Nat

def run (m : Mask) : List Edit → Counts
  | [] => (m,0,0)
  | e :: es =>
    let m' := edit m e
    let before := getBit m e.index
    let after := getBit m' e.index
    let rest := run m' es
    (rest.1, added before after + rest.2.1, cleared before after + rest.2.2)

/-- A successful extra lookup consumes a mark. It must have been set
    initially or by one genuine zero-to-one transition since then. -/
theorem exact_potential (m : Mask) (es : List Edit) :
    weight (run m es).1 + (run m es).2.2 = weight m + (run m es).2.1 := by
  induction es generalizing m with
  | nil => simp [run]
  | cons e es ih =>
    have a := edit_weight m e
    have b := bit_delta (getBit m e.index) (getBit (edit m e) e.index)
    have c := ih (edit m e)
    simp only [run]
    omega

theorem stale_bound (m : Mask) (es : List Edit) :
    (run m es).2.2 ≤ weight m + (run m es).2.1 := by
  have e := exact_potential m es
  omega

theorem accounted_false_visits {m : Mask} {es : List Edit}
    (valid : ValidVisits m es) : falseVisits es = (run m es).2.2 := by
  induction es generalizing m with
  | nil => rfl
  | cons e es ih =>
    cases e with
    | add i =>
      have h := ih (m := edit m (.add i)) valid
      simp only [run,falseVisits,Edit.index,edit] at h ⊢
      rw [h]
      cases hit : getBit m i with
      | false => simp [cleared]
      | true => simp [cleared,get_set_same true (inside_of_hit hit)]
    | look i required =>
      have hit := valid.1
      have h := ih (m := edit m (.look i required)) valid.2
      cases required with
      | false =>
        change falseVisits es = (run (setBit m i false) es).2.2 at h
        change 1 + falseVisits es =
          cleared (getBit m i) (getBit (setBit m i false) i) + (run (setBit m i false) es).2.2
        rw [h,get_set_same false (inside_of_hit hit)]
        simp [cleared,hit]
      | true =>
        change falseVisits es = (run m es).2.2 at h
        change 0 + falseVisits es = cleared (getBit m i) (getBit m i) + (run m es).2.2
        rw [h]
        simp [cleared,hit]

theorem stale_visits_charged {m : Mask} {es : List Edit}
    (valid : ValidVisits m es) :
    falseVisits es ≤ weight m + (run m es).2.1 := by
  rw [accounted_false_visits valid]
  exact stale_bound m es

/-- The unit cost assumption concerns the packed runtime representation.
    In addition to real landings, the right side charges cold setup and
    every affected posting, not just the number of publication events. -/
theorem dispatch_charge {m : Mask} {es : List Edit}
    {cold realLandings postingSync c work : Nat}
    (meter : work ≤ c*(cold+realLandings+postingSync+(run m es).2.2)) :
    work ≤ c*(cold+realLandings+postingSync+weight m+(run m es).2.1) := by
  apply Nat.le_trans meter
  apply Nat.mul_le_mul_left
  have h := stale_bound m es
  omega

/-- For a packed representation with the stated meter, actual stale
    visits add no factor to the aggregate bound. An empty-budget call
    and a state-dependent decline may still be charged as real landings;
    they are not successful stale clears. -/
theorem certified_amortized_dispatch {m : Mask} {es : List Edit}
    (valid : ValidVisits m es) {cold realLandings postingSync c work : Nat}
    (meter : work ≤ c*(cold+realLandings+postingSync+falseVisits es)) :
    work ≤ c*(cold+realLandings+postingSync+weight m+(run m es).2.1) :=
  dispatch_charge (by rw [←accounted_false_visits valid]; exact meter)

/-- To charge an entire execution to its paid boundaries, additionally
    bound the cold and publication ledger by a constant times those
    boundaries. Without this hypothesis a single edit can touch many
    cached occurrences, so a bound in terms of boundary count alone
    does not follow. -/
theorem constant_per_counted_boundary {m : Mask} {es : List Edit}
    (valid : ValidVisits m es) {cold realLandings postingSync c work a boundaries : Nat}
    (meter : work ≤ c*(cold+realLandings+postingSync+falseVisits es))
    (charged : cold+realLandings+postingSync+weight m+(run m es).2.1 ≤ a*boundaries) :
    work ≤ (c*a)*boundaries := by
  calc
    work ≤ c*(cold+realLandings+postingSync+weight m+(run m es).2.1) :=
      certified_amortized_dispatch valid meter
    _ ≤ c*(a*boundaries) := Nat.mul_le_mul_left c charged
    _ = (c*a)*boundaries := (Nat.mul_assoc _ _ _).symm

/-- A serialized history ties each lookup to the actual snapshot
    rather than an unchecked Boolean supplied by a continuation.
    Deletions need no mask update. A required addition must be installed
    before the snapshot changes. A real publisher may batch postings
    using `publication_covers`; these steps specify the one-posting case. -/
inductive SnapshotHistory : (Nat → Bool) → Mask → List Edit → (Nat → Bool) → Prop where
  | done {required : Nat → Bool} {m : Mask} : SnapshotHistory required m [] required
  | remove {before after final : Nat → Bool} {m : Mask} {es : List Edit}
      (onlyDeletes : ∀ i, after i = true → before i = true)
      (rest : SnapshotHistory after m es final) : SnapshotHistory before m es final
  | add {before after final : Nat → Bool} {m : Mask} {i : Nat} {es : List Edit}
      (inside : i < m.length)
      (newRequirement : ∀ j, after j = true → before j = true ∨ i=j)
      (rest : SnapshotHistory after (setBit m i true) es final) :
      SnapshotHistory before m (.add i :: es) final
  | visit {required final : Nat → Bool} {m : Mask} {i : Nat} {es : List Edit}
      (hit : getBit m i = true)
      (rest : SnapshotHistory required (edit m (.look i (required i))) es final) :
      SnapshotHistory required m (.look i (required i) :: es) final

theorem history_preserves_coverage {required final : Nat → Bool} {m : Mask} {es : List Edit}
    (history : SnapshotHistory required m es final) (initial : Covers required m) :
    Covers final (run m es).1 ∧ ValidVisits m es := by
  induction history with
  | done => exact ⟨initial,True.intro⟩
  | remove onlyDeletes _ ih =>
    exact ih (fun i hit => initial i (onlyDeletes i hit))
  | @add before after final m i es inside newRequirement _ ih =>
    apply ih
    intro j required
    cases newRequirement j required with
    | inl was => exact add_mark_covers initial j was
    | inr newly =>
      subst j
      exact get_set_same true inside
  | @visit required final m i es hit _ ih =>
    have next : Covers required (edit m (.look i (required i))) := by
      cases h : required i with
      | false => simpa [edit,h] using clear_absent_covers (i := i) initial h
      | true => simpa [edit,h] using initial
    have h := ih next
    exact ⟨h.1,hit,h.2⟩

theorem snapshot_run_amortized {required final : Nat → Bool} {m : Mask} {es : List Edit}
    (history : SnapshotHistory required m es final) (initial : Covers required m)
    {cold realLandings postingSync c work a boundaries : Nat}
    (meter : work ≤ c*(cold+realLandings+postingSync+falseVisits es))
    (charged : cold+realLandings+postingSync+weight m+(run m es).2.1 ≤ a*boundaries) :
    Covers final (run m es).1 ∧ work ≤ (c*a)*boundaries := by
  have safe := history_preserves_coverage history initial
  exact ⟨safe.1,constant_per_counted_boundary safe.2 meter charged⟩

example : (run [true,false] [.look 0 false,.add 0,.look 0 false]).2 = (1,2) := by decide

#print axioms no_required_before_first_mark
#print axioms publication_covers
#print axioms exact_potential
#print axioms stale_visits_charged
#print axioms certified_amortized_dispatch
#print axioms constant_per_counted_boundary
#print axioms snapshot_run_amortized

end TraceDispatchAmortized
