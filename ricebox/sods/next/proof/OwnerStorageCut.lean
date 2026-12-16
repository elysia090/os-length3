import TypedBank
import OrderedRecords
import OwnerVectorStore

/-! The unknown origins are exactly the free coordinates after binding a
verified snapshot. The byte layout and the owner authority are fixed. -/
namespace Sods.OwnerStorageCut

open TypedBank (Symbol)
open OwnerVectorStore (Byte Memory)
variable {B : Type} {n : Nat}

abbrev Entry (B : Type) := B → Bool
abbrev Row (B : Type) := Fin 8 → Symbol B Bool
abbrev Layout (B : Type) (n : Nat) := Fin n → Option (Row B)
abbrev Edit (n : Nat) := Fin n → Option Byte

def bind (facts : B → Option Bool) (i : B) : Symbol {j : B // facts j = none} Bool :=
  match h : facts i with
  | none => .origin ⟨i,h⟩
  | some b => .fixed b

def Legal (facts : B → Option Bool) (entry : Entry B) : Prop :=
  ∀ i b, facts i = some b → entry i = b

def complete (facts : B → Option Bool) (free : Entry {j : B // facts j = none}) : Entry B :=
  fun i => (bind facts i).value free

private theorem complete_legal (facts : B → Option Bool) (free : Entry {j : B // facts j = none}) :
    Legal facts (complete facts free) := by
  intro i b known
  unfold complete bind
  split
  · rename_i h
    simp [known] at h
  · rename_i c h
    exact Option.some.inj (h.symm.trans known)

theorem legal_iff_completion (facts : B → Option Bool) (entry : Entry B) :
    Legal facts entry ↔ ∃ free, complete facts free = entry := by
  constructor
  · intro legal
    refine ⟨fun j => entry j.val,?_⟩
    funext i
    unfold complete bind
    split
    · rfl
    · rename_i b h
      exact (legal i b h).symm
  · rintro ⟨free,rfl⟩
    exact complete_legal facts free

theorem completions_nonempty (facts : B → Option Bool) : ∃ entry, Legal facts entry :=
  ⟨complete facts (fun _ => false),complete_legal facts _⟩

private def pack (row : Fin 8 → Bool) : Byte :=
  (BitVec.ofBoolListLE (List.ofFn row)).cast (by simp)

private theorem pack_bit (row : Fin 8 → Bool) (k : Fin 8) :
    (pack row).getLsbD k.val = row k := by
  have inside : k.val < (List.ofFn row).length := by simp [k.isLt]
  rw [pack,BitVec.getLsbD_cast,BitVec.getLsbD_ofBoolListLE,List.getD_eq_getElem?_getD,
    List.getElem?_eq_getElem inside,Option.getD_some,List.getElem_ofFn]

def intent (layout : Layout B n) (x : Entry B) : Edit n :=
  fun i => (layout i).map (fun row => pack (fun k => (row k).value x))

private def fixed : Symbol B Bool → Bool
  | .fixed _ => true
  | .origin _ => false

def Ready (layout : Layout B n) : Prop :=
  ∀ i, ((layout i).map (fun row => (List.finRange 8).all (fun k => fixed (row k)))).getD true = true

instance (layout : Layout B n) : Decidable (Ready layout) := by unfold Ready; infer_instance

/-- No unknown bit is relevant iff every legal completion agrees on
the write/keep intent. The finite check only visits demanded rows. -/
theorem ready_iff (layout : Layout B n) :
    Ready layout ↔ ∀ x y, intent layout x = intent layout y := by
  constructor
  · intro known x y
    funext i
    have hi := known i
    cases h : layout i with
    | none => simp [intent,h]
    | some row =>
      simp only [h,Option.map_some,Option.getD_some,List.all_eq_true] at hi
      have equal : (fun k => (row k).value x) = (fun k => (row k).value y) := by
        funext k
        have hk := hi k (List.mem_finRange k)
        cases s : row k <;> simp [s,fixed,Symbol.value] at hk ⊢
      simp [intent,h,equal]
  · intro unique i
    cases h : layout i with
    | none => rfl
    | some row =>
      simp only [Option.map_some,Option.getD_some,List.all_eq_true]
      intro k _
      have frozen : TypedBank.Captured (fun _ : Entry B => True) (row k) := by
        let y : Entry B := fun _ => false
        refine ⟨(row k).value y,fun x _ => ?_⟩
        have same := congrFun (unique x y) i
        simp only [intent,h,Option.map_some,Option.some.injEq] at same
        have bit := congrArg (fun b : Byte => b.getLsbD k.val) same
        simpa only [pack_bit] using bit
      obtain ⟨bit,equal⟩ := (TypedBank.known_iff_fixed _
        (fun _ => ⟨fun _ => false,fun _ => true,trivial,trivial,by simp⟩) _).mp frozen
      simp [equal,fixed]

/-- Concrete minimal witness: one free origin differs; the indicated
output byte differs. Availability and the owner are not part of the flip. -/
theorem missing_bit [DecidableEq B] (layout : Layout B n) (i : Fin n) (row : Row B)
    (hasRow : layout i = some row) (k : Fin 8) (j : B) (isOrigin : row k = .origin j) :
    ∃ x y : Entry B, (∀ other, other ≠ j → x other = y other) ∧ intent layout x i ≠ intent layout y i := by
  refine ⟨fun _ => false,fun atBit => decide (atBit = j),fun other h => by simp [h],?_⟩
  intro equal
  simp only [intent,hasRow,Option.map_some,Option.some.injEq] at equal
  have bit := congrArg (fun b : Byte => b.getLsbD k.val) equal
  have impossible : false = decide (j = j) := by
    simpa only [pack_bit,isOrigin,Symbol.value] using bit
  simp at impossible

def reset (changes : B → Option Bool) : TypedBank.Transfer B Unit Bool :=
  ⟨id,fun i => (changes i).elim (.copy i) (fun b => .known (fun _ => b))⟩

theorem reset_exact (changes : B → Option Bool) (i : B) :
    (TypedBank.applySymbolic (reset changes) (TypedBank.preserveOrigins ())).2 i =
      (changes i).elim (.origin i) .fixed := by
  cases h : changes i <;> simp [TypedBank.applySymbolic,TypedBank.preserveOrigins,reset,h]

def patchAt (p : Edit n) (base addr : Nat) : Option Byte :=
  if h : base ≤ addr ∧ addr < base+n then p ⟨addr-base,by omega⟩ else none

private def fill (p : Edit n) (old : Memory) (base : Nat) (i : Fin n) : Byte :=
  (p i).getD (old (base+i.val))

theorem sparse_eq (p : Edit n) (old : Memory) (base : Nat) :
    OrderedRecords.publish old (patchAt p base) =
      OwnerVectorStore.publish old base (fill p old base) := by
  funext addr
  by_cases h : base ≤ addr ∧ addr < base+n
  · have addressEq : base + (addr-base) = addr := by omega
    simp [OrderedRecords.publish,patchAt,h,OwnerVectorStore.publish,fill,addressEq]
  · simp [OrderedRecords.publish,patchAt,OwnerVectorStore.publish,h]

def actualWrites (p : Edit n) : List (Fin n × Byte) :=
  (List.finRange n).filterMap (fun i => (p i).map (fun b => (i,b)))

theorem actual_iff (p : Edit n) (i : Fin n) (b : Byte) :
    (i,b) ∈ actualWrites p ↔ p i = some b := by
  rw [actualWrites,List.mem_filterMap]
  constructor
  · rintro ⟨j,_,eq⟩
    cases h : p j with
    | none => simp [h] at eq
    | some v =>
      simp only [h,Option.map_some,Option.some.injEq,Prod.mk.injEq] at eq
      obtain ⟨rfl,rfl⟩ := eq
      exact h
  · intro eq
    exact ⟨i,List.mem_finRange i,by simp [eq]⟩

/-- canAccess is the verified permission predicate over the exact
required footprint, including Keep addresses if separately required. -/
def publish (layout : Layout B n) (canAccess : Nat → Bool)
    (old : Memory) (base fuel : Nat) : OwnerVectorStore.Cut :=
  OwnerVectorStore.store true canAccess old base n fuel (fun _ =>
    if Ready layout then some (fill (intent layout (fun _ => false)) old base) else none)

theorem funded_allowed (layout : Layout B n) (canAccess : Nat → Bool) (old : Memory)
    (base fuel : Nat) (paid : fuel > 0) (allowed : OwnerVectorStore.firstDenied canAccess base n = none)
    (closed : Ready layout) (x : Entry B) :
    publish layout canAccess old base fuel =
      ⟨OrderedRecords.publish old (patchAt (intent layout x) base),1,1,.written⟩ := by
  rw [sparse_eq,← (ready_iff layout).mp closed (fun _ => false) x]
  simpa only [publish,if_pos closed] using
    OwnerVectorStore.authorized_full canAccess old base fuel paid allowed _

theorem funded_denied (layout : Layout B n) (canAccess : Nat → Bool) (old : Memory)
    (base fuel i : Nat) (paid : fuel > 0) (denied : OwnerVectorStore.firstDenied canAccess base n = some i) :
    publish layout canAccess old base fuel = ⟨old,1,0,.denied (base+i)⟩ :=
  OwnerVectorStore.funded_denied_independent _ _ _ _ _ _ paid denied _

theorem unresolved (layout : Layout B n) (canAccess : Nat → Bool) (old : Memory)
    (base fuel : Nat) (paid : fuel > 0) (allowed : OwnerVectorStore.firstDenied canAccess base n = none)
    (notReady : ¬ Ready layout) :
    publish layout canAccess old base fuel = ⟨old,0,0,.unresolved⟩ := by
  simp [publish,OwnerVectorStore.store,Nat.ne_of_gt paid,allowed,notReady]

theorem unfunded (layout : Layout B n) (canAccess : Nat → Bool) (old : Memory) (base : Nat) :
    publish layout canAccess old base 0 = ⟨old,0,0,.budget⟩ := rfl

-- Two positions use the same free origin: only 00 and 81 are possible.
private def aliasLayout : Layout Unit 1 := fun _ =>
  some (fun k => if k.val = 0 ∨ k.val = 7 then .origin () else .fixed false)

example (x : Entry Unit) : intent aliasLayout x 0 = some 0 ∨ intent aliasLayout x 0 = some 0x81 := by
  cases h : x () with
  | false =>
    have eq : x = (fun _ => false) := by funext i; cases i; exact h
    rw [eq]
    decide
  | true =>
    have eq : x = (fun _ => true) := by funext i; cases i; exact h
    rw [eq]
    decide

#print axioms legal_iff_completion
#print axioms completions_nonempty
#print axioms ready_iff
#print axioms missing_bit
#print axioms reset_exact
#print axioms sparse_eq
#print axioms actual_iff
#print axioms funded_allowed
#print axioms funded_denied
#print axioms unresolved
#print axioms unfunded

end Sods.OwnerStorageCut
