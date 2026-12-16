import ReadWindow

namespace Sods.TrailingStore
open Sods.ReadWindow

variable {S A R E M V PC : Type}

/-- One already-authorized owner transaction. Error has no replacement
memory. The abstract primitive imposes no architectural fault encoding. -/
abbrev Writer (M A V E : Type) := M → A → V → Except E M

inductive Boundary (E : Type) where
  | budget
  | readDenied (why : E)
  | writeDenied (why : E)
  | finished

structure Result (S M A R E PC : Type) where
  state : S
  memory : M
  rip : PC
  used : Nat
  retired : Nat
  reads : List A
  rawReplies : List R
  storeAttempt : Option A
  stop : Boundary E

/-- Ranks and observations of the pure/read prefix remain live even if
the trailing store denies. The store deliberately never rewrites S;
the source supplies separate architectural PCs before and after it. -/
def appendStore (write : Writer M A V E) (entryPC successorPC : S → PC)
    (project : S → List R → A × V) (old : M) (fuel : Nat) (prefixCut : Cut S A R E) :
    Result S M A R E PC :=
  let view := prefixCut.state
  let r := prefixCut.receipt
  let initial : Result S M A R E PC :=
    ⟨view,old,entryPC view,r.used,r.retired,r.attempted,r.inputs,none,.budget⟩
  match r.stop with
  | .budget => initial
  | .denied why => { initial with stop := .readDenied why }
  | .endScope =>
    if r.used < fuel then
      let (address,value) := project view r.inputs
      match write old address value with
      | .error why => { initial with
          used := r.used+1, storeAttempt := some address, stop := .writeDenied why }
      | .ok updated => { initial with
          memory := updated, rip := successorPC view, used := r.used+1,
          retired := r.retired+1, storeAttempt := some address, stop := .finished }
    else initial

def reference (read : M → Reader A R E) (write : Writer M A V E)
    (entryPC successorPC : S → PC) (project : S → List R → A × V)
    (old : M) (code : List (Effect S A R)) (fuel : Nat) (s : S) :
    Result S M A R E PC :=
  appendStore write entryPC successorPC project old fuel (run (read old) code fuel s)

def staged (read : M → Reader A R E) (write : Writer M A V E)
    (entryPC successorPC : S → PC) (project : S → List R → A × V)
    (old : M) (footprint : Footprint A) (fuel : Nat) (restore : Nat → List R → S) :
    Result S M A R E PC :=
  let receipt := acquire (read old) footprint fuel
  appendStore write entryPC successorPC project old fuel
    ⟨restore receipt.retired receipt.inputs, receipt⟩

theorem composition_exact (read : M → Reader A R E) (write : Writer M A V E)
    (entryPC successorPC : S → PC) (project : S → List R → A × V)
    (old : M) {code : List (Effect S A R)} {footprint : Footprint A} {s : S}
    (cover : Covers s code footprint) (fuel : Nat) (restore : Nat → List R → S)
    (exact : ∀ k inputs, restore k inputs = replayPrefix code k s inputs) :
    staged read write entryPC successorPC project old footprint fuel restore =
      reference read write entryPC successorPC project old code fuel s := by
  unfold staged reference
  rw [closed_cut_exact (read old) cover restore exact fuel]

/-- End of the prefix implies precisely its full retirement rank; this
also identifies the earliest possible funded trailing store. -/
theorem end_rank (reader : Reader A R E) (code : List (Effect S A R)) (s : S) (fuel : Nat)
    (done : (run reader code fuel s).receipt.stop = .endScope) :
    (run reader code fuel s).receipt.used = code.length ∧
      (run reader code fuel s).receipt.retired = code.length := by
  induction code generalizing s fuel with
  | nil => exact ⟨rfl,rfl⟩
  | cons effect rest ih =>
    cases fuel with
    | zero => cases effect <;> simp [run, Receipt.pure] at done
    | succ fuel =>
      cases effect with
      | quiet step =>
        simp only [run,Receipt.quiet] at done ⊢
        obtain ⟨used,retired⟩ := ih (step s) fuel done
        simp [used,retired]
      | read address install =>
        simp only [run] at done ⊢
        cases r : reader (address s) with
        | error e => simp [r,Receipt.denied] at done
        | ok input =>
          simp only [r,Receipt.read] at done ⊢
          obtain ⟨used,retired⟩ := ih (install s input) fuel done
          simp [used,retired]

