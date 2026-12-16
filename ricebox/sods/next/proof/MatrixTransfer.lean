import Growth

/-!
# Dense, finite word transfer

The semantic state is a function on finite coordinates. The executable state
and every coefficient table are instead materialized vectors. Addition and
multiplication are in the word ring, not in a field. Affine transfers use an
extra homogeneous coordinate. When that coordinate is held at one this
module does not add or relax any admission, cut, or flag premise.
-/
namespace Sods.MatrixTransfer

open Sods.Affine

abbrev Word (w : Nat) := BitVec w
abbrev State (w d : Nat) := _root_.Vector (Word w) d
abbrev Matrix (w d : Nat) := _root_.Vector (State w d) d

variable {w d : Nat}

def row (m : Matrix w d) (i j : Fin d) : Word w := (m.get i).get j

def ofRows (r : Fin d → Fin d → Word w) : Matrix w d :=
  _root_.Vector.ofFn (fun i => _root_.Vector.ofFn (r i))

@[simp] theorem row_ofRows (r : Fin d → Fin d → Word w) (i j : Fin d) :
    row (ofRows r) i j = r i j := by
  simp [row,ofRows,Vector.get]

def sum {I : Type} (keys : List I) (f : I → Word w) : Word w :=
  match keys with
  | [] => 0
  | i :: rest => f i + sum rest f

private theorem sum_congr {I : Type} (keys : List I) (f g : I → Word w)
    (eq : ∀ i ∈ keys, f i = g i) : sum keys f = sum keys g := by
  induction keys with
  | nil => rfl
  | cons i rest ih =>
    rw [sum,sum,eq i (by simp),ih (fun j hj => eq j (by simp [hj]))]

private theorem sum_zero {I : Type} (keys : List I) :
    sum keys (fun _ => (0 : Word w)) = 0 := by
  induction keys with
  | nil => rfl
  | cons i rem ih => rw [sum,ih]; rfl

private theorem sum_add {I : Type} (keys : List I) (f g : I → Word w) :
    sum keys (fun i => f i + g i) = sum keys f + sum keys g := by
  induction keys with
  | nil => simp [sum]
  | cons i rest ih =>
    simp only [sum,ih]
    rw [BitVec.add_assoc,BitVec.add_assoc,←BitVec.add_assoc (g i),BitVec.add_comm (g i),BitVec.add_assoc]

private theorem mul_sum {I : Type} (keys : List I) (v : Word w) (f : I → Word w) :
    v * sum keys f = sum keys (fun i => v * f i) := by
  induction keys with
  | nil => simp [sum]
  | cons i rest ih => simp [sum,BitVec.mul_add,ih]

private theorem sum_mul {I : Type} (keys : List I) (v : Word w) (f : I → Word w) :
    sum keys f * v = sum keys (fun i => f i * v) := by
  induction keys with
  | nil => simp [sum]
  | cons i rest ih => simp [sum,BitVec.add_mul,ih]

private theorem sum_swap {I J : Type} (xs : List I) (ys : List J) (f : I → J → Word w) :
    sum xs (fun i => sum ys (f i)) = sum ys (fun j => sum xs (fun i => f i j)) := by
  induction xs with
  | nil => exact (sum_zero ys).symm
  | cons a tail ih => simp [sum,sum_add,ih]

private theorem nodup_map {I J : Type} (f : I → J) (inj : ∀ a b, f a = f b → a = b)
    (indices : List I) (nodup : indices.Nodup) : (indices.map f).Nodup := by
  induction indices with
  | nil => simp
  | cons i rest ih =>
    obtain ⟨fresh,tail⟩ := List.nodup_cons.mp nodup
    refine List.nodup_cons.mpr ⟨?_, ih tail⟩
    intro h
    obtain ⟨j,hj,he⟩ := List.mem_map.mp h
    rw [inj j i he] at hj
    exact fresh hj

