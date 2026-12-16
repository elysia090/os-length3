import Std.Tactic

/-!
# Exact publication of a contiguous store series

Addresses are mathematical naturals, connected below to word addresses by
a no-wrap condition. Stores have precomputed bytes and a fixed permission
snapshot. Do not use these theorems for volatile writes, write-dependent
permissions, concurrent observers, or input bytes changed by earlier stores.
-/
namespace Sods.WriteSeries

abbrev Memory (Byte : Type) := Nat → Byte
abbrev Blocks (Byte : Type) := List (List Byte)

variable {B G : Type}

def width (stores : Blocks B) : Nat := stores.flatten.length

def put (m : Memory B) (base : Nat) (bytes : List B) : Memory B :=
  fun atAddress => if base ≤ atAddress then
    bytes[atAddress-base]?.getD (m atAddress)
  else m atAddress

theorem put_append (m : Memory B) (base : Nat) (a b : List B) :
    put (put m base a) (base+a.length) b = put m base (a++b) := by
  funext target
  unfold put
  by_cases lower : base ≤ target
  · by_cases later : base+a.length ≤ target
    · have offset : a.length ≤ target-base := by omega
      rw [if_pos lower,if_pos later,List.getElem?_append_right offset]
      have gap : target-base-a.length = target-(base+a.length) := by omega
      have past : a[target-base]? = none := List.getElem?_eq_none offset
      simp only [gap,if_pos lower,past,Option.getD_none]
    · have within : target-base < a.length := by omega
      rw [if_neg later,if_pos lower,if_pos lower,List.getElem?_append_left within]
  · have before : ¬base+a.length ≤ target := by omega
    simp [lower,before]

/-- Place each complete store in source order; this is not the effect cut. -/
def publish (m : Memory B) (base : Nat) : Blocks B → Memory B
  | [] => m
  | bytes::rest => publish (put m base bytes) (base+bytes.length) rest

theorem publish_flatten (m : Memory B) (base : Nat) (stores : Blocks B) :
    publish m base stores = put m base stores.flatten := by
  induction stores generalizing m base with
  | nil =>
    funext i
    simp [publish,put]
  | cons bytes rest ih =>
    rw [publish,ih,List.flatten_cons,put_append]

/-- First denied byte relative to the start of this half-open window. -/
def firstDenied (allowed : Nat → Bool) : Nat → Nat → Option Nat
  | _,0 => none
  | base,n+1 => if allowed base then ((firstDenied allowed (base+1) n).map (·+1)) else some 0

theorem firstDenied_lt (allowed : Nat → Bool) (base len d : Nat)
    (h : firstDenied allowed base len = some d) : d < len := by
  induction len generalizing base d with
  | zero => simp [firstDenied] at h
  | succ len ih =>
    by_cases clear : allowed base = true
    · rw [firstDenied,if_pos clear] at h
      cases q : firstDenied allowed (base+1) len with
      | none => simp [q] at h
      | some i =>
        have eq : i+1 = d := by simpa [q] using h
        rw [←eq]
        have := ih _ _ q
        omega
    · have eq : d = 0 := by simpa [firstDenied,clear] using h.symm
      omega

theorem firstDenied_split (allowed : Nat → Bool) (base a b : Nat) :
    firstDenied allowed base (a+b) =
      match firstDenied allowed base a with
      | some d => some d
      | none => (firstDenied allowed (base+a) b).map (·+a) := by
  induction a generalizing base with
  | zero => simp [firstDenied]
  | succ a ih =>
    by_cases clear : allowed base = true
    · rw [Nat.succ_add,firstDenied,firstDenied,if_pos clear,if_pos clear,ih]
      have offset : base+1+a = base+(a+1) := by omega
      rw [offset]
      cases firstDenied allowed (base+1) a <;> simp [Option.map_map,Function.comp_def,Nat.add_assoc]
    · simp [firstDenied,Nat.succ_add,clear]

/-- Locate the containing store, not the count of authorized bytes. -/
def locate : Blocks B → Nat → Option Nat
  | [],_ => none
  | bytes::rest,d =>
    if d < bytes.length then some 0 else (locate rest (d-bytes.length)).map (·+1)

