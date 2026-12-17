import Init.Data.BitVec.Bitblast
import DyadicRoots.MovingWord
import DyadicRoots.ProjectedReplay

/-!
# Full-word symbolic tick refinement

This is the source-shaped model of the *already admitted* register effects
in `verifieder/polynomial.rs::normalize`. The arithmetic and flag formula
are those of `cpu/mod.rs::arithmetic_result` and `signed_product`, with
operand snapshots, write destinations and taken edges as in
`cpu/effect.rs::RegisterEffect::apply`.

No memory operand, partial/high-byte register, carry-input arithmetic,
or new instruction family is represented. The binary decoder and the
ownership/exception premises remain outside this module. The model
uses the canonical paid Tick and does not generate or translate Rust.
-/

namespace SodsSymbolicTick

abbrev Word := BitVec 64
abbrev Register := Fin 16
abbrev Registers := Register → Word

def put {A : Type u} (old : Register → A) (dst : Register) (value : A) : Register → A :=
  fun r => if r = dst then value else old r

theorem put_pointwise {A : Type u} {B : Type v} (f : A → B) (old : Register → A)
    (dst : Register) (value : A) (r : Register) :
    f (put old dst value r) = put (fun i => f (old i)) dst (f value) r := by
  by_cases equal : r = dst <;> simp [put, equal]

/-- Normalization has witnessed Qword, a valid GPR and no high-byte
alias. The concrete CPU's mask/shift read is then exactly a tuple access. -/
theorem normalized_read (gpr : Registers) (idx : Nat) (bounded : idx < 16)
    (high : Bool) (plain : high = false) :
    ((gpr ⟨idx,bounded⟩) >>> (if high then 8 else 0)) &&& BitVec.allOnes 64 =
      gpr ⟨idx,bounded⟩ := by
  subst high
  change ((gpr ⟨idx,bounded⟩) >>> 0) &&& BitVec.allOnes 64 = gpr ⟨idx,bounded⟩
  rw [BitVec.ushiftRight_zero, BitVec.and_allOnes]

theorem normalized_write (gpr : Registers) (dst : Register) (value : Word) :
    put gpr dst (value &&& BitVec.allOnes 64) = put gpr dst value := by rw [BitVec.and_allOnes]

theorem signed_decode (value : Word) :
    value.toInt = SodsMovingWord.signedDecode (2^63) value.toNat := by
  rw [BitVec.toInt_eq_toNat_cond]
  unfold SodsMovingWord.signedDecode
  have eq : 2*(2^63 : Nat) = 2^64 := by decide
  by_cases low : value.toNat < 2^63
  · rw [if_pos low, if_pos (by omega)]
  · have lhs : ¬ 2*value.toNat < 2^64 := by omega
    rw [if_neg low, if_neg lhs, eq]

theorem signed_bias_order (x y : Word) :
    x.slt y = (x ^^^ BitVec.twoPow 64 63).ult (y ^^^ BitVec.twoPow 64 63) := by
  have half : 2*(2^63 : Nat) = 2^64 := by decide
  have xIn : x.toNat < 2*(2^63 : Nat) := by rw [half]; exact x.isLt
  have yIn : y.toNat < 2*(2^63 : Nat) := by rw [half]; exact y.isLt
  have biasX := SodsMovingWord.bias_xor 63 x.toNat xIn
  have biasY := SodsMovingWord.bias_xor 63 y.toNat yIn
  have scoreX := SodsMovingWord.signed_bias xIn
  have scoreY := SodsMovingWord.signed_bias yIn
  simp only [BitVec.slt, BitVec.ult, BitVec.toNat_xor, BitVec.toNat_twoPow_of_lt (by decide : 63 < 64),
    signed_decode, biasX, biasY]
  apply decide_eq_decide.mpr
  omega

/-- Correlate the subtraction overflow mask in the concrete formula
with signed order. This handles both wraparound directions. -/
def subOverflow (a b : Word) : Bool :=
  ((a ^^^ b) &&& (a ^^^ (a-b))).msb

theorem sub_overflow_formula (a b : Word) : subOverflow a b = a.ssubOverflow b := by
  rw [BitVec.ssubOverflow_eq]
  simp only [subOverflow, BitVec.msb_and, BitVec.msb_xor]
  cases a.msb <;> cases b.msb <;> cases (a-b).msb <;> decide

theorem signed_sub_order (a b : Word) : ((a-b).msb ^^ subOverflow a b) = a.slt b := by
  by_cases same : a.msb = b.msb
  · have noOverflow : subOverflow a b = false := by simp [subOverflow, same]
    have safe : ¬ a.ssubOverflow b := by rw [← sub_overflow_formula, noOverflow]; decide
    rw [noOverflow, Bool.xor_false, BitVec.msb_eq_toInt, BitVec.toInt_sub_of_not_ssubOverflow safe]
    unfold BitVec.slt
    apply decide_eq_decide.mpr
    omega
  · rw [BitVec.slt_eq_not_ult_of_msb_neq same, BitVec.ult_eq_msb_of_msb_neq same]
    simp only [subOverflow, BitVec.msb_and, BitVec.msb_xor]
    cases ha : a.msb <;> cases hb : b.msb <;> cases hd : (a-b).msb <;> simp_all

theorem sub_zero (a b : Word) : (a-b == 0) = (a == b) := by
  rw [Bool.beq_eq_decide_eq, Bool.beq_eq_decide_eq, decide_eq_decide]
  constructor
  · intro zero
    have back := BitVec.sub_add_cancel a b
    simpa [zero] using back.symm
  · intro same
    subst b
    exact BitVec.sub_self _

def lowProduct (a b : Word) : Word := BitVec.ofInt 64 (a.toInt*b.toInt)

theorem product_low_word (a b : Word) : lowProduct a b = a*b := by
  simp [lowProduct, BitVec.ofInt_mul]

