import Std.Tactic

/-!
# Finite ordered read window

The normalized instructions are only quiet state changes and atomic
reads from one immutable, authorized owner snapshot. The first denied
read attempts one unit and does not change the state or retire that
unit. The ordered footprint is supplied independently of the sampled
responses. CPU/compiler authority, flags, and per-effect debit must
be mapped separately before applying this model to a machine.
-/
namespace Sods.ReadWindow

variable {S A R E : Type}

inductive Effect (S A R : Type) where
  | quiet (step : S → S)
  | read (address : S → A) (install : S → R → S)

abbrev Reader (A R E : Type) := A → Except E R

inductive Stop (E : Type) where
  | budget
  | endScope
  | denied (why : E)
  deriving DecidableEq

structure Receipt (A R E : Type) where
  used : Nat
  retired : Nat
  attempted : List A
  inputs : List R
  stop : Stop E
  deriving DecidableEq

def Receipt.pure (stop : Stop E) : Receipt A R E :=
  ⟨0,0,[],[],stop⟩

def Receipt.quiet (r : Receipt A R E) : Receipt A R E :=
  ⟨r.used+1,r.retired+1,r.attempted,r.inputs,r.stop⟩

def Receipt.read (r : Receipt A R E) (location : A) (word : R) : Receipt A R E :=
  ⟨r.used+1,r.retired+1,location::r.attempted,word::r.inputs,r.stop⟩

def Receipt.denied (location : A) (why : E) : Receipt A R E :=
  ⟨1,0,[location],[],.denied why⟩

structure Cut (S A R E : Type) where
  state : S
  receipt : Receipt A R E
  deriving DecidableEq

/-- Ordered reference. With zero remaining grant no address is read; an
unsuccessful read publishes only the state at its own entry. -/
def run (memory : Reader A R E) : List (Effect S A R) → Nat → S → Cut S A R E
  | [],_,s => ⟨s,.pure .endScope⟩
  | _::_,0,s => ⟨s,.pure .budget⟩
  | .quiet step :: rest,k+1,s =>
    let out := run memory rest k (step s)
    ⟨out.state,out.receipt.quiet⟩
  | .read atAddress install :: rest,k+1,s =>
    let address := atAddress s
    match memory address with
    | .error why => ⟨s,.denied address why⟩
    | .ok word =>
      let out := run memory rest k (install s word)
      ⟨out.state,out.receipt.read address word⟩

/-- The footprint contains one source position per effect. A missing
address is not a memory read. A concrete address depends on entry state
and must be proved equal on every previous reply history. -/
abbrev Footprint (A : Type) := List (Option A)

inductive Covers : S → List (Effect S A R) → Footprint A → Prop where
  | endScope (start : S) : Covers start [] []
  | quiet {s : S} {step : S → S} {rest : List (Effect S A R)} {after : Footprint A} :
      Covers (step s) rest after →
      Covers s (.quiet step::rest) (none::after)
  | read {s : S} {address : S → A} {install : S → R → S} {a : A}
      {rest : List (Effect S A R)} {after : Footprint A} :
      address s = a →
      (∀ word, Covers (install s word) rest after) →
      Covers s (.read address install::rest) (some a::after)

/-- The finite acquisition operates on the authorized footprint alone.
It cannot run guest state transitions or inspect beyond the cut. -/
def acquire (memory : Reader A R E) : Footprint A → Nat → Receipt A R E
  | [],_ => .pure .endScope
  | _::_,0 => .pure .budget
  | none::rest,k+1 => (acquire memory rest k).quiet
  | some a::rest,k+1 =>
    match memory a with
    | .error why => .denied a why
    | .ok word => (acquire memory rest k).read a word

/-- Reference semantics of an already-retired pure-state replayPrefix, with
the acquired values in ordered argument slots. Failure is never replayed.
The executable representation can be a separately checked closed map. -/
def replayPrefix (code : List (Effect S A R)) : Nat → S → List R → S :=
  match code with
  | [] => fun _ s _ => s
  | .quiet step :: rest => fun
    | 0,s,_ => s
    | k+1,s,words => replayPrefix rest k (step s) words
  | .read _ install :: rest => fun
    | 0,s,_ => s
    | _+1,s,[] => s
    | k+1,s,word::words => replayPrefix rest k (install s word) words

/-- The whole observational result: used/retired/read order, stop,
and every coordinate of state at the executed replayPrefix. -/
theorem acquire_then_prefix (memory : Reader A R E) {s : S}
    {code : List (Effect S A R)} {plan : Footprint A}
    (cert : Covers s code plan) (fuel : Nat) :
    let staged := acquire memory plan fuel
    run memory code fuel s =
      ⟨replayPrefix code staged.retired s staged.inputs,staged⟩ := by
  induction cert generalizing fuel with
  | endScope s => cases fuel <;> rfl
  | quiet _ ih =>
    cases fuel with
    | zero => rfl
    | succ k =>
      rw [run,ih k]
      rfl
  | @read s address install a rest after same tail ih =>
    cases fuel with
    | zero => rfl
    | succ k =>
      rw [run]
      dsimp only
      rw [same]
      cases hidden : memory a with
      | error why =>
        simp only [acquire,hidden]
        rfl
      | ok word =>
        simp only [acquire,hidden]
        rw [ih word k]
        rfl

