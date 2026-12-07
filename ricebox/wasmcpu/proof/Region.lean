import Schedule
import Std.Tactic.BVDecide

/- The supported Wasm body, before and after removing its operand stack.
   Linear memory is byte-addressed; unaligned accesses are legal in the
   instruction model. The one-word physical bank requires alignment. -/
namespace WasmRegion

abbrev Word := BitVec 32
abbrev Byte := BitVec 8
abbrev Bytes := Nat → Byte

def assemble (b0 b1 b2 b3 : Byte) : Word :=
  ((b3.append b2).append b1).append b0

def readLE (m : Bytes) (a : Nat) : Word :=
  assemble (m a) (m (a+1)) (m (a+2)) (m (a+3))

def writeLE (m : Bytes) (a : Nat) (x : Word) (p : Nat) : Byte :=
  if p = a then x.extractLsb' 0 8 else if p = a+1 then x.extractLsb' 8 8
  else if p = a+2 then x.extractLsb' 16 8 else if p = a+3 then x.extractLsb' 24 8
  else m p

theorem assemble_lanes (x : Word) :
    assemble (x.extractLsb' 0 8) (x.extractLsb' 8 8)
      (x.extractLsb' 16 8) (x.extractLsb' 24 8) = x := by
  unfold assemble
  bv_decide

theorem read_written (m : Bytes) (a : Nat) (x : Word) :
    readLE (writeLE m a x) a = x := by
  simpa [readLE, writeLE] using assemble_lanes x

theorem outside_write (m : Bytes) (a p : Nat) (x : Word)
    (h : p < a ∨ a+4 ≤ p) : writeLE m a x p = m p := by
  unfold writeLE
  split <;> try omega
  split <;> try omega
  split <;> try omega
  split <;> first | omega | rfl

/-- At an aligned store there is exactly one changed physical word. -/
theorem as_words_write (m : Bytes) (d : Nat) (x : Word) :
    (fun j => readLE (writeLE m (4*d) x) (4*j)) =
      fun j => if j=d then x else readLE m (4*j) := by
  funext j
  by_cases h : j=d
  · subst j; simp [read_written]
  · simp only [if_neg h]
    have unchanged (k : Nat) (hk : k < 4) :
        writeLE m (4*d) x (4*j+k) = m (4*j+k) :=
      outside_write m (4*d) (4*j+k) x (by omega)
    simp only [readLE, unchanged 1 (by decide), unchanged 2 (by decide),
      unchanged 3 (by decide)]
    rw [show writeLE m (4*d) x (4*j) = m (4*j) by simpa using unchanged 0 (by decide)]

inductive Bin where | add | sub | and | or | xor

def Bin.eval (op : Bin) (lhs rhs : Word) : Word :=
  match op with
  | .add => lhs + rhs
  | .sub => lhs - rhs
  | .and => lhs &&& rhs
  | .or => lhs ||| rhs
  | .xor => lhs ^^^ rhs

inductive Instr where
  | src | dst | const (value : Word) | bin (op : Bin) | load | store | finish

structure State where
  stack : List Word
  mem : Bytes

def one (src dst : Word) (s : State) : Instr → Option State
  | .src => some { s with stack := src::s.stack }
  | .dst => some { s with stack := dst::s.stack }
  | .const value => some { s with stack := value::s.stack }
  | .bin op => match s.stack with
    | rhs::lhs::tail => some { s with stack := op.eval lhs rhs::tail }
    | _ => none
  | .load => match s.stack with
    | a::tail => if a.toNat+4 ≤ 65536 then
        some { s with stack := readLE s.mem a.toNat::tail } else none
    | _ => none
  | .store => match s.stack with
    | value::a::tail => if a.toNat+4 ≤ 65536 then
        some ⟨tail, writeLE s.mem a.toNat value⟩ else none
    | _ => none
  | .finish => match s.stack with | [] => some s | _ => none

def run (src dst : Word) : List Instr → State → Option State
  | [], s => some s
  | op::ops, s => (one src dst s op).bind (run src dst ops)

abbrev Slot := Bin × Word

def stackCode : List Slot → List Instr
  | [] => []
  | (op, k)::rest => .const k :: .bin op :: stackCode rest

def transform : List Slot → Word → Word
  | [], x => x
  | (op, k)::rest, x => transform rest (op.eval x k)

theorem eliminate_stack (src dst : Word) (slots : List Slot)
    (continuation : List Instr) (x : Word) (tail : List Word) (m : Bytes) :
    run src dst (stackCode slots ++ continuation) ⟨x::tail,m⟩ =
      run src dst continuation ⟨transform slots x::tail,m⟩ := by
  induction slots generalizing x with
  | nil => rfl
  | cons slot slots ih =>
    rcases slot with ⟨op,k⟩
    simpa [stackCode, run, one, transform] using ih (op.eval x k)