private theorem i64_abs (a : Word) : a.toInt.natAbs ≤ 2^63 := by
  have lo := BitVec.le_two_mul_toInt (x := a)
  have hi := BitVec.two_mul_toInt_lt (x := a)
  have h : (2^64 : Int) = 2*2^63 := by decide
  change -(2^64 : Int) ≤ 2*a.toInt at lo
  change 2*a.toInt < (2^64 : Int) at hi
  rw [h] at lo hi
  have result : (a.toInt.natAbs : Int) ≤ 2^63 := by
    by_cases sign : 0 ≤ a.toInt
    · rw [Int.natAbs_of_nonneg sign]; omega
    · rw [Int.ofNat_natAbs_of_nonpos (by omega)]; omega
  exact Int.ofNat_le.mp result

theorem add_fits_u128 (a b : Word) : a.toNat+b.toNat < 2^128 := by
  have left := a.isLt
  have right := b.isLt
  have below : 2*2^64 < 2^128 := by decide
  omega

/-- The exact signed product fits the source's i128 intermediate. The
subsequent 64-bit conversion deliberately retains only the low word. -/
theorem product_fits_i128 (a b : Word) :
    -(2^127 : Int) ≤ a.toInt*b.toInt ∧ a.toInt*b.toInt < (2^127 : Int) := by
  let val := a.toInt*b.toInt
  have abs := Nat.mul_le_mul (i64_abs a) (i64_abs b)
  rw [← Int.natAbs_mul] at abs
  have within : val.natAbs ≤ 2^126 := Nat.le_trans abs (by decide)
  have upper : val ≤ val.natAbs := Int.le_natAbs
  have lower : -val ≤ val.natAbs := by simpa only [Int.natAbs_neg] using (Int.le_natAbs (a := -val))
  have high : (2^126 : Nat) < 2^127 := by decide
  change -(2^127 : Int) ≤ val ∧ val < (2^127 : Int)
  omega

inductive Flag
  | carry | parity | auxiliary | zero | sign | overflow | fixedOne
  deriving DecidableEq

def Flag.position : Flag → Nat
  | .carry => 0 | .parity => 2 | .auxiliary => 4 | .zero => 6
  | .sign => 7 | .overflow => 11 | .fixedOne => 1

abbrev Flags := Flag → Bool

inductive Operand
  | register (r : Register)
  | immediate (value : Word)

def Operand.readAs {A : Type u} (literal : Word → A) (regs : Register → A) : Operand → A
  | .register r => regs r
  | .immediate value => literal value

def Operand.read (regs : Registers) (operand : Operand) : Word := operand.readAs id regs

inductive Alu
  | add (rhs : Operand)
  | sub (rhs : Operand)
  | compare (rhs : Operand)
  | dec

def Alu.source : Alu → Operand
  | .add rhs | .sub rhs | .compare rhs => rhs
  | .dec => .immediate 1

def Alu.adding : Alu → Bool
  | .add _ => true | _ => false

def Alu.writesDestination : Alu → Bool
  | .compare _ => false | _ => true

def Alu.producesOrder : Alu → Bool
  | .sub _ | .compare _ => true | _ => false

def Alu.value (op : Alu) (a b : Word) : Word :=
  if op.adding then a+b else a-b

inductive CondBase
  | zero | borrow | borrowOrZero | signedLess | signedLessOrZero
  deriving DecidableEq

structure Condition where
  base : CondBase
  invert : Bool

def CondBase.reads : CondBase → Flag → Bool
  | .zero, .zero => true
  | .borrow, .carry => true
  | .borrowOrZero, .carry | .borrowOrZero, .zero => true
  | .signedLess, .sign | .signedLess, .overflow => true
  | .signedLessOrZero, .zero | .signedLessOrZero, .sign | .signedLessOrZero, .overflow => true
  | _, _ => false

def CondBase.eval (flags : Flags) : CondBase → Bool
  | .zero => flags .zero
  | .borrow => flags .carry
  | .borrowOrZero => flags .carry || flags .zero
  | .signedLess => flags .sign ^^ flags .overflow
  | .signedLessOrZero => flags .zero || (flags .sign ^^ flags .overflow)

def Condition.eval (c : Condition) (flags : Flags) : Bool := c.base.eval flags ^^ c.invert

theorem condition_read_mask (c : Condition) (f g : Flags)
    (agree : ∀ bit, c.base.reads bit = true → f bit = g bit) :
    c.eval f = c.eval g := by
  have z (h : c.base.reads .zero = true) := agree .zero h
  have b (h : c.base.reads .carry = true) := agree .carry h
  have a (h : c.base.reads .sign = true) := agree .sign h
  have o (h : c.base.reads .overflow = true) := agree .overflow h
  cases c with
  | mk base invert =>
    cases base <;> simp only [Condition.eval, CondBase.eval] <;>
      first | rw [z rfl, b rfl] | rw [z rfl, a rfl, o rfl] | rw [a rfl, o rfl] |
        rw [z rfl] | rw [b rfl]

inductive Effect
  | move (dst : Register) (src : Operand)
  | alu (op : Alu) (dst : Register)
  | product (dst : Register) (left right : Operand)
  | branch (condition : Condition) (displacement : Int)

def Effect.reads : Effect → Flag → Bool
  | .branch c _, f => c.base.reads f
  | _, _ => false

/-- The literal arithmetic mask in RegisterEffect (reserved bit 1 is
separate; arithmetic_result establishes it even in DEC). -/
def Effect.arithmeticMask : Effect → Nat
  | .alu .dec _ => 0x8d4
  | .alu _ _ => 0x8d5
  | .product .. => 0x801
  | _ => 0

def Effect.writes : Effect → Flag → Bool
  | .alu .dec _, .carry => false
  | .alu _ _, _ => true
  | .product .., .carry | .product .., .overflow => true
  | _, _ => false

theorem write_mask_exact (effect : Effect) (flag : Flag) :
    effect.writes flag = (effect.arithmeticMask.testBit flag.position ||
      match effect, flag with | .alu .., .fixedOne => true | _, _ => false) := by
  cases effect with
  | alu op _ => cases op <;> cases flag <;> simp [Effect.writes, Effect.arithmeticMask,
      Flag.position, Nat.testBit_eq_decide_div_mod_eq]
  | move | product | branch => cases flag <;> simp [Effect.writes, Effect.arithmeticMask,
      Flag.position, Nat.testBit_eq_decide_div_mod_eq]

