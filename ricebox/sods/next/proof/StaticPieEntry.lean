import OwnedCurrentCut

namespace Sods.StaticPieEntry

abbrev Word := BitVec 64
abbrev Snapshot := Word → Word

/-- A single hypothetical host-applied RELATIVE record. This is a
comparison oracle, not a startup action. The admitted initial owner reads
the unmodified file snapshot instead. -/
def preapply (file : Snapshot) (place bias addend : Word) (addr : Word) : Word :=
  if addr = place then bias + addend else file addr

theorem unchanged_at_other_word (file : Snapshot) (place bias addend addr : Word)
    (other : addr ≠ place) : preapply file place bias addend addr = file addr := by
  simp [preapply,other]

/-- A host shadow write cannot be substituted for startup mapping iff the
first word observation at the target can tell the two snapshots apart. -/
theorem preapplication_invisible_iff (file : Snapshot) (place bias addend : Word) :
    (∀ addr, preapply file place bias addend addr = file addr) ↔ file place = bias + addend := by
  constructor
  · intro h
    simpa [preapply] using (h place).symm
  · intro h addr
    by_cases same : addr = place
    · simp [preapply,same,h]
    · simp [preapply,same]

theorem link_word_rejects_nonzero_preapplication (file : Snapshot) (place bias addend : Word)
    (original : file place = addend) :
    preapply file place bias addend place = file place ↔ bias = 0 := by
  have selected : preapply file place bias addend place = bias + addend := by simp [preapply]
  rw [selected,original]
  constructor
  · intro equal
    have cancel : (bias + addend) - addend = addend - addend :=
      congrArg (fun value : Word => value - addend) equal
    simpa only [BitVec.add_sub_cancel,BitVec.sub_self] using cancel
  · intro zero
    simp [zero]

-- A legitimate snapshot of the selected word broadens entry admission
-- without moving the first I/O edge ahead of the paid quiet prefix.
theorem first_observation_requires_funding (quiet fuel : Nat) :
    (OwnedCurrentCut.cut quiet fuel .service).stop = .offer ↔ quiet < fuel := by
  simp [OwnedCurrentCut.offer_iff]

example : preapply (fun _ => (0x3008 : Word)) 0x3000 0x400000 0x3008 0x3000
    ≠ 0x3008 := by decide

#print axioms unchanged_at_other_word
#print axioms preapplication_invisible_iff
#print axioms link_word_rejects_nonzero_preapplication
#print axioms first_observation_requires_funding

end Sods.StaticPieEntry
