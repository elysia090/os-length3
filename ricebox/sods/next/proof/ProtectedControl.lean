import Init.Data.BitVec.Lemmas

namespace Sods.ProtectedControl

abbrev Word := BitVec 32
abbrev Pair := BitVec 64

-- These predicates define the unpaged protected machine's admitted
-- control registers. In particular the ET readback is fixed by hardware.
def cr0Ready (x : Word) : Bool :=
  (x &&& 0x11 == 0x11) && (x &&& 0xfffaffc0 == 0)

def cr3Ready (x : Word) : Bool := x &&& 0xfff == 0
def cr4Ready (x : Word) : Bool := x &&& 0xffffffdf == 0
def eferReady (x : Pair) : Bool := x &&& 0xfffffffffffffeff == 0

def cr0Input (x : Word) : Bool :=
  (x &&& 1 == 1) && (x &&& 0x7ffaffc0 == 0) && (x &&& 0x80000000 == 0)

def cr0Write (x : Word) : Option Word :=
  if cr0Input x then some (x ||| 0x10) else none

theorem cr0Exact (x y : Word) :
    cr0Write x = some y ↔ cr0Input x = true ∧ y = (x ||| 0x10) := by
  cases h : cr0Input x <;> simp [cr0Write,h,eq_comm]

private theorem underMask {w : Nat} (x mask bits : BitVec w) (h : mask &&& bits = bits) :
    x &&& bits = (x &&& mask) &&& bits := by
  rw [BitVec.and_assoc,h]

private theorem orDominates {w : Nat} (x mask : BitVec w) : (x &&& mask) ||| mask = mask := by
  apply BitVec.eq_of_getElem_eq
  intro i hi
  simp

theorem cr0Closed (x y : Word) (h : cr0Write x = some y) : cr0Ready y = true := by
  obtain ⟨input,rfl⟩ := (cr0Exact x y).mp h
  unfold cr0Input at input
  simp only [Bool.and_eq_true,beq_iff_eq] at input
  obtain ⟨⟨pe,limited⟩,pg⟩ := input
  unfold cr0Ready
  simp only [Bool.and_eq_true,beq_iff_eq,BitVec.and_or_distrib_right]
  have low : x &&& 0x11 = (x &&& 1) ||| (x &&& 0x10) :=
    BitVec.and_or_distrib_left (y := 1) (z := 0x10)
  have allowed : x &&& 0xfffaffc0 = 0 := by
    have split : x &&& 0xfffaffc0 = (x &&& 0x7ffaffc0) ||| (x &&& 0x80000000) :=
      BitVec.and_or_distrib_left (y := 0x7ffaffc0) (z := 0x80000000)
    rw [limited,pg] at split
    exact split
  constructor
  · rw [low,pe,show (0x10 : Word) &&& 0x11 = 0x10 from rfl,BitVec.or_assoc,orDominates]
    rfl
  · rw [allowed]
    rfl

theorem closedIsUnpagedAndProtected (x : Word) (h : cr0Ready x = true) :
    x &&& 0x80000001 = 1 := by
  unfold cr0Ready at h
  simp only [Bool.and_eq_true,beq_iff_eq] at h
  have pe : x &&& 1 = 1 := by
    rw [underMask x 0x11 1 rfl,h.1]
    rfl
  have pg : x &&& 0x80000000 = 0 := by
    rw [underMask x 0xfffaffc0 0x80000000 rfl,h.2]
    rfl
  have split : x &&& 0x80000001 = (x &&& 0x80000000) ||| (x &&& 1) :=
    BitVec.and_or_distrib_left (y := 0x80000000) (z := 1)
  rw [pe,pg] at split
  exact split

-- Other writes are projections of complete accepted register values.
-- In particular a CR3 write cannot acquire memory permission.
def unchangedIf {α : Type} (valid : Bool) (x : α) : Option α :=
  if valid then some x else none

theorem exactProjection {α : Type} (ok : Bool) (x y : α) :
    unchangedIf ok x = some y ↔ ok = true ∧ y = x := by
  cases ok <;> simp [unchangedIf,eq_comm]

def halves (eax edx : Word) : Pair :=
  edx ++ eax

def eferWrite (index eax edx : Word) : Option Pair :=
  unchangedIf ((index == 0xc0000080) && eferReady (halves eax edx)) (halves eax edx)

theorem eferExact (index eax edx : Word) (y : Pair) :
    eferWrite index eax edx = some y ↔
      index = 0xc0000080 ∧ eferReady (halves eax edx) = true ∧ y = halves eax edx := by
  simp [eferWrite,exactProjection,and_assoc]

theorem readbackHalves (eax edx : Word) :
    (halves eax edx).extractLsb' 0 32 = eax ∧ (halves eax edx).extractLsb' 32 32 = edx := by
  exact ⟨BitVec.extractLsb'_append_eq_right (a := edx) (b := eax),
    BitVec.extractLsb'_append_eq_left (a := edx) (b := eax)⟩