def body (slots : List Slot) : List Instr :=
  .dst :: .src :: .load :: (stackCode slots ++ [.store,.finish])

/-- The exact returned state of one admitted Wasm invocation. No stack RAM
    or artificial dependency between instructions is present in this form. -/
theorem step_refines (src dst : Word) (slots : List Slot) (m : Bytes)
    (srcFits : src.toNat+4 ≤ 65536) (dstFits : dst.toNat+4 ≤ 65536) :
    run src dst (body slots) ⟨[],m⟩ =
      some ⟨[], writeLE m dst.toNat (transform slots (readLE m src.toNat))⟩ := by
  have sb : src.toNat ≤ 65532 := by omega
  have db : dst.toNat ≤ 65532 := by omega
  simp [body, run, one, sb, db, eliminate_stack]


abbrev Addr := Fin 16384

def byteAddress (a : Addr) : Word := BitVec.ofNat 32 (4*a.val)

theorem byteAddress_exact (a : Addr) : (byteAddress a).toNat = 4*a.val := by
  have bound := a.isLt
  simp [byteAddress, Nat.mod_eq_of_lt (show 4*a.val < 2^32 by omega)]

theorem word_fits (a : Addr) : (byteAddress a).toNat+4 ≤ 65536 := by
  rw [byteAddress_exact]
  have := a.isLt
  omega

def wordView (m : Bytes) (i : Addr) := readLE m (4*i.val)

def job (n readDelay aluDelay : Nat) (src dst : Nat → Addr) (slots : List Slot) :
    W1Schedule.Map.Job Addr :=
  ⟨n, readDelay, aluDelay, src, dst, transform slots⟩

def wasmBatch (src dst : Nat → Addr) (slots : List Slot) (m : Bytes) : Nat → Option Bytes
  | 0 => some m
  | i+1 => do
    let prev ← wasmBatch src dst slots m i
    let out ← run (byteAddress (src i)) (byteAddress (dst i)) (body slots) ⟨[],prev⟩
    return out.mem

theorem byte_word_view (m : Bytes) (d : Addr) (x : Word) :
    wordView (writeLE m (byteAddress d).toNat x) =
      W1Schedule.Map.assign (wordView m) d x := by
  funext j
  rw [byteAddress_exact]
  have h := congrFun (as_words_write m d.val x) j.val
  simp only [wordView, W1Schedule.Map.assign]
  simpa only [Fin.val_inj] using h

theorem serial_bytes (n lr la : Nat) (src dst : Nat → Addr) (slots : List Slot)
    (m : Bytes) (i : Nat) : ∃ bytes,
    wasmBatch src dst slots m i = some bytes ∧
    wordView bytes = W1Schedule.Map.serial (job n lr la src dst slots) (wordView m) i := by
  induction i with
  | zero => exact ⟨m,rfl,rfl⟩
  | succ i ih =>
    obtain ⟨prev, got, view⟩ := ih
    let x := transform slots (readLE prev (byteAddress (src i)).toNat)
    refine ⟨writeLE prev (byteAddress (dst i)).toNat x, ?_, ?_⟩
    · simp [wasmBatch, got, step_refines _ _ _ _ (word_fits _) (word_fits _), x]
    · rw [byte_word_view, W1Schedule.Map.serial, ← view]
      simp [job, x, byteAddress_exact, wordView]

/-- Composed refinement: after draining the fixed-phase 1R1W schedule, every
    physical word equals the four little-endian bytes left by the sequence of
    actual source instructions, for arbitrary initial bytes and legal aliasing. -/
theorem scheduled_wasm (n lr la : Nat) (src dst : Nat → Addr) (slots : List Slot)
    (initial : Bytes) (junk : Nat → Word)
    (safe : W1Schedule.Map.Timely (job n lr la src dst slots))
    (positive : 0 < lr + la) :
    ∃ bytes, wasmBatch src dst slots initial n = some bytes ∧
      ∀ t, n + (lr + la) ≤ t →
        (W1Schedule.Map.atTick (job n lr la src dst slots) (wordView initial) junk t).memory =
          wordView bytes := by
  obtain ⟨bytes, returned, equivalent⟩ := serial_bytes n lr la src dst slots initial n
  refine ⟨bytes, returned, ?_⟩
  intro t drained
  rw [equivalent]
  exact (W1Schedule.Map.map_correct _ safe positive _ junk).2 t drained

end WasmRegion
