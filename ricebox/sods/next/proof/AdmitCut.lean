import CutAdmission

/-! Wire adapter for the *same* proved executable checker. It does not
accept a test-specific digest, module name, or pre-algebraic result. -/
open Sods.CutAdmission

private def tokens (file : System.FilePath) : IO (List Nat) := do
  let s ← IO.FS.readFile file
  let ns := s.splitToList Char.isWhitespace |>.filter (! ·.isEmpty) |>.map String.toNat?
  match ns.mapM id with
  | some words => pure words
  | none => throw (IO.userError s!"{file}: expected natural numbers")

private def readMatrix (n : Nat) (data : List Nat) : Option (M n) :=
  let d := n+1
  if data.length == d*d && data.all (· < 2^64) then
    let arr := data.toArray
    some (Sods.MatrixTransfer.ofRows (fun i j => BitVec.ofNat 64
      (arr[i.val*d+j.val]?.getD 0)))
  else none

private def readSource (n : Nat) : Nat → List Nat → Option (List (M n))
  | 0, [] => some []
  | 0, _ => none
  | len+1, data => do
    let area := (n+1)*(n+1)
    let cell ← readMatrix n (data.take area)
    let rest ← readSource n len (data.drop area)
    pure (cell :: rest)

def main (args : List String) : IO Unit := do
  let [path] := args | throw (IO.userError "usage: lean --run proof/AdmitCut.lean INPUT_DIR")
  let dir : System.FilePath := ⟨path⟩
  let kind :: n :: cells :: source ← tokens (dir / "source.txt") |
    throw (IO.userError "bad source header")
  let algebra : Algebra ← match kind with
    | 0 => pure .affine
    | 1 => pure .linearBits
    | _ => throw (IO.userError "unsupported source algebra")
  if n > 88 || cells == 0 || source.length != cells*(n+1)*(n+1) then
    throw (IO.userError "bad source dimensions")
  let pc :: fuel :: compiled ← tokens (dir / "claim.txt") |
    throw (IO.userError "bad claim header")
  if pc ≥ 2^64 || fuel ≥ 2^64 then throw (IO.userError "cut exceeds wire bounds")
  let some effects := readSource n cells source | throw (IO.userError "bad source rows")
  let some matrix := readMatrix n compiled | throw (IO.userError "bad candidate matrix")
  let raw ← IO.FS.readBinFile (dir / "kernel.wasm")
  let claim : Claim n := ⟨pc,fuel,matrix,raw.data.toList.map UInt8.toNat⟩
  let some _ := check ⟨algebra,effects⟩ claim | throw (IO.userError "proof admission rejected")
  let debit := used effects pc fuel
  IO.println s!"admitted pc={pc} next={pc+debit} used={debit} retired={debit} bytes={raw.size}"
