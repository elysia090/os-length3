import ReadWindow

namespace Sods.ReadCohort

abbrev Word := BitVec 64

/-- For one symbolic reply, a source lane consists of its row weight,
its value when this reply is zero, and its coefficient on that reply.
All other entry values and replies are held fixed. -/
structure Lane where
  weight : Word
  base : Word
  slope : Word

def value (x : Word) : List Lane → Word
  | [] => 0
  | l::ls => l.weight * (l.base + l.slope*x) + value x ls

def base : List Lane → Word
  | [] => 0
  | l::ls => l.weight*l.base + base ls

def coefficient : List Lane → Word
  | [] => 0
  | l::ls => l.weight*l.slope + coefficient ls

/-- Advance just a reply column, using the same simultaneous affine row
that defines the actual state transfer. This does not evaluate the read. -/
theorem project (x : Word) (lanes : List Lane) :
    value x lanes = base lanes + coefficient lanes*x := by
  induction lanes with
  | nil => simp [value, base, coefficient]
  | cons l ls ih =>
    simp only [value, base, coefficient, ih, BitVec.mul_add, BitVec.add_mul, BitVec.mul_assoc]
    simp only [BitVec.add_assoc]
    congr 1
    rw [← BitVec.add_assoc (l.weight * (l.slope * x)),
        ← BitVec.add_assoc (base ls), BitVec.add_comm (l.weight * (l.slope * x)) (base ls)]

theorem zeroIndependent (lanes : List Lane) (zero : coefficient lanes = 0)
    (u v : Word) : value u lanes = value v lanes := by
  rw [project,project,zero]
  have hu : (0 : Word)*u = 0 := BitVec.zero_mul
  have hv : (0 : Word)*v = 0 := BitVec.zero_mul
  exact congrArg (base lanes + ·) (hu.trans hv.symm)

/-- A genuine witness also needs two *legal* histories. In particular,
unaltered authority and alias-consistent replies are not consequences of
having a nonzero coefficient in a freely varying reply domain. -/
theorem legalPair (lanes : List Lane) (legal : Word → Prop) (u v : Word)
    (hu : legal u) (hv : legal v) (differ : coefficient lanes*u ≠ coefficient lanes*v) :
    ∃ a b, legal a ∧ legal b ∧ value a lanes ≠ value b lanes := by
  refine ⟨u,v,hu,hv,?_⟩
  intro eq
  rw [project,project,BitVec.add_comm (base lanes),BitVec.add_comm (base lanes)] at eq
  exact differ ((BitVec.add_left_inj (base lanes)).mp eq)

theorem equalAliasMayCancel (a b reply : Word) (zero : a+b=0) :
    a*reply+b*reply=0 := by
  rw [← BitVec.add_mul,zero]
  exact BitVec.zero_mul

/-- A distinct read-input slot has no producer before its own read. A
restart before that read leaves its coefficient zero up to that cell.
The same suffix can then advance the coefficient from its unique producer. -/
theorem zeroUntilProducer {C : Type} (z : C) (before : List (C → C))
    (linear : ∀ f ∈ before, f z = z) :
    before.foldl (fun c f => f c) z = z := by
  induction before with
  | nil => rfl
  | cons f fs ih =>
    simp only [List.foldl_cons]
    rw [linear f List.mem_cons_self]
    exact ih (fun g h => linear g (List.mem_cons_of_mem _ h))

theorem restartBeforeOneProducer {C : Type} (z : C) (before after : List (C → C))
    (introduce : C → C) (linear : ∀ f ∈ before, f z = z) :
    after.foldl (fun c f => f c) (introduce (before.foldl (fun c f => f c) z)) =
      after.foldl (fun c f => f c) (introduce z) := by
  rw [zeroUntilProducer z before linear]

#print axioms project
#print axioms zeroIndependent
#print axioms legalPair
#print axioms equalAliasMayCancel
#print axioms zeroUntilProducer
#print axioms restartBeforeOneProducer

end Sods.ReadCohort
