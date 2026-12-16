import BitMatrix

/-!
# One admission for the normalized source, proposed cut, and actual module

The trusted source declares the algebra of its already-normalized, quiet
Word64 effects. The proposed cut cannot change that algebra. Both modes
use one prefix rule, one matrix claim and one exact Wasm-body check. This
verifies a particular cut; it does not model the x86 decoder.
-/
namespace Sods.CutAdmission

abbrev M (n : Nat) := Sods.MatrixTransfer.Matrix 64 (n+1)
abbrev X (n : Nat) := Sods.MatrixTransfer.State 64 (n+1)
abbrev Bytes := Sods.WasmTransfer.Bytes
open Sods.MatrixTransfer (row)

inductive Algebra where
  | affine | linearBits
  deriving DecidableEq

def Algebra.wasm : Algebra → Sods.WasmTransfer.Algebra
  | .affine => .affine
  | .linearBits => .linearBits

def Algebra.unit (e : Algebra) : Sods.WasmTransfer.Word :=
  Sods.WasmTransfer.unit e.wasm

structure Source (n : Nat) where
  algebra : Algebra
  effects : List (M n)

/-- The only algebra-specific inputs to the common composition proof. -/
private structure Transfers (n : Nat) where
  init : M n
  after : M n → M n → M n
  eval : M n → X n → X n
  eval_init : ∀ x, eval init x = x
  eval_after : ∀ later earlier x, eval (after later earlier) x = eval later (eval earlier x)

private def transfers (e : Algebra) (n : Nat) : Transfers n :=
  match e with
  | .affine =>
    ⟨Sods.MatrixTransfer.identity, Sods.MatrixTransfer.after, Sods.MatrixTransfer.apply,
      Sods.MatrixTransfer.apply_identity, Sods.MatrixTransfer.apply_after⟩
  | .linearBits =>
    ⟨Sods.BitMatrix.identity, Sods.BitMatrix.after, Sods.BitMatrix.apply,
      Sods.BitMatrix.apply_identity, Sods.BitMatrix.apply_after⟩

def sourcePrefix {n : Nat} (ops : List (M n)) (pc fuel : Nat) : List (M n) :=
  (ops.drop pc).take fuel

def apply {n : Nat} (e : Algebra) (m : M n) (x : X n) : X n :=
  (transfers e n).eval m x

def compose {n : Nat} (e : Algebra) (ops : List (M n)) : M n :=
  let t := transfers e n
  ops.foldl (fun before later => t.after later before) t.init

def interpret {n : Nat} (e : Algebra) (ops : List (M n)) (x : X n) : X n :=
  ops.foldl (fun old m => apply e m old) x

private theorem fold_refines {n : Nat} (t : Transfers n) (ops : List (M n)) (first : M n) (x : X n) :
    t.eval (ops.foldl (fun before later => t.after later before) first) x =
      ops.foldl (fun old m => t.eval m old) (t.eval first x) := by
  induction ops generalizing first with
  | nil => rfl
  | cons m tail ih =>
    simpa only [List.foldl_cons,t.eval_after] using ih (t.after m first)

theorem compose_refines {n : Nat} (e : Algebra) (ops : List (M n)) (x : X n) :
    apply e (compose e ops) x = interpret e ops x := by
  unfold compose interpret apply
  rw [fold_refines,(transfers e n).eval_init]

/-- Fixed Wasm envelope from the standard import-free one-page, one
`apply(i32,i32,i32)` kernel ABI. This includes the Code section tag;
its length/body are parsed from the submitted bytes. -/
private def framing : Bytes :=
  [0,97,115,109,1,0,0,0, 1,7,1,96,3,127,127,127,0,
   3,2,1,0, 5,4,1,1,1,1, 7,18,2,6,109,101,109,111,114,121,2,0,
   5,97,112,112,108,121,0,0, 10]

private def leb : Nat → Bool → Bytes → Option (Nat × Bytes)
  | 0, _, _ => none
  | _, _, [] => none
  | fuel+1, leading, byte::rest =>
    if byte < 128 then
      if leading || byte != 0 then some (byte,rest) else none
    else if byte < 256 then do
      let (hi,tail) ← leb fuel false rest
      pure ((byte-128)+128*hi,tail)
    else none

