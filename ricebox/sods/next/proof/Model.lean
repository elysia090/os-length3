import Std.Tactic

/-! The machine contract is an exact answer at a funded cut, not an API
for emulating the next guest instruction. The trace definition is used
only to specify the answer. This executable Lean instance uses one
native-width word and named external requests; it is not an x86 subset. -/
namespace Sods.Model
abbrev Word := BitVec 64

inductive Expr where
  | input
  | imm (value : Word)
  | add (a b : Expr)
  | xor (a b : Expr)
  | mul (a b : Expr)
  deriving DecidableEq, Repr

def Expr.eval : Expr → Word → Word
  | .input, x => x
  | .imm v, _ => v
  | .add a b, x => a.eval x + b.eval x
  | .xor a b, x => a.eval x ^^^ b.eval x
  | .mul a b, x => a.eval x * b.eval x

/-- `later` reads the result of `earlier`; no code-fetch operation is a
constructor of this language. -/
def Expr.compose : Expr → Expr → Expr
  | .input, earlier => earlier
  | .imm v, _ => .imm v
  | .add a b, x => .add (a.compose x) (b.compose x)
  | .xor a b, x => .xor (a.compose x) (b.compose x)
  | .mul a b, x => .mul (a.compose x) (b.compose x)

theorem Expr.compose_exact (later earlier : Expr) (x : Word) :
    (later.compose earlier).eval x = later.eval (earlier.eval x) := by
  induction later <;> simp_all [Expr.compose,Expr.eval]

/-- Count each expression node once per occurrence, including input,
constants and arithmetic. No hash or memoization cost is assumed free. -/
def Expr.cost : Expr → Nat
  | .input | .imm _ => 1
  | .add a b | .xor a b | .mul a b => a.cost + b.cost + 1

def Expr.evalMeasured : Expr → Word → Word × Nat
  | .input, x => (x,1)
  | .imm v, _ => (v,1)
  | .add a b, x =>
    let l := a.evalMeasured x
    let r := b.evalMeasured x
    (l.1+r.1,l.2+r.2+1)
  | .xor a b, x =>
    let l := a.evalMeasured x
    let r := b.evalMeasured x
    (l.1 ^^^ r.1,l.2+r.2+1)
  | .mul a b, x =>
    let l := a.evalMeasured x
    let r := b.evalMeasured x
    (l.1*r.1,l.2+r.2+1)

theorem Expr.measured_exact (e : Expr) (x : Word) :
    e.evalMeasured x = (e.eval x,e.cost) := by
  induction e <;> simp_all [Expr.evalMeasured,Expr.eval,Expr.cost]

inductive Op where
  | write (value : Expr)
  | request (service : Nat) (arg : Expr)
  | fault (why : Nat)
  deriving DecidableEq, Repr

structure Authority where
  owner : Nat
  generation : Nat
  deriving DecidableEq, Repr

structure Image where
  authority : Authority
  code : List Op
  deriving DecidableEq, Repr

inductive Stop where
  | budget
  | exit
  | request (service : Nat) (arg : Word) (resume : Nat)
  | fault (why : Nat)
  deriving DecidableEq, Repr

structure Result where
  word : Word
  pc : Nat
  used : Nat
  retired : Nat
  stop : Stop
  deriving DecidableEq, Repr

def Result.chargeWrite (r : Result) : Result :=
  {r with used := r.used+1, retired := r.retired+1}

/-- Reference denotation. There is no new attempt with fuel zero. End of an
authorized slice is an already visible exit and wins the zero-fuel tie.
A request publishes its exact argument but retires only via a reply. -/
def run : List Op → Nat → Nat → Word → Result
  | [], _, pc, x => ⟨x,pc,0,0,.exit⟩
  | _::_, 0, pc, x => ⟨x,pc,0,0,.budget⟩
  | .write e :: rest, fuel+1, pc, x => (run rest fuel (pc+1) (e.eval x)).chargeWrite
  | .request service arg :: _, _+1, pc, x => ⟨x,pc,1,0,.request service (arg.eval x) (pc+1)⟩
  | .fault why :: _, _+1, pc, x => ⟨x,pc,1,0,.fault why⟩

theorem pc_tracks_retirement (code : List Op) (fuel pc : Nat) (x : Word) :
    (run code fuel pc x).pc = pc + (run code fuel pc x).retired := by
  induction fuel generalizing code pc x with
  | zero => cases code <;> simp [run]
  | succ n ih =>
    cases code with
    | nil => simp [run]
    | cons op rest =>
      cases op with
      | write e => simpa [run,Result.chargeWrite,Nat.add_assoc,Nat.add_comm] using ih rest (pc+1) (e.eval x)
      | request service arg => simp [run]
      | fault why => simp [run]

def Result.extend (source : List Op) (more : Nat) (a : Result) : Result :=
  match a.stop with
  | .budget =>
    let b := run (source.drop a.retired) more a.pc a.word
    {b with used := a.used+b.used, retired := a.retired+b.retired}
  | _ => a