def Contains (stores : Blocks B) (j d : Nat) : Prop :=
  j < stores.length ∧ width (stores.take j) ≤ d ∧ d < width (stores.take (j+1))

theorem locate_iff (stores : Blocks B) (j d : Nat) :
    locate stores d = some j ↔ Contains stores j d := by
  induction stores generalizing d j with
  | nil => simp [locate,Contains]
  | cons bytes rest ih =>
    cases j with
    | zero =>
      by_cases own : d < bytes.length
      · simp [locate,Contains,width,own]
      · cases q : locate rest (d-bytes.length) <;> simp [locate,Contains,width,own,q]
    | succ j =>
      by_cases own : d < bytes.length
      · simp [locate,own,Contains,width]
        omega
      · rw [locate,if_neg own]
        have shift : ((locate rest (d-bytes.length)).map (·+1) = some (j+1)) ↔
            locate rest (d-bytes.length) = some j := by
          cases locate rest (d-bytes.length) <;> simp
        rw [shift,ih]
        simp only [Contains,width,List.length_cons,List.take_succ_cons,List.flatten_cons,List.length_append]
        omega

theorem locate_total (stores : Blocks B) (d : Nat) (inRange : d < width stores) :
    ∃ j, locate stores d = some j := by
  induction stores generalizing d with
  | nil => simp [width] at inRange
  | cons bytes rest ih =>
    by_cases own : d < bytes.length
    · exact ⟨0,by simp [locate,own]⟩
    · have rangeNext : d-bytes.length < width rest := by
        simp only [width,List.flatten_cons,List.length_append] at inRange
        unfold width
        omega
      obtain ⟨j,found⟩ := ih _ rangeNext
      exact ⟨j+1,by simp [locate,own,found]⟩

/-- Converting the certified natural address back to machine arithmetic
does not change it. The caller must establish this on the actual window. -/
theorem no_wrap (base offset : Nat) (safe : base+offset < 2^64) :
    (BitVec.ofNat 64 base+BitVec.ofNat 64 offset).toNat = base+offset := by
  rw [←BitVec.ofNat_add,BitVec.toNat_ofNat,Nat.mod_eq_of_lt safe]

/-- Non-overlap is sufficient, not necessary: two equal writes at the
same address publish the same final memory as one. This equality says
nothing about the two distinct paid effects. -/
theorem equal_overlap (m : Memory B) (base : Nat) (bytes : List B) :
    put (put m base bytes) base bytes = put m base bytes := by
  funext address
  unfold put
  by_cases inside : base ≤ address
  · simp [inside]
    cases bytes[address-base]? <;> rfl
  · simp [inside]

end Sods.WriteSeries

#print axioms Sods.WriteSeries.publish_flatten
#print axioms Sods.WriteSeries.firstDenied_split
#print axioms Sods.WriteSeries.locate_iff
#print axioms Sods.WriteSeries.no_wrap
#print axioms Sods.WriteSeries.equal_overlap

namespace Sods.WriteSeries

variable {B G : Type}

inductive Terminal (G : Type) where
  | budget
  | finished
  | guard (reason : G)

inductive Stop (G : Type) where
  | normal (terminal : Terminal G)
  | denied (firstByte : Nat)

structure Cut (B G : Type) where
  memory : Memory B
  attempted : Nat
  retired : Nat
  reason : Stop G

def finish (m : Memory B) (terminal : Terminal G) : Cut B G :=
  let paid := match terminal with | .guard _ => 1 | _ => 0
  ⟨m,paid,paid,.normal terminal⟩

def deny (m : Memory B) (byte : Nat) : Cut B G :=
  ⟨m,1,0,.denied byte⟩

def Cut.charge (c : Cut B G) (n : Nat) : Cut B G :=
  ⟨c.memory,c.attempted+n,c.retired+n,c.reason⟩

private theorem charge_charge (c : Cut B G) (n k : Nat) :
    (c.charge n).charge k = c.charge (n+k) := by
  cases c
  simp [Cut.charge,Nat.add_assoc]

