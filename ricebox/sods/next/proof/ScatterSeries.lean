import Std.Tactic

/-!
# Bounded scatter: affordable prefix and right-biased publication

A prepared record carries its actual positive source-effect cost. The
checked first-event horizon is applied before locating a payable prefix.
The algebra below does not authorize eager reading of values. Lookups of
key/value or permission are explicit effects in the second part.
-/
namespace Sods.ScatterSeries

def prefixCost (costs : List Nat) (n : Nat) : Nat := (costs.take n).sum

def paid (fuel : Nat) : List Nat → Nat
  | [] => 0
  | c::tail => if c ≤ fuel then 1+paid (fuel-c) tail else 0

def Funded (costs : List Nat) (fuel n : Nat) : Prop :=
  n ≤ costs.length ∧ prefixCost costs n ≤ fuel ∧
    (n < costs.length → fuel < prefixCost costs (n+1))

/-- This is the exact upper-bound criterion after clipping, in both
directions. No data guesses, fixed per-record costs, or stride packing. -/
theorem paid_iff (costs : List Nat) (fuel n : Nat) :
    paid fuel costs = n ↔ Funded costs fuel n := by
  induction costs generalizing fuel n with
  | nil => simp [paid,Funded,prefixCost,eq_comm]
  | cons c tail ih =>
    cases n with
    | zero =>
      by_cases h : c ≤ fuel
      · simp [paid,h,Funded,prefixCost] <;> omega
      · simp [paid,h,Funded,prefixCost] <;> omega
    | succ n =>
      by_cases h : c ≤ fuel
      · simp only [paid,h,if_true,Nat.add_comm 1, Nat.succ.injEq,ih,
          Funded,prefixCost,List.length_cons,List.take_succ_cons,List.sum_cons]
        omega
      · simp [paid,h,Funded,prefixCost] <;> omega

theorem funded_unique (costs : List Nat) (fuel i j : Nat)
    (a : Funded costs fuel i) (b : Funded costs fuel j) : i=j :=
  ((paid_iff _ _ _).mpr a).symm.trans ((paid_iff _ _ _).mpr b)

private theorem prefix_next {costs : List Nat} {n : Nat} (bound : n < costs.length) :
    prefixCost costs (n+1) = prefixCost costs n + costs[n] := by
  unfold prefixCost
  rw [List.take_succ_eq_append_getElem bound]
  have sum_one (xs : List Nat) (v : Nat) : (xs++[v]).sum = xs.sum+v := by
    induction xs with
    | nil => simp
    | cons a xs ih => simp [ih,Nat.add_assoc]
  exact sum_one _ _

theorem paid_remainder {costs : List Nat} {fuel n : Nat}
    (h : Funded costs fuel n) (more : n < costs.length) :
    fuel-prefixCost costs n < costs[n] := by
  have next := prefix_next more
  have upto := h.2.1
  have after := h.2.2 more
  omega

/-- When each record is positive, cumulative boundaries are strictly
increasing. With the already-built index, ordinary upper_bound applies. -/
theorem prefix_strict {costs : List Nat} {n : Nat}
    (bound : n < costs.length) (positive : ∀ c ∈ costs, 0<c) :
    prefixCost costs n < prefixCost costs (n+1) := by
  have v := positive costs[n] (List.getElem_mem ..)
  rw [prefix_next bound]
  omega

abbrev Patch (K V : Type) := K → Option V

def empty : Patch K V := fun _ => none

def overlay (before after : Patch K V) : Patch K V :=
  fun k => (after k).or (before k)

theorem overlay_assoc (a b c : Patch K V) :
    overlay (overlay a b) c = overlay a (overlay b c) := by
  funext k
  unfold overlay
  cases c k <;> cases b k <;> rfl

@[simp] theorem overlay_empty_right (p : Patch K V) : overlay p empty = p := by
  funext k; rfl

