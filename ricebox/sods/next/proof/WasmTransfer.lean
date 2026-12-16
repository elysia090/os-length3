import Std.Tactic
/-!
# One decoded matrix kernel, three 64-bit algebras

The fixed import-free function takes (destination, source, coefficients),
each i32. There are no declared locals, calls, results, or other effects.
The checked function body consists of one unrolled row per output: it
leaves the destination address below a zero accumulator, loads each
source/coeff pair, reduces it, then stores. Loads/stores use Wasm's widened
unsigned effective address, a page-bounds check, and little-endian bytes.

The Rust wrapper checks the exact complete module (type, memory, exports,
and body) and owns the input bundles. This file proves the body semantics
and the fused array evaluation, not the Rust parser or the Wasm engine.
-/
namespace Sods.WasmTransfer

abbrev Word := BitVec 64
abbrev Byte := BitVec 8
abbrev Ptr := BitVec 32
abbrev Memory := Nat → Byte

inductive Algebra where
  | affine | relational | linearBits
  deriving DecidableEq, Repr

def unit : Algebra → Word
  | .affine => 1
  | .relational | .linearBits => BitVec.allOnes 64

def add : Algebra → Word → Word → Word
  | .affine, x, y => x+y
  | .relational, x, y => x ||| y
  | .linearBits, x, y => x ^^^ y

def product : Algebra → Word → Word → Word
  | .affine, x, y => x*y
  | .relational, x, y | .linearBits, x, y => x &&& y

structure Arguments where
  out : Ptr
  src : Ptr
  coeff : Ptr

def page : Nat := 65536

def addr (p : Ptr) (i : Nat) : Nat := p.toNat + 8*i

/-- Half-open byte intervals. The two read-only areas may overlap; correct
omission of store/read interference needs both separated from output. -/
def Separate (p : Ptr) (np : Nat) (q : Ptr) (nq : Nat) : Prop :=
  addr p np ≤ addr q 0 ∨ addr q nq ≤ addr p 0

structure Layout (a : Arguments) (d : Nat) : Prop where
  outFit : addr a.out d ≤ page
  srcFit : addr a.src d ≤ page
  coeffFit : addr a.coeff (d*d) ≤ page
  outSrc : Separate a.out d a.src d
  outCoeff : Separate a.out d a.coeff (d*d)

def read64 (m : Memory) (p : Nat) : Word :=
  m (p+7) ++ m (p+6) ++ m (p+5) ++ m (p+4) ++ m (p+3) ++ m (p+2) ++ m (p+1) ++ m p

def write64 (m : Memory) (p : Nat) (x : Word) : Memory :=
  fun i => if p ≤ i ∧ i < p+8 then BitVec.extractLsb' ((i-p)*8) 8 x else m i

/-- A byte at offset o contributes its j-th bit to bit o+j. -/
private theorem join_bit (x : Word) (o j i : Nat) (hj : j < 8) (same : o+j = i) :
    (decide (j < 8) && x.getLsbD (o+j)) = x.getLsbD i := by simp [hj,same]