/-- Scalar source reference, testing all bytes in each store before it
can publish any of them. There are no effects from writes after the cut. -/
def runWindow (allowed : Nat → Bool) (term : Terminal G) :
    Nat → Memory B → Blocks B → Cut B G
  | _,m,[] => finish m term
  | base,m,bytes::rest =>
    match firstDenied allowed base bytes.length with
    | some d => deny m (base+d)
    | none => (runWindow allowed term (base+bytes.length) (put m base bytes) rest).charge 1

/-- The implementation may obtain that byte boundary using the permission
snapshot's range index. Equality below uses a transparent specification
of the first denied byte; it does not presume an index or measure wall time. -/
def bulkWindow (allowed : Nat → Bool) (term : Terminal G) (base : Nat)
    (m : Memory B) (stores : Blocks B) : Option (Cut B G) :=
  match firstDenied allowed base (width stores) with
  | none => some ((finish (put m base stores.flatten) term).charge stores.length)
  | some d => do
    let j ← locate stores d
    let cut := deny (put m base (stores.take j).flatten) (base+d)
    pure (cut.charge j)

theorem bulk_exact (allowed : Nat → Bool) (term : Terminal G) (base : Nat)
    (m : Memory B) (stores : Blocks B) :
    bulkWindow allowed term base m stores = some (runWindow allowed term base m stores) := by
  induction stores generalizing base m with
  | nil =>
    have empty : put m base [] = m := by funext i; simp [put]
    simp [bulkWindow,runWindow,width,firstDenied,Cut.charge,empty]
  | cons bytes rest ih =>
    have span : width (bytes::rest) = bytes.length+width rest := by simp [width]
    unfold bulkWindow
    rw [span,firstDenied_split]
    cases first : firstDenied allowed base bytes.length with
    | some denied =>
      have inside := firstDenied_lt allowed base _ _ first
      have empty : put m base [] = m := by funext i; simp [put]
      simp [locate,inside,runWindow,first,Cut.charge,empty]
    | none =>
      have inner := ih (base+bytes.length) (put m base bytes)
      unfold bulkWindow at inner
      cases suffix : firstDenied allowed (base+bytes.length) (width rest) with
      | none =>
        rw [suffix] at inner
        have result := Option.some.inj inner
        simp only [Option.map_none,List.flatten_cons,List.length_cons]
        rw [runWindow,first,←result,charge_charge,put_append]
      | some denied =>
        have inside := firstDenied_lt allowed (base+bytes.length) _ _ suffix
        obtain ⟨j,slot⟩ := locate_total rest denied inside
        have past : ¬denied+bytes.length < bytes.length := by omega
        have offset : denied+bytes.length-bytes.length = denied := by omega
        have address : base+(denied+bytes.length) = (base+bytes.length)+denied := by omega
        rw [suffix] at inner
        simp only [slot,Option.bind,Bind.bind,Pure.pure] at inner
        have result := Option.some.inj inner
        simp only [Option.map_some,locate,past,if_false,offset,slot]
        change some ((deny (put m base ((bytes::rest).take (j+1)).flatten)
          (base+(denied+bytes.length)) : Cut B G).charge (j+1)) = _
        rw [runWindow,first,←result,charge_charge,List.take_succ_cons,List.flatten_cons,put_append,address]

/-- Higher than the beginning of the failed store, no guest byte of the
series was committed. The permission failure's precise byte is retained. -/
theorem denied_prefix (allowed : Nat → Bool) (term : Terminal G) (base : Nat)
    (m : Memory B) (stores : Blocks B) (d j : Nat)
    (first : firstDenied allowed base (width stores) = some d)
    (slot : Contains stores j d) :
    (runWindow allowed term base m stores).memory = put m base (stores.take j).flatten ∧
    (runWindow allowed term base m stores).attempted = j+1 ∧
    (runWindow allowed term base m stores).retired = j ∧
    (runWindow allowed term base m stores).reason = .denied (base+d) := by
  have eq := bulk_exact allowed term base m stores
  unfold bulkWindow at eq
  simp only [first,(locate_iff _ _ _).mpr slot,Option.bind,Bind.bind,Pure.pure] at eq
  have cut := (Option.some.inj eq).symm
  rw [cut]
  simp [Cut.charge,deny,Nat.add_comm]