/-- Only eight low bits take part in the x86 parity flag. -/
def parity (x : Word) : Bool :=
  ((List.range 8).foldl (fun count bit => count + (x.getLsbD bit).toNat) 0) % 2 == 0

/-- The exact flag recipe for the admitted ADD/SUB/CMP/DEC mask. DEC's
computed borrow is not written. Unwritten bits are handled by update. -/
def aluFlag (op : Alu) (a b : Word) (f : Flag) : Bool :=
  let r := op.value a b
  match f with
  | .carry => if op.adding then decide (2^64 ≤ a.toNat+b.toNat) else a.ult b
  | .overflow => if op.adding then ((~~~(a ^^^ b)) &&& (a ^^^ r)).msb else subOverflow a b
  | .auxiliary => (a ^^^ b ^^^ r).getLsbD 4
  | .zero => r == 0
  | .sign => r.msb
  | .parity => parity r
  | .fixedOne => true

def productFlag (a b : Word) : Bool := decide (a.toInt*b.toInt ≠ (lowProduct a b).toInt)

def Effect.recipe (effect : Effect) (regs : Registers) (f : Flag) : Bool :=
  match effect with
  | .alu op dst => aluFlag op (regs dst) (op.source.read regs) f
  | .product _ left right => productFlag (left.read regs) (right.read regs)
  | _ => false

/-- The same operand snapshots and destination decision produce a
concrete tuple or a symbolic tuple. Producing registers doesn't read
any incoming flags in this admitted set. -/
def Effect.transferAs {A : Type u} (effect : Effect) (literal : Word → A)
    (alu : Alu → A → A → A) (product : A → A → A) (old : Register → A) : Register → A :=
  match effect with
  | .move dst src => put old dst (src.readAs literal old)
  | .alu op dst =>
    if op.writesDestination then put old dst (alu op (old dst) (op.source.readAs literal old)) else old
  | .product dst left right => put old dst (product (left.readAs literal old) (right.readAs literal old))
  | .branch .. => old

def Effect.registers (effect : Effect) (old : Registers) : Registers :=
  effect.transferAs id Alu.value lowProduct old

theorem Effect.transfer_map {A : Type u} {B : Type v} (effect : Effect) (f : A → B)
    {literal : Word → A} {literal' : Word → B} (onLiteral : ∀ w, f (literal w) = literal' w)
    {alu : Alu → A → A → A} {alu' : Alu → B → B → B} (onAlu : ∀ op a b, f (alu op a b) = alu' op (f a) (f b))
    {product : A → A → A} {product' : B → B → B} (onProduct : ∀ a b, f (product a b) = product' (f a) (f b))
    (old : Register → A) (r : Register) :
    f (effect.transferAs literal alu product old r) =
      effect.transferAs literal' alu' product' (fun i => f (old i)) r := by
  have operand (src : Operand) :
      f (src.readAs literal old) = src.readAs literal' (fun i => f (old i)) := by
    cases src with
    | register => rfl
    | immediate w => exact onLiteral w
  cases effect with
  | move dst src =>
    simp only [Effect.transferAs]
    rw [put_pointwise f old dst _ r, operand src]
  | alu op dst =>
    by_cases written : op.writesDestination = true
    · simp only [Effect.transferAs, if_pos written]
      rw [put_pointwise f old dst _ r, onAlu, operand op.source]
    · simp only [Effect.transferAs, if_neg written]
  | product dst left right =>
    simp only [Effect.transferAs]
    rw [put_pointwise f old dst _ r, onProduct, operand left, operand right]
  | branch => rfl

def Effect.flags (effect : Effect) (regs : Registers) (old : Flags) : Flags :=
  fun f => if effect.writes f then effect.recipe regs f else old f

def Effect.successor (effect : Effect) (next : Word) (flags : Flags) : Word :=
  match effect with
  | .branch cond disp => if cond.eval flags then next+BitVec.ofInt 64 disp else next
  | _ => next

theorem taken_pc (next : Word) (displacement : Int) :
    next+BitVec.ofInt 64 displacement = BitVec.ofInt 64 (next.toInt+displacement) := by
  rw [BitVec.ofInt_add, BitVec.ofInt_toInt]

structure State (C : Type u) where
  gpr : Registers
  flags : Flags
  pc : Word
  preserved : C

def apply (effect : Effect) (next : Word) (s : State C) : State C :=
  ⟨effect.registers s.gpr, effect.flags s.gpr s.flags, effect.successor next s.flags, s.preserved⟩

def trustedTick (effect : Effect) (next : Word) (s : State C) : SodsPaidPrefix.Tick (State C) E W :=
  .next (apply effect next s) true []

theorem overwritten_flag (effect : Effect) (next : Word) (s : State C) (f : Flag)
    (written : effect.writes f = true) :
    (apply effect next s).flags f = effect.recipe s.gpr f := by
  simp [apply, Effect.flags, written]

theorem preserved_flag (effect : Effect) (next : Word) (s : State C) (f : Flag)
    (notWritten : effect.writes f = false) :
    (apply effect next s).flags f = s.flags f := by
  simp [apply, Effect.flags, notWritten]


/-! ## Operands and the producer of a guard

A symbolic form here is its denotation on the entry register tuple.
Canonicalized sparse polynomials in Rust implement these operations
only when their representation fits. Their key normalization, finite
difference extraction and acceptance are not proved by replacing them
with this denotation. A failed representation must still reject.
-/

abbrev Form := Registers → Word

structure Symbols where
  forms : Register → Form
  lastZero : Option Form
  lastOrder : Option (Form × Form)
  killed : Flag → Bool
  usesOrder : Bool

def Symbols.start (usesOrder : Bool) : Symbols := ⟨fun r regs => regs r, none, none, fun _ => false, usesOrder⟩