private theorem unique_indices (d : Nat) : (List.finRange d).Nodup := by
  induction d with
  | zero => simp
  | succ n ih =>
    rw [List.finRange_succ,List.nodup_cons]
    constructor
    · intro h
      obtain ⟨i,_,e⟩ := List.mem_map.mp h
      exact Fin.succ_ne_zero i e
    · apply nodup_map _ _ _ ih
      intro a b e
      exact Fin.succ_inj.mp e

private theorem sum_delta {I : Type} [DecidableEq I] (keys : List I) (nodup : keys.Nodup)
    (i : I) (v : Word w) :
    sum keys (fun j => if j = i then v else 0) = if i ∈ keys then v else 0 := by
  induction keys with
  | nil => simp [sum]
  | cons k rest ih =>
    obtain ⟨fresh,tail⟩ := List.nodup_cons.mp nodup
    rw [sum,ih tail]
    by_cases h : k = i
    · subst k; simp [fresh]
    · simp [h,Ne.symm h]

def evaluate (m : Matrix w d) (x : Affine.Vector w (Fin d)) (i : Fin d) : Word w :=
  sum (List.finRange d) (fun j => row m i j * x j)

def apply (m : Matrix w d) (x : State w d) : State w d :=
  _root_.Vector.ofFn (evaluate m x.get)

@[simp] theorem get_apply (m : Matrix w d) (x : State w d) (i : Fin d) :
    (apply m x).get i = evaluate m x.get i := by
  simp [apply,Vector.get]

def identity : Matrix w d := ofRows (fun i j => if i = j then 1 else 0)

/-- Earlier first. All rows of the product are produced and stored once. -/
def after (later earlier : Matrix w d) : Matrix w d :=
  ofRows (fun i j => sum (List.finRange d) (fun h => row later i h * row earlier h j))

theorem evaluate_identity (x : Affine.Vector w (Fin d)) (i : Fin d) :
    evaluate identity x i = x i := by
  unfold evaluate identity
  simp only [row_ofRows]
  rw [sum_congr _ _ (fun j => if j = i then x i else 0)
    (fun j _ => by
      by_cases hi : j = i
      · subst j; simp
      · simp [hi,Ne.symm hi])]
  rw [sum_delta _ (unique_indices _) i (x i),if_pos (List.mem_finRange _)]

theorem evaluate_after (later earlier : Matrix w d) (x : Affine.Vector w (Fin d)) (i : Fin d) :
    evaluate (after later earlier) x i = evaluate later (evaluate earlier x) i := by
  unfold evaluate after
  simp only [row_ofRows,sum_mul,mul_sum,BitVec.mul_assoc]
  exact sum_swap _ _ _

theorem apply_identity (x : State w d) : apply identity x = x := by
  apply _root_.Vector.ext
  intro i hi
  exact (get_apply identity x ⟨i,hi⟩).trans (evaluate_identity x.get ⟨i,hi⟩)

theorem apply_after (later earlier : Matrix w d) (x : State w d) :
    apply (after later earlier) x = apply later (apply earlier x) := by
  apply _root_.Vector.ext
  intro i hi
  change (apply (after later earlier) x).get ⟨i,hi⟩ = (apply later (apply earlier x)).get ⟨i,hi⟩
  rw [get_apply,get_apply,evaluate_after]
  exact congrArg (fun f => evaluate later f ⟨i,hi⟩) (funext (fun j => (get_apply earlier x j).symm))

/-! ### Connection to the functional affine layer -/

def transfer (m : Matrix w d) : Affine.Transfer w (Fin d) where
  apply := evaluate m
  preservesAdd x y := by
    funext i
    simp only [evaluate,Affine.add,BitVec.mul_add,sum_add]
  preservesScale n x := by
    funext i
    simp only [evaluate,Affine.scale,mul_sum]
    apply sum_congr
    intro j _
    rw [← BitVec.mul_assoc,BitVec.mul_comm (row m i j),BitVec.mul_assoc]

private def vectorSum {I J : Type} (keys : List I) (f : I → Affine.Vector w J) :
    Affine.Vector w J := fun j => sum keys (fun i => f i j)

