import MatrixPayload

/-!
# Dense bit-linear word transfer

Each bit of AND/XOR is multiplication/addition in the existing
one-bit word ring. Lift the finite matrix laws one bit at a time;
neither the shape of a source instruction nor a sampled value is used.
The same row-major words feed the exact checked Wasm payload.
-/
namespace Sods.BitMatrix

abbrev Word := WasmTransfer.Word
abbrev State (d : Nat) := MatrixTransfer.State 64 d
abbrev Matrix (d : Nat) := MatrixTransfer.Matrix 64 d

def unit : Word := BitVec.allOnes 64

private def sum {I : Type} (is : List I) (f : I → Word) : Word :=
  match is with
  | [] => 0
  | i::rest => f i ^^^ sum rest f

def evaluate {d : Nat} (m : Matrix d) (x : Fin d → Word) (i : Fin d) : Word :=
  sum (List.finRange d) (fun j => MatrixTransfer.row m i j &&& x j)

def apply {d : Nat} (m : Matrix d) (x : State d) : State d :=
  Vector.ofFn (evaluate m x.get)

@[simp] theorem get_apply {d : Nat} (m : Matrix d) (x : State d) (i : Fin d) :
    (apply m x).get i = evaluate m x.get i := by simp [apply,Vector.get]

def identity {d : Nat} : Matrix d := MatrixTransfer.ofRows (fun i j => if i = j then unit else 0)

/-- Apply the earlier rows first. -/
def after {d : Nat} (later earlier : Matrix d) : Matrix d :=
  MatrixTransfer.ofRows (fun i j => sum (List.finRange d)
    (fun k => MatrixTransfer.row later i k &&& MatrixTransfer.row earlier k j))

private def pick (bit : Nat) (x : Word) : BitVec 1 := BitVec.ofBool (x.getLsbD bit)