@[simp] theorem read_write (m : Memory) (p : Nat) (x : Word) :
    read64 (write64 m p x) p = x := by
  have part (i : Nat) (h : i < 8) :
      write64 m p x (p+i) = BitVec.extractLsb' (i*8) 8 x := by
    unfold write64
    rw [if_pos (by omega),Nat.add_sub_cancel_left]
  have zero := part 0 (by decide)
  rw [Nat.add_zero] at zero
  simp only [read64, zero, part 1 (by decide),part 2 (by decide),part 3 (by decide),
    part 4 (by decide),part 5 (by decide),part 6 (by decide),part 7 (by decide)]
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  simp only [BitVec.getLsbD_append,BitVec.getLsbD_extractLsb']
  repeat' split
  all_goals apply join_bit <;> omega

private theorem read_write_away (m : Memory) (p q : Nat) (x : Word)
    (disjoint : p+8 ≤ q ∨ q+8 ≤ p) :
    read64 (write64 m p x) q = read64 m q := by
  have away (i : Nat) (hi : i < 8) : write64 m p x (q+i) = m (q+i) := by
    exact if_neg (by omega)
  have zero := away 0 (by decide)
  rw [Nat.add_zero] at zero
  simp only [read64, zero, away 1 (by decide),away 2 (by decide),away 3 (by decide),
    away 4 (by decide),away 5 (by decide),away 6 (by decide),away 7 (by decide)]

private theorem index_fit {p : Ptr} {i n : Nat} (h : i < n) (f : addr p n ≤ page) :
    addr p i+8 ≤ page := by unfold addr at *; omega

private theorem indices_away {p q : Ptr} {i j n k : Nat}
    (h : Separate p n q k) (hi : i < n) (hj : j < k) :
    addr p i+8 ≤ addr q j ∨ addr q j+8 ≤ addr p i := by
  unfold Separate addr at *
  omega

private theorem rows_index {d r i : Nat} (rr : r < d) (ri : i < d) : r*d+i < d*d := by
  have h : (r+1)*d ≤ d*d := Nat.mul_le_mul_right d rr
  rw [Nat.add_mul,Nat.one_mul] at h
  omega

/-! ## Decoded Wasm, independently of the fused matrix evaluator -/

inductive Value where
  | i32 (v : Ptr)
  | i64 (v : Word)
  deriving DecidableEq, Repr

inductive Bin where
  | add64 | mul64 | and64 | or64 | xor64
  deriving DecidableEq, Repr

def Bin.eval : Bin → Word → Word → Word
  | .add64, x, y => x+y
  | .mul64, x, y => x*y
  | .and64, x, y => x &&& y
  | .or64, x, y => x ||| y
  | .xor64, x, y => x ^^^ y

inductive Op where
  | localGet (n : Nat)
  | zero64
  | load64 (offset : Nat)
  | store64 (offset : Nat)
  | binary (b : Bin)
  deriving DecidableEq, Repr

structure Frame where
  mem : Memory
  stack : List Value

def Arguments.get (a : Arguments) : Nat → Option Ptr
  | 0 => some a.out
  | 1 => some a.src
  | 2 => some a.coeff
  | _ => none

def step (a : Arguments) (f : Frame) (op : Op) : Option Frame :=
  match op, f.stack with
  | .localGet n, s => (a.get n).map (fun p => ⟨f.mem,.i32 p :: s⟩)
  | .zero64, s => some ⟨f.mem,.i64 0 :: s⟩
  | .load64 off, .i32 p :: s =>
    let address := p.toNat+off
    if address+8 ≤ page then some ⟨f.mem,.i64 (read64 f.mem address) :: s⟩ else none
  | .store64 off, .i64 v :: .i32 p :: s =>
    let address := p.toNat+off
    if address+8 ≤ page then some ⟨write64 f.mem address v,s⟩ else none
  | .binary b, .i64 y :: .i64 x :: s => some ⟨f.mem,.i64 (b.eval x y) :: s⟩
  | _, _ => none

def run (a : Arguments) : List Op → Frame → Option Frame
  | [], f => some f
  | i :: tail, f => (step a f i).bind (run a tail)

private theorem run_append (a : Arguments) (is js : List Op) (f : Frame) :
    run a (is ++ js) f = (run a is f).bind (run a js) := by
  induction is generalizing f with
  | nil => rfl
  | cons op rest ih =>
    simp only [List.cons_append,run]
    cases hs : step a f op <;> simp [ih]

def mulOp : Algebra → Bin
  | .affine => .mul64
  | .relational | .linearBits => .and64

def sumOp : Algebra → Bin
  | .affine => .add64
  | .relational => .or64
  | .linearBits => .xor64

private def term (e : Algebra) (d r j : Nat) : List Op :=
  [.localGet 1,.load64 (8*j),.localGet 2,.load64 (8*(r*d+j)),.binary (mulOp e),.binary (sumOp e)]

private def row (e : Algebra) (d r : Nat) : List Op :=
  [.localGet 0,.zero64] ++ (List.range' 0 d).flatMap (term e d r) ++ [.store64 (8*r)]

def kernel (e : Algebra) (d : Nat) : List Op := (List.range' 0 d).flatMap (row e d)

/-! ## Arrays and the loaded words -/

abbrev Words := Nat → Word

structure Inputs (a : Arguments) (d : Nat) (x c : Words) (m : Memory) : Prop where
  src : ∀ j, j < d → read64 m (addr a.src j) = x j
  coeff : ∀ j, j < d*d → read64 m (addr a.coeff j) = c j

private theorem Inputs.write_output {a : Arguments} {d : Nat} {x c : Words} {m : Memory}
    (reads : Inputs a d x c m) (h : Layout a d) {r : Nat} (rr : r < d) (v : Word) :
    Inputs a d x c (write64 m (addr a.out r) v) := by
  exact ⟨fun j hj => (read_write_away m _ _ v (indices_away h.outSrc rr hj)).trans (reads.src j hj),
    fun j hj => (read_write_away m _ _ v (indices_away h.outCoeff rr hj)).trans (reads.coeff j hj)⟩

private def update (e : Algebra) (d r : Nat) (x c : Words) (acc : Word) (j : Nat) : Word :=
  add e acc (product e (x j) (c (r*d+j)))

/-- The fused inner loop, starting from zero over all columns. -/
def evalRow (e : Algebra) (d : Nat) (x c : Words) (r : Nat) : Word :=
  (List.range' 0 d).foldl (update e d r x c) 0

/-- The third kernel is a row over 64 independent copies of F₂.
No relation on the input or coefficient words is required. -/
theorem evalRow_linearBits (d : Nat) (x c : Words) (r : Nat) :
    evalRow .linearBits d x c r =
      (List.range' 0 d).foldl (fun acc j => acc ^^^ (x j &&& c (r*d+j))) 0 := rfl

theorem evalRow_linearBits_bit (d : Nat) (x c : Words) (r bit : Nat) :
    (evalRow .linearBits d x c r).getLsbD bit =
      (List.range' 0 d).foldl
        (fun acc j => Bool.xor acc ((x j).getLsbD bit && (c (r*d+j)).getLsbD bit)) false := by
  have go (js : List Nat) (acc : Word) :
      (js.foldl (fun a j => a ^^^ (x j &&& c (r*d+j))) acc).getLsbD bit =
        js.foldl (fun a j => Bool.xor a ((x j).getLsbD bit && (c (r*d+j)).getLsbD bit))
          (acc.getLsbD bit) := by
    induction js generalizing acc with
    | nil => rfl
    | cons j tail ih => simp [List.foldl_cons,ih,BitVec.getLsbD_xor,BitVec.getLsbD_and]
  rw [evalRow_linearBits,go]
  simp

private theorem term_equiv {a : Arguments} {d : Nat} {x c : Words} {m : Memory}
    (h : Layout a d) (reads : Inputs a d x c m) (e : Algebra) {r j : Nat} (rr : r < d)
    (jj : j < d) (acc : Word) (s : List Value) :
    run a (term e d r j) ⟨m,.i64 acc :: s⟩ = some ⟨m,.i64 (update e d r x c acc j) :: s⟩ := by
  have cc := rows_index rr jj
  have srcFits := index_fit jj h.srcFit
  have coeffFits := index_fit cc h.coeffFit
  have src := reads.src _ jj
  have coeff := reads.coeff _ cc
  unfold addr at srcFits coeffFits src coeff
  cases e <;> simp [run,term,step,Arguments.get,srcFits,coeffFits,src,coeff,mulOp,sumOp,
    Bin.eval,update,add,product]

private theorem terms_equiv {a : Arguments} {d : Nat} {x c : Words} {m : Memory}
    (h : Layout a d) (reads : Inputs a d x c m) (e : Algebra) {r : Nat} (rr : r < d)
    (js : List Nat) (valid : ∀ j ∈ js, j < d) (acc : Word) (s : List Value) :
    run a (js.flatMap (term e d r)) ⟨m,.i64 acc :: s⟩ =
      some ⟨m,.i64 (js.foldl (update e d r x c) acc) :: s⟩ := by
  induction js generalizing acc with
  | nil => rfl
  | cons j js ih =>
    rw [List.flatMap_cons,run_append,term_equiv h reads e rr (valid _ (by simp))]
    exact ih (fun j hj => valid j (by simp [hj])) _

private theorem row_equiv {a : Arguments} {d : Nat} {x c : Words} {m : Memory}
    (h : Layout a d) (reads : Inputs a d x c m) (e : Algebra) {r : Nat} (rr : r < d)
    (s : List Value) :
    run a (row e d r) ⟨m,s⟩ = some ⟨write64 m (addr a.out r) (evalRow e d x c r),s⟩ := by
  unfold row
  simp only [run_append]
  change (run a ((List.range' 0 d).flatMap (term e d r)) ⟨m,.i64 0 :: .i32 a.out :: s⟩).bind
    (run a [.store64 (8*r)]) = _
  rw [terms_equiv h reads e rr _ (by intro j hj; simp at hj; omega)]
  have fit := index_fit rr h.outFit
  unfold addr at fit
  simp [run,step,fit,evalRow,addr]

def cells (p : Ptr) (rows : List Nat) (byRow : Words) (m : Memory) : Memory :=
  rows.foldl (fun b r => write64 b (addr p r) (byRow r)) m

private theorem rows_equiv {a : Arguments} {d : Nat} {x c : Words} {m : Memory}
    (h : Layout a d) (reads : Inputs a d x c m) (e : Algebra)
    (rs : List Nat) (valid : ∀ r ∈ rs, r < d) (s : List Value) :
    run a (rs.flatMap (row e d)) ⟨m,s⟩ =
      some ⟨cells a.out rs (evalRow e d x c) m,s⟩ := by
  induction rs generalizing m with
  | nil => rfl
  | cons r rs ih =>
    have rr := valid r (by simp)
    rw [List.flatMap_cons,run_append,row_equiv h reads e rr]
    exact ih (reads.write_output h rr _) (fun j hj => valid j (by simp [hj]))

/-- Equality of full post-state and stack, not a test of one row or a
pointwise sample. No stack underflow or memory trap on an admitted call. -/
theorem kernel_equiv {a : Arguments} {d : Nat} {x c : Words} {m : Memory}
    (h : Layout a d) (reads : Inputs a d x c m) (e : Algebra) (s : List Value) :
    run a (kernel e d) ⟨m,s⟩ =
      some ⟨cells a.out (List.range' 0 d) (evalRow e d x c) m,s⟩ :=
  rows_equiv h reads e _ (by intro j hj; simp at hj; omega) s

private theorem cells_get (p : Ptr) (rs : List Nat) (y : Words) (m : Memory) (j : Nat) :
    read64 (cells p rs y m) (addr p j) =
      if j ∈ rs then y j else read64 m (addr p j) := by
  induction rs generalizing m with
  | nil => rfl
  | cons r rs ih =>
    change read64 (cells p rs y (write64 m (addr p r) (y r))) (addr p j) = _
    rw [ih]
    by_cases later : j ∈ rs
    · simp [later]
    by_cases here : j = r
    · subst r
      simp [later]
    · have away : addr p r + 8 ≤ addr p j ∨ addr p j + 8 ≤ addr p r := by
        unfold addr
        omega
      simp [later,here,read_write_away m _ _ (y r) away]

/-- Every byte outside the destination interval is unchanged. -/
theorem cells_frame (p : Ptr) (d : Nat) (rs : List Nat) (y : Words) (m : Memory) (j : Nat)
    (valid : ∀ r ∈ rs, r < d) (away : j < addr p 0 ∨ addr p d ≤ j) :
    cells p rs y m j = m j := by
  induction rs generalizing m with
  | nil => rfl
  | cons r rs ih =>
    have rr := valid r (by simp)
    change cells p rs y (write64 m (addr p r) (y r)) j = m j
    rw [ih _ (fun k hk => valid k (by simp [hk]))]
    unfold write64 addr at *
    exact if_neg (by omega)

/-- Interpret the final coordinate exactly as the host does, rather than
taking its value from the payload or silently ignoring it. -/
def homogeneousInput (e : Algebra) (n : Nat) (x : Words) : Words :=
  fun i => if i = n then unit e else x i

def Homogeneous (e : Algebra) (n : Nat) (c : Words) : Prop :=
  ∀ j, j < n+1 → c (n*(n+1)+j) = if j = n then unit e else 0

private theorem fold_identity (indices : List Nat) (f : Word → Nat → Word)
    (ok : ∀ i ∈ indices, f 0 i = 0) : indices.foldl f 0 = 0 := by
  induction indices with
  | nil => rfl
  | cons i tail ih =>
    rw [List.foldl_cons,ok i (by simp)]
    exact ih (fun j hj => ok j (by simp [hj]))

theorem homogeneous_lane (e : Algebra) (n : Nat) (x c : Words) (hc : Homogeneous e n c) :
    evalRow e (n+1) (homogeneousInput e n x) c n = unit e := by
  unfold evalRow
  rw [List.range'_1_concat,List.foldl_append]
  have zeros : (List.range' 0 n).foldl (update e (n+1) n (homogeneousInput e n x) c) 0 = 0 :=
    fold_identity _ _ (by
      intro i hi
      have lt : i < n := by simpa [← List.range_eq_range'] using hi
      rw [update,hc i (by omega),if_neg (by omega : i ≠ n)]
      cases e <;> simp [product,add])
  rw [zeros]
  simp only [Nat.zero_add,List.foldl_cons,List.foldl_nil,update,homogeneousInput,if_pos]
  rw [hc n (by omega),if_pos rfl]
  cases e <;> simp [product,add,unit]


private theorem add_assoc (e : Algebra) (a b c : Word) :
    add e (add e a b) c = add e a (add e b c) := by
  cases e
  · exact BitVec.add_assoc a b c
  · exact BitVec.or_assoc a b c
  · exact BitVec.xor_assoc a b c

private theorem add_comm (e : Algebra) (a b : Word) : add e a b = add e b a := by
  cases e
  · exact BitVec.add_comm a b
  · exact BitVec.or_comm a b
  · exact BitVec.xor_comm a b

private theorem fold_seed (e : Algebra) (term : Nat → Word)
    (is : List Nat) (z seed : Word) :
    is.foldl (fun a i => add e a (term i)) (add e z seed) =
      add e (is.foldl (fun a i => add e a (term i)) z) seed := by
  induction is generalizing z with
  | nil => rfl
  | cons j rest ih =>
    simp only [List.foldl_cons]
    rw [add_assoc, add_comm e seed (term j), ← add_assoc, ih]

private theorem without_unit_column (e : Algebra) (n r : Nat) (x c : Words)
    (is : List Nat) (z : Word) (ok : ∀ i ∈ is, i < n) :
    is.foldl (update e (n+1) r (homogeneousInput e n x) c) z =
      is.foldl (update e (n+1) r x c) z := by
  induction is generalizing z with
  | nil => rfl
  | cons j rest ih =>
    have hj := Nat.ne_of_lt (ok j (by simp))
    have tail : ∀ i ∈ rest, i < n := fun i hi => ok i (by simp [hi])
    simp only [List.foldl_cons]
    rw [ih _ tail]
    simp [update, homogeneousInput, hj]

/-- Strict byte admission fixes canonical row/column addresses. The host
may consume only the payload rows, with the unit-coordinate coefficient
as their initial accumulator, independently of values in previous lanes. -/
theorem constant_seed_dense_row (e : Algebra) (n r : Nat) (x c : Words) :
    evalRow e (n+1) (homogeneousInput e n x) c r =
      (List.range' 0 n).foldl (update e (n+1) r x c) (c (r*(n+1)+n)) := by
  unfold evalRow
  rw [List.range'_1_concat,List.foldl_append]
  simp only [Nat.zero_add,List.foldl_cons,List.foldl_nil]
  rw [without_unit_column e n r x c (List.range' 0 n) 0
    (by intro i hi; simpa [← List.range_eq_range'] using hi)]
  let k := c (r*(n+1)+n)
  have unitTerm : product e (unit e) k = k := by
    cases e
    · exact BitVec.one_mul k
    · exact BitVec.allOnes_and
    · exact BitVec.allOnes_and
  have zero : add e 0 k = k := by cases e <;> simp [add]
  rw [update, show homogeneousInput e n x n = unit e from if_pos rfl, unitTerm]
  let term (i : Nat) := product e (x i) (c (r*(n+1)+i))
  have h := fold_seed e term (List.range' 0 n) 0 k
  rw [zero] at h
  exact h.symm

def outputPayload (e : Algebra) (n : Nat) (x c : Words) : List Word :=
  (List.range n).map (evalRow e (n+1) (homogeneousInput e n x) c)

/-- Fusing load/compute/store into an array transform returns the entire
payload. The discarded coordinate is the appropriate multiplicative unit,
and no byte outside the destination (including input and coefficients)
changes. All input words and coefficients above the homogeneous row are
arbitrary 64-bit values, also for both bitwise algebras. -/
theorem apply_equiv {a : Arguments} {n : Nat} {x c : Words} {m : Memory}
    (e : Algebra) (layout : Layout a (n+1))
    (reads : Inputs a (n+1) (homogeneousInput e n x) c m)
    (hc : Homogeneous e n c) :
    ∃ out,
      run a (kernel e (n+1)) ⟨m,[]⟩ = some ⟨out,[]⟩ ∧
      (List.range n).map (fun i => read64 out (addr a.out i)) = outputPayload e n x c ∧
      read64 out (addr a.out n) = unit e ∧
      ∀ j, j < addr a.out 0 ∨ addr a.out (n+1) ≤ j → out j = m j := by
  let y := evalRow e (n+1) (homogeneousInput e n x) c
  let ranges := List.range' 0 (n+1)
  have exactAt (j : Nat) (hj : j < n+1) : read64 (cells a.out ranges y m) (addr a.out j) = y j := by
    rw [cells_get, if_pos (by simpa [ranges,← List.range_eq_range'] using hj)]
  refine ⟨cells a.out ranges y m,kernel_equiv layout reads e [],?_,?_,?_⟩
  · unfold outputPayload
    exact List.map_congr_left (fun j hj => exactAt _ (by have := List.mem_range.mp hj; omega))
  · exact (exactAt _ (Nat.lt_succ_self n)).trans (homogeneous_lane e n x c hc)
  · exact fun j hj => cells_frame _ _ ranges y m j
      (by intro r hr; simpa [ranges,← List.range_eq_range'] using hr) hj

#print axioms read_write
#print axioms kernel_equiv
#print axioms homogeneous_lane
#print axioms apply_equiv

/-! ## The exact function-body bytes

A fixed page limits every used offset to less than 65536. Hence a
canonical offset immediate here has at most three LEB bytes. The decoder
uses the actual unsigned LEB semantics (up to five bytes), independent of
the encoder's one/two/three-byte cases. The Rust verifier independently
checks the module framing, the one function's signature, its exports and
the code section; this bridge starts at that function's locals vector.
-/

abbrev Bytes := List Nat

private def uleb (n : Nat) : Bytes :=
  if n < 128 then [n]
  else if n < 16384 then [128+n%128,n/128]
  else [128+n%128,128+(n/128)%128,n/16384]

private def parseULEB : Nat → Bytes → Option (Nat × Bytes)
  | 0,_ | _,[] => none
  | k+1,b :: bs =>
    if b < 128 then some (b,bs)
    else if b < 256 then do
      let (n, tail) ← parseULEB k bs
      pure (b-128+128*n,tail)
    else none

private theorem parse_uleb_prefix (k n : Nat) (limit : n < 65536) (tail : Bytes) :
    parseULEB (k+3) (uleb n ++ tail) = some (n,tail) := by
  have lo := Nat.mod_lt n (by decide : 0 < 128)
  have hi := Nat.mod_lt (n/128) (by decide : 0 < 128)
  have join := Nat.mod_add_div n 128
  have join2 := Nat.mod_add_div (n/128) 128
  rw [Nat.div_div_eq_div_mul] at join2
  unfold uleb
  split
  · rename_i small
    simp [parseULEB, small]
  split
  · have small : n/128 < 128 := by omega
    have lead : ¬128+n%128 < 128 := by omega
    have byteOk : 128+n%128 < 256 := by omega
    simp [parseULEB,lead,byteOk,small,join]
  · have small : n/16384 < 128 := by omega
    have first : ¬128+n%128 < 128 := by omega
    have firstOk : 128+n%128 < 256 := by omega
    have next : ¬128+(n/128)%128 < 128 := by omega
    have nextOk : 128+(n/128)%128 < 256 := by omega
    simp only [List.cons_append,List.nil_append,parseULEB,first,firstOk,next,nextOk,small,
      if_true,if_false,Option.bind,Bind.bind,Pure.pure]
    change some (128+n%128-128 + 128 * (128+(n/128)%128-128 + 128*(n/16384)),tail) = _
    have eq : 128+n%128-128 + 128 * (128+(n/128)%128-128 + 128*(n/16384)) = n := by
      rw [Nat.add_sub_cancel_left, Nat.add_sub_cancel_left]
      exact (congrArg (fun z => n%128 + 128*z) join2).trans join
    rw [eq]

private def spell : Op → Bytes
  | .localGet n => [0x20,n]
  | .zero64 => [0x42,0]
  | .load64 n => [0x29,3] ++ uleb n
  | .store64 n => [0x37,3] ++ uleb n
  | .binary .mul64 => [0x7e]
  | .binary .add64 => [0x7c]
  | .binary .and64 => [0x83]
  | .binary .or64 => [0x84]
  | .binary .xor64 => [0x85]

private def memoryArg (make : Nat → Op) (xs : Bytes) : Option (Op × Bytes) := do
  let (off,rest) ← parseULEB 5 xs
  if off < 2^32 then some (make off,rest) else none

private def decodeOne : Bytes → Option (Op × Bytes)
  | 0x20 :: n :: rest => if n < 3 then some (.localGet n,rest) else none
  | 0x42 :: 0 :: rest => some (.zero64,rest)
  | 0x29 :: 3 :: rest => memoryArg .load64 rest
  | 0x37 :: 3 :: rest => memoryArg .store64 rest
  | 0x7e :: rest => some (.binary .mul64,rest)
  | 0x7c :: rest => some (.binary .add64,rest)
  | 0x83 :: rest => some (.binary .and64,rest)
  | 0x84 :: rest => some (.binary .or64,rest)
  | 0x85 :: rest => some (.binary .xor64,rest)
  | _ => none

private def encodable : Op → Prop
  | .localGet n => n < 3
  | .load64 off | .store64 off => off < page
  | _ => True

private theorem decodeOne_spell (op : Op) (ok : encodable op) (tail : Bytes) :
    decodeOne (spell op ++ tail) = some (op,tail) := by
  cases op with
  | localGet n => exact if_pos ok
  | zero64 => rfl
  | binary b => cases b <;> rfl
  | load64 n =>
    have fit : n < 2^32 := by unfold encodable page at ok; omega
    simp [spell,decodeOne,memoryArg,parse_uleb_prefix 2 n ok,fit]
  | store64 n =>
    have fit : n < 2^32 := by unfold encodable page at ok; omega
    simp [spell,decodeOne,memoryArg,parse_uleb_prefix 2 n ok,fit]

private def decodeCode : Nat → Bytes → Option (List Op)
  | 0,bytes => if bytes = [0x0b] then some [] else none
  | k+1,bytes =>
    if bytes = [0x0b] then some [] else do
      let (op,rest) ← decodeOne bytes
      let is ← decodeCode k rest
      pure (op :: is)

def decodeBody : Bytes → Option (List Op)
  | 0 :: xs => decodeCode xs.length xs
  | _ => none

private theorem spell_nonempty (op : Op) : spell op ≠ [] := by
  cases op with
  | binary b => cases b <;> decide
  | _ => intro neq; contradiction

private theorem decodeCode_spell (ops : List Op) (valid : ∀ o ∈ ops, encodable o)
    (fuel : Nat) (enough : ops.length ≤ fuel) :
    decodeCode fuel (ops.flatMap spell ++ [0x0b]) = some ops := by
  induction ops generalizing fuel with
  | nil => cases fuel <;> rfl
  | cons op ops ih =>
    cases fuel with
    | zero => simp at enough
    | succ fuel =>
      have tailOK : ∀ o ∈ ops, encodable o := fun o ho => valid o (by simp [ho])
      have ins := decodeOne_spell op (valid _ (by simp)) (ops.flatMap spell ++ [0x0b])
      have suffix := ih tailOK fuel (by simp at enough; omega)
      have notEnd : spell op ++ (ops.flatMap spell ++ [0x0b]) ≠ [0x0b] := by
        intro last
        rw [last] at ins
        contradiction
      rw [List.flatMap_cons, List.append_assoc]
      simp [decodeCode,notEnd,ins,suffix]

private theorem spell_length (ops : List Op) : ops.length ≤ (ops.flatMap spell).length := by
  induction ops with
  | nil => exact Nat.zero_le _
  | cons op ops ih =>
    rw [List.flatMap_cons,List.length_append,List.length_cons]
    have positive := List.length_pos_iff.mpr (spell_nonempty op)
    omega

private theorem kernel_encodable {a : Arguments} {d : Nat} (layout : Layout a d) (e : Algebra) :
    ∀ op ∈ kernel e d, encodable op := by
  intro op h
  unfold kernel at h
  obtain ⟨r,rr,hr⟩ := List.mem_flatMap.mp h
  have ri : r < d := by simpa [← List.range_eq_range'] using rr
  unfold row at hr
  simp only [List.mem_append,List.mem_cons,List.not_mem_nil,or_false] at hr
  rcases hr with ((rfl | rfl) | terms) | rfl
  · change 0 < 3; decide
  · trivial
  · obtain ⟨j,jr,hj⟩ := List.mem_flatMap.mp terms
    have ji : j < d := by simpa [← List.range_eq_range'] using jr
    have readFit := index_fit ji layout.srcFit
    have coeffFit := index_fit (rows_index ri ji) layout.coeffFit
    unfold addr at readFit coeffFit
    simp only [term,List.mem_cons,List.not_mem_nil,or_false] at hj
    rcases hj with rfl | rfl | rfl | rfl | rfl | rfl <;>
      simp only [encodable] <;> try omega
  · have storeFits := index_fit ri layout.outFit
    unfold addr at storeFits
    exact show 8*r < page by omega

def bodyPayload (e : Algebra) (d : Nat) : Bytes :=
  0 :: ((kernel e d).flatMap spell ++ [0x0b])

/-- The byte encoding really has the claimed stack program: this is not
an identity on the abstract matrix operation. -/
theorem decode_payload {a : Arguments} {d : Nat} (h : Layout a d) (e : Algebra) :
    decodeBody (bodyPayload e d) = some (kernel e d) := by
  unfold decodeBody bodyPayload
  apply decodeCode_spell _ (kernel_encodable h e)
  rw [List.length_append]
  exact Nat.le_trans (spell_length _) (Nat.le_add_right _ _)

def executePayload (a : Arguments) (body : Bytes) (m : Memory) : Option Frame := do
  let ops ← decodeBody body
  run a ops ⟨m,[]⟩

/-- A checked payload has the exact transfer effect, with no guest-state
hypotheses. The homogeneity premise is on the checked matrix, not on inputs. -/
theorem checked_body_apply {a : Arguments} {n : Nat} {x c : Words} {m : Memory}
    (e : Algebra) (payload : Bytes) (exactBytes : payload = bodyPayload e (n+1))
    (layout : Layout a (n+1))
    (reads : Inputs a (n+1) (homogeneousInput e n x) c m)
    (hc : Homogeneous e n c) :
    ∃ out,
      executePayload a payload m = some ⟨out,[]⟩ ∧
      (List.range n).map (fun i => read64 out (addr a.out i)) = outputPayload e n x c ∧
      read64 out (addr a.out n) = unit e ∧
      ∀ j, j < addr a.out 0 ∨ addr a.out (n+1) ≤ j → out j = m j := by
  unfold executePayload
  rw [exactBytes, decode_payload layout e]
  exact apply_equiv e layout reads hc

#print axioms evalRow_linearBits_bit
#print axioms decode_payload
#print axioms checked_body_apply
#print axioms constant_seed_dense_row

end Sods.WasmTransfer
