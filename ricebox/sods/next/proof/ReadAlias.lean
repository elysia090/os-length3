import ReadWindow

/-!
# Equal reads in one immutable owner snapshot

The free-reply window accepts every interior architectural entry. Alias
facts from before an interior entry instead require a witnessed prefix in
the *same* snapshot. The evaluator and its ordered acquire receipt are
still those of `ReadWindow`; a denial does not advance the seal.
-/
namespace Sods.ReadAlias

open ReadWindow

variable {S A R E : Type}

structure Position (S A R : Type) where
  state : S
  suffix : List (Effect S A R)
  footprint : Footprint A

/-- The reader takes the entire access key, including width, and belongs
to one immutable owner snapshot. Read reuse is not part of this model. -/
inductive Covered (m : Reader A R E) : Position S A R → Prop where
  | done (s : S) : Covered m ⟨s, [], []⟩
  | quiet {s : S} {f : S → S} {code plan} :
      Covered m ⟨f s, code, plan⟩ →
      Covered m ⟨s, .quiet f :: code, none :: plan⟩
  | load {s : S} {addr : S → A} {set : S → R → S} {a code plan} :
      addr s = a →
      (∀ v, m a = .ok v → Covered m ⟨set s v, code, plan⟩) →
      Covered m ⟨s, .read addr set :: code, some a :: plan⟩

/-- Evidence from the owned checkout, not a caller's raw register tuple.
Only paid successful effects advance the sealed position. -/
inductive Reached (m : Reader A R E) (root : Position S A R) :
    Position S A R → Prop where
  | root : Reached m root root
  | quiet {s : S} {f : S → S} {code plan} :
      Reached m root ⟨s, .quiet f :: code, none :: plan⟩ →
      Reached m root ⟨f s, code, plan⟩
  | load {s : S} {addr : S → A} {set : S → R → S} {a code plan v} :
      Reached m root ⟨s, .read addr set :: code, some a :: plan⟩ →
      m a = .ok v →
      Reached m root ⟨set s v, code, plan⟩

private theorem reachedCovered {m : Reader A R E} {root next : Position S A R}
    (cert : Covered m root) (reached : Reached m root next) : Covered m next := by
  induction reached with
  | root => exact cert
  | quiet _ ih => cases ih with | quiet next => exact next
  | load _ ok ih => cases ih with | load _ next => exact next _ ok

private theorem exactCut {m : Reader A R E} {pos : Position S A R}
    (covered : Covered m pos) (fuel : Nat) :
    let got := acquire m pos.footprint fuel
    run m pos.suffix fuel pos.state =
      ⟨replayPrefix pos.suffix got.retired pos.state got.inputs, got⟩ := by
  induction covered generalizing fuel with
  | done s => cases fuel <;> rfl
  | quiet _ ih =>
    cases fuel with
    | zero => rfl
    | succ k =>
      change run m (.quiet _ :: _) (k+1) _ = _
      rw [run, ih k]
      rfl
  | @load s addr set a code plan same tail ih =>
    cases fuel with
    | zero => rfl
    | succ k =>
      change run m (.read addr set :: code) (k+1) s = _
      rw [run, same]
      cases h : m a with
      | error why => simp only [acquire, h]; rfl
      | ok v =>
        simp only [acquire, h]
        rw [ih v h k]
        rfl

/-- Main split theorem. The same proof and snapshot survive a split, but
not re-entry merely by PC. Includes denied attempt, no later probe,
provisional input order, paid retirement, and the exact published state. -/
theorem sealed_resume {m : Reader A R E} {root next : Position S A R}
    (cert : Covered m root) (reached : Reached m root next) (fuel : Nat) :
    let got := acquire m next.footprint fuel
    run m next.suffix fuel next.state =
      ⟨replayPrefix next.suffix got.retired next.state got.inputs, got⟩ :=
  exactCut (reachedCovered cert reached) fuel


private theorem Reached.append {m : Reader A R E} {a b c : Position S A R}
    (first : Reached m a b) (second : Reached m b c) : Reached m a c := by
  induction second with
  | root => exact first
  | quiet _ ih => exact .quiet ih
  | load _ ok ih => exact .load ih ok

/-- Only the retired prefix cuts off source positions. A denial still
leaves the attempted position at the next seal, not at its successor. -/
def afterGrant (m : Reader A R E) (start : Position S A R) (fuel : Nat) : Position S A R :=
  let out := run m start.suffix fuel start.state
  ⟨out.state, start.suffix.drop out.receipt.retired,
    start.footprint.drop out.receipt.retired⟩

