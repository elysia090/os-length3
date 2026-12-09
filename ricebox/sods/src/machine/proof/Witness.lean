import Transitions

namespace MachineProof.Witness

def mapping : Key := .leaf 0 12
def source (k : Key) : Nat :=
  if k = mapping then 4096 else if k = .phys 4096 then 49 else if k = .phys 8192 then 115 else 0
def program (pc : Nat) : Reader :=
  if pc = 0 then .read mapping fun frame => .read (.phys frame) fun b => .done (.output b)
  else .done (.jump 0)
def seed := fresh source
def start := change 2 program seed (.start 0)
def live := change 2 program start (.publish 0)
def writeNew (s : Cache) := change 2 program s (.write (.phys 4096) 115)

-- Every example below is reduced by the Lean kernel on a concrete execution.
example : (walk (program 0) source).1 = [mapping, .phys 4096] := by decide
example : (change 2 program live (.write (.phys 4097) 70)).cells (.live 0) = live.cells (.live 0) := by decide
example : (writeNew live).cells (.live 0) = none ∧ resolve program (writeNew live) 0 0 = .output 115 := by decide
example : (change 2 program (writeNew start) (.publish 0)).cells (.live 0) = none := by decide

-- Countermodels: missing a write notice, omitting a mapping dependency,
-- or republishing a changed candidate gives an actual wrong observable value.
def silentlyWrite (c : Cache) := {c with world:=put c.world (.phys 4096) 115}
abbrev stale (c : Cache) := resolve program c 0 0 ≠ (walk (program 0) c.world).2
example : stale (silentlyWrite live) := by decide
example : stale (change 2 program (silentlyWrite start) (.publish 0)) := by decide
def missingLeaf : Cache :=
  {live with cells := assign live.cells (.live 0) (some ⟨0,1,[.phys 4096],.output 49⟩)}
example : stale (change 2 program missingLeaf (.write mapping 8192)) := by decide

-- Starting from a real live entry, NOT injected numeric tags: a second
-- switch must clear old entries before the bounded epoch returns to 1.
def second := change 2 program live (.switch (put source mapping 8192))
def wrapped := change 2 program second (.switch (put source mapping 8192))
example : second.epoch=2 ∧ second.cells (.live 0)=live.cells (.live 0) := by decide
example : wrapped.epoch=1 ∧ wrapped.cells (.live 0)=none ∧ resolve program wrapped 0 0 = .output 115 := by decide
example : stale {second with epoch:=1} := by decide

def driver : List Command := [
  .edit (.start 0),.edit (.publish 0),.edit (.write (.phys 4097) 70),.run 0 true,
  .run 0 true,.ack 2,.ack 1,.ack 1,
  .edit (.start 1),.edit (.publish 1),.run 1 true,
  .edit (.write (.phys 4096) 115),.edit (.start 0),.edit (.publish 0),.run 0 true,.ack 2]
def begin : Fast := ⟨seed,{},[]⟩
def final := driver.foldl (fastStep (2^64-1) (2^64-1) program) begin
example : final.recent.reverse = [.retire 0,.offer 1 49,.complete 1 49,.retire 1,
    .retire 0,.offer 2 115,.complete 2 115] := by decide
example : final.recent.reverse ≠ [.offer 1 49,.retire 0,.complete 1 49,.retire 1,
    .retire 0,.offer 2 115,.complete 2 115] := by decide

def repProg (_ : Nat) : Reader := .done .repeat
def repDriver (n : Nat) :=
  List.replicate n (.run 0 true : Command) ++ [.signal,.run 0 true,.run 0 false]
def repFinal := (repDriver 2).foldl (fastStep 2 2 repProg) ⟨seed,{left:=5},[]⟩
example : repFinal.recent.reverse = [.element 0 4,.element 0 3,.interrupt 0,.fault 0] ∧
          repFinal.core.left=3 ∧ repFinal.core.pc=0 := by decide

-- Second implementation bridge: nine dword elements start 15 bytes before
-- the nonpresent page, so precisely three complete, then a fault at the REP.
def edgeCommands : List Command := List.replicate 3 (.run 0 true) ++ [.run 0 false]
def edge := edgeCommands.foldl (fastStep 2 2 repProg) ⟨seed,{left:=9},[]⟩
def edgeProjection : String :=
  let count := (edge.recent.filter (fun e => match e with | .element .. => true | _ => false)).length
  let cause := match edge.recent.head? with | some (.fault _) => "fault" | _ => "other"
  s!"rep:{count}:{edge.core.left}:{if edge.core.pc=0 then "same" else "advanced"}:{cause}"

def packet : Event → Option String
  | .offer i b => some s!"offer:{i}:{b}"
  | .complete i b => some s!"complete:{i}:{b}"
  | _ => none

end MachineProof.Witness

open MachineProof.Witness in
def main : IO Unit := do
  IO.println (String.intercalate "," (final.recent.reverse.filterMap packet))
  IO.println edgeProjection