def Symbols.advance (syms : Symbols) (effect : Effect) : Symbols :=
  let registers := effect.transferAs (fun w _ => w)
    (fun op a b regs => op.value (a regs) (b regs)) (fun a b regs => a regs*b regs) syms.forms
  let killed := fun f => syms.killed f || effect.arithmeticMask.testBit f.position
  match effect with
  | .alu op dst =>
    let src := op.source.readAs (fun w _ => w) syms.forms
    let lhs := syms.forms dst
    { syms with
      forms := registers
      lastZero := some (fun seed => op.value (lhs seed) (src seed))
      lastOrder := if syms.usesOrder && op.producesOrder then some (lhs,src) else none
      killed := killed }
  | .product .. => {syms with forms := registers, lastOrder := none, killed := killed}
  | .move .. => {syms with forms := registers}
  | .branch .. => syms

def OrderFacts (flags : Flags) (a b : Word) : Prop :=
  flags .carry = a.ult b ∧ flags .zero = (a == b) ∧
    (flags .sign ^^ flags .overflow) = a.slt b

structure Symbols.Sound (syms : Symbols) (seed : Registers) (s : State C) : Prop where
  registers : ∀ r, syms.forms r seed = s.gpr r
  zero : ∀ form, syms.lastZero = some form → s.flags .zero = (form seed == 0)
  order : ∀ left right, syms.lastOrder = some (left,right) → OrderFacts s.flags (left seed) (right seed)

theorem Symbols.start_sound (s : State C) (usesOrder : Bool) :
    (Symbols.start usesOrder).Sound s.gpr s := by
  refine ⟨fun _ => rfl,?_,?_⟩
  · intro _ never
    simp [Symbols.start] at never
  · intro _ _ never
    simp [Symbols.start] at never

private theorem symbolic_read {syms : Symbols} {seed : Registers} {s : State C}
    (h : syms.Sound seed s) (value : Operand) :
    value.readAs (fun w _ => w) syms.forms seed = value.read s.gpr := by
  cases value with
  | immediate => rfl
  | register r => exact h.registers r

