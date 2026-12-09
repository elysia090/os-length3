import Cache

namespace MachineProof

inductive Phase where | ready | held (id byte : Nat) | stopped deriving DecidableEq, Repr
structure Arch where
  pc : Nat := 0
  acc : Nat := 0
  left : Nat := 0
  issued : Nat := 0
  irq : Bool := false
  phase : Phase := .ready
  deriving DecidableEq, Repr

inductive Event where
  | retire (pc : Nat)
  | element (pc remaining : Nat)
  | offer (id byte : Nat)
  | complete (id byte : Nat)
  | interrupt (restartPC : Nat)
  | fault (pc : Nat)
  | limit
  deriving DecidableEq, Repr

abbrev Result := Arch × List Event
def nextPC (a : Arch) := {a with pc := a.pc+1}
def commit (ticketCap : Nat) (a : Arch) (op : Op) (accessible : Bool) : Result :=
  match op with
  | .add n => ({nextPC a with acc := a.acc+n},[.retire a.pc])
  | .jump pc => ({a with pc},[.retire a.pc])
  | .output n =>
    if a.issued < ticketCap then
      let id := a.issued+1
      let b := n%256
      ({nextPC a with issued:=id, phase:=.held id b},[.retire a.pc,.offer id b])
    else ({a with phase:=.stopped},[.limit])
  | .fault => ({a with phase:=.stopped},[.fault a.pc])
  | .repeat =>
    match a.left with
    | 0 => (nextPC a,[.retire a.pc])
    | n+1 =>
      if accessible then
        if n = 0 then ({nextPC a with left:=0},[.element a.pc 0,.retire a.pc])
        else ({a with left:=n},[.element a.pc n])
      else ({a with phase:=.stopped},[.fault a.pc])

/-- IRQ means a deliverable interrupt at this boundary, not an arbitrary
    timer pulse. No decoder or operation runs during a held outbound offer. -/
def boundary (limit : Nat) (a : Arch) (fetch : Unit → Op) (access : Bool) : Result :=
  match a.phase with
  | .ready => if a.irq then ({a with irq:=false},[.interrupt a.pc]) else commit limit a (fetch ()) access
  | _ => (a,[])

def reply (a : Arch) (id : Nat) : Result :=
  match a.phase with
  | .held expected byte => if id = expected then ({a with phase:=.ready},[.complete id byte]) else (a,[])
  | _ => (a,[])

theorem retire_before_offer (cap : Nat) (a : Arch) (b : Nat) (ready : a.phase = .ready)
    (clear : a.irq = false) (room : a.issued < cap) :
    boundary cap a (fun _ => .output b) true =
    ({nextPC a with issued:=a.issued+1,phase:=.held (a.issued+1) (b%256)},
      [.retire a.pc,.offer (a.issued+1) (b%256)]) := by simp [boundary,ready,clear,commit,room]

theorem held_cannot_retire (cap id byte : Nat) (a : Arch) (held : a.phase = .held id byte)
    (get : Unit → Op) (g : Bool) : boundary cap a get g = (a,[]) := by simp [boundary,held]

theorem stale_reply_is_silent (a : Arch) (i j b : Nat) (held : a.phase = .held i b) (bad : j ≠ i) :
    reply a j = (a,[]) := by simp [reply, held, bad]

theorem interrupt_before_work (a : Arch) (h : a.phase = .ready) (enabled : a.irq = true)
    (cap : Nat) (get : Unit → Op) (g : Bool) :
    boundary cap a get g = ({a with irq:=false},[.interrupt a.pc]) := by simp [boundary,h,enabled]

theorem repeat_next_fault (cap n : Nat) (a : Arch) (h : a.phase=.ready) (noIRQ : a.irq=false)
    (more : a.left=n+1) :
    boundary cap a (fun _ => .repeat) false = ({a with phase:=.stopped},[.fault a.pc]) := by
  simp [boundary,h,noIRQ,commit,more]