@[simp] theorem overlay_empty_left (p : Patch K V) : overlay empty p = p := by
  funext k; unfold overlay empty; cases p k <;> rfl

def single [DecidableEq K] (key : K) (value : V) : Patch K V :=
  fun k => if k=key then some value else none

def collect : List (Patch K V) → Patch K V
  | [] => empty
  | p::rest => overlay p (collect rest)

theorem combine (a b : List (Patch K V)) :
    collect (a++b) = overlay (collect a) (collect b) := by
  induction a with
  | nil => exact (overlay_empty_left _).symm
  | cons p rest ih =>
    simp only [List.cons_append,collect,ih]
    exact (overlay_assoc _ _ _).symm

theorem apply_in_order (initial : Patch K V) (patches : List (Patch K V)) :
    patches.foldl overlay initial = overlay initial (collect patches) := by
  induction patches generalizing initial with
  | nil => simp [collect]
  | cons p rest ih => simpa only [List.foldl_cons,collect,overlay_assoc] using ih (overlay initial p)

/-- Define the latest present value independently as first present in
reverse source order. No match means the original cell is unchanged. -/
def lastWrite (xs : List (Patch K V)) (k : K) : Option V :=
  xs.reverse.findSome? (fun p => p k)

theorem collect_is_last (xs : List (Patch K V)) (k : K) : collect xs k = lastWrite xs k := by
  induction xs with
  | nil => rfl
  | cons p rest ih =>
    simp [collect,lastWrite,List.reverse_cons,List.findSome?_append,overlay,lastWrite] at *
    rw [ih]

end Sods.ScatterSeries

#print axioms Sods.ScatterSeries.paid_iff
#print axioms Sods.ScatterSeries.paid_remainder
#print axioms Sods.ScatterSeries.prefix_strict
#print axioms Sods.ScatterSeries.overlay_assoc
#print axioms Sods.ScatterSeries.collect_is_last

/-! No actual key, value, or permission is read for an unfunded effect.
A snapshot here means stable, independent sources for the whole admitted
prefix, not permission to eagerly inspect them. All access attempts are
in the returned trace. Unsupported aliasing is not a seriality result. -/
namespace Sods.ScatterSeries

inductive Route (K : Type) where
  | terminate
  | ignore
  | write (target : K)

structure Timing where
  afterKey : Nat
  ignoreRest : Nat
  beforeValue : Nat
  beforeWrite : Nat
  afterWrite : Nat

def Timing.terminateCost (t : Timing) : Nat := 1+t.afterKey
def Timing.ignoreCost (t : Timing) : Nat := t.terminateCost+t.ignoreRest
def Timing.valueIndex (t : Timing) : Nat := t.terminateCost+t.beforeValue
def Timing.writeIndex (t : Timing) : Nat := t.valueIndex+1+t.beforeWrite
def Timing.writeCost (t : Timing) : Nat := t.writeIndex+1+t.afterWrite

inductive Touch (K : Type) where
  | key (index : Nat)
  | value (index : Nat)
  | write (target : K)
  deriving DecidableEq

inductive Boundary (E : Type) where
  | budget
  | next
  | terminal
  | denied (why : E)
  deriving DecidableEq

structure Receipt (K V E : Type) where
  attempted : Nat
  retired : Nat
  touches : List (Touch K)
  writes : List (K × V)
  stop : Boundary E
  deriving DecidableEq

def Receipt.close (stop : Boundary E) : Receipt K V E := ⟨0,0,[],[],stop⟩

def Receipt.charge (n : Nat) (r : Receipt K V E) : Receipt K V E :=
  ⟨n+r.attempted,n+r.retired,r.touches,r.writes,r.stop⟩

def Receipt.observe (touch : Touch K) (r : Receipt K V E) : Receipt K V E :=
  ⟨1+r.attempted,1+r.retired,touch::r.touches,r.writes,r.stop⟩

def Receipt.deny (touch : Touch K) (why : E) : Receipt K V E :=
  ⟨1,0,[touch],[],.denied why⟩