theorem unchanged_from_end (m : Memory B) (base : Nat) (bytes : List B) (address : Nat)
    (past : base+bytes.length ≤ address) :
    put m base bytes address = m address := by
  have afterBase : base ≤ address := by omega
  have afterBytes : bytes.length ≤ address-base := by omega
  simp [put,afterBase,List.getElem?_eq_none afterBytes]

inductive Action (B G : Type) where
  | store (bytes : List B)
  | guard (reason : G)

/-- A guard is the already-derived first-effect condition, not a guess
about a dynamic branch. It must be funded before it can take precedence
over a budget stop. Its own effects must be covered by its premise. -/
def window : Nat → List (Action B G) → Blocks B × Terminal G
  | _,[] => ([],.finished)
  | 0,_::_ => ([],.budget)
  | _+1,.guard why::_ => ([],.guard why)
  | fuel+1,.store bytes::rest =>
    let later := window fuel rest
    (bytes::later.1,later.2)

def run (allowed : Nat → Bool) :
    Nat → Nat → Memory B → List (Action B G) → Cut B G
  | _,_,m,[] => finish m .finished
  | 0,_,m,_::_ => finish m .budget
  | _+1,_,m,.guard why::_ => finish m (.guard why)
  | fuel+1,base,m,.store bytes::rest =>
    match firstDenied allowed base bytes.length with
    | some d => deny m (base+d)
    | none => (run allowed fuel (base+bytes.length) (put m base bytes) rest).charge 1

private theorem run_window (allowed : Nat → Bool) (fuel base : Nat) (m : Memory B)
    (program : List (Action B G)) :
    run allowed fuel base m program =
      runWindow allowed (window fuel program).2 base m (window fuel program).1 := by
  induction fuel generalizing base m program with
  | zero => cases program <;> rfl
  | succ fuel ih =>
    cases program with
    | nil => rfl
    | cons op rest =>
      cases op with
      | guard why => rfl
      | store bytes =>
        rw [run,window]
        change (match firstDenied allowed base bytes.length with
          | some d => deny m (base+d)
          | none => (run allowed fuel (base+bytes.length) (put m base bytes) rest).charge 1) =
          runWindow allowed (window fuel rest).2 base m (bytes::(window fuel rest).1)
        rw [runWindow,ih]

/-- Planning orders budget and guards first, without inspecting any store
after that boundary. A denied byte before the boundary wins, but leaves
the result at the start of its whole store. Both counts and all bytes agree. -/
theorem funded_cut_exact (allowed : Nat → Bool) (fuel base : Nat)
    (m : Memory B) (program : List (Action B G)) :
    let chosen := window fuel program
    bulkWindow allowed chosen.2 base m chosen.1 = some (run allowed fuel base m program) := by
  change bulkWindow allowed (window fuel program).2 base m (window fuel program).1 = _
  rw [bulk_exact,run_window]

end Sods.WriteSeries

#print axioms Sods.WriteSeries.bulk_exact
#print axioms Sods.WriteSeries.denied_prefix
#print axioms Sods.WriteSeries.funded_cut_exact

namespace Sods.WriteSeries

variable {B : Type}

def FirstFailure (allowed : Nat → Bool) (base len d : Nat) : Prop :=
  d < len ∧ allowed (base+d) = false ∧ ∀ i<d, allowed (base+i) = true

