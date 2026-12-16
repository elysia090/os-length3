import Std

namespace Sods.OwnerVectorStore

abbrev Byte := BitVec 8
abbrev Memory := Nat → Byte
abbrev Payload (n : Nat) := Fin n → Byte

/-- The declared owner footprint is a nonwrapping natural byte interval.
This query uses permissions only, independent of the hidden bank. -/
def firstDenied (canWrite : Nat → Bool) (base n : Nat) : Option Nat :=
  (List.range n).find? (fun i => !(canWrite (base+i)))

theorem first_denied_exact (canWrite : Nat → Bool) (base n i : Nat) :
    firstDenied canWrite base n = some i ↔
      i < n ∧ canWrite (base+i) = false ∧
        ∀ j, j < i → canWrite (base+j) = true := by
  rw [firstDenied,List.find?_eq_some_iff_getElem]
  constructor
  · rintro ⟨bad,k,h,hki,earlier⟩
    have eq : k = i := (List.getElem_range h).symm.trans hki
    subst i
    refine ⟨by simpa using h, by simpa using bad, ?_⟩
    intro j hj
    have hjk : j < k := by simpa using hj
    simpa using earlier j hjk
  · rintro ⟨hi,bad,earlier⟩
    exact ⟨by simpa using bad,i,by simpa using hi,by simp,
      fun j hj => by simpa using earlier j hj⟩

theorem all_authorized_exact (canWrite : Nat → Bool) (base n : Nat) :
    firstDenied canWrite base n = none ↔
      ∀ i, i < n → canWrite (base+i) = true := by
  simp [firstDenied,List.find?_eq_none]

def publish (old : Memory) (base : Nat) (bytes : Payload n) : Memory :=
  fun addr => if h : base ≤ addr ∧ addr < base+n
    then bytes ⟨addr-base,by omega⟩ else old addr

theorem outside_unchanged (old : Memory) (base addr : Nat) (bytes : Payload n)
    (outside : addr < base ∨ base+n ≤ addr) : publish old base bytes addr = old addr := by
  have h : ¬ (base ≤ addr ∧ addr < base+n) := by omega
  simp [publish,h]

theorem written_byte (old : Memory) (base : Nat) (bytes : Payload n) (i : Fin n) :
    publish old base bytes (base+i.val) = bytes i := by
  obtain ⟨i,hi⟩ := i
  have h : base ≤ base+i ∧ base+i < base+n := by omega
  simp [publish,h,Nat.add_sub_cancel_left]

inductive Stop where
  | budget
  | outside
  | denied (address : Nat)
  | unresolved
  | written

structure Cut where
  memory : Memory
  used : Nat
  retired : Nat
  stop : Stop

/-- Projection is evaluated in the authorized branch only. Candidate
rejection and unresolved data are nonarchitectural model boundaries,
not fabricated fault vectors. Successful publication is owner-atomic. -/
def store (candidate : Bool) (canWrite : Nat → Bool) (old : Memory)
    (base n fuel : Nat) (acquire : Unit → Option (Payload n)) : Cut :=
  if fuel = 0 then ⟨old,0,0,.budget⟩
  else if !candidate then ⟨old,0,0,.outside⟩
  else match firstDenied canWrite base n with
    | some i => ⟨old,1,0,.denied (base+i)⟩
    | none => match acquire () with
      | none => ⟨old,0,0,.unresolved⟩
      | some bytes => ⟨publish old base bytes,1,1,.written⟩

theorem funded_denied_independent (canWrite : Nat → Bool) (old : Memory)
    (base n fuel i : Nat) (paid : fuel > 0) (denied : firstDenied canWrite base n = some i)
    (acquire : Unit → Option (Payload n)) :
    store true canWrite old base n fuel acquire = ⟨old,1,0,.denied (base+i)⟩ := by
  simp [store,Nat.ne_of_gt paid,denied]