theorem repeat_prefix_survives_fault (n cap : Nat) (a : Arch)
    (ready : a.phase=.ready) (clear : a.irq=false) (remaining : a.left=n+2) :
    let first := boundary cap a (fun _ => .repeat) true
    let second := boundary cap first.1 (fun _ => .repeat) false
    first.2 ++ second.2 = [.element a.pc (n+1),.fault a.pc] ∧
      second.1.pc=a.pc ∧ second.1.left=n+1 := by
  simp [boundary,ready,clear,commit,remaining]
theorem receipt_limit_never_recycles (cap : Nat) (a : Arch) (n : Nat) (full : cap ≤ a.issued) :
    commit cap a (.output n) true = ({a with phase:=.stopped},[.limit]) := by
  simp [commit, Nat.not_lt.mpr full]

inductive Command where
  | edit (which : Edit)
  | run (slot : Nat) (access : Bool)
  | signal
  | ack (id : Nat)

structure Reference where
  world : Store
  core : Arch
  history : List Event
structure Fast where
  cache : Cache
  core : Arch
  recent : List Event  -- optimized log is newest first, not the reference accumulator

def updateWorld (m : Store) (e : Edit) : Store :=
  match e with | .write k v => put m k v | .switch n => n | _ => m

theorem change_world (cap : Nat) (p : Programs) (s : Cache) (e : Edit) :
    (change cap p s e).world = updateWorld s.world e := by
  cases e with
  | publish i => simp only [change,updateWorld]; split <;> (repeat' split) <;> rfl
  | write k v =>
    by_cases eq : s.world k = v
    · simp only [change,updateWorld,if_pos eq]
      funext q; by_cases a : q = k <;> simp_all [put]
    · simp [change,updateWorld,eq]
  | switch m => simp only [change,updateWorld]; split <;> rfl
  | _ => rfl

def refLog (s : Reference) (r : Result) : Reference :=
  {s with core:=r.1,history:=s.history++r.2}
def project (s : Fast) : Reference := ⟨s.cache.world,s.core,s.recent.reverse⟩

/-- The fast machine does not call reference commit/reply. It emits records
    individually, newest first. In particular a guest OUT first commits its
    PC, then holds/announces a ticket on the *updated* state. -/
def mark (s : Fast) (a : Arch) (event : Event) : Fast :=
  {s with core:=a, recent:=event::s.recent}

def fastBoundary (cap : Nat) (s : Fast) (get : Unit → Op) (access : Bool) : Fast :=
  let a := s.core
  match a.phase with
  | .ready =>
    if a.irq then mark s {a with irq:=false} (.interrupt a.pc)
    else match get () with
    | .add n => mark s {a with pc:=a.pc+1,acc:=a.acc+n} (.retire a.pc)
    | .jump dest => mark s {a with pc:=dest} (.retire a.pc)
    | .fault => mark s {a with phase:=.stopped} (.fault a.pc)
    | .output n =>
      if a.issued < cap then
        let committed := mark s {a with pc:=a.pc+1} (.retire a.pc)
        let id := a.issued+1
        mark committed {committed.core with phase:=.held id (n%256),issued:=id} (.offer id (n%256))
      else mark s {a with phase:=.stopped} .limit
    | .repeat =>
      match a.left with
      | 0 => mark s {a with pc:=a.pc+1} (.retire a.pc)
      | n+1 =>
        if access then
          let element := mark s {a with left:=n} (.element a.pc n)
          if n=0 then mark element {element.core with pc:=a.pc+1} (.retire a.pc) else element
        else mark s {a with phase:=.stopped} (.fault a.pc)
  | _ => s

def fastReply (s : Fast) (id : Nat) : Fast :=
  match s.core.phase with
  | .held i b => if i = id then mark s {s.core with phase:=.ready} (.complete i b) else s
  | _ => s

private theorem boundary_refines (cap : Nat) (s : Fast) (get : Unit → Op) (access : Bool) :
    project (fastBoundary cap s get access) = refLog (project s) (boundary cap s.core get access) := by
  rcases s with ⟨cache,⟨pc,acc,left,issued,irq,phase⟩,recent⟩
  cases phase <;> cases irq <;> simp [fastBoundary,boundary,project,refLog,mark]
  generalize h : get () = op
  cases op <;> simp [commit,nextPC]
  · by_cases room : issued < cap <;> simp [room]
  · cases left with
    | zero => simp
    | succ n => cases access <;> by_cases last : n=0 <;> simp [last]

private theorem reply_refines (s : Fast) (id : Nat) :
    project (fastReply s id) = refLog (project s) (reply s.core id) := by
  cases h : s.core.phase with
  | held i b => by_cases eq : i = id <;> simp_all [fastReply,reply,mark,project,refLog,eq_comm]
  | _ => simp [fastReply,reply,h,project,refLog]

private theorem boundary_cache (cap : Nat) (s : Fast) (f : Unit → Op) (g : Bool) :
    (fastBoundary cap s f g).cache=s.cache := by
  simp only [fastBoundary]; split <;> (repeat' first | split | dsimp only) <;> rfl

private theorem reply_cache (s : Fast) (i : Nat) : (fastReply s i).cache=s.cache := by
  simp only [fastReply]; split <;> (repeat' split) <;> rfl

/-- The reference neither translates, stores observations in reverse, nor
    consults a cached output. It reads current memory at the actual boundary. -/
def refStep (ticketCap : Nat) (p : Programs) (s : Reference) : Command → Reference
  | .edit e => {s with world:=updateWorld s.world e}
  | .signal => {s with core:={s.core with irq:=true}}
  | .ack id => refLog s (reply s.core id)
  | .run _ grant => refLog s (boundary ticketCap s.core (fun _ => (walk (p s.core.pc) s.world).2) grant)

def fastStep (epochCap ticketCap : Nat) (p : Programs) (s : Fast) : Command → Fast
  | .edit e => {s with cache:=change epochCap p s.cache e}
  | .signal => {s with core:={s.core with irq:=true}}
  | .ack id => fastReply s id
  | .run slot grant => fastBoundary ticketCap s (fun _ => resolve p s.cache s.core.pc slot) grant

theorem step_refines (epochs tickets : Nat) (p : Programs) (s : Fast) (a : Command)
    (ok : Sound p s.cache) :
    project (fastStep epochs tickets p s a) = refStep tickets p (project s) a := by
  cases a with
  | edit e => simp [fastStep,refStep,project,change_world]
  | signal => rfl
  | ack i => exact reply_refines _ _
  | run slot g => simp only [fastStep,refStep,boundary_refines,no_stale p s.cache s.core.pc slot ok] <;> rfl

private theorem preserve (epochs tickets : Nat) (p : Programs) (s : Fast) (a : Command)
    (ok : Sound p s.cache) : Sound p (fastStep epochs tickets p s a).cache := by
  cases a with
  | edit e => exact sound_change epochs p s.cache e ok
  | run slot g => simpa only [fastStep,boundary_cache] using ok
  | ack i => simpa only [fastStep,reply_cache] using ok
  | signal => exact ok

/-- Induction over arbitrary finite command lists, not an elapsed-time test
    or bounded enumeration. The full ordered list and architectural state
    agree after EVERY prefix, including all cache edits and delayed replies. -/
theorem trace_refines (epochs tickets : Nat) (p : Programs) (commands : List Command)
    (s : Fast) (ok : Sound p s.cache) :
    project (commands.foldl (fastStep epochs tickets p) s) =
    commands.foldl (refStep tickets p) (project s) := by
  induction commands generalizing s with
  | nil => rfl
  | cons h t ih =>
    simp only [List.foldl_cons]
    rw [ih _ (preserve epochs tickets p s h ok), step_refines epochs tickets p s h ok]

theorem sound_after (epochs tickets : Nat) (p : Programs) (commands : List Command)
    (s : Fast) (ok : Sound p s.cache) :
    Sound p (commands.foldl (fastStep epochs tickets p) s).cache := by
  induction commands generalizing s with
  | nil => exact ok
  | cons a t ih => exact ih _ (preserve epochs tickets p s a ok)

theorem warm_after (epochs tickets slot pc : Nat) (p : Programs) (world : Store) (a : Arch)
    (commands : List Command) :
    let s := (commands.foldl (fastStep epochs tickets p) ⟨fresh world,a,[]⟩).cache
    resolve p s pc slot = (walk (p pc) s.world).2 := by
  exact no_stale _ _ _ _ (sound_after epochs tickets p commands _ (sound_fresh p world))

end MachineProof
