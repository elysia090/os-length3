import Std

namespace Sods.OwnerRequest

abbrev Word := BitVec 64

structure Guest (G : Type) where
  regs : G
  rip : Word
  rax : Word
  rcx : Word
  r11 : Word
  flags : Word

structure Captured (A : Type) where
  args : A
  successor : Word
  incomingFlags : Word

/-- The pair denotes a routed owner and a monotonically fresh generation.
Treat equality as capability validation; this does not model cryptography
or justify exposing forgeable runtime tokens. -/
structure Ticket where
  owner : Nat
  generation : Nat
  deriving DecidableEq

structure Pending (A : Type) where
  ticket : Ticket
  payload : Captured A

structure Machine (G L A : Type) where
  owner : Nat
  generation : Nat
  guest : Guest G
  localState : L
  pending : Option (Pending A)

inductive Status (A : Type) where
  | budget
  | noService
  | newlyPending (ticket : Ticket) (payload : Captured A)
  | stillPending
  | stale
  | unresolved
  | committed

structure Cut (G L A : Type) where
  state : Machine G L A
  used : Nat
  retired : Nat
  status : Status A

def quiet (state : Machine G L A) (status : Status A) : Cut G L A := ⟨state,0,0,status⟩

/-- Issue uses no reply and does not publish either architectural or
service state. The driver's capture function supplies only accepted
service requests and records all original arguments. -/
def grant (capture : Guest G → Option (A × Word))
    (st : Machine G L A) (fuel : Nat) : Cut G L A :=
  if fuel = 0 then quiet st .budget
  else match st.pending with
  | some _ => quiet st .stillPending
  | none => match capture st.guest with
    | none => quiet st .noService
    | some (args, successor) =>
      let t := Ticket.mk st.owner st.generation
      let payload := Captured.mk args successor st.guest.flags
      ⟨{ st with generation := st.generation+1, pending := some ⟨t,payload⟩ },
        1, 0, .newlyPending t payload⟩

abbrev Service (A L : Type) := Captured A → L → Option (Word × L)

/-- The resolver can compute a proposed local change, but only the
matching pending capability can publish it, atomically with the exact
reply and source continuation. An unresolved proposal publishes nothing. -/
def complete (resolve : Service A L) (st : Machine G L A) (ticket : Ticket) : Cut G L A :=
  match st.pending with
  | none => quiet st .stale
  | some request =>
    if ticket = request.ticket then
      match resolve request.payload st.localState with
      | none => quiet st .unresolved
      | some (reply, localNext) =>
        let guest := { st.guest with
          rip := request.payload.successor, rax := reply,
          rcx := request.payload.successor, r11 := request.payload.incomingFlags }
        ⟨{ st with guest, localState := localNext, pending := none }, 0, 1, .committed⟩
    else quiet st .stale

theorem unpaid (capture : Guest G → Option (A × Word)) (st : Machine G L A) :
    grant capture st 0 = quiet st .budget := rfl

theorem unfunded_or_pending (capture : Guest G → Option (A × Word))
    (st : Machine G L A) (fuel : Nat)
    (request : Pending A) (h : st.pending = some request) :
    grant capture st fuel = if fuel = 0 then quiet st .budget else quiet st .stillPending := by
  simp [grant,h]

theorem issue_exact (capture : Guest G → Option (A × Word))
    (st : Machine G L A) (fuel : Nat) (paid : fuel > 0) (free : st.pending = none)
    (args : A) (after : Word) (accepted : capture st.guest = some (args,after)) :
    grant capture st fuel =
      let t := Ticket.mk st.owner st.generation
      let payload := Captured.mk args after st.guest.flags
      ⟨{ st with generation := st.generation+1, pending := some ⟨t,payload⟩ },
        1, 0, .newlyPending t payload⟩ := by
  simp [grant,Nat.ne_of_gt paid,free,accepted]

theorem wrong_ticket (resolve : Service A L) (st : Machine G L A)
    (request : Pending A) (ticket : Ticket) (held : st.pending = some request)
    (wrong : ticket ≠ request.ticket) :
    complete resolve st ticket = quiet st .stale := by simp [complete,held,wrong]

theorem foreign_owner (resolve : Service A L) (st : Machine G L A)
    (request : Pending A) (ticket : Ticket) (held : st.pending = some request)
    (foreign : ticket.owner ≠ request.ticket.owner) :
    complete resolve st ticket = quiet st .stale :=
  wrong_ticket resolve st request ticket held (fun eq => foreign (congrArg Ticket.owner eq))

theorem unresolved (resolve : Service A L) (st : Machine G L A) (request : Pending A)
    (held : st.pending = some request) (none : resolve request.payload st.localState = Option.none) :
    complete resolve st request.ticket = quiet st .unresolved := by simp [complete,held,none]

theorem entitlement (resolve : Service A L) (st : Machine G L A) (ticket : Ticket) :
    (complete resolve st ticket).retired = 1 ↔
      ∃ request, st.pending = some request ∧ ticket = request.ticket ∧
        ∃ reply localNext, resolve request.payload st.localState = some (reply, localNext) := by
  cases h : st.pending with
  | none => simp [complete,h,quiet]
  | some request =>
    by_cases eq : ticket = request.ticket
    · cases r : resolve request.payload st.localState with
      | none => simp [complete,h,eq,r,quiet]
      | some value => obtain ⟨reply,localNext⟩ := value; simp [complete,h,eq,r]
    · simp [complete,h,eq,quiet]

theorem commit_exact_once (resolve : Service A L) (st : Machine G L A)
    (request : Pending A) (held : st.pending = some request)
    (reply : Word) (localNext : L) (response : resolve request.payload st.localState = some (reply,localNext)) :
    let guest := { st.guest with
      rip := request.payload.successor, rax := reply,
      rcx := request.payload.successor, r11 := request.payload.incomingFlags }
    let settled := { st with guest, localState := localNext, pending := none }
    complete resolve st request.ticket = ⟨settled,0,1,.committed⟩ ∧
      complete resolve settled request.ticket = quiet settled .stale := by
  simp [complete,held,response]

/-- Advance of the generation on issue ensures an obsolete local
capability cannot be reused even after a different request was issued. -/
theorem old_generation (resolve : Service A L) (st : Machine G L A)
    (request : Pending A) (ticket : Ticket) (held : st.pending = some request)
    (old : ticket.generation < request.ticket.generation) :
    complete resolve st ticket = quiet st .stale :=
  wrong_ticket resolve st request ticket held fun eq =>
    (Nat.ne_of_lt old) (congrArg Ticket.generation eq)

#print axioms Sods.OwnerRequest.issue_exact
#print axioms Sods.OwnerRequest.unfunded_or_pending
#print axioms Sods.OwnerRequest.foreign_owner
#print axioms Sods.OwnerRequest.entitlement
#print axioms Sods.OwnerRequest.commit_exact_once
#print axioms Sods.OwnerRequest.old_generation

end Sods.OwnerRequest