structure Snapshot (K V E : Type) where
  key : Nat → Except E K
  value : Nat → Except E V
  mayWrite : K → Except E Unit

/-- This is the semantics of a record's *ordered effects*, not x86. A
continuation cannot be selected before the preceding funded response. -/
inductive Script (K V : Type) where
  | done
  | halt
  | spend (cost : Nat) (next : Script K V)
  | key (index : Nat) (after : K → Script K V)
  | value (index : Nat) (after : V → Script K V)
  | write (target : K) (value : V) (next : Script K V)

def runScript (io : Snapshot K V E) (fuel : Nat) : Script K V → Receipt K V E
  | .done => .close .next
  | .halt => .close .terminal
  | .spend cost rest =>
    if cost ≤ fuel then (runScript io (fuel-cost) rest).charge cost
    else (Receipt.close .budget).charge fuel
  | .key i rest =>
    match fuel with
    | 0 => .close .budget
    | n+1 =>
      match io.key i with
      | .error why => .deny (.key i) why
      | .ok k => (runScript io n (rest k)).observe (.key i)
  | .value i rest =>
    match fuel with
    | 0 => .close .budget
    | n+1 =>
      match io.value i with
      | .error why => .deny (.value i) why
      | .ok v => (runScript io n (rest v)).observe (.value i)
  | .write key val rest =>
    match fuel with
    | 0 => .close .budget
    | n+1 =>
      match io.mayWrite key with
      | .error why => .deny (.write key) why
      | .ok _ =>
        let out := (runScript io n rest).observe (.write key)
        { out with writes := (key,val)::out.writes }

def script (timing : Timing) (classify : K → Route K) (record : Nat) : Script K V :=
  .key record fun key =>
    .spend timing.afterKey <|
      match classify key with
      | .terminate => .halt
      | .ignore => .spend timing.ignoreRest .done
      | .write key =>
        .spend timing.beforeValue <| .value record fun value =>
          .spend timing.beforeWrite <|
            .write key value (.spend timing.afterWrite .done)

/-- An ignored record can never report a denied value, even if its
uncharged value address is actually inaccessible. -/
theorem ignore_does_not_read_value (io : Snapshot K V E) (t : Timing)
    (classify : K → Route K) (record fuel : Nat) (key : K)
    (read : io.key record = .ok key) (ignored : classify key = .ignore) :
    (runScript io fuel (script t classify record)).touches =
      if fuel=0 then [] else [.key record] := by
  cases fuel with
  | zero => rfl
  | succ f =>
    have positive : f+1 ≠ 0 := by omega
    simp only [script,runScript,read,ignored,if_neg positive]
    split
    · split <;> rfl
    · rfl

/-- Exact-threshold result even when the recorded value is a permission
error: if it is outside the paid cut, the failure is not observed. -/
theorem unfunded_does_not_read_value (io : Snapshot K V E) (t : Timing)
    (classify : K → Route K) (record fuel : Nat) (key target : K)
    (read : io.key record = .ok key) (selected : classify key = .write target)
    (small : fuel ≤ t.valueIndex) :
    (runScript io fuel (script t classify record)).touches =
      if fuel=0 then [] else [.key record] := by
  cases fuel with
  | zero => rfl
  | succ f =>
    unfold Timing.valueIndex Timing.terminateCost at small
    simp only [script,runScript,read,selected]
    by_cases keyReady : t.afterKey ≤ f
    · simp only [if_pos keyReady]
      by_cases beforeValue : t.beforeValue ≤ f-t.afterKey
      · have none : f-t.afterKey-t.beforeValue = 0 := by omega
        simp [if_pos beforeValue,none,runScript,Receipt.charge,Receipt.observe,Receipt.close]
      · simp [if_neg beforeValue,Receipt.charge,Receipt.observe,Receipt.close]
    · simp [if_neg keyReady,Receipt.charge,Receipt.observe,Receipt.close]