/-- A separately verified closed transfer can replace the replayPrefix evaluator
without changing any observational part of the cut. No work bound for its
implementation is implied by this theorem. -/
theorem closed_cut_exact (memory : Reader A R E) {s : S}
    {code : List (Effect S A R)} {plan : Footprint A} (cert : Covers s code plan)
    (restore : Nat → List R → S) (exact : ∀ k inputs, restore k inputs = replayPrefix code k s inputs)
    (fuel : Nat) :
    let staged := acquire memory plan fuel
    run memory code fuel s = ⟨restore staged.retired staged.inputs,staged⟩ := by
  simpa only [exact] using acquire_then_prefix memory cert fuel

end Sods.ReadWindow

#print axioms Sods.ReadWindow.acquire_then_prefix
#print axioms Sods.ReadWindow.closed_cut_exact

/-! Derive an address trace with symbolic reply arguments, by composing
the very same normalized effects. A footprint has no hidden oracle or
given answer about its correctness. -/
namespace Sods.ReadWindow

variable {S A R : Type}

def prepend (word : R) (rest : Nat → R) : Nat → R
  | 0 => word
  | k+1 => rest k

def declare : List (Effect S A R) → S → (Nat → R) → Footprint A
  | [],_,_ => []
  | .quiet step::rest,s,args => none::declare rest (step s) args
  | .read addr install::rest,s,args =>
    some (addr s)::declare rest (install s (args 0)) (fun k => args (k+1))

theorem declares_the_same {s : S} {code : List (Effect S A R)} {plan : Footprint A}
    (cert : Covers s code plan) (args : Nat → R) : declare code s args = plan := by
  induction cert generalizing args with
  | endScope => rfl
  | quiet _ ih => rw [declare,ih]
  | read same _ ih => rw [declare,same,ih]

/-- Exact criterion on the declared arbitrary-response domain. A real
source may have a narrower relation between reads, for example when two
addresses alias. No serial lower bound follows from a failed certificate. -/
theorem coverage_iff [Inhabited R] (s : S)
    (code : List (Effect S A R)) (plan : Footprint A) :
    Covers s code plan ↔ ∀ args, declare code s args = plan := by
  constructor
  · intro cert args
    exact declares_the_same cert args
  · intro stable
    induction code generalizing s plan with
    | nil =>
      have shape : ([] : Footprint A) = plan := stable (fun _ => default)
      subst plan
      exact .endScope s
    | cons op rest ih =>
      have nonempty := stable (fun _ => default)
      cases op with
      | quiet step =>
        cases plan with
        | nil => simp [declare] at nonempty
        | cons slot after =>
          have tag := (List.cons.inj nonempty).1
          subst slot
          apply Covers.quiet
          apply ih
          intro args
          exact (List.cons.inj (stable args)).2
      | read addr install =>
        cases plan with
        | nil => simp [declare] at nonempty
        | cons slot after =>
          have tag := (List.cons.inj nonempty).1
          subst slot
          refine Covers.read rfl ?_
          intro word
          apply ih
          intro args
          exact (List.cons.inj (stable (prepend word args))).2

def prepare [Inhabited R] (s : S) (code : List (Effect S A R)) : Footprint A :=
  declare code s (fun _ => default)

theorem prepare_iff [Inhabited R] (s : S) (code : List (Effect S A R)) :
    Covers s code (prepare s code) ↔
      ∀ x y, declare code s x = declare code s y := by
  rw [coverage_iff]
  constructor
  · intro fixed x y
    exact (fixed x).trans (fixed y).symm
  · intro independent x
    exact independent x (fun _ => default)

theorem dependency_witness {s : S} {code : List (Effect S A R)}
    (x y : Nat → R) (different : declare code s x ≠ declare code s y) :
    ∀ plan, ¬ Covers s code plan := by
  intro plan cert
  exact different ((declares_the_same cert x).trans (declares_the_same cert y).symm)

end Sods.ReadWindow

#print axioms Sods.ReadWindow.prepare_iff
#print axioms Sods.ReadWindow.dependency_witness

/-! For an affine pulled-back address, the independence test is exactly
zero on all sampled-input coefficients, over the wrapping word ring. -/
namespace Sods.ReadWindow.AffineAddress

variable {w : Nat}

