import Std

namespace Sods.OwnerProcess

/-- The owner and its successive grants are distinct capabilities, as in
OwnerRequest. No guest address here is a host pointer. -/
structure Ticket where
  owner : Nat
  generation : Nat
  deriving DecidableEq

inductive Stream where
  | stdout | stderr
  deriving DecidableEq

inductive Call where
  | write (stream : Stream) (address count : Nat)
  | exit (word : Nat)
  | outside

structure Held where
  ticket : Ticket
  call : Call
  successor : Nat
  savedFlags : Nat

inductive Life where
  | running
  | waiting (request : Held)
  | exited (status : Nat)

structure Guest where
  pc : Nat
  rax : Nat
  rcx : Nat
  r11 : Nat
  flags : Nat

structure Task where
  owner : Nat
  generation : Nat
  life : Life
  guest : Guest
  capacity : Nat
  clearTid : Nat
  used : Nat
  retired : Nat

inductive Observation where
  | budget | awaiting | offered | refused
  | output (stream : Stream) (bytes : List UInt8)
  | exited (status : Nat)
  deriving DecidableEq

structure Cut where
  task : Task
  event : Observation

abbrev Read := Nat → Option UInt8

/-- A readable byte is supplied by this owner. No prefix is published if a
later byte lacks authority. Reading is preparation, never a guest change. -/
def snapshot (read : Read) (start : Nat) : Nat → Option (List UInt8)
  | 0 => some []
  | n+1 => do
    let byte ← read start
    let more ← snapshot read (start+1) n
    pure (byte :: more)

def issue (task : Task) (fuel : Nat) (call : Call) (next : Nat) : Cut :=
  match task.life with
  | .exited status => ⟨task,.exited status⟩
  | .waiting _ => ⟨task,.awaiting⟩
  | .running =>
    if fuel = 0 then ⟨task,.budget⟩
    else
      let held := Held.mk ⟨task.owner,task.generation⟩ call next task.guest.flags
      ⟨{task with generation := task.generation+1, life := .waiting held, used := task.used+1},.offered⟩

def complete (read : Read) (task : Task) (ticket : Ticket) : Cut :=
  match task.life with
  | .running => ⟨task,.refused⟩
  | .exited status => ⟨task,.exited status⟩
  | .waiting req =>
    if ticket = req.ticket then
      match req.call with
      | .write stream address count =>
        if count > 0 ∧ count ≤ task.capacity then
          match snapshot read address count with
          | none => ⟨task,.refused⟩
          | some bytes =>
            let guest := {task.guest with
              pc := req.successor, rcx := req.successor, rax := count, r11 := req.savedFlags }
            let next := {task with
              life := .running, guest := guest, capacity := task.capacity-count
              retired := task.retired+1 }
            ⟨next,.output stream bytes⟩
        else ⟨task,.refused⟩
      | .exit word =>
        if task.clearTid = 0 then
          let status := word % 256
          ⟨{task with life := .exited status, retired := task.retired+1},.exited status⟩
        else ⟨task,.refused⟩
      | .outside => ⟨task,.refused⟩
    else ⟨task,.refused⟩

theorem denied_byte (read : Read) (base n : Nat) (offset : Nat) (inside : offset < n)
    (denied : read (base+offset) = none) :
    snapshot read base n = none := by
  induction n generalizing base offset with
  | zero => omega
  | succ n ih =>
    cases offset with
    | zero =>
      have missing : read base = none := by simpa only [Nat.add_zero] using denied
      simp [snapshot,missing]
    | succ i =>
      have missing : read ((base+1)+i) = none := by
        rw [show base+1+i=base+(i+1) by omega]
        exact denied
      have tail := ih (base+1) i (by omega) missing
      cases first : read base with
      | none => simp [snapshot,first]
      | some _ => simp [snapshot,first,tail]

theorem snapshot_length (read : Read) (base n : Nat) (bytes : List UInt8)
    (h : snapshot read base n = some bytes) : bytes.length = n := by
  induction n generalizing base bytes with
  | zero => simp [snapshot] at h; simp [← h]
  | succ n ih =>
    cases hb : read base with
    | none => simp [snapshot,hb] at h
    | some byte =>
      cases hs : snapshot read (base+1) n with
      | none => simp [snapshot,hb,hs] at h
      | some more =>
        simp [snapshot,hb,hs] at h
        simp [← h,ih (base+1) more hs]