/-- Once the value read is actually funded, its first denial consumes one
attempt but retires neither that load nor its later potential store. -/
theorem funded_denied_value (io : Snapshot K V E) (t : Timing)
    (classify : K → Route K) (record remainder : Nat) (key target : K) (why : E)
    (read : io.key record = .ok key) (selected : classify key = .write target)
    (denied : io.value record = .error why) :
    runScript io (t.valueIndex+1+remainder) (script t classify record) =
      ⟨t.valueIndex+1,t.valueIndex,[.key record,.value record],[],.denied why⟩ := by
  unfold Timing.valueIndex Timing.terminateCost
  have funding : 1+t.afterKey+t.beforeValue+1+remainder =
      (t.afterKey+t.beforeValue+1+remainder)+1 := by omega
  rw [funding]
  simp only [script, runScript, read, selected]
  have keyReady : t.afterKey ≤ t.afterKey+t.beforeValue+1+remainder := by omega
  have before : t.beforeValue ≤ t.afterKey+t.beforeValue+1+remainder-t.afterKey := by omega
  have remains : t.afterKey+t.beforeValue+1+remainder-t.afterKey-t.beforeValue = remainder+1 := by omega
  simp only [if_pos keyReady,if_pos before,remains,runScript,denied,
    Receipt.charge,Receipt.observe,Receipt.deny]
  have use : 1+(t.afterKey+(t.beforeValue+1)) = 1+t.afterKey+t.beforeValue+1 := by omega
  have retire : 1+(t.afterKey+t.beforeValue) = 1+t.afterKey+t.beforeValue := by omega
  simp only [Nat.add_zero,use,retire]

end Sods.ScatterSeries

#print axioms Sods.ScatterSeries.ignore_does_not_read_value
#print axioms Sods.ScatterSeries.unfunded_does_not_read_value
#print axioms Sods.ScatterSeries.funded_denied_value

namespace Sods.ScatterSeries

def Receipt.continues (r : Receipt K V E) : Bool :=
  match r.stop with | .next => true | _ => false

/-- Keep the complete observed receipts through the first event, including
that receipt; the event can only become visible when its cost is paid. -/
def clip : List (Receipt K V E) → List (Receipt K V E)
  | [] => []
  | r::rest => r :: (if r.continues then clip rest else [])

def completeReference (fuel : Nat) : List (Receipt K V E) → List (Receipt K V E)
  | [] => []
  | r::rest =>
    if r.attempted ≤ fuel then
      r :: (if r.continues then completeReference (fuel-r.attempted) rest else [])
    else []

def completeSummary (fuel : Nat) (observed : List (Receipt K V E)) : List (Receipt K V E) :=
  let available := clip observed
  available.take (paid fuel (available.map Receipt.attempted))

/-- This computes the whole-record prefix and does not contain an eager
observation of the remainder. At most the next script needs a funded cut. -/
theorem complete_exact (fuel : Nat) (observed : List (Receipt K V E)) :
    completeReference fuel observed = completeSummary fuel observed := by
  induction observed generalizing fuel with
  | nil => rfl
  | cons r rest ih =>
    by_cases funded : r.attempted≤fuel
    · by_cases next : r.continues = true
      · simp [completeReference,completeSummary,clip,paid,funded,next,ih,Nat.add_comm 1]
      · simp [completeReference,completeSummary,clip,paid,funded,next]
    · simp [completeReference,completeSummary,clip,paid,funded]

def writesOf (observed : List (Receipt K V E)) : List (K × V) :=
  observed.flatMap Receipt.writes

def cells [DecidableEq K] (ws : List (K × V)) : List (Patch K V) :=
  ws.map (fun (key,val) => single key val)

def sequentialPublication [DecidableEq K] (initial : Patch K V)
    (observed : List (Receipt K V E)) : Patch K V :=
  (writesOf observed).foldl (fun mem kv => overlay mem (single kv.1 kv.2)) initial