private theorem charge_extend (op : Op) (rest : List Op) (fuel : Nat) (r : Result) :
    r.chargeWrite.extend (op::rest) fuel = (r.extend rest fuel).chargeWrite := by
  cases h : r.stop <;> simp [Result.extend,Result.chargeWrite,h,List.drop_succ_cons,Nat.add_assoc,Nat.add_comm,Nat.add_left_comm]

/-- Split a budget at any cut and recover exactly the same answer. A
requested effect or a fault is not crossed by composing more fuel. -/
theorem split (code : List Op) (first rest pc : Nat) (x : Word) :
    run code (first+rest) pc x = (run code first pc x).extend code rest := by
  induction first generalizing code pc x with
  | zero =>
    cases code <;> simp [run,Result.extend]
  | succ first ih =>
    rw [Nat.succ_add]
    cases code with
    | nil => simp [run,Result.extend]
    | cons op tail =>
      cases op with
      | write e =>
        simp only [run]
        rw [ih,charge_extend]
      | request service arg => simp [run,Result.extend]
      | fault why => simp [run,Result.extend]

def runImage (image : Image) (fuel pc : Nat) (x : Word) : Result :=
  run (image.code.drop pc) fuel pc x

/-- The authorized continuation is the absolute PC of the exact cut.
It is not chosen afresh by the producer of the second answer. -/
def Result.join (left right : Result) : Result :=
  {right with used := left.used + right.used, retired := left.retired + right.retired}

theorem image_split (image : Image) (first more pc : Nat) (x : Word) :
    let cut := runImage image first pc x
    runImage image (first + more) pc x =
      match cut.stop with
      | .budget => cut.join (runImage image more cut.pc cut.word)
      | _ => cut := by
  dsimp only
  unfold runImage
  rw [split]
  let r := run (image.code.drop pc) first pc x
  have address : r.pc = pc + r.retired := pc_tracks_retirement _ _ _ _
  change r.extend (image.code.drop pc) more =
    match r.stop with
    | .budget => r.join (run (image.code.drop r.pc) more r.pc r.word)
    | _ => r
  cases status : r.stop <;>
    simp [Result.extend,Result.join,status,List.drop_drop,address]

theorem budget_tied_with_end (pc : Nat) (x : Word) :
    run [] 0 pc x = ⟨x,pc,0,0,.exit⟩ := rfl

theorem request_needs_a_funded_attempt (service : Nat) (arg : Expr) (code : List Op)
    (pc : Nat) (x : Word) :
    run (.request service arg :: code) 0 pc x = ⟨x,pc,0,0,.budget⟩ ∧
    run (.request service arg :: code) 1 pc x =
      ⟨x,pc,1,0,.request service (arg.eval x) (pc+1)⟩ := ⟨rfl,rfl⟩

structure Ticket where
  authority : Authority
  nonce : Nat
  deriving DecidableEq, Repr

structure Pending where
  ticket : Ticket
  resume : Nat
  deriving DecidableEq, Repr

structure Resident where
  authority : Authority
  pc : Nat
  word : Word
  retired : Nat
  pending : Option Pending
  deriving DecidableEq, Repr

/-- This abstracts the live owner's one-way state change. Owner identity
and nonce minting occur outside this pure transition. -/
def acceptReply (state : Resident) (ticket : Ticket) (value : Word) : Option Resident :=
  match state.pending with
  | none => none
  | some owed =>
    if owed.ticket = ticket ∧ ticket.authority = state.authority then
      some {state with pc := owed.resume, word := value, retired := state.retired+1, pending := none}
    else none

theorem wrong_owner_reply (state : Resident) (ticket : Ticket) (v : Word)
    (outside : ticket.authority ≠ state.authority) : acceptReply state ticket v = none := by
  cases h : state.pending <;> simp [acceptReply,h,outside]

theorem accepted_reply_once (state after : Resident) (ticket : Ticket) (value again : Word)
    (matched : acceptReply state ticket value = some after) :
    after.pending = none ∧ after.retired=state.retired+1 ∧ acceptReply after ticket again = none := by
  cases h : state.pending with
  | none => simp [acceptReply,h] at matched
  | some pending =>
    simp only [acceptReply,h] at matched
    split at matched
    · cases matched
      exact ⟨rfl,rfl,rfl⟩
    · simp at matched

end Sods.Model

#print axioms Sods.Model.Expr.compose_exact
#print axioms Sods.Model.Expr.measured_exact
#print axioms Sods.Model.pc_tracks_retirement
#print axioms Sods.Model.split
#print axioms Sods.Model.image_split
#print axioms Sods.Model.request_needs_a_funded_attempt
#print axioms Sods.Model.wrong_owner_reply
#print axioms Sods.Model.accepted_reply_once