/-- Extract exactly one body from the submitted *whole* module. No other
sections, imports, functions, start effects, or trailing bytes are admitted. -/
def codeBody (moduleBytes : Bytes) : Option Bytes := do
  if moduleBytes.take framing.length != framing then none else
    let (sectionLen,code) ← leb 5 true (moduleBytes.drop framing.length)
    if code.length != sectionLen || sectionLen ≥ 2^32 then none else
      let (count,rest) ← leb 5 true code
      if count != 1 then none else
        let (bodyLen,body) ← leb 5 true rest
        if body.length != bodyLen || bodyLen ≥ 2^32 then none else
          some body

def executeModule (a : Sods.WasmTransfer.Arguments) (moduleBytes : Bytes)
    (m : Sods.WasmTransfer.Memory) : Option Sods.WasmTransfer.Frame := do
  let body ← codeBody moduleBytes
  Sods.WasmTransfer.executePayload a body m

def WellFormed {n : Nat} (e : Algebra) (m : M n) : Prop :=
  ∀ j : Fin (n+1), row m (Fin.last n) j = if j = Fin.last n then e.unit else 0

instance {n : Nat} (e : Algebra) (m : M n) : Decidable (WellFormed e m) := by
  unfold WellFormed
  infer_instance

structure Claim (n : Nat) where
  pc : Nat
  fuel : Nat
  matrix : M n
  moduleBytes : Bytes

def Admitted {n : Nat} (source : Source n) (c : Claim n) : Prop :=
  8*(n+1)*(n+3) ≤ 65536 ∧ c.pc ≤ source.effects.length ∧
  (∀ m ∈ source.effects, WellFormed source.algebra m) ∧ WellFormed source.algebra c.matrix ∧
  c.matrix = compose source.algebra (sourcePrefix source.effects c.pc c.fuel) ∧
  codeBody c.moduleBytes = some (Sods.WasmTransfer.bodyPayload source.algebra.wasm (n+1))

instance {n : Nat} (source : Source n) (c : Claim n) : Decidable (Admitted source c) := by
  unfold Admitted
  infer_instance

structure Checked {n : Nat} (source : Source n) (c : Claim n) : Type where
  valid : Admitted source c

/-- The same executable entry checks both source algebras against the
submitted matrix and whole Wasm module. -/
def check {n : Nat} (source : Source n) (c : Claim n) : Option (Checked source c) :=
  if proof : Admitted source c then some ⟨proof⟩ else none

theorem accept_iff {n : Nat} (source : Source n) (c : Claim n) :
    (check source c).isSome = true ↔ Admitted source c := by
  unfold check
  by_cases h : Admitted source c <;> simp [h]

theorem accepted_transfer {n : Nat} {source : Source n} {c : Claim n}
    (accepted : Checked source c) (x : X n) :
    apply source.algebra c.matrix x =
      interpret source.algebra (sourcePrefix source.effects c.pc c.fuel) x := by
  obtain ⟨_,_,_,_,matrix,_⟩ := accepted.valid
  rw [matrix]
  exact compose_refines _ _ _

theorem accepted_module {n : Nat} {source : Source n} {c : Claim n}
    (accepted : Checked source c) (a : Sods.WasmTransfer.Arguments) (m : Sods.WasmTransfer.Memory) :
    executeModule a c.moduleBytes m =
      Sods.WasmTransfer.executePayload a (Sods.WasmTransfer.bodyPayload source.algebra.wasm (n+1)) m := by
  obtain ⟨_,_,_,_,_,body⟩ := accepted.valid
  simp [executeModule,body]