theorem grant_advances_seal {m : Reader A R E} {root : Position S A R}
    (cert : Covered m root) (fuel : Nat) : Reached m root (afterGrant m root fuel) := by
  induction cert generalizing fuel with
  | done s => cases fuel <;> exact .root
  | quiet _ ih =>
    cases fuel with
    | zero => exact .root
    | succ k =>
      simpa only [afterGrant, run, Receipt.quiet, List.drop_succ_cons] using
        Reached.append (.quiet .root) (ih k)
  | @load s addr set a code plan same tail ih =>
    cases fuel with
    | zero => exact .root
    | succ k =>
      dsimp only [afterGrant]
      simp only [run, same]
      cases h : m a with
      | error e => exact .root
      | ok v =>
        simpa only [afterGrant, Receipt.read, List.drop_succ_cons] using
          Reached.append (.load .root h) (ih v h k)

abbrev Word := BitVec 64
private abbrev Pair := Word × Word
private def exampleMemory : Reader Word Word Unit :=
  fun a => if a = 16 then .ok 5 else if a = 32 then .ok 37 else .error ()

private def first : Effect Pair Word Word := .read (fun _ => 16) (fun s r => (r, s.2))
private def second : Effect Pair Word Word := .read (fun _ => 16) (fun s r => (s.1, r))
private def third : Effect Pair Word Word := .read (fun s => 32 + s.1 - s.2) (fun s _ => s)
private def root : Position Pair Word Word := ⟨(0, 0), [first, second, third], [some 16, some 16, some 32]⟩
private def afterFirst : Position Pair Word Word := ⟨(5, 0), [second, third], [some 16, some 32]⟩
private def arbitrary : Position Pair Word Word := ⟨(6, 0), [second, third], [some 16, some 32]⟩

private theorem exampleCovered : Covered exampleMemory root := by
  apply Covered.load rfl
  intro u ok₁
  have h₁ : u = 5 := by simpa [exampleMemory] using ok₁.symm
  subst u
  apply Covered.load rfl
  intro v ok₂
  have h₂ : v = 5 := by simpa [exampleMemory] using ok₂.symm
  subst v
  apply Covered.load rfl
  intro _ _
  apply Covered.done

private theorem paidPrefix : Reached exampleMemory root afterFirst := by
  exact Reached.load (a:=16) (addr:=fun _ => 16) (set:=fun s r => (r,s.2)) .root rfl

theorem alias_example_split :
    (run exampleMemory afterFirst.suffix 2 afterFirst.state).receipt =
      acquire exampleMemory afterFirst.footprint 2 :=
  congrArg Cut.receipt (sealed_resume exampleCovered paidPrefix 2)

/-- Same source position and footprint, arbitrary GPR instead of sealed
prefix: the third address is 33, not 32, and the correct cut denies it. -/
theorem arbitrary_interior_is_not_a_continuation :
    ¬ Reached exampleMemory root arbitrary := by
  intro falsePrefix
  have same := congrArg Cut.receipt (sealed_resume exampleCovered falsePrefix 2)
  exact (by decide : (run exampleMemory arbitrary.suffix 2 arbitrary.state).receipt ≠
                       acquire exampleMemory arbitrary.footprint 2) same

end Sods.ReadAlias

#print axioms Sods.ReadAlias.sealed_resume
#print axioms Sods.ReadAlias.grant_advances_seal
#print axioms Sods.ReadAlias.alias_example_split
#print axioms Sods.ReadAlias.arbitrary_interior_is_not_a_continuation

namespace Sods.ReadAlias.ClassSum

abbrev Word := BitVec 64
abbrev Terms := List (Nat × Word) -- source occurrence labelled by canonical class

def sumBy : Nat → (Nat → Word) → Word
  | 0, _ => 0
  | n+1, f => sumBy n f + f n

private theorem agree {n : Nat} {f g : Nat → Word} (h : ∀ j < n, f j = g j) :
    sumBy n f = sumBy n g := by
  induction n with
  | zero => rfl
  | succ n ih =>
    change sumBy n f + f n = sumBy n g + g n
    rw [ih (fun j lt => h j (by omega)), h n (by omega)]

private theorem zeroSum (n : Nat) : sumBy n (fun _ => 0) = 0 := by
  induction n with
  | zero => rfl
  | succ n ih =>
    change sumBy n (fun _ => 0) + (0 : Word) = 0
    exact (BitVec.add_zero _).trans ih

private theorem sumAdd (n : Nat) (x y : Nat → Word) :
    sumBy n (fun j => x j + y j) = sumBy n x + sumBy n y := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [sumBy, ih]
    ac_rfl

private def one (i : Nat) (v : Word) (j : Nat) : Word := if j = i then v else 0