@[simp] private theorem pick_zero (bit : Nat) : pick bit (0#64) = (0#1) := by
  rw [pick,BitVec.getLsbD_zero]
  rfl

@[simp] private theorem pick_unit (bit : Nat) (live : bit < 64) : pick bit unit = 1 := by
  simp only [pick,unit,BitVec.getLsbD_allOnes,live,decide_true]
  rfl

@[simp] private theorem pick_xor (k : Nat) (a b : Word) :
    pick k (a ^^^ b) = pick k a + pick k b := by
  simp only [pick,BitVec.getLsbD_xor]
  cases a.getLsbD k <;> cases b.getLsbD k <;> rfl

@[simp] private theorem pick_and (k : Nat) (a b : Word) :
    pick k (a &&& b) = pick k a * pick k b := by
  simp only [pick,BitVec.getLsbD_and]
  cases a.getLsbD k <;> cases b.getLsbD k <;> rfl

private theorem pick_sum {I : Type} (bit : Nat) (is : List I) (f : I → Word) :
    pick bit (sum is f) = MatrixTransfer.sum is (fun i => pick bit (f i)) := by
  induction is with
  | nil => simp [sum,MatrixTransfer.sum]
  | cons i tail ih => simp [sum,MatrixTransfer.sum,ih]

private def projectState {d : Nat} (bit : Nat) (x : State d) : MatrixTransfer.State 1 d :=
  Vector.ofFn (fun i => pick bit (x.get i))

@[simp] private theorem projected_get {d : Nat} (bit : Nat) (x : State d) (i : Fin d) :
    (projectState bit x).get i = pick bit (x.get i) := by
  simp [projectState,Vector.get]

private def projectMatrix {d : Nat} (bit : Nat) (m : Matrix d) : MatrixTransfer.Matrix 1 d :=
  MatrixTransfer.ofRows (fun i j => pick bit (MatrixTransfer.row m i j))

@[simp] private theorem projected_row {d : Nat} (bit : Nat)
    (m : Matrix d) (i j : Fin d) :
    MatrixTransfer.row (projectMatrix bit m) i j = pick bit (MatrixTransfer.row m i j) := by
  simp [projectMatrix]

private theorem matrix_ext {w d : Nat} {m p : MatrixTransfer.Matrix w d}
    (same : ∀ i j, MatrixTransfer.row m i j = MatrixTransfer.row p i j) : m = p := by
  apply Vector.ext
  intro i hi
  apply Vector.ext
  intro j hj
  exact same ⟨i,hi⟩ ⟨j,hj⟩

private theorem state_ext {d : Nat} {x y : State d}
    (same : ∀ bit, bit < 64 → projectState bit x = projectState bit y) : x = y := by
  apply Vector.ext
  intro i hi
  apply BitVec.eq_of_getLsbD_eq
  intro bit hb
  have word := congrArg (fun z : MatrixTransfer.State 1 d => z.get ⟨i,hi⟩) (same bit hb)
  simp only [projected_get,pick] at word
  simpa [BitVec.getLsbD_ofBool] using congrArg (fun b : BitVec 1 => b.getLsbD 0) word

private theorem project_identity {d : Nat} (bit : Nat) (live : bit < 64) :
    projectMatrix bit (identity : Matrix d) = MatrixTransfer.identity := by
  apply matrix_ext
  intro i j
  by_cases h : i = j <;> simp [identity,MatrixTransfer.identity,h,live]

private theorem project_after {d : Nat} (bit : Nat) (later earlier : Matrix d) :
    projectMatrix bit (after later earlier) =
      MatrixTransfer.after (projectMatrix bit later) (projectMatrix bit earlier) := by
  apply matrix_ext
  intro i j
  simp [after,MatrixTransfer.after,pick_sum]

private theorem project_apply {d : Nat} (bit : Nat) (m : Matrix d) (x : State d) :
    projectState bit (apply m x) =
      MatrixTransfer.apply (projectMatrix bit m) (projectState bit x) := by
  apply Vector.ext
  intro i hi
  change (projectState bit (apply m x)).get ⟨i,hi⟩ =
    (MatrixTransfer.apply (projectMatrix bit m) (projectState bit x)).get ⟨i,hi⟩
  simp [evaluate,MatrixTransfer.evaluate,pick_sum]

theorem apply_after {d : Nat} (later earlier : Matrix d) (x : State d) :
    apply (after later earlier) x = apply later (apply earlier x) := by
  apply state_ext
  intro bit _
  simp only [project_apply,project_after,MatrixTransfer.apply_after]

theorem apply_identity {d : Nat} (x : State d) : apply identity x = x := by
  apply state_ext
  intro bit live
  rw [project_apply,project_identity bit live,MatrixTransfer.apply_identity]

def compose {d : Nat} (ops : List (Matrix d)) : Matrix d :=
  ops.foldl (fun before later => after later before) identity

def interpret {d : Nat} (ops : List (Matrix d)) (x : State d) : State d :=
  ops.foldl (fun before later => apply later before) x

private theorem fold_refines {d : Nat} (ops : List (Matrix d)) (first : Matrix d) (x : State d) :
    apply (ops.foldl (fun before later => after later before) first) x =
      interpret ops (apply first x) := by
  induction ops generalizing first with
  | nil => rfl
  | cons m tail ih =>
    simpa only [interpret,List.foldl_cons,apply_after] using ih (after m first)

theorem compose_refines {d : Nat} (ops : List (Matrix d)) (x : State d) :
    apply (compose ops) x = interpret ops x := by
  unfold compose
  rw [fold_refines,apply_identity]

private theorem column_indices (d : Nat) :
    (List.finRange d).map (fun i => i.val) = List.range' 0 d := by
  apply List.ext_getElem
  · simp
  · intro j _ _
    simp [List.finRange]

private theorem ordered_fold {I : Type} (is : List I) (f : I → Word) (acc : Word) :
    is.foldl (fun a i => a ^^^ f i) acc = acc ^^^ sum is f := by
  induction is generalizing acc with
  | nil => simp [sum]
  | cons i tail ih => simp [sum,ih,BitVec.xor_assoc]

theorem eval_row {d : Nat} (m : Matrix d) (x : State d) (r : Fin d) :
    WasmTransfer.evalRow .linearBits d (MatrixPayload.stateWords x) (MatrixPayload.coefficientWords m) r =
      (apply m x).get r := by
  rw [WasmTransfer.evalRow_linearBits,← column_indices d,List.foldl_map]
  have atColumn (a : Word) (j : Fin d) :
      a ^^^ (MatrixPayload.stateWords x j &&& MatrixPayload.coefficientWords m (r.val*d+j.val)) =
        a ^^^ (MatrixTransfer.row m r j &&& x.get j) := by
    rw [MatrixPayload.state_at,MatrixPayload.coefficient_at,BitVec.and_comm]
  simp only [atColumn,get_apply,evaluate,ordered_fold]
  exact BitVec.zero_xor

def HomogeneousMatrix {n : Nat} (m : Matrix (n+1)) : Prop :=
  ∀ j, MatrixTransfer.row m (Fin.last n) j = if j = Fin.last n then unit else 0

private theorem source_homogeneous {n : Nat} (x : State (n+1))
    (hx : x.get (Fin.last n) = unit) :
    WasmTransfer.homogeneousInput .linearBits n (MatrixPayload.stateWords x) =
      MatrixPayload.stateWords x := by
  funext j
  by_cases hj : j = n
  · subst j
    rw [WasmTransfer.homogeneousInput,if_pos rfl]
    change unit = MatrixPayload.stateWords x (Fin.last n)
    rw [MatrixPayload.state_at,hx]
  · simp [WasmTransfer.homogeneousInput,hj]

private theorem coefficients_homogeneous {n : Nat} (m : Matrix (n+1))
    (hm : HomogeneousMatrix m) :
    WasmTransfer.Homogeneous .linearBits n (MatrixPayload.coefficientWords m) := by
  intro j hj
  have right := hm ⟨j,hj⟩
  change MatrixPayload.coefficientWords m ((Fin.last n).val*(n+1)+(⟨j,hj⟩ : Fin (n+1)).val) = _
  rw [MatrixPayload.coefficient_at]
  simpa [Fin.ext_iff,Fin.last,WasmTransfer.unit,unit] using right

/-- The exact checked XOR/AND body returns every coordinate of the
bit-linear result, with the same untouched-byte frame theorem. -/
theorem checked_bit_apply {a : WasmTransfer.Arguments} {n : Nat}
    (m : Matrix (n+1)) (x : State (n+1))
    (payload : WasmTransfer.Bytes) (mem : WasmTransfer.Memory)
    (bytes : payload = WasmTransfer.bodyPayload .linearBits (n+1))
    (layout : WasmTransfer.Layout a (n+1))
    (reads : WasmTransfer.Inputs a (n+1) (MatrixPayload.stateWords x) (MatrixPayload.coefficientWords m) mem)
    (hx : x.get (Fin.last n) = unit) (hm : HomogeneousMatrix m) :
    ∃ out,
      WasmTransfer.executePayload a payload mem = some ⟨out,[]⟩ ∧
      MatrixPayload.readState a.out out = apply m x ∧
      WasmTransfer.read64 out (WasmTransfer.addr a.out n) = unit ∧
      ∀ j, j < WasmTransfer.addr a.out 0 ∨ WasmTransfer.addr a.out (n+1) ≤ j →
        out j = mem j := by
  have input := source_homogeneous x hx
  have matrix := coefficients_homogeneous m hm
  obtain ⟨out,execute,words,last,frame⟩ :=
    WasmTransfer.checked_body_apply .linearBits payload bytes layout (by rw [input]; exact reads) matrix
  refine ⟨out,execute,?_,last,frame⟩
  apply Vector.ext
  intro i hi
  have outAt :
      WasmTransfer.read64 out (WasmTransfer.addr a.out i) =
        WasmTransfer.evalRow .linearBits (n+1) (MatrixPayload.stateWords x)
          (MatrixPayload.coefficientWords m) i := by
    by_cases small : i < n
    · have found := congrArg (fun l : List Word => l[i]?) words
      simpa [WasmTransfer.outputPayload,List.getElem?_map,List.getElem?_range,small,input] using found
    · have eq : i = n := by omega
      subst i
      rw [← input]
      exact last.trans (WasmTransfer.homogeneous_lane .linearBits n (MatrixPayload.stateWords x) _ matrix).symm
  simpa [MatrixPayload.readState,Vector.get] using outAt.trans (eval_row m x ⟨i,hi⟩)

/-! ### Binary powering, with the same bit projection -/

def doubling {d : Nat} (m : Matrix d) : Nat → List (Matrix d)
  | 0 => []
  | n+1 => m :: doubling (after m m) n

/-- Apply the stored powers in low-bit order, or report insufficient levels. -/
def applyBits {d : Nat} : List (Matrix d) → Nat → State d → Option (State d)
  | _,0,x => some x
  | [],_+1,_ => none
  | m::tail,k+1,x => applyBits tail ((k+1)/2) (if (k+1)%2 = 0 then x else apply m x)

private theorem project_doubling {d : Nat} (b : Nat) (m : Matrix d) (levels : Nat) :
    (doubling m levels).map (projectMatrix b) = MatrixTransfer.doubling (projectMatrix b m) levels := by
  induction levels generalizing m with
  | zero => rfl
  | succ k ih => simp [doubling,MatrixTransfer.doubling,ih,project_after]

private theorem project_applyBits {d : Nat} (b : Nat) (table : List (Matrix d))
    (k : Nat) (x : State d) :
    (applyBits table k x).map (projectState b) =
      MatrixTransfer.applyBits (table.map (projectMatrix b)) k (projectState b x) := by
  induction table generalizing k x with
  | nil => cases k <;> rfl
  | cons m tail ih =>
    cases k with
    | zero => rfl
    | succ k =>
      simp only [applyBits,MatrixTransfer.applyBits,List.map_cons,ih]
      by_cases even : (k+1)%2 = 0 <;> simp [even,project_apply]

theorem applyBits_admits {d : Nat} (table : List (Matrix d)) (k : Nat) (x : State d) :
    (applyBits table k x).isSome ↔ k < 2^table.length := by
  have same := congrArg Option.isSome (project_applyBits 0 table k x)
  simp only [Option.isSome_map] at same
  rw [same]
  simpa using MatrixTransfer.applyBits_admits (table.map (projectMatrix 0)) k (projectState 0 x)

private theorem project_iterate {d : Nat} (b : Nat) (m : Matrix d)
    (k : Nat) (x : State d) :
    projectState b (Affine.iterate (apply m) k x) =
      Affine.iterate (MatrixTransfer.apply (projectMatrix b m)) k (projectState b x) := by
  induction k with
  | zero => rfl
  | succ k ih => simp only [Affine.iterate,project_apply,ih]

theorem doubling_exact {d : Nat} (m : Matrix d) (levels k : Nat)
    (x : State d) (bound : k < 2^levels) :
    applyBits (doubling m levels) k x = some (Affine.iterate (apply m) k x) := by
  have projected (b : Nat) :=
    (project_applyBits b (doubling m levels) k x).trans
      (by rw [project_doubling,MatrixTransfer.doubling_exact _ _ _ _ bound])
  cases result : applyBits (doubling m levels) k x with
  | none =>
    have impossible := projected 0
    rw [result] at impossible
    contradiction
  | some out =>
    congr
    apply state_ext
    intro b _
    have same := projected b
    rw [result] at same
    exact (Option.some.inj same).trans (project_iterate b m k x).symm

#print axioms applyBits_admits
#print axioms doubling_exact
#print axioms apply_after
#print axioms compose_refines
#print axioms checked_bit_apply

end Sods.BitMatrix