private theorem checked_payload {n : Nat} (e : Algebra) {a : Sods.WasmTransfer.Arguments}
    (matrix : M n) (x : X n) (mem : Sods.WasmTransfer.Memory)
    (layout : Sods.WasmTransfer.Layout a (n+1))
    (reads : Sods.WasmTransfer.Inputs a (n+1) (Sods.MatrixPayload.stateWords x)
      (Sods.MatrixPayload.coefficientWords matrix) mem)
    (hx : x.get (Fin.last n) = e.unit) (hm : WellFormed e matrix) :
    ∃ out,
      Sods.WasmTransfer.executePayload a (Sods.WasmTransfer.bodyPayload e.wasm (n+1)) mem =
        some ⟨out,[]⟩ ∧
      Sods.MatrixPayload.readState a.out out = apply e matrix x ∧
      Sods.WasmTransfer.read64 out (Sods.WasmTransfer.addr a.out n) = e.unit ∧
      ∀ j, j < Sods.WasmTransfer.addr a.out 0 ∨ Sods.WasmTransfer.addr a.out (n+1) ≤ j →
        out j = mem j := by
  cases e with
  | affine =>
    exact Sods.MatrixPayload.checked_affine_apply matrix x _ mem rfl layout reads hx hm
  | linearBits =>
    exact Sods.BitMatrix.checked_bit_apply matrix x _ mem rfl layout reads hx hm

/-- The admitted *whole bytes* execute the source-defined prefix for every
live homogeneous input, not just a sampled input. The theorem states the
host's contiguous, disjoint output placement as an explicit premise. -/
theorem accepted_real_wasm_cut {n : Nat} {source : Source n} {c : Claim n}
    (accepted : Checked source c) {a : Sods.WasmTransfer.Arguments}
    (x : X n) (m : Sods.WasmTransfer.Memory)
    (layout : Sods.WasmTransfer.Layout a (n+1))
    (reads : Sods.WasmTransfer.Inputs a (n+1) (Sods.MatrixPayload.stateWords x)
      (Sods.MatrixPayload.coefficientWords c.matrix) m)
    (hx : x.get (Fin.last n) = source.algebra.unit) :
    ∃ out,
      executeModule a c.moduleBytes m = some ⟨out,[]⟩ ∧
      Sods.MatrixPayload.readState a.out out =
        interpret source.algebra (sourcePrefix source.effects c.pc c.fuel) x ∧
      Sods.WasmTransfer.read64 out (Sods.WasmTransfer.addr a.out n) = source.algebra.unit ∧
      ∀ j, j < Sods.WasmTransfer.addr a.out 0 ∨ Sods.WasmTransfer.addr a.out (n+1) ≤ j →
        out j = m j := by
  obtain ⟨_,_,_,hm,_,_⟩ := accepted.valid
  obtain ⟨out,exec,hstate,last,unchanged⟩ :=
    checked_payload source.algebra c.matrix x m layout reads hx hm
  refine ⟨out,?_,hstate.trans (accepted_transfer accepted x),last,unchanged⟩
  rw [accepted_module accepted a m]
  exact exec

def used {n : Nat} (source : List (M n)) (pc fuel : Nat) : Nat :=
  (sourcePrefix source pc fuel).length

theorem exact_cut_count {n : Nat} (source : List (M n)) (pc fuel : Nat) :
    used source pc fuel = min fuel (source.length - pc) := by
  simp [used,sourcePrefix]

theorem accepted_cut_count {n : Nat} {source : Source n} {c : Claim n}
    (accepted : Checked source c) :
    c.pc + used source.effects c.pc c.fuel ≤ source.effects.length := by
  have pc := accepted.valid.2.1
  rw [exact_cut_count]
  omega

theorem accepted_exhausts_or_ends {n : Nat} {source : Source n} {c : Claim n}
    (accepted : Checked source c) :
    used source.effects c.pc c.fuel = c.fuel ∨ c.pc + used source.effects c.pc c.fuel = source.effects.length := by
  have pc := accepted.valid.2.1
  rw [exact_cut_count]
  omega

#print axioms accept_iff
#print axioms accepted_transfer
#print axioms accepted_module
#print axioms accepted_real_wasm_cut
#print axioms accepted_cut_count
#print axioms accepted_exhausts_or_ends

end Sods.CutAdmission
