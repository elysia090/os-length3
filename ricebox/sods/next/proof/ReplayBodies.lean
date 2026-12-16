import WasmTransfer

/-!
Run after the Rust reference exporter has materialized every valid
dimension's checked function-body payload. This executable checks the
literal byte descriptions used by the theorem, not a digest or a sample.
It is a finite artifact replay, not a source-code proof of the Rust parser.
-/
open Sods.WasmTransfer

private def check (dir : System.FilePath) (e : Algebra) (label : String) (d : Nat) : IO Nat := do
  let path := dir / s!"{label}-{d}.body"
  let actual ← IO.FS.readBinFile path
  let expected := (bodyPayload e d).toArray
  if actual.size != expected.size then
    throw (IO.userError s!"{path}: actual {actual.size} bytes; Lean expected {expected.size}")
  for i in [:expected.size] do
    let a := actual[i]!.toNat
    let b := expected[i]!
    if a != b then
      throw (IO.userError s!"{path}: mismatch at offset {i}, actual {a}, Lean expected {b}")
  pure actual.size

def main (args : List String) : IO Unit := do
  let [dir] := args | throw (IO.userError "usage: lean --run proof/ReplayBodies.lean BODY_DIRECTORY")
  let dir : System.FilePath := ⟨dir⟩
  let mut total := 0
  for d in [1:90] do
    total := total + (← check dir .affine "affine" d)
  for d in [2:90] do
    total := total + (← check dir .relational "or" d)
  for d in [1:90] do
    total := total + (← check dir .linearBits "bit-linear" d)
  IO.println s!"266 checked Wasm bodies, {total} bytes, exact Lean payload equality"