theorem firstDenied_iff (allowed : Nat → Bool) (base len d : Nat) :
    firstDenied allowed base len = some d ↔ FirstFailure allowed base len d := by
  induction len generalizing base d with
  | zero => simp [firstDenied,FirstFailure]
  | succ len ih =>
    by_cases permit : allowed base = true
    · cases d with
      | zero =>
        rw [firstDenied,if_pos permit]
        cases firstDenied allowed (base+1) len <;> simp [FirstFailure,permit]
      | succ d =>
        rw [firstDenied,if_pos permit]
        have shift : (firstDenied allowed (base+1) len |>.map (·+1)) = some (d+1) ↔
            firstDenied allowed (base+1) len = some d := by
          cases firstDenied allowed (base+1) len <;> simp
        rw [shift,ih]
        unfold FirstFailure
        have address : base+1+d = base+(d+1) := by omega
        rw [address]
        constructor
        · rintro ⟨bound,miss,before⟩
          refine ⟨by omega,miss,?_⟩
          intro i hi
          cases i with
          | zero => simpa only [Nat.add_zero] using permit
          | succ i =>
            have same : base+(i+1) = base+1+i := by omega
            rw [same]
            exact before i (by omega)
        · rintro ⟨bound,miss,before⟩
          refine ⟨by omega,miss,?_⟩
          intro i hi
          have same : base+1+i = base+(i+1) := by omega
          rw [same]
          exact before (i+1) (by omega)
    · have denied : allowed base = false := by cases h : allowed base <;> simp_all
      rw [firstDenied,if_neg permit]
      constructor
      · intro found
        have eq : d=0 := by simpa using found.symm
        subst d
        simp [FirstFailure,denied]
      · rintro ⟨bound,miss,before⟩
        by_cases eq : d=0
        · simp [eq]
        · have fail := before 0 (by omega)
          simp [denied] at fail

private theorem width_cons (bytes : List B) (rest : Blocks B) :
    width (bytes::rest) = bytes.length + width rest := by simp [width]

private theorem width_append (left right : Blocks B) :
    width (left++right) = width left+width right := by simp [width]

private theorem locate_before (left right : Blocks B) (d : Nat) (inside : d < width left) :
    locate (left++right) d = locate left d := by
  induction left generalizing d with
  | nil => simp [width] at inside
  | cons b rest ih =>
    rw [width_cons] at inside
    by_cases direct : d < b.length
    · simp [locate,direct]
    · have there : d-b.length < width rest := by omega
      simp [locate,direct,ih _ there]

private theorem locate_after (left right : Blocks B) (d : Nat) (past : width left ≤ d) :
    locate (left++right) d =
      (locate right (d-width left)).map (fun j => left.length+j) := by
  induction left generalizing d with
  | nil => simp [width]
  | cons b rest ih =>
    rw [width_cons] at past
    have beyond : ¬d < b.length := by omega
    have there : width rest ≤ d-b.length := by omega
    have index : d-b.length-width rest = d-width (b::rest) := by rw [width_cons]; omega
    simp only [List.cons_append,locate,if_neg beyond,ih _ there,index,Option.map_map,List.length_cons]
    cases locate right (d-width (b::rest)) <;>
      simp [Function.comp_def,Nat.add_comm,Nat.add_assoc]

def repeated (stores : Blocks B) : Nat → Blocks B
  | 0 => []
  | n+1 => stores ++ repeated stores n

theorem repeated_width (stores : Blocks B) (n : Nat) :
    width (repeated stores n) = n*width stores := by
  induction n with
  | zero => simp [repeated,width]
  | succ n ih => rw [repeated,width_append,ih,Nat.succ_mul,Nat.add_comm]

private theorem repeated_count (stores : Blocks B) (n : Nat) :
    (repeated stores n).length = n*stores.length := by
  induction n with
  | zero => simp [repeated]
  | succ n ih => rw [repeated,List.length_append,ih,Nat.succ_mul,Nat.add_comm]

private theorem repeated_add (stores : Blocks B) (a b : Nat) :
    repeated stores (a+b) = repeated stores a ++ repeated stores b := by
  induction a with
  | zero => simp [repeated]
  | succ a ih => rw [Nat.succ_add,repeated,ih,repeated,List.append_assoc]

