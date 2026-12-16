import MatrixTransfer
import WasmTransfer

/-!
# The checked Wasm payload is the finite word transfer

The only representation step is the inverse of a row-major index:
for r,j < d, (r*d+j)/d = r and (r*d+j)%d = j. The row evaluator
then uses precisely the same finite coefficient table, in the same column
order. The proved memory operation has an arbitrary live input vector;
homogeneity is a premise on its final lane and the matrix's final row.
-/
namespace Sods.MatrixPayload

/-- Outside the finite source range the word is unused. -/
def stateWords {d : Nat} (x : MatrixTransfer.State 64 d) : WasmTransfer.Words :=
  fun i => if h : i < d then x.get ⟨i,h⟩ else 0

/-- Decode the flat coefficient index exactly as row-major packing.
The dimensions are logical: no runtime index overflow is assumed here. -/
def coefficientWords {d : Nat} (matrix : MatrixTransfer.Matrix 64 d) : WasmTransfer.Words :=
  fun k =>
    if hr : k / d < d then
      if hj : k % d < d then MatrixTransfer.row matrix ⟨k/d,hr⟩ ⟨k%d,hj⟩ else 0
    else 0

@[simp] theorem state_at {d : Nat} (x : MatrixTransfer.State 64 d) (j : Fin d) :
    stateWords x j = x.get j := by
  simp [stateWords,j.isLt]

@[simp] theorem coefficient_at {d : Nat} (m : MatrixTransfer.Matrix 64 d) (i j : Fin d) :
    coefficientWords m (i.val*d+j.val) = MatrixTransfer.row m i j := by
  have positive : 0 < d := Nat.zero_lt_of_lt j.isLt
  have rowIndex : (i.val*d+j.val)/d = i.val := by
    rw [Nat.mul_comm i.val d,Nat.mul_add_div positive,Nat.div_eq_of_lt j.isLt,Nat.add_zero]
  have columnIndex : (i.val*d+j.val)%d = j.val := Nat.mul_add_mod_of_lt j.isLt
  simp [coefficientWords,rowIndex,columnIndex,i.isLt,j.isLt]

private theorem column_indices (d : Nat) :
    (List.finRange d).map (fun i => i.val) = List.range' 0 d := by
  apply List.ext_getElem
  · simp
  · intro j _ _
    simp [List.finRange]

private theorem ordered_fold {I : Type} (rows : List I)
    (f : I → WasmTransfer.Word) (acc : WasmTransfer.Word) :
    rows.foldl (fun a i => a + f i) acc = acc + MatrixTransfer.sum rows f := by
  induction rows generalizing acc with
  | nil => simp [MatrixTransfer.sum]
  | cons i tail ih => simp [MatrixTransfer.sum,ih,BitVec.add_assoc]

