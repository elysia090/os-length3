import Std

/-!
# Certificates for an aligned, fixed-latency 1R1W memory machine

`Fixed` characterizes a given periodic phase assignment on supplied effect
edges. `Map` proves a concrete overlapping schedule against sequential memory
semantics. Neither result assumes a stack shift per Wasm instruction or asserts
that all programs have II=1.
-/
namespace W1Schedule
namespace Fixed

structure Edge (Node : Type) where
  src : Node
  dst : Node
  distance : Nat -- from iteration i to i + distance
  latency : Nat  -- value / ordering constraint visible this many ticks later

def time (ii : Nat) (phase : Node → Nat) (i : Nat) (u : Node) : Nat :=
  i * ii + phase u

def Respects (ii : Nat) (phase : Node → Nat) (edges : List (Edge Node)) : Prop :=
  ∀ e ∈ edges, ∀ i, time ii phase i e.src + e.latency ≤
    time ii phase (i + e.distance) e.dst

def EdgeCertificate (ii : Nat) (phase : Node → Nat) (edges : List (Edge Node)) : Prop :=
  ∀ e ∈ edges, phase e.src + e.latency ≤ e.distance * ii + phase e.dst

/-- One finite inequality per edge is necessary and sufficient for this
    phase assignment to meet that edge in every iteration. -/
theorem edges_iff (ii : Nat) (phase : Node → Nat) (edges : List (Edge Node)) :
    Respects ii phase edges ↔ EdgeCertificate ii phase edges := by
  constructor
  · intro valid e member
    simpa [time] using valid e member 0
  · intro cert e member i
    have h := cert e member
    simp only [time, Nat.add_mul]
    omega

inductive Port where | read | write deriving DecidableEq

/-- Each port node denotes one unmerged request per iteration; none denotes
    a non-memory node. At most one issuer of each kind per tick. -/
def NoPortCollision (ii : Nat) (phase : Node → Nat) (port : Node → Option Port) : Prop :=
  ∀ u v i j p, port u = some p → port v = some p →
    time ii phase i u = time ii phase j v → u = v ∧ i = j

def PortCertificate (ii : Nat) (phase : Node → Nat) (port : Node → Option Port) : Prop :=
  ∀ u v p, port u = some p → port v = some p →
    phase u % ii = phase v % ii → u = v

/-- Same-port nodes use different phase residues. This catches conflicts
    between different iterations, not just within one iteration. -/
theorem ports_iff {ii : Nat} (positive : 0 < ii) (phase : Node → Nat)
    (port : Node → Option Port) :
    NoPortCollision ii phase port ↔ PortCertificate ii phase port := by
  constructor
  · intro valid u v p hu hv residue
    have a := Nat.mod_add_div (phase u) ii
    have b := Nat.mod_add_div (phase v) ii
    apply (valid u v (phase v / ii) (phase u / ii) p hu hv ?_).1
    simp only [time]
    rw [Nat.mul_comm (phase v / ii), Nat.mul_comm (phase u / ii)]
    omega
  · intro cert u v i j p hu hv hit
    have residue := congrArg (· % ii) hit
    simp [time, Nat.add_mod] at residue
    have uv := cert u v p hu hv residue
    subst v
    have eqMul : i * ii = j * ii := by simpa [time] using hit
    exact ⟨rfl, Nat.eq_of_mul_eq_mul_right positive eqMul⟩

/-- At II=1 there is one residue per port: one static read and one static
    write can coexist, but distinct static reads (or writes) cannot. -/
theorem ports_at_one (phase : Node → Nat) (port : Node → Option Port) :
    NoPortCollision 1 phase port ↔
      ∀ u v p, port u = some p → port v = some p → u = v := by
  rw [ports_iff (by decide : 0 < 1)]
  simp [PortCertificate, Nat.mod_one]

/-- Next iteration's address consumes the previous load. The same edge
    permits II=1 at Lr=1, but rules it out at Lr>1. -/
theorem pointer_chase (ii readLatency : Nat) (phase : Unit → Nat) :
    Respects ii phase [⟨(), (), 1, readLatency⟩] ↔ readLatency ≤ ii := by
  rw [edges_iff]
  simp [EdgeCertificate]
  omega

/-- Even with responses restricted to legal aligned byte pointers 4 and 8
    in one page, a guessed next address cannot replace the value edge. -/
theorem no_response_free_prediction (guess : BitVec 32) :
    ¬ ∀ m : Fin 16384 → BitVec 32, (m 0 = 4 ∨ m 0 = 8) → guess = m 0 := by
  intro h
  have h4 := h (fun _ => 4) (Or.inl rfl)
  have h8 := h (fun _ => 8) (Or.inr rfl)
  exact (by decide : (4 : BitVec 32) ≠ 8) (h4.symm.trans h8)

end Fixed

namespace Map

abbrev Word := BitVec 32
abbrev Memory (Address : Type) := Address → Word

/-- Address denotes one full aligned word. Use Fin 16384 for a 64 KiB page.
    Indices ≥ n never issue. No other agent changes memory during this run. -/