/-- Final memory from completed receipts plus the *actual* receipt of the
one partial script. A write in a partially retired record counts if and
only if that write effect itself completed. No assumed record atomicity. -/
theorem scatter_cut_exact [DecidableEq K] (initial : Patch K V) (fuel : Nat)
    (observed : List (Receipt K V E)) (trailing : List (Receipt K V E)) (key : K) :
    sequentialPublication initial (completeReference fuel observed ++ trailing) key =
      (lastWrite (cells (writesOf (completeSummary fuel observed ++ trailing))) key).or
        (initial key) := by
  rw [complete_exact]
  let committed := writesOf (completeSummary fuel observed ++ trailing)
  change committed.foldl (fun mem kv => overlay mem (single kv.1 kv.2)) initial key =
    (lastWrite (cells committed) key).or (initial key)
  have eq := congrFun (apply_in_order initial (cells committed)) key
  simp only [cells,List.foldl_map,overlay,collect_is_last] at eq
  simpa only [cells] using eq

-- Generic model fixtures exercise the distinguishing boundaries. The
-- shape has whole-route costs 3/6/9, not exact x86 silent-position evidence.
private def auxProfile : Timing := ⟨2,3,3,1,0⟩
private def auxRoute (key : Nat) : Route Nat :=
  if key = 0 then .terminate else if key ≤ 31 then .write key else .ignore

private def testSnapshot : Snapshot Nat Nat Nat where
  key i := if i = 0 then .ok 123 else if i = 1 then .ok 9 else .ok 0
  value i := if i = 1 then .ok 0x198 else .error 101
  mayWrite _ := .ok ()

private def failValue : Snapshot Nat Nat Nat :=
  { testSnapshot with value := fun _ => .error 207 }

private def failWrite : Snapshot Nat Nat Nat :=
  { testSnapshot with mayWrite := fun _ => .error 301 }

example : [auxProfile.terminateCost,auxProfile.ignoreCost,auxProfile.writeCost] = [3,6,9] := by decide
example : runScript testSnapshot 6 (script auxProfile auxRoute 0) =
  ⟨6,6,[.key 0],[],.next⟩ := by decide
example : runScript testSnapshot 3 (script auxProfile auxRoute 2) =
  ⟨3,3,[.key 2],[],.terminal⟩ := by decide
example : runScript failValue 6 (script auxProfile auxRoute 1) =
  ⟨6,6,[.key 1],[],.budget⟩ := by decide
example : runScript failValue 7 (script auxProfile auxRoute 1) =
  ⟨7,6,[.key 1,.value 1],[],.denied 207⟩ := by decide
example : runScript failWrite 8 (script auxProfile auxRoute 1) =
  ⟨8,8,[.key 1,.value 1],[],.budget⟩ := by decide
example : runScript failWrite 9 (script auxProfile auxRoute 1) =
  ⟨9,8,[.key 1,.value 1,.write 9],[],.denied 301⟩ := by decide
example : runScript testSnapshot 9 (script auxProfile auxRoute 1) =
  ⟨9,9,[.key 1,.value 1,.write 9],[(9,0x198)],.next⟩ := by decide

private def records : List (Receipt Nat Nat Nat) :=
  [runScript testSnapshot 9 (script auxProfile auxRoute 1),
   runScript testSnapshot 6 (script auxProfile auxRoute 0),
   runScript testSnapshot 3 (script auxProfile auxRoute 2),
   runScript testSnapshot 9 (script auxProfile auxRoute 1)]

example : (completeSummary 100 records).length = 3 := by decide
example : (completeSummary 16 records).length = 2 := by decide
example : (completeSummary 18 records).length = 3 := by decide
example : collect (cells ([(9,7),(10,8),(9,11)] : List (Nat×Nat))) 9 = some 11 := by decide

end Sods.ScatterSeries