private theorem sumOne (n i : Nat) (v : Word) (h : i < n) :
    sumBy n (one i v) = v := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases eq : n = i
    · subst i
      have empty : sumBy n (one n v) = 0 :=
        (agree (g := fun _ => 0) (fun j hb => by simp [one, Nat.ne_of_lt hb])).trans (zeroSum n)
      simp [sumBy, one, empty]
    · have before : i < n := by omega
      rw [sumBy, ih before]
      simp [one, eq]

def coefficient : Terms → Nat → Word
  | [], _ => 0
  | (k,c)::rest, i => (if i = k then c else 0) + coefficient rest i

def evaluate : Terms → (Nat → Word) → Word
  | [], _ => 0
  | (k,c)::rest, q => c*q k + evaluate rest q

/-- The term scan is precisely grouping occurrences by class, not
discarding individual read effects. All arithmetic wraps at word width. -/
theorem group_exact (terms : Terms) (n : Nat) (fits : ∀ t ∈ terms, t.1 < n) (q : Nat → Word) :
    evaluate terms q = sumBy n (fun j => coefficient terms j * q j) := by
  induction terms with
  | nil => exact (agree (g := fun _ => 0) (fun _ _ => BitVec.zero_mul)).trans (zeroSum n) |>.symm
  | cons p rest ih =>
    obtain ⟨i,c⟩ := p
    rw [evaluate, ih (fun t m => fits t (.tail _ m))]
    have owned : i < n := fits (i,c) List.mem_cons_self
    have expand : (fun j => coefficient ((i,c)::rest) j * q j) =
        (fun j => one i (c*q i) j + coefficient rest j * q j) := by
      funext j
      rw [coefficient, BitVec.add_mul]
      by_cases eq : j=i
      · subst j; simp [one]
      · simp [one, eq, BitVec.zero_mul]
    rw [expand, sumAdd, sumOne n i _ owned]

def Legal (known : Nat → Option Word) (allowed : Nat → Word → Prop) (q : Nat → Word) : Prop :=
  ∀ i, match known i with
    | none => allowed i (q i)
    | some v => q i = v

/-- Exact iff on the declared product of legal alias classes: at each
unknown coordinate both 0 and 1 are legal, and known coordinates come
from the *same* already paid immutable snapshot. Does not assert that
distinct or overlapping guest ranges form independent coordinates. -/
theorem invariant_iff (terms : Terms) (n : Nat) (fits : ∀ t ∈ terms, t.1 < n)
    (known : Nat → Option Word) (allowed : Nat → Word → Prop)
    (unit : ∀ i, known i = none → allowed i 0 ∧ allowed i 1) :
    (∀ x y, Legal known allowed x → Legal known allowed y → evaluate terms x = evaluate terms y)
      ↔ (∀ i < n, known i = none → coefficient terms i = 0) := by
  constructor
  · intro invariant i inRange free
    let base : Nat → Word := fun j => (known j).getD 0
    let probe : Nat → Word := fun j => if j=i then 1 else base j
    have baseLegal : Legal known allowed base := by
      intro j
      cases h : known j with
      | none => simpa [base, h] using (unit j h).1
      | some v => simp [base, h]
    have probeLegal : Legal known allowed probe := by
      intro j
      by_cases h : j=i
      · subst j; simpa [probe, free] using (unit i free).2
      · simpa only [probe, if_neg h] using baseLegal j
    have relation : (fun j => coefficient terms j * probe j) =
        (fun j => coefficient terms j * base j + one i (coefficient terms i) j) := by
      funext j
      by_cases h : j=i
      · subst j; simp [probe, base, free, one, BitVec.mul_one, BitVec.mul_zero, BitVec.zero_add]
      · simp [probe, one, h, BitVec.add_zero]
    have same := invariant probe base probeLegal baseLegal
    rw [group_exact terms n fits probe, group_exact terms n fits base, relation,
        sumAdd, sumOne n i _ inRange] at same
    let total := sumBy n (fun j => coefficient terms j * base j)
    have k : coefficient terms i + total = total :=
      (BitVec.add_comm _ _).trans same
    have z : (0 : Word) + total = total := BitVec.zero_add total
    exact (BitVec.add_left_inj _).mp (k.trans z.symm)
  · intro zero x y hx hy
    rw [group_exact terms n fits x, group_exact terms n fits y]
    apply agree
    intro j inRange
    cases h : known j with
    | none => simp [zero j inRange h, BitVec.zero_mul]
    | some v =>
      have a : x j = v := by simpa only [h] using hx j
      have b : y j = v := by simpa only [h] using hy j
      rw [a,b]

end Sods.ReadAlias.ClassSum

#print axioms Sods.ReadAlias.ClassSum.group_exact
#print axioms Sods.ReadAlias.ClassSum.invariant_iff