theorem no_unpaid_store (write : Writer M A V E) (entryPC successorPC : S → PC)
    (project : S → List R → A × V) (old : M) (fuel : Nat) (cut : Cut S A R E)
    (notPaid : fuel ≤ cut.receipt.used) :
    (appendStore write entryPC successorPC project old fuel cut).storeAttempt = none := by
  have h := Nat.not_lt_of_ge notPaid
  cases stop : cut.receipt.stop <;> simp [appendStore,stop,h]

theorem zero_store_absent (write : Writer M A V E) (entryPC successorPC : S → PC)
    (project : S → List R → A × V) (old : M) (cut : Cut S A R E) :
    (appendStore write entryPC successorPC project old 0 cut).storeAttempt = none :=
  no_unpaid_store write entryPC successorPC project old 0 cut (Nat.zero_le _)

theorem earlier_denial_blocks_store (write : Writer M A V E) (entryPC successorPC : S → PC)
    (project : S → List R → A × V) (old : M) (fuel : Nat) (cut : Cut S A R E)
    (why : E) (blocked : cut.receipt.stop = .denied why) :
    appendStore write entryPC successorPC project old fuel cut =
      ⟨cut.state,old,entryPC cut.state,cut.receipt.used,cut.receipt.retired,
        cut.receipt.attempted,cut.receipt.inputs,none,.readDenied why⟩ := by
  simp [appendStore,blocked]

theorem store_denial_exact (write : Writer M A V E) (entryPC successorPC : S → PC)
    (project : S → List R → A × V) (old : M) (fuel : Nat) (cut : Cut S A R E)
    (done : cut.receipt.stop = .endScope) (funded : cut.receipt.used < fuel)
    (address : A) (value : V) (projection : project cut.state cut.receipt.inputs = (address,value))
    (why : E) (denied : write old address value = .error why) :
    appendStore write entryPC successorPC project old fuel cut =
      ⟨cut.state,old,entryPC cut.state,cut.receipt.used+1,cut.receipt.retired,
        cut.receipt.attempted,cut.receipt.inputs,some address,.writeDenied why⟩ := by
  simp [appendStore,done,funded,projection,denied]

theorem store_success_exact (write : Writer M A V E) (entryPC successorPC : S → PC)
    (project : S → List R → A × V) (old : M) (fuel : Nat) (cut : Cut S A R E)
    (done : cut.receipt.stop = .endScope) (funded : cut.receipt.used < fuel)
    (address : A) (value : V) (projection : project cut.state cut.receipt.inputs = (address,value))
    (updated : M) (allowed : write old address value = .ok updated) :
    appendStore write entryPC successorPC project old fuel cut =
      ⟨cut.state,updated,successorPC cut.state,cut.receipt.used+1,cut.receipt.retired+1,
        cut.receipt.attempted,cut.receipt.inputs,some address,.finished⟩ := by
  simp [appendStore,done,funded,projection,allowed]

/-- Allowed source/destination alias: the initial read must precede the
store. An observer routed to the new owner memory sees a different word. -/
theorem alias_order_witness :
    let read : Nat → Reader Unit Nat Unit := fun m _ => .ok m
    let write : Writer Nat Unit Nat Unit := fun _ _ v => .ok v
    let code : List (Effect Nat Unit Nat) := [.read (fun _ => ()) (fun _ r => r)]
    let out := reference read write id (·+1) (fun _ _ => ((),9)) 7 code 2 0
    out.state = 7 ∧ out.memory = 9 ∧ out.rawReplies = [7] ∧
      read out.memory () ≠ .ok 7 := by
  refine ⟨rfl,rfl,rfl,?_⟩
  intro h
  cases h

#print axioms Sods.TrailingStore.composition_exact
#print axioms Sods.TrailingStore.end_rank
#print axioms Sods.TrailingStore.no_unpaid_store
#print axioms Sods.TrailingStore.store_denial_exact
#print axioms Sods.TrailingStore.store_success_exact
#print axioms Sods.TrailingStore.alias_order_witness

end Sods.TrailingStore