theorem Symbols.advance_registers {syms : Symbols} {seed : Registers} {s : State C}
    (h : syms.Sound seed s) (effect : Effect) (next : Word) (r : Register) :
    (syms.advance effect).forms r seed = (apply effect next s).gpr r := by
  have map := effect.transfer_map (f := fun f : Form => f seed)
    (literal := fun a _ => a) (literal' := id) (onLiteral := fun _ => rfl)
    (alu := fun op a b regs => op.value (a regs) (b regs)) (alu' := Alu.value)
    (onAlu := fun _ _ _ => rfl)
    (product := fun a b regs => a regs*b regs) (product' := lowProduct)
    (onProduct := fun _ _ => (product_low_word ..).symm) syms.forms r
  have seedEq : (fun reg => syms.forms reg seed) = s.gpr := funext h.registers
  rw [seedEq] at map
  change _ = effect.registers s.gpr r
  cases effect <;> exact map

theorem Symbols.killed_step (syms : Symbols) (effect : Effect) (bit : Flag) :
    (syms.advance effect).killed bit = (syms.killed bit || effect.arithmeticMask.testBit bit.position) := by
  cases effect with
  | alu | product => rfl
  | move | branch => simp [Symbols.advance, Effect.arithmeticMask]

private theorem alu_zero_exact (op : Alu) (dst : Register) (next : Word) (s : State C) :
    (apply (.alu op dst) next s).flags .zero =
      (op.value (s.gpr dst) (op.source.read s.gpr) == 0) := by
  have written : (Effect.alu op dst).writes .zero = true := by cases op <;> rfl
  rw [overwritten_flag _ _ _ _ written]
  rfl

private theorem alu_order_exact (op : Alu) (dst : Register) (next : Word) (s : State C)
    (valid : op.producesOrder = true) :
    OrderFacts (apply (.alu op dst) next s).flags (s.gpr dst) (op.source.read s.gpr) := by
  have cmp (e : Alu) (h : e.adding = false) (g : (Effect.alu e dst).writes .carry = true) :
      OrderFacts (apply (.alu e dst) next s).flags (s.gpr dst) (e.source.read s.gpr) := by
    have writesSign : (Effect.alu e dst).writes .sign = true := by cases e <;> rfl
    have writesOverflow : (Effect.alu e dst).writes .overflow = true := by cases e <;> rfl
    refine ⟨?_,?_,?_⟩
    · rw [overwritten_flag _ _ _ .carry g]
      simp [Effect.recipe, aluFlag, h]
    · rw [alu_zero_exact]
      simpa only [Alu.value, h, Bool.false_eq_true, if_false] using
        sub_zero (s.gpr dst) (e.source.read s.gpr)
    · rw [overwritten_flag _ _ _ .sign writesSign, overwritten_flag _ _ _ .overflow writesOverflow]
      simpa only [Effect.recipe, aluFlag, h, Bool.false_eq_true, if_false, Alu.value] using
        signed_sub_order (s.gpr dst) (e.source.read s.gpr)
  cases op with
  | add => contradiction
  | dec => contradiction
  | sub rhs => exact cmp (.sub rhs) rfl rfl
  | compare rhs => exact cmp (.compare rhs) rfl rfl

private theorem unchanged_flags (effect : Effect) (next : Word) (s : State C)
    (notWritten : ∀ f, effect.writes f = false) : (apply effect next s).flags = s.flags :=
  funext (fun f => preserved_flag effect next s f (notWritten f))

/-- The symbolic destination and safety of the recorded flag producers
are preserved by the corresponding concrete tick. In particular the old
operand pair of SUB is captured before its destination changes. -/
theorem Symbols.advance_sound {syms : Symbols} {seed : Registers} {s : State C}
    (h : syms.Sound seed s) (effect : Effect) (next : Word) :
    (syms.advance effect).Sound seed (apply effect next s) := by
  refine ⟨Symbols.advance_registers h effect next,?_,?_⟩
  · intro form claim
    cases effect with
    | move dst src =>
      rw [unchanged_flags (.move dst src) next s (fun f => by cases f <;> rfl)]
      exact h.zero form claim
    | branch c disp =>
      rw [unchanged_flags (.branch c disp) next s (fun f => by cases f <;> rfl)]
      exact h.zero form claim
    | product dst left right =>
      rw [preserved_flag (.product dst left right) next s .zero rfl]
      exact h.zero form claim
    | alu op dst =>
      have snapshot := Option.some.inj (show
        some (fun regs => op.value (syms.forms dst regs) (op.source.readAs (fun w _ => w) syms.forms regs))
          = some form from claim)
      rw [alu_zero_exact, ← h.registers dst, ← symbolic_read h op.source, ← snapshot]
  · intro left right claim
    cases effect with
    | move dst src =>
      rw [unchanged_flags (.move dst src) next s (fun f => by cases f <;> rfl)]
      exact h.order left right claim
    | branch c disp =>
      rw [unchanged_flags (.branch c disp) next s (fun f => by cases f <;> rfl)]
      exact h.order left right claim
    | product => simp [Symbols.advance] at claim
    | alu op dst =>
      let lhs := syms.forms dst
      let rhs := op.source.readAs (fun w _ => w) syms.forms
      change (if syms.usesOrder && op.producesOrder then some (lhs,rhs) else none) =
        some (left,right) at claim
      by_cases take : (syms.usesOrder && op.producesOrder) = true
      · have exactPair : some (lhs,rhs) = some (left,right) := by simpa only [if_pos take] using claim
        have record := Option.some.inj exactPair
        have one : lhs = left := congrArg Prod.fst record
        have two : rhs = right := congrArg Prod.snd record
        have source := alu_order_exact op dst next s (Bool.and_eq_true_iff.mp take).2
        rw [← h.registers dst, ← symbolic_read h op.source] at source
        change OrderFacts (apply (.alu op dst) next s).flags (lhs seed) (rhs seed) at source
        rwa [one, two] at source
      · simp [take] at claim


/-! ## Projected control output

The selected symbolic guard does not have its own control executor.
A recorded producer suffices to predict canonical control, and a
nondegenerate branch uses that prediction for its exact outgoing PC.
-/

def CondBase.onOperands (a b : Word) : CondBase → Bool
  | .zero => a == b
  | .borrow => a.ult b
  | .borrowOrZero => a.ult b || (a == b)
  | .signedLess => a.slt b
  | .signedLessOrZero => (a == b) || a.slt b

theorem order_base (base : CondBase) {flags : Flags} {a b : Word}
    (record : OrderFacts flags a b) : base.eval flags = base.onOperands a b := by
  cases base with
  | zero => exact record.2.1
  | borrow => exact record.1
  | borrowOrZero => simp only [CondBase.eval, CondBase.onOperands, record.1, record.2.1]
  | signedLess => exact record.2.2
  | signedLessOrZero => simp only [CondBase.eval, CondBase.onOperands, record.2.1, record.2.2]

def Symbols.taken (syms : Symbols) (condition : Condition) (seed : Registers) : Option Bool :=
  match condition.base with
  | .zero => syms.lastZero.map (fun form => (form seed == 0) ^^ condition.invert)
  | _ => syms.lastOrder.map (fun pair =>
      (condition.base.onOperands (pair.1 seed) (pair.2 seed)) ^^ condition.invert)

theorem Symbols.taken_exact {syms : Symbols} {seed : Registers} {s : State C}
    (h : syms.Sound seed s) (cond : Condition) {prediction : Bool}
    (someGuard : syms.taken cond seed = some prediction) :
    prediction = cond.eval s.flags := by
  cases cond with
  | mk base invert =>
    cases base with
    | zero =>
      cases recorded : syms.lastZero with
      | none => simp [Symbols.taken, recorded] at someGuard
      | some form =>
        have equals : ((form seed == 0) ^^ invert) = prediction := by
          simpa [Symbols.taken, recorded] using someGuard
        rw [← equals]
        simp [Condition.eval, CondBase.eval, h.zero form recorded]
    | borrow | borrowOrZero | signedLess | signedLessOrZero =>
      cases recorded : syms.lastOrder with
      | none => simp [Symbols.taken, recorded] at someGuard
      | some pair =>
        have sync := h.order pair.1 pair.2 recorded
        have bases (t : CondBase) : t.eval s.flags = t.onOperands (pair.1 seed) (pair.2 seed) :=
          order_base t sync
        simp only [Condition.eval, bases]
        simpa [Symbols.taken, recorded] using someGuard.symm

/-- The wrapped taken/fallthrough successor, including zero displacement
where both outcomes have the same actual PC. -/
theorem branch_pc_exact {syms : Symbols} {seed : Registers} {s : State C}
    (h : syms.Sound seed s) (cond : Condition) (disp : Int) (next : Word)
    {prediction : Bool} (observed : syms.taken cond seed = some prediction) :
    (apply (.branch cond disp) next s).pc =
      (if prediction then next+BitVec.ofInt 64 disp else next) := by
  have valid := Symbols.taken_exact h cond observed
  simp [apply, Effect.successor, valid]

theorem degenerate_branch_pc (cond : Condition) (disp : Int) (next : Word) (s : State C)
    (same : next+BitVec.ofInt 64 disp = next) :
    (apply (.branch cond disp) next s).pc = next := by simp [apply, Effect.successor, same]


def Symbols.predictPC (syms : Symbols) (effect : Effect) (next : Word) (seed : Registers) : Option Word :=
  match effect with
  | .branch cond disp =>
    let target := next+BitVec.ofInt 64 disp
    if target = next then some next
    else (syms.taken cond seed).map (fun taken => if taken then target else next)
  | _ => some next

theorem Symbols.predictPC_exact {syms : Symbols} {seed : Registers} {s : State C}
    (h : syms.Sound seed s) (effect : Effect) (next : Word) {out : Word}
    (known : syms.predictPC effect next seed = some out) :
    (apply effect next s).pc = out := by
  cases effect with
  | move | alu | product => exact Option.some.inj known
  | branch cond disp =>
    by_cases same : next+BitVec.ofInt 64 disp = next
    · have value : next = out := Option.some.inj (by simpa only [Symbols.predictPC, if_pos same] using known)
      exact (degenerate_branch_pc cond disp next s same).trans value
    · simp only [Symbols.predictPC, if_neg same] at known
      cases observed : syms.taken cond seed with
      | none => simp [observed] at known
      | some prediction =>
        have value := Option.some.inj (by simpa only [observed, Option.map_some] using known)
        exact (branch_pc_exact h cond disp next observed).trans value

def projectState (s : State C) : Registers × Word × C := ⟨s.gpr,s.pc,s.preserved⟩

/-- One actual charged, retired tick, projected only at its output.
The concrete step computes flags, and the symbolic edge is checked
against its successor rather than acting as a second dispatcher. -/
theorem projected_tick_exact {syms : Symbols} {seed : Registers} {s : State C}
    (h : syms.Sound seed s) (effect : Effect) (next : Word) {out : Word}
    (known : syms.predictPC effect next seed = some out) :
    (trustedTick effect next s : SodsPaidPrefix.Tick (State C) E W).map projectState =
      .next ⟨fun r => (syms.advance effect).forms r seed,out,s.preserved⟩ true [] := by
  have regs := (funext (Symbols.advance_registers h effect next)).symm
  have pc := Symbols.predictPC_exact h effect next known
  change SodsPaidPrefix.Tick.next (projectState (apply effect next s)) true [] = _
  have preserved : (apply effect next s).preserved = s.preserved := rfl
  simp only [projectState, regs, pc, preserved]

/-! ## Supplying the canonical replay witness

The projection omits flags at heads. Within an arm, only the bits
read by the next concrete tick need already agree. Source-defined
flag values are equal when their register operands agree, and all
unwritten bits retain their prior values independently. This is
the local law required by ProjectedReplay.Replay.next.
-/

def stateView (C : Type u) : SodsProjectedReplay.View (State C) Registers Word C Flag where
  registers := State.gpr
  location := State.pc
  context := State.preserved
  arithmetic := State.flags
  replace s regs := {s with gpr := regs}
  registers_replace _ _ := rfl
  location_replace _ _ := rfl
  context_replace _ _ := rfl
  arithmetic_replace _ _ _ := rfl
  exact_state := by
    intro s t regs pc keep flags
    have bank := funext flags
    cases s
    cases t
    simp_all

/-- A real branch still reads its flags; when both targets coincide
there is no flag dependency of the projected or concrete result. -/
def Effect.needed (effect : Effect) (next : Word) (flag : Flag) : Bool :=
  match effect with
  | .branch c disp => if next+BitVec.ofInt 64 disp = next then false else c.base.reads flag
  | _ => false

private theorem same_successor (effect : Effect) (next : Word) {x y : Flags}
    (reads : ∀ f, effect.needed next f = true → x f = y f) :
    effect.successor next x = effect.successor next y := by
  cases effect with
  | move | product | alu => rfl
  | branch cond disp =>
    by_cases same : next+BitVec.ofInt 64 disp = next
    · simp [Effect.successor,same]
    · have ready f (h : cond.base.reads f = true) : x f = y f :=
        reads f (by simp [Effect.needed,same,h])
      simp [Effect.successor, condition_read_mask cond x y ready]

theorem paired_canonical_step (effect : Effect) (next : Word) {s t : State C}
    (core : (stateView C).sameCore s t)
    (reads : ∀ f, effect.needed next f = true → s.flags f = t.flags f) :
    let a := apply effect next s
    let b := apply effect next t
    (stateView C).sameCore a b ∧
      ∀ f, (effect.writes f = true → a.flags f = b.flags f) ∧
        (¬ effect.writes f = true → a.flags f = s.flags f ∧ b.flags f = t.flags f) := by
  dsimp only
  have data : s.gpr = t.gpr := core.1
  have nextPC := same_successor effect next reads
  have keep : s.preserved = t.preserved := core.2.2
  refine ⟨⟨congrArg effect.registers data,nextPC,keep⟩,?_⟩
  intro f
  constructor
  · intro writes
    rw [overwritten_flag effect next s f writes, overwritten_flag effect next t f writes, data]
  · intro preserve
    have quiet := Bool.eq_false_iff.mpr preserve
    exact ⟨preserved_flag effect next s f quiet,preserved_flag effect next t f quiet⟩

/-- The Sods arithmetic mask omits the architecturally fixed bit 1.
A lap which has overwritten ZF must have executed an ALU tick and it
therefore establishes that fixed bit as well; no canonical value is
assumed for the incoming bit. -/
theorem fixed_one_from_zf (effect : Effect) (writesZero : effect.writes .zero = true) :
    effect.writes .fixedOne = true := by
  cases effect with
  | alu op _ => cases op <;> rfl
  | move | product | branch => contradiction

theorem all_tracked_written {effects : Nat → Effect} {length : Nat}
    (arithmetic : ∀ (bit : Flag), bit ≠ .fixedOne → SodsProjectedReplay.WrittenBefore
      (fun j f => (effects j).arithmeticMask.testBit f.position = true) length bit) :
    ∀ bit, SodsProjectedReplay.WrittenBefore (fun j f => (effects j).writes f = true) length bit := by
  have sourceMask f (nonFixed : f ≠ .fixedOne) :
      SodsProjectedReplay.WrittenBefore (fun j b => (effects j).writes b = true) length f := by
    obtain ⟨j,inside,write⟩ := arithmetic f nonFixed
    refine ⟨j,inside,?_⟩
    change (effects j).writes f = true
    rw [write_mask_exact, write, Bool.true_or]
  intro f
  by_cases fixed : f = .fixedOne
  · subst f
    obtain ⟨j,inside,writesZero⟩ := sourceMask .zero (by decide)
    exact ⟨j,inside,fixed_one_from_zf _ writesZero⟩
  · exact sourceMask f fixed

/-- Instantiate the existing predecessor certificate where the actual
interpreter's paid dispatch has the supplied decoded effect. Dispatch
may depend on validated location and preserved authority, not just PC.
No instruction fetch, exception exclusion, or Rust decoding theorem is
smuggled into this arithmetic proof. -/
def replayFromDecoded (step : State C → SodsPaidPrefix.Tick (State C) E W)
    (entry : State C) (length : Nat) (path : Nat → State C) (effect : Nat → Effect) (fallthrough : Nat → Word)
    (start : path 0 = entry)
    (dispatch : ∀ j, j < length → ∀ t, t.pc = (path j).pc → t.preserved = (path j).preserved →
      step t = trustedTick (effect j) (fallthrough j) t)
    (pathNext : ∀ j, j < length → path (j+1) = apply (effect j) (fallthrough j) (path j))
    (established : ∀ j, j < length → ∀ f, (effect j).needed (fallthrough j) f = true →
      SodsProjectedReplay.WrittenBefore (fun k b => (effect k).writes b = true) j f)
    (covered : ∀ (f : Flag), f ≠ .fixedOne → SodsProjectedReplay.WrittenBefore
      (fun k b => (effect k).arithmeticMask.testBit b.position = true) length f) :
    SodsProjectedReplay.Replay (stateView C) step entry length where
  path := path
  start := start
  reads := fun j f => (effect j).needed (fallthrough j) f = true
  writes := fun j f => (effect j).writes f = true
  initialized := established
  kills := all_tracked_written covered
  refTick j inside := by
    rw [dispatch j inside (path j) rfl rfl, pathNext j inside]
    rfl
  preservesContext j inside := by
    rw [pathNext j inside]
    rfl
  next j inside t core agrees := by
    refine ⟨apply (effect j) (fallthrough j) t, ?_, ?_⟩
    · exact dispatch j inside t core.2.1.symm core.2.2.symm
    · rw [pathNext j inside]
      exact paired_canonical_step (effect j) (fallthrough j) core agrees


/-! ## The comparison sent to the ordered clock

The observed bit is departure from the witnessed branch, not a
separate flag formula. Reversing weak comparisons and XORing the sign
bit are exactly the existing MovingWord convention. The lemma applies
to arbitrary already-evaluated words at any rank, not a chosen seed.
-/

def Condition.clock (condition : Condition) (quietTaken : Bool) : Option SodsMovingWord.Comparison :=
  let inverted := condition.invert ^^ quietTaken
  match condition.base with
  | .zero => none
  | .borrow => some ⟨false,false,!inverted⟩
  | .borrowOrZero => some ⟨false,true,inverted⟩
  | .signedLess => some ⟨true,false,!inverted⟩
  | .signedLessOrZero => some ⟨true,true,inverted⟩

def asClockWord (a : Word) : SodsMovingWord.Word := ⟨a.toNat,0⟩

private theorem seed64 (a : Word) :
    (asClockWord a).value (2*2^63) 0 = a.toNat := by
  have modulus : 2*2^63 = 2^64 := by decide
  simp [asClockWord, SodsMovingWord.Word.value, SodsMovingWord.Word.lift, modulus, Nat.mod_eq_of_lt a.isLt]

private theorem oriented_seed (signed : Bool) (a : Word) :
    ((asClockWord a).normalize (2*2^63) (if signed then 2^63 else 0)).value (2*2^63) 0 =
      (if signed then a ^^^ BitVec.twoPow 64 63 else a).toNat := by
  cases signed with
  | false =>
    have modulus : 2*2^63 = 2^64 := by decide
    rw [SodsMovingWord.normalized_value, seed64]
    simp [modulus, Nat.mod_eq_of_lt a.isLt]
  | true =>
    change ((asClockWord a).normalize (2*2^63) (2^63)).value (2*2^63) 0 =
      (a ^^^ BitVec.twoPow 64 63).toNat
    rw [SodsMovingWord.Word.normalized_signed_bits, seed64]
    simp [BitVec.toNat_twoPow_of_lt (by decide : 63 < 64)]

def signedOrUnsigned (signed : Bool) (a b : Word) : Bool := if signed then a.slt b else a.ult b

theorem comparison_on_words (signed reverse wantLess : Bool) (a b : Word) :
    (SodsMovingWord.Comparison.mk signed reverse wantLess).holds (2^63)
      (asClockWord a) (asClockWord b) 0 =
      ((if reverse then signedOrUnsigned signed b a else signedOrUnsigned signed a b) == wantLess) := by
  have one (x y : Word) : decide (
      ((asClockWord x).normalize (2*2^63) (if signed then 2^63 else 0)).value (2*2^63) 0 <
      ((asClockWord y).normalize (2*2^63) (if signed then 2^63 else 0)).value (2*2^63) 0) =
      signedOrUnsigned signed x y := by
    rw [oriented_seed signed x, oriented_seed signed y]
    cases signed with
    | false => rfl
    | true => exact (signed_bias_order x y).symm
  cases reverse with
  | false => exact congrArg (fun k => k == wantLess) (one a b)
  | true => exact congrArg (fun k => k == wantLess) (one b a)

private theorem unsigned_weak (a b : Word) : (a.ult b || (a == b)) = !b.ult a := by
  by_cases small : a.toNat < b.toNat
  · have reverse : ¬ b.toNat < a.toNat := by omega
    simp [BitVec.ult, small, reverse]
  · by_cases equal : a = b
    · subst b
      simp [BitVec.ult]
    · have notEq : a.toNat ≠ b.toNat := fun h => equal (BitVec.eq_of_toNat_eq h)
      have reverse : b.toNat < a.toNat := by omega
      simp [BitVec.ult, small, reverse, Bool.beq_eq_decide_eq, equal]

private theorem signed_weak (a b : Word) : ((a == b) || a.slt b) = !b.slt a := by
  rw [Bool.or_comm, ← BitVec.sle_eq_slt_or_eq, BitVec.sle_eq_not_slt]

private theorem invert_strict (before invert quiet : Bool) :
    (before == !(invert ^^ quiet)) = ((before ^^ invert) ^^ quiet) := by
  cases before <;> cases invert <;> cases quiet <;> rfl

private theorem invert_weak (opposite invert quiet : Bool) :
    (opposite == (invert ^^ quiet)) = (((!opposite) ^^ invert) ^^ quiet) := by
  cases opposite <;> cases invert <;> cases quiet <;> rfl

theorem clock_departure_exact (condition : Condition) (quietTaken : Bool)
    {cmp : SodsMovingWord.Comparison} (valid : condition.clock quietTaken = some cmp)
    {flags : Flags} {a b : Word} (record : OrderFacts flags a b) :
    cmp.holds (2^63) (asClockWord a) (asClockWord b) 0 =
      (condition.eval flags ^^ quietTaken) := by
  cases condition with
  | mk base invert =>
    have canonical := order_base base record
    simp only [Condition.eval, canonical]
    cases base with
    | zero => simp [Condition.clock] at valid
    | borrow =>
      have word := Option.some.inj valid
      rw [← word, comparison_on_words]
      exact invert_strict (a.ult b) invert quietTaken
    | borrowOrZero =>
      have word := Option.some.inj valid
      rw [← word, comparison_on_words]
      simp only [CondBase.onOperands, unsigned_weak]
      exact invert_weak (b.ult a) invert quietTaken
    | signedLess =>
      have word := Option.some.inj valid
      rw [← word, comparison_on_words]
      exact invert_strict (a.slt b) invert quietTaken
    | signedLessOrZero =>
      have word := Option.some.inj valid
      rw [← word, comparison_on_words]
      simp only [CondBase.onOperands, signed_weak]
      exact invert_weak (b.slt a) invert quietTaken


/-! ## Worked source-shaped predicate and replay

MIN-1 wraps to signed MAX, so SF is clear but OF is set. The signed
branch still takes using SF xor OF. SUB's symbolic predicate uses
the old destination MIN, not the MAX it wrote. A two-tick predecessor
then rejoins exactly even from a shadow whose entire flag bank differs
at entry. Numeric PCs in this example are abstract instruction locations.
-/

private def demoA : Register := ⟨0,by decide⟩
private def demoB : Register := ⟨1,by decide⟩
private def demoCond : Condition := ⟨.signedLess,false⟩
private def demoSub : Effect := .alu (.sub (.register demoB)) demoA
private def demoBranch : Effect := .branch demoCond 2

private def demoEntry : State Unit :=
  ⟨fun r => if r=demoA then BitVec.intMin 64 else if r=demoB then 1 else 0,
   fun _ => false,0,()⟩
private def demoShadow : State Unit := {demoEntry with flags := fun _ => true}
private def demoAfterSub := apply demoSub 1 demoEntry
private def demoAfterBranch := apply demoBranch 2 demoAfterSub
private def demoSyms := (Symbols.start true).advance demoSub

#guard demoAfterSub.gpr demoA == BitVec.intMax 64
#guard demoAfterSub.flags .overflow && !(demoAfterSub.flags .sign)
#guard demoSyms.taken demoCond demoEntry.gpr == some true
#guard demoAfterBranch.pc == 4
#guard (!(Effect.writes (.alu .dec demoA) .carry)) && (Effect.writes (.alu .dec demoA) .fixedOne)
#guard productFlag (BitVec.intMin 64) 2 && (lowProduct (BitVec.intMin 64) 2 == 0)

private theorem demo_projected_successor :
    (trustedTick demoBranch 2 demoAfterSub : SodsPaidPrefix.Tick (State Unit) Unit Unit).map projectState =
      .next ⟨fun r => (demoSyms.advance demoBranch).forms r demoEntry.gpr,4,()⟩ true [] := by
  have produces : demoSyms.Sound demoEntry.gpr demoAfterSub :=
    Symbols.advance_sound (Symbols.start_sound demoEntry true) demoSub 1
  exact projected_tick_exact produces demoBranch 2 (by decide)

private def demoStep (s : State Unit) : SodsPaidPrefix.Tick (State Unit) Unit Unit :=
  if s.pc = 0 then trustedTick demoSub 1 s
  else if s.pc = 1 then trustedTick demoBranch 2 s
  else .stopped s () false false []

private def demoPath (i : Nat) : State Unit :=
  if i=0 then demoEntry else if i=1 then demoAfterSub else demoAfterBranch

private def demoEffect (i : Nat) : Effect := if i=0 then demoSub else demoBranch
private def demoFallthrough (i : Nat) : Word := if i=0 then 1 else 2

private def demoReplay : SodsProjectedReplay.Replay (stateView Unit) demoStep demoEntry 2 := by
  refine replayFromDecoded demoStep demoEntry 2 demoPath demoEffect demoFallthrough rfl ?_ ?_ ?_ ?_
  · intro j inside s pc _
    have bound : j=0 ∨ j=1 := by omega
    cases bound with
    | inl zero =>
      subst j
      change s.pc=0 at pc
      simp [demoStep, pc, demoEffect, demoFallthrough]
    | inr one =>
      subst j
      change s.pc=1 at pc
      simp [demoStep, pc, demoEffect, demoFallthrough]
  · intro j inside
    have bound : j=0 ∨ j=1 := by omega
    cases bound <;> subst j <;> rfl
  · intro j inside f read
    have bound : j=0 ∨ j=1 := by omega
    cases bound with
    | inl zero => subst j; contradiction
    | inr one =>
      subst j
      refine ⟨0,by decide,?_⟩
      cases f <;> rfl
  · intro f nonFixed
    refine ⟨0,by decide,?_⟩
    cases f <;> simp_all [demoEffect, demoSub, Effect.arithmeticMask, Flag.position, Nat.testBit_eq_decide_div_mod_eq]

example :
    SodsPaidPrefix.run demoStep 2 demoShadow = SodsPaidPrefix.run demoStep 2 demoEntry :=
  demoReplay.sealed ⟨rfl,rfl,rfl⟩

#print axioms normalized_read
#print axioms signed_sub_order
#print axioms product_fits_i128
#print axioms write_mask_exact
#print axioms Symbols.advance_sound
#print axioms projected_tick_exact
#print axioms clock_departure_exact
#print axioms paired_canonical_step
#print axioms replayFromDecoded
#print axioms demo_projected_successor

end SodsSymbolicTick