theorem unpaid_never_demands (candidate : Bool) (canWrite : Nat → Bool) (old : Memory)
    (base n : Nat) (acquire : Unit → Option (Payload n)) :
    store candidate canWrite old base n 0 acquire = ⟨old,0,0,.budget⟩ := rfl

theorem unauthorized_no_demand (canWrite : Nat → Bool) (old : Memory)
    (base n fuel : Nat) (paid : fuel > 0) (acquire : Unit → Option (Payload n)) :
    store false canWrite old base n fuel acquire = ⟨old,0,0,.outside⟩ := by
  simp [store,Nat.ne_of_gt paid]

theorem authorized_full (canWrite : Nat → Bool) (old : Memory) (base fuel : Nat)
    (paid : fuel > 0) (allowed : firstDenied canWrite base n = none) (bytes : Payload n) :
    store true canWrite old base n fuel (fun _ => some bytes) =
      ⟨publish old base bytes,1,1,.written⟩ := by
  simp [store,Nat.ne_of_gt paid,allowed]

/-- Two legal origins giving different demanded bytes are a direct
contextual witness at precisely that byte of the published memory. -/
theorem payload_witness (old : Memory) (base : Nat) (x y : Payload n) (i : Fin n)
    (different : x i ≠ y i) : publish old base x ≠ publish old base y := by
  intro same
  have h := congrFun same (base+i.val)
  rw [written_byte, written_byte] at h
  exact different h

theorem fixed_memory_iff_demanded_bytes (old : Memory) (base : Nat)
    (legal : O → Prop) (payload : O → Payload n) :
    (∀ x y, legal x → legal y → publish old base (payload x) = publish old base (payload y)) ↔
    (∀ x y, legal x → legal y → ∀ i, payload x i = payload y i) := by
  constructor
  · intro h x y lx ly i
    have equal := congrFun (h x y lx ly) (base+i.val)
    simpa only [written_byte] using equal
  · intro h x y lx ly
    have equal : payload x = payload y := funext (h x y lx ly)
    rw [equal]

/-- Wrap signed observations modulo 2^64 before taking byte i in
little-endian order. Truth about the owner address is separate. -/
def signedByte (value : Int) (i : Nat) : Byte :=
  BitVec.ofNat 8 ((BitVec.ofInt 64 value).toNat / 256^i)

theorem signed_wrapping_little_endian (value : Int) (i : Nat) :
    (signedByte value i).toNat =
      (((value % (2^64 : Nat)).toNat / 256^i) % 256) := by
  simp [signedByte,BitVec.toNat_ofInt,BitVec.toNat_ofNat]

def siblings (lo hi : Int) : Payload 16 := fun i =>
  if i.val < 8 then signedByte lo i.val else signedByte hi (i.val-8)

theorem siblings_exact (old : Memory) (base : Nat) (lo hi : Int) (i : Fin 8) :
    publish old base (siblings lo hi) (base+i.val) = signedByte lo i.val ∧
      publish old base (siblings lo hi) (base+(8+i.val)) = signedByte hi i.val := by
  have low : i.val < 16 := by have h := i.isLt; omega
  have high : 8+i.val < 16 := by have h := i.isLt; omega
  rw [written_byte old base _ ⟨i.val,low⟩, written_byte old base _ ⟨8+i.val,high⟩]
  simp [siblings,i.isLt]
  omega

example : (signedByte (-1) 7).toNat = 255 := by decide
example : (signedByte (-256) 0).toNat = 0 := by decide
example : (signedByte (-256) 1).toNat = 255 := by decide

#print axioms Sods.OwnerVectorStore.first_denied_exact
#print axioms Sods.OwnerVectorStore.funded_denied_independent
#print axioms Sods.OwnerVectorStore.fixed_memory_iff_demanded_bytes
#print axioms Sods.OwnerVectorStore.payload_witness
#print axioms Sods.OwnerVectorStore.siblings_exact

end Sods.OwnerVectorStore