def dot : List (BitVec w) → (Nat → BitVec w) → BitVec w
  | [],_ => 0
  | a::rest,args => a*args 0 + dot rest (fun i => args (i+1))

def basis (i : Nat) (j : Nat) : BitVec w := if j=i then 1 else 0

theorem dot_zero (row : List (BitVec w)) : dot row (fun _ => 0) = 0 := by
  induction row with
  | nil => rfl
  | cons a rest ih =>
    change a*(0 : BitVec w) + dot rest (fun _ => 0) = 0
    have term : a*(0 : BitVec w) = 0 := BitVec.mul_zero
    rw [term,ih]
    rfl

theorem dot_basis (row : List (BitVec w)) (i : Nat) :
    dot row (basis i) = row[i]?.getD 0 := by
  induction row generalizing i with
  | nil => rfl
  | cons a rest ih =>
    cases i with
    | zero =>
      have tail : (fun j => basis (w:=w) 0 (j+1)) = fun _ => 0 := by funext j; simp [basis]
      change a*basis 0 0 + dot rest (fun j => basis 0 (j+1)) = a
      rw [tail,dot_zero]
      have first : a*basis 0 0 = a := BitVec.mul_one a
      rw [first]
      exact BitVec.add_zero a
    | succ i =>
      have tail : (fun j => basis (w:=w) (i+1) (j+1)) = basis i := by
        funext j
        simp [basis]
      have head : basis (w:=w) (i+1) 0 = 0 := by simp [basis]
      simp [dot,tail,head,ih]

def address (base : BitVec w) (row : List (BitVec w)) (args : Nat → BitVec w) : BitVec w :=
  base+dot row args

private theorem cancel_base (base delta : BitVec w) (eq : base+delta=base) : delta=0 := by
  have eq' := congrArg (fun v => v-base) eq
  change (base+delta)-base = base-base at eq'
  rw [BitVec.add_comm,BitVec.add_sub_cancel,BitVec.sub_self] at eq'
  exact eq'

theorem independent_iff_zero (base : BitVec w) (row : List (BitVec w)) :
    (∀ args, address base row args = base) ↔ (∀ a ∈ row, a=0) := by
  constructor
  · intro stable a mem
    obtain ⟨i,hi,same⟩ := List.mem_iff_getElem.mp mem
    have atBasis := stable (basis i)
    rw [address,dot_basis,List.getElem?_eq_getElem hi,same] at atBasis
    exact cancel_base _ _ atBasis
  · intro zero args
    have gone : dot row args = 0 := by
      induction row generalizing args with
      | nil => rfl
      | cons a rest ih =>
        have aZero := zero a List.mem_cons_self
        have tail := ih (fun c h => zero c (List.mem_cons_of_mem _ h)) (fun j => args (j+1))
        simp [dot,aZero,tail]
    simp [address,gone]

/-- One nonzero coefficient gives a concrete difference between the
origin and its unit input. This tests dependence, not impossibility of
all other fast representations. -/
theorem nonzero_witness (base : BitVec w) (row : List (BitVec w)) (i : Nat)
    (nonzero : row[i]?.getD 0 ≠ 0) :
    address base row (basis i) ≠ address base row (fun _ => 0) := by
  intro same
  rw [address,address,dot_basis,dot_zero] at same
  have unit : base+(0 : BitVec w) = base := BitVec.add_zero base
  rw [unit] at same
  exact nonzero (cancel_base _ _ same)

end Sods.ReadWindow.AffineAddress

#print axioms Sods.ReadWindow.AffineAddress.independent_iff_zero
#print axioms Sods.ReadWindow.AffineAddress.nonzero_witness

/-! Sparse representation: a runtime need not iterate over quiet source
effects just to count paid positions. This representation queries only
the necessary read sites and uses the source ordinal of a denial. -/
namespace Sods.ReadWindow.Sparse

variable {A R E : Type}

def bump (slots : List (Nat×A)) : List (Nat×A) :=
  slots.map (fun (position,address) => (position+1,address))

def sites : Footprint A → List (Nat×A)
  | [] => []
  | none::rest => bump (sites rest)
  | some a::rest => (0,a)::bump (sites rest)

def normal (size fuel : Nat) : Receipt A R E :=
  let taken := min size fuel
  ⟨taken,taken,[],[],if size ≤ fuel then .endScope else .budget⟩

def Receipt.pushRead (r : Receipt A R E) (address : A) (word : R) : Receipt A R E :=
  { r with attempted := address::r.attempted, inputs := word::r.inputs }

def gather (memory : Reader A R E) (size fuel : Nat) :
    List (Nat×A) → Receipt A R E
  | [] => normal size fuel
  | (position,address)::rest =>
    if position < fuel then
      match memory address with
      | .error why => ⟨position+1,position,[address],[],.denied why⟩
      | .ok value => Receipt.pushRead (gather memory size fuel rest) address value
    else normal size fuel

