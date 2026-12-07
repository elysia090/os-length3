import Std

/-! Only private local slots occur in these projected frame actions; a Wasm
instruction's other effects are not part of this theorem. Its destination
value is computed from the same observed operands before either write. -/

namespace FrameInit

abbrev Slot := Nat
abbrev Word := UInt64
abbrev Frame := Slot → Word

def setSlot (f : Frame) (j : Slot) (v : Word) : Frame :=
  fun i => if i = j then v else f i

def agree (a b : Frame) (live : Slot → Prop) : Prop :=
  ∀ i, live i → a i = b i

structure Node where
  reads : List Slot
  write : Option Slot
  exits : List Nat

def closed (graph : Nat → Node) (live : Nat → Slot → Prop) : Prop :=
  ∀ pc i, (i ∈ (graph pc).reads → live pc i) ∧
    (∀ q, q ∈ (graph pc).exits → (graph pc).write ≠ some i → live q i → live pc i)

def commit (n : Node) (f : Frame) (v : Word) : Frame :=
  n.write.elim f (fun i => setSlot f i v)

theorem same_operands {graph live pc a b}
    (checked : closed graph live) (safe : agree a b (live pc)) :
    (graph pc).reads.map a = (graph pc).reads.map b := by
  apply List.map_congr_left
  intro i hi
  exact safe i ((checked pc i).1 hi)

theorem preserve_agreement {graph live pc q a b}
    (checked : closed graph live) (safe : agree a b (live pc))
    (edge : q ∈ (graph pc).exits) (value : Word) :
    agree (commit (graph pc) a value) (commit (graph pc) b value) (live q) := by
  intro i hi
  cases h : (graph pc).write with
  | none =>
    simpa [commit, h] using safe i ((checked pc i).2 q edge (by simp [h]) hi)
  | some j =>
    by_cases eq : i = j
    · simp [commit, h, setSlot, eq]
    · simpa [commit, h, setSlot, eq] using
        safe i ((checked pc i).2 q edge (by simp [h]; exact Ne.symm eq) hi)

inductive Walk (graph : Nat → Node) : Nat → Type where
  | stop (pc) : Walk graph pc
  | step {pc q} (edge : q ∈ (graph pc).exits) (writeValue : Word) (tail : Walk graph q) :
      Walk graph pc

def observeWalk (graph : Nat → Node) {pc : Nat} (f : Frame) : Walk graph pc → List Word
  | .stop _ => []
  | .step _ value tail => (graph pc).reads.map f ++ observeWalk graph (commit (graph pc) f value) tail

theorem same_on_walk {graph live pc a b}
    (checked : closed graph live) (safe : agree a b (live pc)) (walk : Walk graph pc) :
    observeWalk graph a walk = observeWalk graph b walk := by
  induction walk generalizing a b with
  | stop _ => rfl
  | step edge value _ ih =>
    simp only [observeWalk]
    rw [same_operands checked safe, ih (preserve_agreement checked safe edge value)]

/- A physical renaming, injective and applied identically at all uses,
does not affect logical loads/stores. Parameter slots and scratch-stack
slots are fixed by construction; we never reduce the full frame stride. -/
theorem physical_write {a b : Frame} {slot : Slot → Slot}
    (distinct : ∀ {i j}, slot i = slot j → i = j)
    (before : ∀ i, a i = b (slot i)) (j : Slot) (v : Word) :
    ∀ i, setSlot a j v i = setSlot b (slot j) v (slot i) := by
  intro i
  by_cases eq : i = j
  · simp [setSlot, eq]
  · have different : slot i ≠ slot j := fun h => eq (distinct h)
    simpa [setSlot, eq, different] using before i

inductive Event where
  | read (slot : Slot)
  | write (slot : Slot) (value : Word)

inductive Needed (i : Slot) : List Event → Prop where
  | first (tail) : Needed i (.read i :: tail)
  | after_read (j) {tail} : Needed i tail → Needed i (.read j :: tail)
  | after_write (j v) {tail} : i ≠ j → Needed i tail → Needed i (.write j v :: tail)

def observed (f : Frame) : List Event → List Word
  | [] => []
  | .read i :: tail => f i :: observed f tail
  | .write i v :: tail => observed (setSlot f i v) tail

theorem sufficient (trace : List Event) (a b : Frame)
    (h : ∀ i, Needed i trace → a i = b i) :
    observed a trace = observed b trace := by
  induction trace generalizing a b with
  | nil => rfl
  | cons event tail ih =>
    cases event with
    | read j =>
      simp only [observed]
      rw [h j (.first tail)]
      exact congrArg (List.cons (b j)) (ih a b (fun i hi => h i (.after_read j hi)))
    | write j val =>
      simp only [observed]
      apply ih
      intro i hi
      by_cases eq : i = j
      · simp [setSlot, eq]
      · simpa [setSlot, eq] using h i (.after_write j val eq hi)

theorem necessary {i trace} (seen : Needed i trace) {a b : Frame}
    (dirty : a i ≠ b i) :
    observed a trace ≠ observed b trace := by
  induction seen generalizing a b with
  | first tail =>
    intro eq
    exact dirty (List.cons.inj eq).1
  | after_read j _ ih =>
    intro eq
    exact ih dirty (List.cons.inj eq).2
  | after_write j v distinct _ ih =>
    exact ih (by simpa [setSlot, distinct] using dirty)

end FrameInit