private theorem vectorSum_cons {I J : Type} (i : I) (rest : List I) (f : I → Affine.Vector w J) :
    vectorSum (i::rest) f = Affine.add (f i) (vectorSum rest f) := rfl

private theorem transfer_vectorSum {I J : Type} (t : Affine.Transfer w J) (keys : List I)
    (f : I → Affine.Vector w J) :
    t.apply (vectorSum keys f) = vectorSum keys (fun i => t.apply (f i)) := by
  induction keys with
  | nil => exact t.preservesZero
  | cons i rest ih => rw [vectorSum_cons,t.preservesAdd,ih,vectorSum_cons]

private theorem expand_basis (x : Affine.Vector w (Fin d)) :
    vectorSum (List.finRange d) (fun j => Affine.scale (x j).toNat (Affine.basis j)) = x := by
  funext i
  unfold vectorSum
  rw [sum_congr _ _ (fun j => if j = i then x i else 0)]
  · rw [sum_delta _ (unique_indices _) i (x i),if_pos (List.mem_finRange _)]
  · intro j _
    by_cases hi : j = i
    · subst j; simp [Affine.scale,Affine.basis,BitVec.ofNat_toNat]
    · simp [Affine.scale,Affine.basis,hi,Ne.symm hi]

/-- A constructive representation. The cost of obtaining the basis
evaluations depends on the original transfer representation. -/
def fromTransfer (t : Affine.Transfer w (Fin d)) : Matrix w d :=
  let columns : Matrix w d := ofRows (fun j => t.apply (Affine.basis j))
  ofRows (fun i j => row columns j i)

theorem evaluate_fromTransfer (t : Affine.Transfer w (Fin d)) (x : Affine.Vector w (Fin d)) :
    evaluate (fromTransfer t) x = t.apply x := by
  funext i
  conv => rhs; rw [← expand_basis x,transfer_vectorSum]
  unfold evaluate vectorSum fromTransfer
  simp only [row_ofRows]
  apply sum_congr
  intro j _
  rw [t.preservesScale]
  simp only [Affine.scale,BitVec.ofNat_toNat,BitVec.setWidth_eq]
  exact BitVec.mul_comm _ _

/-- Lower one ordered row update without a dense product. Both rows on the
right are from the *old* matrix, also when dst = src. -/
def updateRow (m : Matrix w d) (dst src : Fin d) (coefficient : Word w) : Matrix w d :=
  m.set dst.val (_root_.Vector.ofFn (fun j => row m dst j + coefficient * row m src j)) dst.isLt

