import Std

namespace MachineProof

/-- One logical fact may be shared by arbitrarily many programs/aliases. -/
inductive Key where
  | phys (byteAddress : Nat)
  | leaf (virtualBase sizeLog : Nat)
  deriving DecidableEq, Repr

abbrev Store := Key → Nat
inductive Op where
  | add (n : Nat)
  | jump (pc : Nat)
  | output (byte : Nat)
  | repeat
  | fault
  deriving DecidableEq, Repr

/-- A decoder is a terminating decision tree: the *next key* can depend on
    the byte or mapping just read. Thus a saved static list is not an oracle. -/
inductive Reader where
  | done (op : Op)
  | read (key : Key) (next : Nat → Reader)

def walk (p : Reader) (m : Store) : List Key × Op :=
  match p with
  | .done op => ([],op)
  | .read k next => let r := walk (next (m k)) m; (k :: r.1,r.2)

def put (m : Store) (k : Key) (v : Nat) : Store := fun q => if q = k then v else m q

/-- Including mapping keys is essential: changing a mapping can change which
    physical keys the remainder of the walk would read. -/
theorem disjoint_walk (p : Reader) (m : Store) (k : Key) (v : Nat)
    (h : k ∉ (walk p m).1) : walk p (put m k v) = walk p m := by
  induction p with
  | done => rfl
  | read q next ih =>
    simp only [walk, List.mem_cons, not_or] at h
    have neq : q ≠ k := Ne.symm h.1
    simp only [walk, put, if_neg neq]
    exact congrArg (fun r : List Key × Op => (q :: r.1,r.2)) (ih (m q) h.2)

/-- A cold decoder may observe keys in separate steps. This evidence records
    actual values (not merely an assumed footprint) along a path. -/
inductive Prefix : Reader → List (Key × Nat) → Reader → Prop where
  | stop (p : Reader) : Prefix p [] p
  | next (k : Key) (f : Nat → Reader) (v : Nat) (rest : List (Key × Nat))
      (tail : Reader) (h : Prefix (f v) rest tail) :
      Prefix (.read k f) ((k,v)::rest) tail

def Agrees (m : Store) (observed : List (Key × Nat)) : Prop :=
  ∀ x ∈ observed, m x.1 = x.2

theorem prefix_walk {p suffix : Reader} {facts : List (Key × Nat)}
    (h : Prefix p facts suffix) (m : Store) (valid : Agrees m facts) :
    walk p m = (facts.map Prod.fst ++ (walk suffix m).1, (walk suffix m).2) := by
  induction h with
  | stop => simp
  | next k f v rest tail _ ih =>
    have headEq : m k = v := valid (k,v) (by simp)
    have tailOK : Agrees m rest := fun x hx => valid x (List.mem_cons_of_mem _ hx)
    simp [walk,headEq,ih tailOK]

theorem unrelated_preserves_prefix (m : Store) (facts : List (Key × Nat)) (k : Key) (v : Nat)
    (before : Agrees m facts) (disjoint : k ∉ facts.map Prod.fst) : Agrees (put m k v) facts := by
  intro x hx
  have different : x.1 ≠ k := by
    intro eq; exact disjoint (eq ▸ List.mem_map_of_mem hx)
  simp [put,different,before x hx]

abbrev Programs := Nat → Reader
inductive Slot where | pending | live (number : Nat) deriving DecidableEq, Repr
structure UnitCode where
  pc : Nat
  stamp : Nat
  keys : List Key
  op : Op
  deriving DecidableEq, Repr
abbrev Cells := Slot → Option UnitCode

structure Cache where
  world : Store
  epoch : Nat
  cells : Cells

def compile (prog : Programs) (s : Cache) (pc : Nat) : UnitCode :=
  let r := walk (prog pc) s.world
  ⟨pc,s.epoch,r.1,r.2⟩

theorem completed_prefix_is_compile (prog : Programs) (s : Cache) (pc : Nat)
    (facts : List (Key × Nat)) (op : Op) (h : Prefix (prog pc) facts (.done op))
    (ok : Agrees s.world facts) :
    (⟨pc,s.epoch,facts.map Prod.fst,op⟩ : UnitCode) = compile prog s pc := by
  have result : walk (prog pc) s.world = (facts.map Prod.fst,op) := by
    simpa [walk] using prefix_walk h s.world ok
  simp [compile,result]

def empty : Cells := fun _ => none
def fresh (m : Store) : Cache := ⟨m,1,empty⟩
def assign (xs : Cells) (i : Slot) (new : Option UnitCode) : Cells :=
  fun j => if j = i then new else xs j

def without (xs : Cells) (k : Key) : Cells := fun i =>
  match xs i with
  | some u => if k ∈ u.keys then none else some u
  | none => none

inductive Edit where
  | start (pc : Nat)
  | publish (slot : Nat)
  | evict (slot : Slot)
  | write (key : Key) (value : Nat)
  | invalidate (key : Key)
  | switch (newMapping : Store)

/-- cap is the greatest usable positive epoch, 2^64−1 for the production
    counter. Old entries may remain at ordinary context changes; on recycling
    1 we discard *all* slots, including a candidate waiting for the linker. -/
