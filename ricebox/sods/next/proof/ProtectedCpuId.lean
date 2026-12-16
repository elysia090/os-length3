import Init.Data.BitVec.Lemmas
import Init.Omega

namespace Sods.ProtectedCpuId

abbrev Dword := BitVec 32

structure Reply where
  eax : Dword
  ebx : Dword
  edx : Dword
  ecx : Dword
  deriving DecidableEq

def identityOnly : Reply :=
  ⟨0,0x73646f53,0x74726956,0x316c6175⟩

def query (bound : Bool) (leaf _subleaf : Dword) : Option Reply :=
  if bound ∧ leaf = 0 then some identityOnly else none

theorem acceptsExactlyBoundLeafZero (bound : Bool) (leaf subleaf : Dword) :
    query bound leaf subleaf = some identityOnly ↔ bound = true ∧ leaf = 0 := by
  cases bound <;> simp [query]

theorem subleafCannotChangeLeafZero (bound : Bool) (a b : Dword) :
    query bound 0 a = query bound 0 b := rfl

theorem authorityCannotBeInferredFromGuestInputs :
    ¬ ∃ f : Dword → Dword → Option Reply, ∀ bound leaf subleaf,
      f leaf subleaf = query bound leaf subleaf := by
  rintro ⟨f,h⟩
  have absent : f 0 0 = none := h false 0 0
  have present : f 0 0 = some identityOnly := h true 0 0
  rw [absent] at present
  cases present

theorem neitherFeatureLeafIsAvailable (bound : Bool) (subleaf : Dword) :
    query bound 1 subleaf = none ∧ query bound 0x80000001 subleaf = none := by
  change query bound 1 0 = none ∧ query bound 0x80000001 0 = none
  cases bound <;> decide

def encodingOrder (r : Reply) : List Dword := [r.eax,r.ecx,r.edx,r.ebx]

theorem exactEncodingOrder :
    encodingOrder identityOnly = [0,0x316c6175,0x74726956,0x73646f53] := rfl

structure Cut where
  pc : Nat
  retired : Nat
  flags : Dword
  lanes : List Dword
  otherGprs : List Dword
  deriving DecidableEq

def publish (fuel : Nat) (reply : Option Reply) (s : Cut) : Cut :=
  match fuel,reply with
  | _+1,some r => {s with pc:=s.pc+2,retired:=s.retired+1,lanes:=encodingOrder r}
  | _,_ => s

theorem deniedOrUnpaidPublishesNothing (fuel : Nat) (reply : Option Reply) (s : Cut)
    (unfunded : fuel=0 ∨ reply=none) : publish fuel reply s = s := by
  rcases unfunded with h | h
  · simp [publish,h]
  · cases fuel <;> simp [publish,h]

theorem leafZeroPublishesOnlyFourRegistersAndPc (extra : Nat) (s : Cut) :
    publish (extra+1) (query true 0 0) s =
      {s with pc:=s.pc+2,retired:=s.retired+1,lanes:=[0,0x316c6175,0x74726956,0x73646f53]} := rfl

-- The first signed qualification predicate compares the maximum advertised
-- basic function unsigned against 1. Vendor chunks are not feature bits.
def signedFirstCheck (r : Reply) : Prop := r.eax.toNat ≥ 1
instance (r : Reply) : Decidable (signedFirstCheck r) := inferInstanceAs (Decidable (_ ≥ _))

theorem diagnosticDoesNotPassSignedCheck : ¬ signedFirstCheck identityOnly := by decide

theorem exactSignedFailureTarget (pc : Nat) (atBranch : pc=0x01b5ef0e) :
    pc+6+0xd2 = 0x01b5efe6 := by simp [atBranch]

end Sods.ProtectedCpuId