/-- Divide by the positive stride for the lap; only then locate the store
inside one shape. The reference repeated list need not be materialized. -/
theorem repeated_location (stores : Blocks B) (laps d : Nat)
    (stride : 0 < width stores) (inside : d < laps*width stores) :
    locate (repeated stores laps) d =
      (locate stores (d % width stores)).map (fun j => (d / width stores)*stores.length+j) := by
  let q := d/width stores
  have inLap : q < laps := (Nat.div_lt_iff_lt_mul stride).mpr inside
  have prior : q*width stores ≤ d := by
    have shape := Nat.div_add_mod d (width stores)
    rw [Nat.mul_comm] at shape
    change q*width stores + d % width stores = d at shape
    omega
  have residual : d-q*width stores = d % width stores := by
    have shape := Nat.div_add_mod d (width stores)
    rw [Nat.mul_comm] at shape
    change q*width stores + d % width stores = d at shape
    omega
  have splits : laps = q + ((laps-q-1)+1) := by omega
  conv => lhs; rw [splits]
  rw [repeated_add,repeated,locate_after _ _ _ (by rwa [repeated_width]),repeated_width,
    residual,locate_before _ _ _ (Nat.mod_lt d stride),repeated_count]

end Sods.WriteSeries

#print axioms Sods.WriteSeries.firstDenied_iff
#print axioms Sods.WriteSeries.repeated_location

namespace Sods.WriteSeries

variable {B G : Type}

/-- The published half-open prefix ends before the failed store. In
particular a permission fault on its second byte does not publish its
first byte. Source order, not physical byte order, defines the counts. -/
theorem exact_denial_cut (allowed : Nat → Bool) (term : Terminal G) (base : Nat)
    (m : Memory B) (stores : Blocks B) (d : Nat)
    (witness : FirstFailure allowed base (width stores) d) :
    ∃ j, Contains stores j d ∧
      (runWindow allowed term base m stores).reason = .denied (base+d) ∧
      (runWindow allowed term base m stores).attempted = j+1 ∧
      (runWindow allowed term base m stores).retired = j ∧
      (runWindow allowed term base m stores).memory = put m base (stores.take j).flatten ∧
      ∀ address, base+width (stores.take j) ≤ address →
        (runWindow allowed term base m stores).memory address = m address := by
  obtain ⟨j,hit⟩ := locate_total stores d witness.1
  have position := (locate_iff _ _ _).mp hit
  have first := (firstDenied_iff _ _ _ _).mpr witness
  obtain ⟨memory,attempted,retired,reason⟩ := denied_prefix allowed term base m stores d j first position
  refine ⟨j,position,reason,attempted,retired,memory,?_⟩
  intro address beyond
  rw [memory]
  exact unchanged_from_end _ _ _ _ beyond

/-! Checks at the real semantic boundaries of this model, not just at an
end-state example. The denied byte is 13; address 12 is allowed but lies
inside the same failed two-plus-one-byte store. -/
private def exampleAllows (address : Nat) : Bool := address != 13

private def exampleProgram : List (Action Nat Nat) :=
  [.store [5,6],.store [7,8,9],.guard 99]

private def guardFirst : List (Action Nat Nat) :=
  [.store [5,6],.guard 99,.store [7,8,9]]

private def observe (c : Cut Nat Nat) : List Nat :=
  let stop := match c.reason with
    | .normal .finished => 1
    | .normal .budget => 2
    | .normal (.guard tag) => tag
    | .denied address => 100+address
  [c.attempted,c.retired,stop,c.memory 10,c.memory 11,c.memory 12,c.memory 13]

example : observe (run exampleAllows 1 10 (fun _ => 0) exampleProgram) = [1,1,2,5,6,0,0] := by
  decide

example : observe (run exampleAllows 3 10 (fun _ => 0) exampleProgram) = [2,1,113,5,6,0,0] := by
  decide

example : observe (run exampleAllows 1 10 (fun _ => 0) guardFirst) = [1,1,2,5,6,0,0] := by
  decide

example : observe (run exampleAllows 2 10 (fun _ => 0) guardFirst) = [2,2,99,5,6,0,0] := by
  decide

example : locate (repeated [[1,2],[3,4,5]] 8) 23 = some 9 := by
  decide

end Sods.WriteSeries

#print axioms Sods.WriteSeries.exact_denial_cut