structure Job (Address : Type) where
  n : Nat
  readLatency : Nat
  aluLatency : Nat
  src : Nat → Address
  dst : Nat → Address
  compute : Word → Word

def Job.delay (q : Job A) : Nat := q.readLatency + q.aluLatency

/-- Every older store on which this read might depend is visible *before*
    the read clock. Equality is deliberately not considered safe: a simultaneous
    read and write of the same physical word has no assumed RAM semantics. -/
def Timely (q : Job A) : Prop :=
  ∀ j i, j < i → i < q.n → q.dst j = q.src i → j + q.delay < i

theorem separated (q : Job A)
    (apart : ∀ i j, i < q.n → j < q.n → q.dst j ≠ q.src i) : Timely q := by
  intro j i earlier active hit
  exact False.elim ((apart i j active (by omega)) hit)

theorem same_index (q : Job A) (same : ∀ i, i < q.n → q.src i = q.dst i)
    (unique : ∀ i j, i < q.n → j < q.n → q.dst i = q.dst j → i = j) :
    Timely q := by
  intro j i earlier active eq
  rw [same i active] at eq
  have := unique j i (by omega) active eq
  omega

def assign [DecidableEq A] (m : A → Word) (addr : A) (w : Word) : A → Word :=
  fun a => if a = addr then w else m a

/-- Sequential specification: iteration i reads the memory left by i−1. -/
def serial [DecidableEq A] (q : Job A) (m : Memory A) : Nat → Memory A
  | 0 => m
  | i+1 =>
    let prev := serial q m i
    assign prev (q.dst i) (q.compute (prev (q.src i)))

structure Access (A : Type) where
  index : Nat
  address : A
  word : Word

/-- Independent ports: zero or one read and zero or one write each tick. -/
structure Bus (A : Type) where
  read : Option (Access A)
  write : Option (Access A)

structure State (A : Type) where
  memory : Memory A
  samples : Nat → Word -- tag history; only tags from the last D ticks are used

/-- Read i at i, write i at i+D, using actual machine state. Reads sample
    memory before this tick's write. Writes consume the captured word, not
    an oracle lookup in the initial memory. -/
def bus (q : Job A) (t : Nat) (s : State A) : Bus A :=
  let i := t - q.delay
  { read := if t < q.n then some ⟨t, q.src t, s.memory (q.src t)⟩ else none
    write := if q.delay ≤ t ∧ i < q.n then
      some ⟨i, q.dst i, q.compute (s.samples i)⟩ else none }

def applyBus [DecidableEq A] (s : State A) (b : Bus A) : State A :=
  { memory := match b.write with
      | none => s.memory
      | some w => assign s.memory w.address w.word
    samples := match b.read with
      | none => s.samples
      | some r => assign s.samples r.index r.word }

/-- State immediately before tick t. Initial sample registers are arbitrary. -/
def atTick [DecidableEq A] (q : Job A) (m : Memory A) (junk : Nat → Word) : Nat → State A
  | 0 => ⟨m, junk⟩
  | t+1 =>
    let s := atTick q m junk t
    applyBus s (bus q t s)

/-- Expected schedule including fill, overlap, drain and idle clocks.
    Its value for tag i is the serial read, not necessarily an initial word. -/
def expectedBus [DecidableEq A] (q : Job A) (m : Memory A) (t : Nat) : Bus A :=
  let i := t - q.delay
  { read := if t < q.n then some ⟨t, q.src t, serial q m t (q.src t)⟩ else none
    write := if q.delay ≤ t ∧ i < q.n then
      some ⟨i, q.dst i, q.compute (serial q m i (q.src i))⟩ else none }

/-- A suffix of stores to other words does not change the observed word. -/
private theorem untouched [DecidableEq A] (q : Job A) (m : Memory A) (a : A)
    {lo hi : Nat} (le : lo ≤ hi)
    (absent : ∀ j, lo ≤ j → j < hi → q.dst j ≠ a) :
    serial q m hi a = serial q m lo a := by
  induction hi with
  | zero =>
    have : lo = 0 := by omega
    rw [this]
  | succ hi ih =>
    by_cases equal : lo = hi+1
    · rw [equal]
    · have ord : lo ≤ hi := by omega
      have last := Ne.symm (absent hi ord (by omega))
      have earlier := ih ord (fun j hj lt => absent j hj (by omega))
      simp [serial, assign, last, earlier]

private def committed (q : Job A) (t : Nat) := min q.n (t - q.delay)

private def Invariant [DecidableEq A] (q : Job A) (m : Memory A) (t : Nat)
    (s : State A) : Prop :=
  s.memory = serial q m (committed q t) ∧
  ∀ i, i < q.n → i < t → s.samples i = serial q m i (q.src i)