/-- The generated Wasm's left fold is exactly the finite evaluator's row.
No prior restriction on either the matrix or the input words is needed. -/
theorem eval_row {d : Nat} (m : MatrixTransfer.Matrix 64 d)
    (x : MatrixTransfer.State 64 d) (r : Fin d) :
    WasmTransfer.evalRow .affine d (stateWords x) (coefficientWords m) r =
      (MatrixTransfer.apply m x).get r := by
  change (List.range' 0 d).foldl
    (fun a j => a + stateWords x j * coefficientWords m (r.val*d+j)) 0 = _
  rw [← column_indices d,List.foldl_map]
  have atColumn (a : WasmTransfer.Word) (j : Fin d) :
      a + stateWords x j * coefficientWords m (r.val*d+j.val) =
        a + MatrixTransfer.row m r j * x.get j := by
    rw [state_at,coefficient_at,BitVec.mul_comm]
  simp only [atColumn,MatrixTransfer.get_apply,MatrixTransfer.evaluate,ordered_fold]
  exact BitVec.zero_add _

def readState {d : Nat} (p : WasmTransfer.Ptr) (mem : WasmTransfer.Memory) :
    MatrixTransfer.State 64 d :=
  Vector.ofFn (fun i => WasmTransfer.read64 mem (WasmTransfer.addr p i))

/-- The final affine coordinate starts and ends at one. -/
def HomogeneousMatrix {n : Nat} (m : MatrixTransfer.Matrix 64 (n+1)) : Prop :=
  ∀ j, MatrixTransfer.row m (Fin.last n) j = if j = Fin.last n then 1 else 0

private theorem source_homogeneous {n : Nat} (x : MatrixTransfer.State 64 (n+1))
    (hx : x.get (Fin.last n) = 1) :
    WasmTransfer.homogeneousInput .affine n (stateWords x) = stateWords x := by
  funext j
  by_cases hj : j = n
  · subst j
    rw [WasmTransfer.homogeneousInput,if_pos rfl]
    change (1 : WasmTransfer.Word) = stateWords x (Fin.last n)
    rw [state_at,hx]
  · simp [WasmTransfer.homogeneousInput,hj]

private theorem coefficients_homogeneous {n : Nat} (m : MatrixTransfer.Matrix 64 (n+1))
    (hm : HomogeneousMatrix m) : WasmTransfer.Homogeneous .affine n (coefficientWords m) := by
  intro j hj
  have last := hm ⟨j,hj⟩
  rw [show n*(n+1)+j = (Fin.last n).val*(n+1)+(⟨j,hj⟩ : Fin (n+1)).val from rfl,coefficient_at]
  simpa [Fin.ext_iff,Fin.last,WasmTransfer.unit] using last

/-- The actual checked function body evaluates the same dense matrix on
every live input in the admitted memory layout. The result includes every
coordinate (not just the visible payload), and writes no other bytes. -/
theorem checked_affine_apply {a : WasmTransfer.Arguments} {n : Nat}
    (m : MatrixTransfer.Matrix 64 (n+1)) (x : MatrixTransfer.State 64 (n+1))
    (payload : WasmTransfer.Bytes) (mem : WasmTransfer.Memory)
    (bytes : payload = WasmTransfer.bodyPayload .affine (n+1))
    (layout : WasmTransfer.Layout a (n+1))
    (reads : WasmTransfer.Inputs a (n+1) (stateWords x) (coefficientWords m) mem)
    (hx : x.get (Fin.last n) = 1) (hm : HomogeneousMatrix m) :
    ∃ out,
      WasmTransfer.executePayload a payload mem = some ⟨out,[]⟩ ∧
      readState a.out out = MatrixTransfer.apply m x ∧
      WasmTransfer.read64 out (WasmTransfer.addr a.out n) = 1 ∧
      ∀ j, j < WasmTransfer.addr a.out 0 ∨ WasmTransfer.addr a.out (n+1) ≤ j →
        out j = mem j := by
  have input := source_homogeneous x hx
  have matrix := coefficients_homogeneous m hm
  obtain ⟨out,execute,words,last,frame⟩ :=
    WasmTransfer.checked_body_apply .affine payload bytes layout (by rw [input]; exact reads) matrix
  refine ⟨out,execute,?_,last,frame⟩
  apply Vector.ext
  intro i hi
  have outAt :
      WasmTransfer.read64 out (WasmTransfer.addr a.out i) =
        WasmTransfer.evalRow .affine (n+1) (stateWords x) (coefficientWords m) i := by
    by_cases small : i < n
    · have found := congrArg (fun l : List WasmTransfer.Word => l[i]?) words
      simpa [WasmTransfer.outputPayload,List.getElem?_map,List.getElem?_range,small,input] using found
    · have eq : i = n := by omega
      subst i
      rw [← input]
      exact last.trans (WasmTransfer.homogeneous_lane .affine n (stateWords x) _ matrix).symm
  simpa [readState,Vector.get] using outAt.trans (eval_row m x ⟨i,hi⟩)

#print axioms eval_row
#print axioms checked_affine_apply

end Sods.MatrixPayload
