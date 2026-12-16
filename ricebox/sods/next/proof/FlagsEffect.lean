import Std.Tactic
/-!
# Snapshot-based CMP flags

The closed profile accepts register CMP 39/3B at widths 16, 32, and
64. One affine transfer captures the entering values of both operands
and the width. It does not modify a GPR. The Rust cut projection computes
flags once from the last capture; it does not look at live operands.

First connect the exact formulas used by the projection to architectural
subtraction. Then establish that moving evaluation to the cut is lawful
for any finite sequence of captures and flag-preserving transfers.
-/
namespace Sods.FlagsEffect

abbrev Word := BitVec 64

inductive Width where
  | word | dword | qword

def Width.bits : Width → Nat
  | .word => 16
  | .dword => 32
  | .qword => 64

theorem Width.fits (e : Width) : 8 ≤ e.bits ∧ e.bits ≤ 64 := by cases e <;> decide

def narrow (w : Nat) (a : Word) : Word := a &&& BitVec.ofNat 64 (2^w - 1)

private theorem toNatWiden {w : Nat} (fits : w ≤ 64) (x : BitVec w) :
    (x.setWidth 64).toNat = x.toNat := by
  rw [BitVec.toNat_setWidth,Nat.mod_eq_of_lt]
  exact Nat.lt_of_lt_of_le x.isLt (Nat.pow_le_pow_right (by decide) fits)

private theorem narrow_is_resize {w : Nat} (fits : w ≤ 64) (x : Word) :
    narrow w x = (x.setWidth w).setWidth 64 := by
  apply BitVec.eq_of_toNat_eq
  rw [narrow,BitVec.toNat_and,BitVec.toNat_ofNat,
    Nat.mod_eq_of_lt (by have := Nat.pow_le_pow_right (by decide : 0 < 2) fits
                         have := Nat.two_pow_pos w; omega),
    Nat.and_two_pow_sub_one_eq_mod,toNatWiden fits,BitVec.toNat_setWidth]