theorem unpaid (task : Task) (running : task.life = .running) (call : Call) (next : Nat) :
    issue task 0 call next = ⟨task,.budget⟩ := by simp [issue,running]

theorem paid (task : Task) (running : task.life = .running) (fuel : Nat)
    (funded : fuel > 0) (call : Call) (next : Nat) :
    let ready := {task with
      generation := task.generation+1, used := task.used+1
      life := .waiting ⟨⟨task.owner,task.generation⟩,call,next,task.guest.flags⟩ }
    issue task fuel call next = ⟨ready,.offered⟩ := by
  simp [issue,running,Nat.ne_of_gt funded]

theorem wrong_ticket (read : Read) (task : Task) (req : Held) (held : task.life = .waiting req)
    (ticket : Ticket) (wrong : ticket ≠ req.ticket) :
    complete read task ticket = ⟨task,.refused⟩ := by simp [complete,held,wrong]

theorem output_iff (read : Read) (task : Task) (request : Held) (held : task.life = .waiting request)
    (ticket : Ticket) (stream : Stream) (address count : Nat)
    (call : request.call = .write stream address count) (bytes : List UInt8) :
    (complete read task ticket).event = .output stream bytes ↔
      ticket = request.ticket ∧ count > 0 ∧ count ≤ task.capacity ∧
      snapshot read address count = some bytes := by
  by_cases ht : ticket = request.ticket
  · by_cases hc : count > 0 ∧ count ≤ task.capacity
    · cases hs : snapshot read address count <;> simp [complete,held,call,ht,hc,hs]
    · simp [complete,held,call,ht,hc]
      intro positive fits _
      exact hc ⟨positive,fits⟩
  · simp [complete,held,ht]

theorem write_exactly_once (read : Read) (task : Task) (request : Held)
    (held : task.life = .waiting request) (stream : Stream) (address count : Nat)
    (call : request.call = .write stream address count)
    (within : count > 0 ∧ count ≤ task.capacity) (bytes : List UInt8)
    (all : snapshot read address count = some bytes) :
    let guest := {task.guest with
      pc := request.successor, rcx := request.successor, rax := count, r11 := request.savedFlags }
    let next := {task with
      life := .running, capacity := task.capacity-count
      retired := task.retired+1, guest := guest }
    complete read task request.ticket = ⟨next,.output stream bytes⟩ ∧
      complete read next request.ticket = ⟨next,.refused⟩ := by
  simp [complete,held,call,within,all]

theorem partial_span_no_publication (read : Read) (task : Task) (request : Held)
    (held : task.life = .waiting request) (stream : Stream) (address count offset : Nat)
    (call : request.call = .write stream address count) (inside : offset < count)
    (denied : read (address+offset) = none) :
    complete read task request.ticket = ⟨task,.refused⟩ := by
  have absent := denied_byte read address count offset inside denied
  simp [complete,held,call,absent]

theorem terminal_is_not_return (read : Read) (task : Task) (request : Held)
    (held : task.life = .waiting request) (word : Nat) (call : request.call = .exit word)
    (clean : task.clearTid = 0) (fuel : Nat) (later : Call) (pc : Nat) :
    let status := word % 256
    let finished := {task with life := .exited status, retired := task.retired+1}
    complete read task request.ticket = ⟨finished,.exited status⟩ ∧
      issue finished fuel later pc = ⟨finished,.exited status⟩ ∧
      complete read finished request.ticket = ⟨finished,.exited status⟩ := by
  simp [complete,held,call,clean,issue]

theorem registered_exit_not_silenced (read : Read) (task : Task) (request : Held)
    (held : task.life = .waiting request) (word : Nat) (call : request.call = .exit word)
    (registered : task.clearTid ≠ 0) :
    complete read task request.ticket = ⟨task,.refused⟩ := by
  simp [complete,held,call,registered]

#print axioms denied_byte
#print axioms snapshot_length
#print axioms unpaid
#print axioms paid
#print axioms wrong_ticket
#print axioms output_iff
#print axioms write_exactly_once
#print axioms partial_span_no_publication
#print axioms terminal_is_not_return
#print axioms registered_exit_not_silenced

end Sods.OwnerProcess
