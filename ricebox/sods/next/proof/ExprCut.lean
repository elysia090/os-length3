import Std

namespace Sods.ExprCut

abbrev Word := BitVec 64
abbrev State (n : Nat) := Fin n → Word

inductive Expr (Op : Type) (n : Nat) where
  | input (i : Fin n)
  | constant (v : Word)
  | binary (op : Op) (l r : Expr Op n)

variable {Op : Type} {n : Nat}
abbrev Meaning (Op : Type) := Op → Word → Word → Word
abbrev Transfer (Op : Type) (n : Nat) := Fin n → Expr Op n

def Expr.eval (meaning : Meaning Op) (s : State n) : Expr Op n → Word
  | .input i => s i
  | .constant v => v
  | .binary op l r => meaning op (l.eval meaning s) (r.eval meaning s)

def Expr.subst (before : Transfer Op n) : Expr Op n → Expr Op n
  | .input i => before i
  | .constant v => .constant v
  | .binary op l r => .binary op (l.subst before) (r.subst before)

def denote (m : Meaning Op) (t : Transfer Op n) (s : State n) : State n :=
  fun i => (t i).eval m s

theorem subst_exact (m : Meaning Op) (before : Transfer Op n) (s : State n)
    (e : Expr Op n) : (e.subst before).eval m s = e.eval m (denote m before s) := by
  induction e with
  | input i => rfl
  | constant v => rfl
  | binary op l r il ir => simp only [Expr.subst, Expr.eval, il, ir]

/-- Each output is substituted against the same previous state: no
earlier output in this very transfer is available to a later one. -/
def thenDo (before after : Transfer Op n) : Transfer Op n :=
  fun i => (after i).subst before

theorem simultaneous_exact (m : Meaning Op) (before after : Transfer Op n) (s : State n) :
    denote m (thenDo before after) s = denote m after (denote m before s) := by
  funext i
  exact subst_exact m before s (after i)

def assemble (ops : List (Transfer Op n)) : Transfer Op n :=
  ops.foldl thenDo Expr.input

def reference (m : Meaning Op) (ops : List (Transfer Op n)) (start : State n) : State n :=
  ops.foldl (fun s t => denote m t s) start

private theorem fold_exact (m : Meaning Op) (ops : List (Transfer Op n))
    (before : Transfer Op n) (s : State n) :
    denote m (ops.foldl thenDo before) s = reference m ops (denote m before s) := by
  induction ops generalizing before with
  | nil => rfl
  | cons t tail ih =>
    simp only [reference, List.foldl_cons]
    rw [ih, simultaneous_exact]
    rfl

theorem assemble_exact (m : Meaning Op) (ops : List (Transfer Op n)) (s : State n) :
    denote m (assemble ops) s = reference m ops s := fold_exact m ops Expr.input s

def funded (ops : List (Transfer Op n)) (pc fuel : Nat) : List (Transfer Op n) :=
  (ops.drop pc).take fuel

theorem funded_count (ops : List (Transfer Op n)) (pc fuel : Nat) :
    (funded ops pc fuel).length = min fuel (ops.length-pc) := by simp [funded]

theorem interval_exact (m : Meaning Op) (ops : List (Transfer Op n)) (pc fuel : Nat) (s : State n) :
    denote m (assemble (funded ops pc fuel)) s =
      reference m ((ops.drop pc).take (min fuel (ops.length-pc))) s := by
  rw [assemble_exact, funded, ← List.length_drop]
  exact congrArg (fun xs => reference m xs s) List.take_eq_take_min

theorem zero_unpaid (m : Meaning Op) (ops : List (Transfer Op n)) (pc : Nat) (s : State n) :
    denote m (assemble (funded ops pc 0)) s = s := by rfl

theorem funded_split (m : Meaning Op) (ops : List (Transfer Op n))
    (pc first second : Nat) (s : State n) :
    denote m (assemble (funded ops pc (first+second))) s =
      denote m (thenDo (assemble (funded ops pc first))
        (assemble (funded ops (pc + (funded ops pc first).length) second))) s := by
  rw [simultaneous_exact]
  simp only [assemble_exact, funded, reference, List.take_add, List.foldl_append, List.drop_drop]
  have eq : (ops.drop (pc + (List.take first (ops.drop pc)).length)).take second =
      (ops.drop (pc+first)).take second := by
    by_cases h : first ≤ (ops.drop pc).length
    · simp [List.length_take_of_le h]
    · have le : (ops.drop pc).length ≤ first := by omega
      have a : ops.length ≤ pc + (List.take first (ops.drop pc)).length := by
        simp only [List.length_take, List.length_drop] at *
        rw [Nat.min_eq_right le]
        omega
      have b : ops.length ≤ pc+first := by
        simp only [List.length_drop] at le
        omega
      rw [List.drop_eq_nil_of_le a, List.drop_eq_nil_of_le b]
  rw [eq]

section Live

/-- A DAG encoding may share nodes. Node indices need only be
well-founded; all edges go to a strictly smaller topological rank. -/
inductive Node (Op : Type) (n : Nat) where
  | input (i : Fin n)
  | constant (v : Word)
  | binary (op : Op) (l r : Nat)

def Node.localEval (m : Meaning Op) (s : State n) (values : Nat → Word) :
    Node Op n → Word
  | .input i => s i
  | .constant v => v
  | .binary op l r => m op (values l) (values r)

def Topological (graph : Nat → Node Op n) : Prop :=
  ∀ i op l r, graph i = .binary op l r → l < i ∧ r < i

inductive Live (graph : Nat → Node Op n) (out : Nat → Prop) : Nat → Prop where
  | root {i} : out i → Live graph out i
  | left {i op l r} : Live graph out i → graph i = .binary op l r → Live graph out l
  | right {i op l r} : Live graph out i → graph i = .binary op l r → Live graph out r

/-- Retaining the actual local equation on every transitive dependency of
the requested outputs suffices. Unreachable node values are arbitrary. -/
theorem live_pruning (m : Meaning Op) (s : State n) (graph : Nat → Node Op n)
    (out : Nat → Prop) (topo : Topological graph) (full pruned : Nat → Word)
    (full_ok : ∀ i, full i = (graph i).localEval m s full)
    (pruned_ok : ∀ i, Live graph out i → pruned i = (graph i).localEval m s pruned) :
    ∀ i, Live graph out i → full i = pruned i := by
  intro i
  induction i using Nat.strongRecOn with
  | ind i ih =>
    intro live
    rw [full_ok i, pruned_ok i live]
    cases b : graph i with
    | input j => rfl
    | constant v => rfl
    | binary op l r =>
      obtain ⟨ltl,ltr⟩ := topo i op l r b
      simp only [Node.localEval]
      rw [ih l ltl (.left live b), ih r ltr (.right live b)]

end Live

#print axioms Sods.ExprCut.simultaneous_exact
#print axioms Sods.ExprCut.interval_exact
#print axioms Sods.ExprCut.funded_split
#print axioms Sods.ExprCut.live_pruning

end Sods.ExprCut