private theorem normal_shift (size fuel : Nat) :
    (normal (A:=A) (R:=R) (E:=E) (size+1) (fuel+1)) =
      (normal size fuel).quiet := by
  by_cases all : size ≤ fuel
  · have shifted : size+1 ≤ fuel+1 := by omega
    simp only [normal,if_pos all,if_pos shifted,Nat.min_eq_left all,Nat.min_eq_left shifted,Receipt.quiet]
  · have shifted : ¬size+1 ≤ fuel+1 := by omega
    have before : fuel ≤ size := by omega
    have beforeShifted : fuel+1 ≤ size+1 := by omega
    simp only [normal,if_neg all,if_neg shifted,
      Nat.min_eq_right before,Nat.min_eq_right beforeShifted,Receipt.quiet]

private theorem gather_shift (memory : Reader A R E) (size fuel : Nat)
    (slots : List (Nat×A)) :
    gather memory (size+1) (fuel+1) (bump slots) = (gather memory size fuel slots).quiet := by
  induction slots with
  | nil => exact normal_shift size fuel
  | cons item rest ih =>
    obtain ⟨position,address⟩ := item
    by_cases ready : position<fuel
    · have ready' : position+1<fuel+1 := by omega
      change gather memory (size+1) (fuel+1) ((position+1,address)::bump rest) = _
      simp only [gather,if_pos ready,if_pos ready']
      cases memory address with
      | error => rfl
      | ok word =>
        rw [ih]
        rfl
    · have notReady : ¬position+1<fuel+1 := by omega
      change gather memory (size+1) (fuel+1) ((position+1,address)::bump rest) = _
      simp only [gather,if_neg ready,if_neg notReady]
      exact normal_shift size fuel

private theorem gather_empty_grant (memory : Reader A R E) (size : Nat) (slots : List (Nat×A)) :
    gather memory size 0 slots = normal size 0 := by
  cases slots with
  | nil => rfl
  | cons item rest =>
    obtain ⟨position,address⟩ := item
    simp [gather]

theorem sparse_acquisition_exact (memory : Reader A R E) (plan : Footprint A) (fuel : Nat) :
    gather memory plan.length fuel (sites plan) = acquire memory plan fuel := by
  induction plan generalizing fuel with
  | nil => simp [sites,gather,normal,acquire,Receipt.pure]
  | cons slot rest ih =>
    cases fuel with
    | zero =>
      rw [gather_empty_grant]
      simp [normal,acquire,Receipt.pure]
    | succ fuel =>
      cases slot with
      | none =>
        change gather memory (rest.length+1) (fuel+1) (bump (sites rest)) = _
        rw [gather_shift,ih]
        rfl
      | some address =>
        change gather memory (rest.length+1) (fuel+1) ((0,address)::bump (sites rest)) = _
        simp only [gather,Nat.zero_lt_succ,if_true,acquire]
        cases memory address with
        | error why => rfl
        | ok word =>
          rw [gather_shift,ih]
          rfl

end Sods.ReadWindow.Sparse

#print axioms Sods.ReadWindow.Sparse.sparse_acquisition_exact

namespace Sods.ReadWindow

private def threeWords : List (Effect (Nat×List Nat) Nat Nat) :=
  [ .read (fun s => s.1) (fun s v => (s.1,s.2++[v])),
    .quiet (fun s => (s.1+8,s.2)),
    .read (fun s => s.1) (fun s v => (s.1,s.2++[v])),
    .read (fun s => s.1+8) (fun s v => (s.1,s.2++[v])) ]

private def toyReader : Reader Nat Nat Nat :=
  fun address => if address=72 then .error 572 else .ok (address+1)

private def toyPlan : Footprint Nat := [some 64,none,some 72,some 80]

example : Covers (64,[]) threeWords toyPlan := by
  unfold threeWords toyPlan
  refine Covers.read rfl ?_
  intro a
  apply Covers.quiet
  refine Covers.read rfl ?_
  intro b
  exact Covers.read rfl (fun _ => Covers.endScope _)

example : Sparse.sites toyPlan = [(0,64),(2,72),(3,80)] := by decide

example : Sparse.gather toyReader toyPlan.length 0 (Sparse.sites toyPlan) =
    ⟨0,0,[],[],.budget⟩ := by decide

example : run toyReader threeWords 2 (64,[]) =
    ⟨(72,[65]),⟨2,2,[64],[65],.budget⟩⟩ := by decide

example : run toyReader threeWords 3 (64,[]) =
    ⟨(72,[65]),⟨3,2,[64,72],[65],.denied 572⟩⟩ := by decide

example : run toyReader threeWords 4 (64,[]) =
    ⟨(72,[65]),⟨3,2,[64,72],[65],.denied 572⟩⟩ := by decide

end Sods.ReadWindow