#print axioms Sods.ScatterSeries.complete_exact
#print axioms Sods.ScatterSeries.scatter_cut_exact

namespace Sods.ScatterSeries

def costsOf (observed : List (Receipt K V E)) : List Nat :=
  (clip observed).map Receipt.attempted

/-- The next record is supplied only when it lies inside the first-event
horizon. Not finding a next record cannot authorize any further query. -/
def nextSlice (fuel : Nat) (observed : List (Receipt K V E)) : Option (Nat×Nat) :=
  let costs := costsOf observed
  let done := paid fuel costs
  if done < costs.length then some (done,fuel-prefixCost costs done) else none

theorem nextSlice_exact (fuel : Nat) (observed : List (Receipt K V E))
    (done remain : Nat) :
    nextSlice fuel observed = some (done,remain) →
      ∃ next : done < (costsOf observed).length,
        Funded (costsOf observed) fuel done ∧
        remain = fuel-prefixCost (costsOf observed) done ∧
        remain < (costsOf observed)[done] := by
  unfold nextSlice
  dsimp only
  split
  · intro eq
    cases eq
    have paidProof := (paid_iff (costsOf observed) fuel
      (paid fuel (costsOf observed))).mp rfl
    rename_i more
    exact ⟨more,paidProof,rfl,paid_remainder paidProof more⟩
  · intro eq
    cases eq

theorem no_next_when_horizon_paid (fuel : Nat) (observed : List (Receipt K V E))
    (all : paid fuel (costsOf observed) = (costsOf observed).length) :
    nextSlice fuel observed = none := by
  simp [nextSlice,all]

def evaluateTail (io : Snapshot K V E) (t : Timing) (classify : K → Route K)
    (first fuel : Nat) (observed : List (Receipt K V E)) : List (Receipt K V E) :=
  match nextSlice fuel observed with
  | none => []
  | some (done,remain) => [runScript io remain (script t classify (first+done))]

/-- Composition on the declared observed receipts and one funded source
script. The time at which observed receipts become available, and the
authority to move queries earlier, are independent obligations. -/
theorem scheduled_scatter_exact [DecidableEq K] (initial : Patch K V)
    (io : Snapshot K V E) (t : Timing) (classify : K → Route K)
    (first fuel : Nat) (observed : List (Receipt K V E)) (target : K) :
    let suffix := evaluateTail io t classify first fuel observed
    sequentialPublication initial (completeReference fuel observed ++ suffix) target =
      (lastWrite (cells (writesOf (completeSummary fuel observed ++ suffix))) target).or
        (initial target) := by
  exact scatter_cut_exact initial fuel observed (evaluateTail io t classify first fuel observed) target

/-- Equal destination addresses are not inherently sequential. A later
write supersedes the earlier one in the final patch, even for different
values. This does not erase an intermediate read or per-write observations. -/
theorem last_destination_wins [DecidableEq K] (initial : Patch K V)
    (key : K) (first last : V) :
    overlay (overlay initial (single key first)) (single key last) =
      overlay initial (single key last) := by
  funext cell
  by_cases same : cell = key <;> simp [overlay,single,same]

theorem record_no_wrap (base stride record offset : Nat)
    (fits : base+stride*record+offset < 2^64) :
    (BitVec.ofNat 64 base + BitVec.ofNat 64 stride * BitVec.ofNat 64 record +
      BitVec.ofNat 64 offset).toNat = base+stride*record+offset := by
  rw [←BitVec.ofNat_mul,←BitVec.ofNat_add,←BitVec.ofNat_add,BitVec.toNat_ofNat,Nat.mod_eq_of_lt fits]

end Sods.ScatterSeries

#print axioms Sods.ScatterSeries.nextSlice_exact
#print axioms Sods.ScatterSeries.scheduled_scatter_exact
#print axioms Sods.ScatterSeries.last_destination_wins
#print axioms Sods.ScatterSeries.record_no_wrap