private theorem events_from_invariant [DecidableEq A] (q : Job A) (safe : Timely q)
    (positive : 0 < q.delay) (m : Memory A) {t : Nat} {s : State A}
    (inv : Invariant q m t s) : bus q t s = expectedBus q m t := by
  obtain ⟨memory, samples⟩ := inv
  simp only [bus, expectedBus, Bus.mk.injEq]
  constructor
  · by_cases read : t < q.n
    · have count : committed q t ≤ t := by unfold committed; omega
      have stable : serial q m t (q.src t) = serial q m (committed q t) (q.src t) := by
        apply untouched q m _ count
        intro j lower earlier hit
        have := safe j t earlier read hit
        unfold committed at lower
        omega
      simp [read, memory, stable]
    · simp [read]
  · by_cases write : q.delay ≤ t ∧ t - q.delay < q.n
    · simp [write, samples _ write.2 (by omega)]
    · simp [write]

private theorem invariant_at [DecidableEq A] (q : Job A) (safe : Timely q)
    (positive : 0 < q.delay) (m : Memory A) (junk : Nat → Word) (t : Nat) :
    Invariant q m t (atTick q m junk t) := by
  induction t with
  | zero => simp [Invariant, atTick, committed, serial]
  | succ t ih =>
    have eqBus := events_from_invariant q safe positive m ih
    obtain ⟨memory, samples⟩ := ih
    simp only [atTick, eqBus]
    constructor
    · by_cases write : q.delay ≤ t ∧ t - q.delay < q.n
      · have old : committed q t = t - q.delay := by unfold committed; omega
        have next : committed q (t+1) = t - q.delay + 1 := by unfold committed; omega
        simp [applyBus, expectedBus, write, memory, old, next, serial]
      · have next : committed q (t+1) = committed q t := by unfold committed; omega
        simp [applyBus, expectedBus, write, memory, next]
    · intro i inRange prior
      by_cases read : t < q.n
      · by_cases current : i = t
        · subst i
          simp [applyBus, expectedBus, read, assign]
        · simp [applyBus, expectedBus, read, assign, current, samples i inRange (by omega)]
      · simp [applyBus, expectedBus, read, samples i inRange (by omega)]

/-- Serial refinement and exact requests. For every clock the scheduled 0/1
    read and 0/1 write have the serial tag, address and word. After drain, every
    word in the machine memory equals the sequential result. -/
theorem map_correct [DecidableEq A] (q : Job A) (safe : Timely q)
    (positive : 0 < q.delay) (m : Memory A) (junk : Nat → Word) :
    (∀ t, bus q t (atTick q m junk t) = expectedBus q m t) ∧
    (∀ t, q.n + q.delay ≤ t → (atTick q m junk t).memory = serial q m q.n) := by
  constructor
  · intro t
    exact events_from_invariant q safe positive m (invariant_at q safe positive m junk t)
  · intro t drained
    have mem := (invariant_at q safe positive m junk t).1
    have count : committed q t = q.n := by unfold committed; omega
    rw [mem, count]

/-- Simultaneous ports on an accepted job cannot touch the same word. -/
theorem simultaneous_distinct (q : Job A) (safe : Timely q)
    (positive : 0 < q.delay) {t : Nat} (read : t < q.n)
    (write : q.delay ≤ t ∧ t - q.delay < q.n) : q.dst (t - q.delay) ≠ q.src t := by
  intro hit
  have := safe (t-q.delay) t (by omega) read hit
  omega

/-- For contiguous, aligned word streams with no address wrap let delta be
    dstBase−srcBase in words. Aliasing implies i=j+delta. A *pending*
    earlier alias exists exactly within this finite positive shift window.
    In particular delta=D is unsafe without a defined same-clock bypass. -/
theorem contiguous_raw_window (n delay : Nat) (delta : Int) :
    (∃ i j : Nat, i < n ∧ j < n ∧ (i : Int) = (j : Int) + delta ∧
      j < i ∧ i ≤ j + delay) ↔ 0 < delta ∧ delta ≤ (delay : Int) ∧ delta < (n : Int) := by
  constructor
  · rintro ⟨i, j, active, _, offset, earlier, pending⟩
    omega
  · rintro ⟨positive, pending, active⟩
    exact ⟨delta.toNat, 0, by omega, by omega, by omega, by omega, by omega⟩

/-- The dynamic safety premise in map_correct is equivalent to a single
    range test on the signed offset for these contiguous, nonwrapping streams. -/
theorem contiguous_safe_iff (q : Job A) (delta : Int)
    (addr : ∀ i j, i < q.n → j < q.n →
      (q.dst j = q.src i ↔ (i : Int) = (j : Int) + delta)) :
    Timely q ↔ ¬ (0 < delta ∧ delta ≤ (q.delay : Int) ∧ delta < (q.n : Int)) := by
  constructor
  · intro safe bad
    obtain ⟨i, j, active, prev, off, older, late⟩ := (contiguous_raw_window ..).mpr bad
    have := safe j i older active ((addr i j active prev).mpr off)
    omega
  · intro good j i older active hit
    have prev : j < q.n := by omega
    have off := (addr i j active prev).mp hit
    by_cases late : i ≤ j + q.delay
    · exact False.elim (good ((contiguous_raw_window ..).mp ⟨i, j, active, prev, off, older, late⟩))
    · omega

end Map
end W1Schedule