private theorem subtractLow {w : Nat} (fits : w ≤ 64) (a b : Word) :
    (a-b).setWidth w = a.setWidth w - b.setWidth w := by
  apply BitVec.eq_of_toNat_eq
  rw [BitVec.toNat_setWidth,BitVec.toNat_sub,Nat.mod_mod_of_dvd _ (Nat.pow_dvd_pow 2 fits),
    BitVec.toNat_sub,BitVec.toNat_setWidth,BitVec.toNat_setWidth]
  let M := 2^64
  let m := 2^w
  change (M-b.toNat+a.toNat)%m = (m-b.toNat%m+a.toNat%m)%m
  have bb : b.toNat ≤ M := Nat.le_of_lt b.isLt
  have sum := Nat.mod_add_mod_eq (a:=M-b.toNat) (b:=b.toNat) (c:=m)
  rw [Nat.sub_add_cancel bb,Nat.mod_eq_zero_of_dvd (Nat.pow_dvd_pow 2 fits)] at sum
  change (M-b.toNat)%m+b.toNat%m = 0+(if (M-b.toNat)%m+b.toNat%m<m then 0 else m) at sum
  have smaller : (M-b.toNat)%m = (m-b.toNat%m)%m := by
    have rm : b.toNat%m < m := Nat.mod_lt b.toNat (Nat.two_pow_pos w)
    split at sum
    · have z : (M-b.toNat)%m = 0 := by omega
      have z' : b.toNat%m = 0 := by omega
      rw [z,z',Nat.sub_zero,Nat.mod_self]
    · have rem : m-b.toNat%m < m := by
        have rs : (M-b.toNat)%m < m := Nat.mod_lt _ (Nat.two_pow_pos w)
        omega
      rw [Nat.mod_eq_of_lt rem]
      omega
  conv => lhs; rw [Nat.add_mod,smaller,Nat.mod_add_mod]

def parity (x : Nat) : Bool :=
  (List.range 8).countP (fun i => (x % 256).testBit i) % 2 == 0

def flag (i : Nat) (v : Bool) : Word := if v then BitVec.twoPow 64 i else 0

def mask : Word := 0x8d5

def put (old : Word) (cf pf af zf sf ofl : Bool) : Word :=
  (old &&& ~~~mask) ||| flag 0 cf ||| flag 2 pf ||| flag 4 af |||
    flag 6 zf ||| flag 7 sf ||| flag 11 ofl

/-- The wide operations in the Rust cut projection. -/
def project (w : Width) (old left right : Word) : Word :=
  let a := narrow w.bits left
  let b := narrow w.bits right
  let r := narrow w.bits (a-b)
  let sign := BitVec.twoPow 64 (w.bits-1)
  put old (decide (a.toNat < b.toNat)) (parity r.toNat)
    (decide (a.toNat &&& 15 < b.toNat &&& 15))
    (decide (r = 0)) (decide ((r &&& sign) ≠ 0))
    (decide ((((a ^^^ b) &&& (a ^^^ r)) &&& sign) ≠ 0))

/-- The reference arithmetic flags at the operand width: low-nibble
borrow, low-byte parity, wrapped zero/sign and mathematical signed overflow. -/
def architectural (w : Width) (old left right : Word) : Word :=
  let a := left.setWidth w.bits
  let b := right.setWidth w.bits
  let r := a-b
  put old (decide (a.toNat < b.toNat)) (parity r.toNat)
    (decide (a.toNat % 16 < b.toNat % 16))
    (decide (r = 0)) r.msb (a.ssubOverflow b)

private theorem masked_bit (x : Word) (i : Nat) (fits : i < 64) :
    decide ((x &&& BitVec.twoPow 64 i) ≠ 0) = x.getLsbD i := by
  rw [BitVec.and_twoPow]
  cases hb : x.getLsbD i
  · simp
  · have power : BitVec.twoPow 64 i ≠ 0 := by
      intro zero
      have h := congrArg (fun y : Word => y.getLsbD i) zero
      simp [fits] at h
    rw [if_pos rfl,decide_eq_true_eq]
    exact power

private theorem nibble (x : Nat) : x &&& 15 = x % 16 :=
  Nat.and_two_pow_sub_one_eq_mod x 4

private theorem widen_zero {w : Nat} (fits : w ≤ 64) (x : BitVec w) :
    x.setWidth 64 = 0 ↔ x = 0 := by
  rw [BitVec.toNat_eq, BitVec.toNat_eq, toNatWiden fits]
  rfl

/-- All six packed flags agree for arbitrary incoming RFLAGS and arbitrary
full register values, including signed wrap and high bits above operand width. -/
theorem project_exact (e : Width) (old left right : Word) :
    project e old left right = architectural e old left right := by
  let w := e.bits
  have tight : w ≤ 64 := e.fits.2
  have large : 8 ≤ w := e.fits.1
  let a := left.setWidth w
  let b := right.setWidth w
  let r := a-b
  have unwrap (x : Word) : (narrow w x).setWidth w = x.setWidth w := by
    rw [narrow_is_resize tight,BitVec.setWidth_setWidth_of_le (x.setWidth w) tight,BitVec.setWidth_eq]
  have dr : narrow w (narrow w left - narrow w right) = r.setWidth 64 := by
    unfold r a b
    rw [narrow_is_resize tight (narrow w left - narrow w right),subtractLow tight,unwrap,unwrap]
  have sg (x : BitVec w) : (x.setWidth 64).getLsbD (e.bits-1) = x.msb := by
    rw [BitVec.getLsbD_setWidth,BitVec.msb_eq_getLsbD_last]
    rw [decide_eq_true (show e.bits-1 < 64 by change w-1 < 64; omega), Bool.true_and]
  have bit : e.bits-1 < 64 := by change w-1 < 64; omega
  have inspect (x : Word) := masked_bit x (e.bits-1) bit
  unfold project architectural
  dsimp only
  rw [dr,narrow_is_resize tight left,narrow_is_resize tight right]
  simp only [inspect, BitVec.getLsbD_and, BitVec.getLsbD_xor,
    toNatWiden tight,nibble,widen_zero tight,sg]
  change put old _ _ _ _ r.msb ((a.msb ^^ b.msb) && (a.msb ^^ r.msb)) =
    put old _ _ _ _ r.msb (a.ssubOverflow b)
  rw [BitVec.ssubOverflow_eq]
  cases a.msb <;> cases b.msb <;> cases r.msb <;> rfl

private theorem idle_flag (i : Nat) (v : Bool) (h : BitVec.twoPow 64 i &&& ~~~mask = 0) :
    flag i v &&& ~~~mask = 0 := by cases v <;> simp [flag,h]

/-- Every other flag bit is kept, even across many flag producers. -/
theorem put_keep (old : Word) (cf pf af zf sf ofl : Bool) :
    put old cf pf af zf sf ofl &&& ~~~mask = old &&& ~~~mask := by
  have orZero (x : Word) : x ||| (0 : Word) = x := BitVec.or_zero
  simp only [put,BitVec.and_or_distrib_right,BitVec.and_assoc,BitVec.and_self,
    idle_flag 0 cf (by decide), idle_flag 2 pf (by decide), idle_flag 4 af (by decide),
    idle_flag 6 zf (by decide), idle_flag 7 sf (by decide), idle_flag 11 ofl (by decide),
    orZero]

theorem project_keep (w : Width) (old a b : Word) :
    project w old a b &&& ~~~mask = old &&& ~~~mask := by unfold project; exact put_keep ..

private theorem architectural_kept (w : Width) (old₁ old₂ a b : Word)
    (same : old₁ &&& ~~~mask = old₂ &&& ~~~mask) :
    architectural w old₁ a b = architectural w old₂ a b := by
  unfold architectural put
  simp only [same]

abbrev Registers := Fin 16 → Word

structure Snapshot where
  width : Width
  left : Word
  right : Word

structure Public where
  gpr : Registers
  flags : Word

structure Captured where
  gpr : Registers
  entryFlags : Word
  last : Option Snapshot

/-- All other effects in this scope preserve arithmetic flags. They may
arbitrarily overwrite registers, including either compared operand. -/
inductive Effect where
  | keep (f : Registers → Registers)
  | compare (w : Width) (left right : Fin 16)

def bind (s : Public) : Captured := ⟨s.gpr,s.flags,none⟩

def publish (s : Captured) : Public := ⟨s.gpr, match s.last with
  | none => s.entryFlags
  | some c => project c.width s.entryFlags c.left c.right⟩

def capture (s : Captured) : Effect → Captured
  | .keep f => {s with gpr := f s.gpr}
  | .compare w left right => {s with last := some ⟨w,s.gpr left,s.gpr right⟩}

def execute (s : Public) : Effect → Public
  | .keep f => {s with gpr := f s.gpr}
  | .compare w left right => {s with flags := architectural w s.flags (s.gpr left) (s.gpr right)}

private theorem publish_kept (s : Captured) : (publish s).flags &&& ~~~mask = s.entryFlags &&& ~~~mask := by
  unfold publish
  cases s.last with
  | none => rfl
  | some c => exact project_keep c.width _ c.left c.right

private theorem publish_commutes (s : Captured) (op : Effect) :
    publish (capture s op) = execute (publish s) op := by
  cases op with
  | keep f => rfl
  | compare w l r =>
    change Public.mk s.gpr (project w s.entryFlags _ _) =
      Public.mk s.gpr (architectural w (publish s).flags (s.gpr l) (s.gpr r))
    rw [project_exact,architectural_kept w _ _ _ _ (publish_kept s).symm]

theorem publish_fold (s : Captured) (ops : List Effect) :
    publish (ops.foldl capture s) = ops.foldl execute (publish s) := by
  induction ops generalizing s with
  | nil => rfl
  | cons op ops ih => rw [List.foldl_cons,List.foldl_cons,ih,publish_commutes]

/-- Every funded prefix, including zero and one CMP followed by a cut.
Direct binding starts with the supplied state, not a guessed previous CMP.
A composed transfer may elide flag calculation until publication, but not
elide the flag-definedness of the architecturally final producer. -/
theorem every_cut (s : Public) (ops : List Effect) (fuel : Nat) :
    publish ((ops.take fuel).foldl capture (bind s)) = (ops.take fuel).foldl execute s := by
  rw [publish_fold]
  rfl

/-- A new binding at a previously returned cut yields exactly the same next
publication as retaining the capture, including when no new CMP executes. -/
theorem rebind (s : Captured) (ops : List Effect) :
    publish (ops.foldl capture (bind (publish s))) = publish (ops.foldl capture s) := by
  rw [publish_fold,publish_fold]
  rfl

#print axioms project_exact
#print axioms put_keep
#print axioms every_cut
#print axioms rebind

end Sods.FlagsEffect