theorem noSoftwareLma (efer : Pair) (h : eferReady efer = true) :
    efer &&& 0x400 = 0 := by
  unfold eferReady at h
  simp only [beq_iff_eq] at h
  rw [underMask efer 0xfffffffffffffeff 0x400 rfl,h]
  rfl

theorem acceptedEferHighZero (efer : Pair) (h : eferReady efer = true) :
    efer.extractLsb' 32 32 = 0 := by
  simp only [eferReady,beq_iff_eq] at h
  have high := congrArg (BitVec.extractLsb' 32 32) h
  rw [BitVec.extractLsb'_and] at high
  change efer.extractLsb' 32 32 &&& BitVec.allOnes 32 = 0 at high
  rw [BitVec.and_allOnes] at high
  exact high

structure Setup where
  cr0 : Word
  cr3 : Word
  cr4 : Word
  efer : Pair

def ready (s : Setup) : Prop :=
  cr0Ready s.cr0 = true ∧ cr3Ready s.cr3 = true ∧
  cr4Ready s.cr4 = true ∧ eferReady s.efer = true

inductive Write : Setup → Setup → Prop where
  | cr0 {s : Setup} {raw next : Word} : cr0Write raw = some next →
      Write s {s with cr0 := next}
  | cr3 {s : Setup} {raw : Word} : cr3Ready raw = true →
      Write s {s with cr3 := raw}
  | cr4 {s : Setup} {raw : Word} : cr4Ready raw = true →
      Write s {s with cr4 := raw}
  | efer {s : Setup} {index eax edx : Word} {next : Pair} : eferWrite index eax edx = some next →
      Write s {s with efer := next}

theorem closedUnderWrites {before after : Setup} (h : ready before) (step : Write before after) :
    ready after := by
  obtain ⟨a,b,c,d⟩ := h
  cases step with
  | cr0 h => exact ⟨cr0Closed _ _ h,b,c,d⟩
  | cr3 h => exact ⟨a,h,c,d⟩
  | cr4 h => exact ⟨a,b,h,d⟩
  | efer h =>
    obtain ⟨_,ok,rfl⟩ := (eferExact _ _ _ _).mp h
    exact ⟨a,b,c,ok⟩

-- Only a request is discriminated; none of these outcomes activates paging.
inductive Paging where | legacy32 | pae | ia32e4
deriving DecidableEq

def requested (lme pae : Bool) : Option Paging :=
  match lme,pae with
  | false,false => some .legacy32
  | false,true => some .pae
  | true,true => some .ia32e4
  | true,false => none

theorem legacyExactly (lme pae : Bool) :
    requested lme pae = some .legacy32 ↔ lme = false ∧ pae = false := by
  cases lme <;> cases pae <;> decide

theorem paeExactly (lme pae : Bool) :
    requested lme pae = some .pae ↔ lme = false ∧ pae = true := by
  cases lme <;> cases pae <;> decide

theorem longExactly (lme pae : Bool) :
    requested lme pae = some .ia32e4 ↔ lme = true ∧ pae = true := by
  cases lme <;> cases pae <;> decide

theorem missingPaeExactly (lme pae : Bool) :
    requested lme pae = none ↔ lme = true ∧ pae = false := by
  cases lme <;> cases pae <;> decide

-- The owner's quiet prefix has already produced `prior`. No prepared
-- update makes the attempted observation retire without its own funding.
def publish {α : Type} (funded : Bool) (prior : α) (update : Option α) : α × Nat :=
  if funded then update.elim (prior,0) (fun next => (next,1)) else (prior,0)

theorem publishesExactly {α : Type} (funded : Bool) (prior next : α) (update : Option α) :
    publish funded prior update = (next,1) ↔ funded = true ∧ update = some next := by
  cases funded <;> cases update <;> simp [publish]

theorem deniedPreservesPrior {α : Type} (funded : Bool) (prior : α) :
    publish funded prior none = (prior,0) := by
  cases funded <;> rfl

-- Exact lower bound at activation: two legal page-table environments may
-- share register state and linear EIP while translating to different data.
-- If that makes the first fetch differ, no function of just CR3 and EIP
-- can recover both. This is independent of how the future walker works.
def fetch (walk : Word → Word → Option Word) (bytes : Word → Option (BitVec 8))
    (cr3 eip : Word) : Option (BitVec 8) :=
  (walk cr3 eip).bind bytes

theorem requiresPageAuthority (a b : Word → Word → Option Word)
    (bytes : Word → Option (BitVec 8)) (cr3 eip : Word)
    (witness : fetch a bytes cr3 eip ≠ fetch b bytes cr3 eip) :
    ¬ ∃ answer : Word → Word → Option (BitVec 8),
        answer cr3 eip = fetch a bytes cr3 eip ∧ answer cr3 eip = fetch b bytes cr3 eip := by
  rintro ⟨_,left,right⟩
  exact witness (left.symm.trans right)

end Sods.ProtectedControl
