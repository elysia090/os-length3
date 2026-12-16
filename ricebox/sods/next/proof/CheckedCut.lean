import Verifieder

/-! Composition of two independently authorized cut certificates. This
does not compose past a request or conjure a different source at resume. -/
namespace Sods.CheckedCut
open Sods.Model Sods.Verifieder

theorem invoke_split {image : Image} {pc first more cap₁ cap₂ : Nat}
    (a : Checked image pc first cap₁) (live : Authority) (x : Word)
    (left : Result) (work₁ : Nat)
    (h₁ : invoke a live x = some (left,work₁))
    (openCut : left.stop = .budget)
    (b : Checked image left.pc more cap₂) (right : Result) (work₂ : Nat)
    (h₂ : invoke b live left.word = some (right,work₂)) :
    left.join right = runImage image (first+more) pc x ∧
      work₁ + work₂ ≤ cap₁+cap₂ := by
  have e₁ := (invoke_exact a live x (left,work₁)).mp h₁
  have e₂ := (invoke_exact b live left.word (right,work₂)).mp h₂
  have leftExact : left = runImage image first pc x := congrArg Prod.fst e₁.2
  have rightExact : right = runImage image more left.pc left.word := congrArg Prod.fst e₂.2
  have exactSplit := image_split image first more pc x
  dsimp only at exactSplit
  rw [← leftExact, openCut, ← rightExact] at exactSplit
  exact ⟨exactSplit.symm, Nat.add_le_add (invoke_cost a h₁) (invoke_cost b h₂)⟩

theorem stale_invocation {image : Image} {pc fuel cap : Nat}
    (checked : Checked image pc fuel cap) (live : Authority)
    (stale : live ≠ image.authority) (x : Word) :
    invoke checked live x = none := by
  simp [invoke,stale]

private def source : Image :=
  ⟨⟨11,8⟩,[.write (.add .input (.imm 2)),.request 5 .input]⟩

private def approved : Candidate :=
  ⟨⟨11,8⟩,⟨.add .input (.imm 2),1,2,1,.request 5 (.add .input (.imm 2)) 2⟩⟩

private def trial (live : Authority) (x : Word) : Option (Result × Nat) := do
  let handle ← verify source 0 2 6 approved
  invoke handle live x

example : trial ⟨11,8⟩ (-1#64) = some (⟨1,1,2,1,.request 5 1 2⟩,6) := by decide
example : trial ⟨11,9⟩ (-1#64) = none := by decide

private def identityImage : Image := ⟨⟨11,8⟩,[.write (.add .input (.imm 0))]⟩
private def alternative : Candidate := ⟨⟨11,8⟩,⟨.input,1,1,1,.exit⟩⟩

/-- An exact, cheaper algebraic representation can be outside this
particular syntactic checker. Such failure is not a lower bound. -/
theorem non_admission_is_not_inequality :
    (∀ x, alternative.plan.evaluate x = runImage identityImage 1 0 x) ∧
    (verify identityImage 0 1 10 alternative).isSome = false := by
  constructor
  · intro x
    simp [alternative,Plan.evaluate,Event.observe,runImage,identityImage,run,Result.chargeWrite,Expr.eval]
  · decide

end Sods.CheckedCut

#print axioms Sods.CheckedCut.invoke_split
#print axioms Sods.CheckedCut.stale_invocation
#print axioms Sods.CheckedCut.non_admission_is_not_inequality