theorem row_updateRow (m : Matrix w d) (dst src i j : Fin d) (coefficient : Word w) :
    row (updateRow m dst src coefficient) i j =
    if i = dst then row m i j + coefficient * row m src j else row m i j := by
  by_cases h : i = dst
  · subst i; simp [row,updateRow,Vector.get]
  · have h' : dst.val ≠ i.val := fun eq => h (Fin.val_inj.mp eq).symm
    simp [row,updateRow,Vector.get,h,h']

theorem evaluate_updateRow (m : Matrix w d) (dst src : Fin d) (coefficient : Word w)
    (x : Affine.Vector w (Fin d)) :
    evaluate (updateRow m dst src coefficient) x =
    (Affine.rowUpdate dst src coefficient).apply (evaluate m x) := by
  funext i
  unfold evaluate Affine.rowUpdate
  simp only [row_updateRow]
  by_cases h : i = dst
  · subst i; simp [BitVec.add_mul,BitVec.mul_assoc,sum_add,mul_sum]
  · simp [h]

structure Update (w d : Nat) where
  dst : Fin d
  src : Fin d
  coefficient : Word w

def Update.effect (u : Update w d) : Affine.Transfer w (Fin d) :=
  Affine.rowUpdate u.dst u.src u.coefficient

def Update.lower (m : Matrix w d) (u : Update w d) : Matrix w d :=
  updateRow m u.dst u.src u.coefficient

def lowerOrdered (code : List (Update w d)) : Matrix w d :=
  code.foldl Update.lower identity

theorem evaluate_lowerOrdered (code : List (Update w d)) (x : Affine.Vector w (Fin d)) :
    evaluate (lowerOrdered code) x = (Affine.ordered (code.map Update.effect)).apply x := by
  have go (ops : List (Update w d)) (m : Matrix w d) :
      evaluate (ops.foldl Update.lower m) x =
        (Affine.ordered (ops.map Update.effect)).apply (evaluate m x) := by
    induction ops generalizing m with
    | nil => rfl
    | cons op tail ih =>
      simp only [List.foldl_cons,List.map_cons,Affine.ordered,Affine.Transfer.after]
      rw [ih,Update.lower,evaluate_updateRow]
      rfl
  unfold lowerOrdered
  rw [go]
  have h : evaluate (identity : Matrix w d) x = x := funext (evaluate_identity x)
  rw [h]

/-! ### Dyadic preparation and reuse

For L stored rows-of-rows, coefficient storage is d²L. Building the table
uses at most L dense products; each product has d² dot products of length d.
Using the table performs at most one dense vector application per set bit;
it never creates a product on the reuse path. With bounded word operations,
indexed vector storage, and L levels covering k, these are O(d³L) preparation,
O(d²L) coefficient storage, and O((1+d²)log(k+1)) positive-k reuse. k=0
returns the input immediately. Compiler/Wasm allocation and runtime timings
are not asserted by these abstract operation counts.
-/

def doubling : Matrix w d → Nat → List (Matrix w d)
  | _,0 => []
  | m,n+1 => m :: doubling (after m m) n

/-- None rejects a table too short to cover the exponent. The list is
consumed from the low bit upward; there is no repeated list indexing. -/
def applyBits : List (Matrix w d) → Nat → State w d → Option (State w d)
  | _,0,x => some x
  | [],_+1,_ => none
  | m::rest,k+1,x =>
    applyBits rest ((k+1)/2) (if (k+1)%2 = 0 then x else apply m x)

@[simp] theorem doubling_length (m : Matrix w d) (L : Nat) :
    (doubling m L).length = L := by
  induction L generalizing m with
  | zero => rfl
  | succ j ih => simp [doubling,ih]

theorem applyBits_admits (table : List (Matrix w d)) (k : Nat) (x : State w d) :
    (applyBits table k x).isSome ↔ k < 2^table.length := by
  induction table generalizing k x with
  | nil => cases k <;> simp [applyBits]
  | cons m tail ih =>
    cases k with
    | zero => simp [applyBits,Nat.two_pow_pos]
    | succ v =>
      rw [applyBits,ih,List.length_cons,Nat.pow_succ]
      omega

theorem doubling_exact (m : Matrix w d) (L k : Nat) (x : State w d) (bound : k < 2^L) :
    applyBits (doubling m L) k x = some (iterate (apply m) k x) := by
  induction L generalizing m k x with
  | zero =>
    have h : k = 0 := by simp at bound; omega
    simp [h,applyBits,iterate]
  | succ j ih =>
    cases k with
    | zero => rfl
    | succ n =>
      have smaller : (n+1) / 2 < 2^j := by rw [Nat.pow_succ] at bound; omega
      have pair : apply (after m m) = iterate (apply m) 2 := by
        funext s
        exact apply_after m m s
      rw [doubling,applyBits,ih _ _ _ smaller,pair,iterate_blocks]
      by_cases h : (n+1)%2 = 0
      · rw [if_pos h,show (n+1)/2*2 = n+1 by omega]
      · rw [if_neg h,show apply m x = iterate (apply m) 1 x by rfl,←iterate_add,
            show 1 + (n+1)/2*2 = n+1 by omega]

/-- Logical coefficient counts, including zero entries. List/vector headers
and object padding are not numeric words in this accounting. -/
def matrixWords (m : Matrix w d) : Nat :=
  m.toList.foldr (fun v acc => v.toArray.size + acc) 0

private theorem foldCount {I : Type} (xs : List I) (per : Nat) :
    xs.foldr (fun _ acc => per + acc) 0 = per * xs.length := by
  induction xs with
  | nil => simp
  | cons v rest ih => simp [ih,Nat.mul_succ,Nat.add_comm]

theorem matrixWords_exact (m : Matrix w d) : matrixWords m = d*d := by
  unfold matrixWords
  have counts : (fun (v : State w d) acc => v.toArray.size + acc) = (fun _ acc => d + acc) := by
    funext v acc
    rw [_root_.Vector.size_toArray]
  rw [counts,foldCount,_root_.Vector.length_toList]

def coefficientWords (table : List (Matrix w d)) : Nat :=
  table.foldr (fun m rest => matrixWords m + rest) 0

theorem doubling_words (m : Matrix w d) (L : Nat) :
    coefficientWords (doubling m L) = d*d*L := by
  unfold coefficientWords
  have counts : (fun (m : Matrix w d) rest => matrixWords m + rest) = (fun _ rest => d*d + rest) := by
    funext m rest
    rw [matrixWords_exact]
  rw [counts,foldCount,doubling_length]

def levels (k : Nat) : Nat := if k = 0 then 0 else k.log2 + 1

theorem levels_necessary_sufficient (k L : Nat) : levels k ≤ L ↔ k < 2^L := by
  by_cases h : k = 0
  · subst k; simp [levels,Nat.two_pow_pos]
  · rw [levels,if_neg h,← Nat.log2_lt h]; omega

def prepareFor (m : Matrix w d) (k : Nat) : List (Matrix w d) := doubling m (levels k)

theorem prepareFor_exact (m : Matrix w d) (k : Nat) (x : State w d) :
    applyBits (prepareFor m k) k x = some (iterate (apply m) k x) :=
  doubling_exact m _ k x ((levels_necessary_sufficient k _).mp (Nat.le_refl _))

theorem get_iterate (m : Matrix w d) (k : Nat) (x : State w d) :
    (iterate (apply m) k x).get = iterate (evaluate m) k x.get := by
  induction k with
  | zero => rfl
  | succ j ih =>
    funext i
    rw [iterate,get_apply,ih,iterate]

/-- End-to-end bridge from actual ordered row effects to the finite table.
The guarantee holds for all entering states, not just calibration vectors. -/
theorem execute_lowerOrdered (code : List (Update w d)) (k : Nat) (x : State w d) :
    (applyBits (prepareFor (lowerOrdered code) k) k x).map (fun result => result.get) =
    some (iterate (Affine.ordered (code.map Update.effect)).apply k x.get) := by
  have h : evaluate (lowerOrdered code) = (Affine.ordered (code.map Update.effect)).apply :=
    funext (evaluate_lowerOrdered code)
  rw [prepareFor_exact]
  change some ((iterate (apply (lowerOrdered code)) k x).get) = _
  rw [get_iterate,h]

/-- Two dependent row updates really observe instruction order. -/
theorem twoRows_example :
    let code : List (Update 8 2) := [⟨0,1,1⟩,⟨1,0,1⟩]
    let state : State 8 2 := _root_.Vector.ofFn (fun i => if i = 0 then 3 else 5)
    let base := lowerOrdered code
    ((applyBits (prepareFor base 3) 3 state).map (fun s => (s.get 0,s.get 1))) =
      some (55,89) := by
  decide

end Sods.MatrixTransfer

#print axioms Sods.MatrixTransfer.apply_identity
#print axioms Sods.MatrixTransfer.apply_after
#print axioms Sods.MatrixTransfer.evaluate_fromTransfer
#print axioms Sods.MatrixTransfer.evaluate_lowerOrdered
#print axioms Sods.MatrixTransfer.applyBits_admits
#print axioms Sods.MatrixTransfer.doubling_exact
#print axioms Sods.MatrixTransfer.doubling_words
#print axioms Sods.MatrixTransfer.levels_necessary_sufficient
#print axioms Sods.MatrixTransfer.execute_lowerOrdered