def change (cap : Nat) (prog : Programs) (s : Cache) (e : Edit) : Cache :=
  match e with
  | .start pc => {s with cells := assign s.cells .pending (some (compile prog s pc))}
  | .publish i =>
    let clear := assign s.cells .pending none
    match s.cells .pending with
    | some u => if u.stamp = s.epoch then {s with cells := assign clear (.live i) (some u)}
                else {s with cells := clear}
    | none => {s with cells := clear}
  | .evict i => {s with cells := assign s.cells i none}
  | .write k v => if s.world k = v then s else {s with world := put s.world k v, cells := without s.cells k}
  | .invalidate k => {s with cells := without s.cells k}
  | .switch m => if s.epoch < cap then ⟨m,s.epoch+1,s.cells⟩ else fresh m

def Good (prog : Programs) (m : Store) (epoch : Nat) (u : UnitCode) : Prop :=
  u.stamp ≤ epoch ∧ (u.stamp = epoch → (u.keys,u.op) = walk (prog u.pc) m)
def All (P : UnitCode → Prop) (xs : Cells) : Prop :=
  ∀ i u, xs i = some u → P u
def Sound (prog : Programs) (s : Cache) : Prop := All (Good prog s.world s.epoch) s.cells

theorem sound_fresh (p : Programs) (m : Store) : Sound p (fresh m) := by
  intro i u h; simp [fresh, empty] at h

private theorem all_assign {P : UnitCode → Prop} {xs : Cells} (hx : All P xs)
    (i : Slot) (n : Option UnitCode) (hn : ∀ u, n = some u → P u) : All P (assign xs i n) := by
  intro j u hu
  by_cases eq : j = i
  · exact hn u (by simpa [assign, eq] using hu)
  · exact hx j u (by simpa [assign, eq] using hu)

private theorem all_clear {P : UnitCode → Prop} {xs : Cells} (hx : All P xs) (i : Slot) :
    All P (assign xs i none) := all_assign hx i none (by simp)

private theorem retained (xs : Cells) (k : Key) (i : Slot) (u : UnitCode)
    (h : without xs k i = some u) : xs i = some u ∧ k ∉ u.keys := by
  cases hw : xs i with
  | none => simp [without, hw] at h
  | some old =>
    by_cases tracked : k ∈ old.keys
    · simp [without,hw,tracked] at h
    · have : old = u := by simpa [without,hw,tracked] using h
      subst u
      exact ⟨rfl, tracked⟩

theorem sound_change (cap : Nat) (p : Programs) (s : Cache) (e : Edit) (ok : Sound p s) :
    Sound p (change cap p s e) := by
  cases e with
  | start pc =>
    apply all_assign ok
    intro u h; cases h
    exact ⟨Nat.le_refl _, fun _ => by simp [compile]⟩
  | evict i => exact all_clear ok i
  | publish i =>
    unfold change
    cases hp : s.cells .pending with
    | none => exact all_clear ok .pending
    | some u =>
      by_cases hc : u.stamp = s.epoch
      · simp only [if_pos hc]; apply all_assign (all_clear ok .pending)
        intro z hz; cases hz; exact ok .pending u hp
      · simp only [if_neg hc]; exact all_clear ok .pending
  | invalidate k =>
    intro i u h; exact ok i u (retained s.cells k i u h).1
  | write k v =>
    by_cases same : s.world k = v
    · simpa [change,same] using ok
    · intro i u hu
      have h := retained s.cells k i u (by simpa [change,same] using hu)
      obtain ⟨bound,eq⟩ := ok i u h.1
      simp only [change,if_neg same,Good]
      refine ⟨bound,fun cur => ?_⟩
      have matched := eq cur
      have untouched : k ∉ (walk (p u.pc) s.world).1 := (congrArg Prod.fst matched) ▸ h.2
      exact matched.trans (disjoint_walk (p u.pc) s.world k v untouched).symm
  | switch m =>
    by_cases room : s.epoch < cap
    · intro i u hu
      obtain ⟨bound,_⟩ := ok i u (by simpa [change,room] using hu)
      simp only [change,if_pos room,Good]
      exact ⟨by omega, by omega⟩
    · simpa [change,room] using sound_fresh p m

theorem epoch_bound (cap : Nat) (positive : 0 < cap) (p : Programs) (s : Cache) (e : Edit)
    (h : 0 < s.epoch ∧ s.epoch ≤ cap) :
    0 < (change cap p s e).epoch ∧ (change cap p s e).epoch ≤ cap := by
  cases e <;> simp only [change, fresh] <;> (repeat' split) <;> simp_all <;> omega

/-- This is the actual abstract hot lookup: tag and PC only, no byte reread.
    The reference cold-decodes from current mapping+RAM. -/
def resolve (p : Programs) (s : Cache) (pc slot : Nat) : Op :=
  match s.cells (.live slot) with
  | some u => if u.pc = pc ∧ u.stamp = s.epoch then u.op else (walk (p pc) s.world).2
  | none => (walk (p pc) s.world).2

theorem no_stale (p : Programs) (s : Cache) (pc slot : Nat) (ok : Sound p s) :
    resolve p s pc slot = (walk (p pc) s.world).2 := by
  cases h : s.cells (.live slot) with
  | none => simp [resolve,h]
  | some u =>
    by_cases valid : u.pc = pc ∧ u.stamp = s.epoch
    · simpa [resolve,h,valid,valid.1] using congrArg Prod.snd ((ok (.live slot) u h).2 valid.2)
    · simp [resolve,h,valid]

end MachineProof
