//! Architectural meaning for the declared long-mode slice.
//! This module has no Source, Cell, eligibility policy, or Wasm dependency.
use super::Width;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gpr(usize);

impl Gpr {
    pub(super) fn from_bits(low: u8, extended: bool) -> Self {
        debug_assert!(low < 8);
        Self(usize::from(low) + 8 * usize::from(extended))
    }
    pub fn index(self) -> usize { self.0 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    None,
    Register(Gpr),
    NextRip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScaledIndex {
    pub reg: Gpr,
    pub multiplier: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address {
    pub base: Base,
    pub index: Option<ScaledIndex>,
    pub displacement: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operand { Register(Gpr), Immediate(u64), Loaded }

impl From<Operand> for Value {
    fn from(i:Operand)->Self {
        match i {
            Operand::Register(r)=>Self::Register(r),
            Operand::Immediate(v)=>Self::Immediate(v),
            Operand::Loaded=>Self::Loaded,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Logic { And, Or, Xor }

impl Logic {
    pub fn apply(self,x:u64,y:u64)->u64 {
        match self {Self::And=>x&y,Self::Or=>x|y,Self::Xor=>x^y}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arithmetic { Add, Subtract }

impl Arithmetic {
    pub fn apply(self,l:u64,r:u64)->u64 {
        match self {Self::Add=>l.wrapping_add(r),Self::Subtract=>l.wrapping_sub(r)}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Operator { Arithmetic(Arithmetic), Logic(Logic) }

/// A value read from the pre-instruction state. EffectiveAddress is integer
/// computation and does not read data memory or check canonicality.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Register(Gpr),
    Immediate(u64),
    EffectiveAddress(Address),
    /// The zero-extended result of this meaning's authorized Load.
    Loaded,
    /// Sign-extend the specified low view; the destination still has its
    /// independently specified x86 write width.
    SignExtend { register:Gpr,from:Width },
    Logic { op:Logic,left:Operand,right:Operand },
    Arithmetic { op:Arithmetic,left:Operand,right:Operand },
}

/// Read the low input bits of value and write the architectural GPR view.
/// The destination's surviving old bits are read from the same prestate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegisterWrite {
    pub register: Gpr,
    pub width: Width,
    pub value: Value,
}

impl RegisterWrite {
    pub fn merge(self, old: u64, value: u64) -> u64 {
        (old & self.width.write_keep_mask()) | (value & self.width.mask())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlagMask {
    pub defined: u64,
    pub preserved: u64,
    pub undefined: u64,
}

/// Logical or subtraction flag effects over selected low views.
/// This is an effect description; it does not specify an evaluation tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flags {
    Preserve,
    Arithmetic { op:Arithmetic,width:Width,left:Operand,right:Operand },
    Logic { width:Width,value:Value },
}

pub(crate) const AF:u64=1<<4;
const STATUS: u64 = 0x8d5; // CF, PF, AF, ZF, SF, OF
impl FlagMask {
    pub(crate) const PRESERVE:Self=Self::new(0,0);
    pub(crate) const ARITHMETIC:Self=Self::new(STATUS,0);
    pub(crate) const LOGIC:Self=Self::new(STATUS&!AF,AF);

    const fn new(defined:u64,undefined:u64)->Self {
        Self{defined,preserved:!(defined|undefined),undefined}
    }

    /// The defining operands have already been supplied as known values.
    pub(crate) fn unknown_after(self, before:u64)->u64 {
        (before&self.preserved)|self.undefined
    }
}
impl Flags {
    pub fn mask(self) -> FlagMask {
        match self {
            Self::Preserve=>FlagMask::PRESERVE,
            Self::Arithmetic{..}=>FlagMask::ARITHMETIC,
            Self::Logic{..}=>FlagMask::LOGIC,
        }
    }
}

/// The eight Intel condition bases; the low condition-code bit inverts
/// the selected proposition. No condition observes undefined AF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConditionBase { Overflow, Carry, Zero, CarryOrZero, Sign, Parity, SignedLess, SignedLessOrEqual }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Condition {
    base:ConditionBase,
    invert:bool,
}

impl Condition {
    pub(super) fn decode(n:u8)->Self {
        use ConditionBase::*;
        let base=[Overflow,Carry,Zero,CarryOrZero,Sign,Parity,SignedLess,SignedLessOrEqual][(n>>1) as usize];
        Self {base,invert:n&1!=0}
    }

    pub(super) fn zero_stops(self)->Option<bool> {
        (self.base==ConditionBase::Zero).then_some(self.invert)
    }

    /// Determine the condition on every completion of the unknown bits.
    /// If it varies, return two concrete completions (false, true).
    pub(crate) fn decide(self,flags:u64,unknown:u64)->Result<bool,(u64,u64)> {
        use ConditionBase::*;
        const CF:u64=1<<0;
        const PF:u64=1<<2;
        const ZF:u64=1<<6;
        const SF:u64=1<<7;
        const OF:u64=1<<11;
        let observed=match self.base {
            Overflow=>OF, Carry=>CF, Zero=>ZF, CarryOrZero=>CF|ZF,
            Sign=>SF, Parity=>PF, SignedLess=>SF|OF, SignedLessOrEqual=>ZF|SF|OF,
        };
        // The other completion dimensions are immaterial. This walks at
        // most eight assignments to the observed undefined bits.
        let vary=observed&unknown;
        let base=flags&!vary;
        let first=self.holds(base);
        let mut subset=vary;
        while subset!=0 {
            let completion=base|subset;
            if self.holds(completion)!=first {
                return Err(if first {(completion,base)} else {(base,completion)});
            }
            subset=(subset-1)&vary;
        }
        Ok(first)
    }

    pub(crate) fn decide32(self,flags:u32,unknown:u32)->Result<bool,(u32,u32)> {
        self.decide(u64::from(flags),u64::from(unknown)).map_err(|(f,t)|(f as u32,t as u32))
    }

    pub fn holds(self,rflags:u64)->bool {
        let flag=|i:u32|rflags&(1u64<<i)!=0u64;
        use ConditionBase::*;
        let value=match self.base {
            Overflow=>flag(11), Carry=>flag(0), Zero=>flag(6),
            CarryOrZero=>flag(0)||flag(6), Sign=>flag(7), Parity=>flag(2),
            SignedLess=>flag(7)^flag(11),SignedLessOrEqual=>flag(6)||(flag(7)^flag(11)),
        };
        value^self.invert
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReturnFrame { Near, Far, Interrupt }

impl ReturnFrame {
    pub(crate) fn words(self) -> u32 {
        match self { Self::Near => 1, Self::Far => 2, Self::Interrupt => 3 }
    }
}

/// The successor is distinct from the next encoded byte. Reading an
/// instruction at the successor is a separate, newly funded operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Direct(u64),
    IndirectNear(Operand),
    Conditional { target:u64, condition:Condition },
    Return { frame: ReturnFrame, stack: Address, width: Width },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Store { pub address:Address, pub width:Width, pub value:Value }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Load { pub address:Address, pub width:Width }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableRegister { Gdt, Idt }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlagsStack { Push, Pop }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearedFlag { Direction, Interrupt }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentRegister { Es, Cs, Ss, Ds, Fs, Gs }

impl SegmentRegister {
    pub(super) fn modrm(n: u8) -> Option<Self> {
        [Self::Es, Self::Cs, Self::Ss, Self::Ds, Self::Fs, Self::Gs].get(usize::from(n)).copied()
    }

    pub(crate) fn index(self) -> usize { self as usize }
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum SelectSource { Register(Gpr), Memory(Address) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Select {
    pub condition:Condition,
    pub dst:Gpr,
    pub width:Width,
    pub source:SelectSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlRegister { Cr0, Cr3, Cr4 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterAccess { Read, Write }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlAccess {
    Mov { register: ControlRegister, gpr: Gpr, access: RegisterAccess },
    Msr(RegisterAccess),
}

pub const XMM_WORDS:usize=32;

/// One of the two visible 64-bit words of a legacy XMM register.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct XmmWord(u8);

impl XmmWord {
    pub fn new(register:u8,high:bool)->Option<Self> {
        (register<16).then_some(Self((register&15)*2+u8::from(high)))
    }
    pub fn index(self)->usize {usize::from(self.0)}
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BankSource { Gpr(Gpr), Xmm(XmmWord), Constant(u64) }

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct BankWrite {pub dst:XmmWord,pub source:BankSource}

/// State or memory observations that are not ordinary unconditional
/// register rows. A selector is not a physical address, and a conditional
/// memory source is not an optional read.
/// An architecturally established fault, not a translation refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SynchronousFault { InvalidOpcode, DeviceNotAvailable }

impl SynchronousFault {
    pub fn vector(self)->u8 {
        match self { Self::InvalidOpcode=>6, Self::DeviceNotAvailable=>7 }
    }
}

/// The admitted no-wait control forms, not the x87 data stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum X87ControlOp { Initialize, StoreControl(Address), StoreStatusAx }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemEffect {
    /// User-mode SYSCALL event before privilege/host observation.
    SystemCall64,
    /// The exact normal transfer reads at FS.base + the effective address.
    FsQualifiedLoad,
    /// Simultaneous pure word copies in the typed XMM bank.
    XmmWords([BankWrite;2]),
    /// One unaligned two-word store from the typed bank.
    XmmStore { address:Address, low:XmmWord },
    CpuId,
    X87Control(X87ControlOp),
    Fault(SynchronousFault),
    RepeatedStore {first:Gpr,count:Gpr,value:Gpr,width:std::num::NonZeroU8},
    LoadTable32 { table: TableRegister, address: Address },
    LoadSegment16 { register: SegmentRegister, selector: Gpr },
    FlagsStack { direction: FlagsStack, address: Address, width: Width },
    Select(Select),
    CompareExchange8 { address: Address, locked: bool },
    Control(ControlAccess),
    ClearFlag(ClearedFlag),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meaning {
    pub pc: u64,
    /// Fallthrough after the encoded bytes, also the near-call return word.
    pub next_rip: u64,
    /// Simultaneous architectural writes, not a sequence of assignments.
    pub writes: [Option<RegisterWrite>; 2],
    pub flags: Flags,
    pub load:Option<Load>,
    pub store:Option<Store>,
    pub flow:Flow,
    pub system:Option<SystemEffect>,
}

impl Meaning {
    pub fn is_quiet(self)->bool {self.flow==Flow::Continue && self.load.is_none() && self.store.is_none() && self.system.is_none()}

    /// Within the checked scalar frontier, ordinary values and addresses do
    /// not read incoming flags. Here the successor is independent too. Do
    /// not infer this from Flags::Preserve, which says only what is written.
    pub(crate) fn frontier_has_no_flag_input(self)->bool {
        self.system.is_none() && matches!(self.flow,Flow::Continue|Flow::Direct(_))
    }

    /// The only observation of this effect is its selected successor.
    pub(crate) fn pure_condition(self)->Option<(u64,Condition)> {
        match self {
            Self{flow:Flow::Conditional{target,condition},flags:Flags::Preserve,
                writes:[None,None],system:None,load:None,store:None,..}=>Some((target,condition)),
            _=>None,
        }
    }

    /// Indirect successors are provided by the verified source projection.
    pub fn successor(self,rflags:u64)->Option<u64> {
        match self.flow {
            Flow::Direct(target)=>Some(target),
            Flow::Conditional{target,condition} if condition.holds(rflags)=>Some(target),
            Flow::Continue | Flow::Conditional { .. }=>Some(self.next_rip),
            Flow::IndirectNear(_)|Flow::Return { .. }=>None,
        }
    }
}

pub(super) enum Instruction {
    Nop,
    Direct { displacement:i64,link:bool },
    Indirect { target:Operand,load:Option<Load> },
    Branch { displacement:i64,condition:Condition },
    Move { width: Width, dst: Gpr, src: Value },
    ExtendAccumulator { from:Width,to:Width },
    Load {dst:Gpr,access:Load,fs:bool},
    LoadExtended { dst:Gpr, width:Width, access:Load },
    Store(Store),
    Exchange { left: Gpr, right: Gpr },
    Alu { width:Width,operator:Operator,left:Operand,right:Operand,dst:Option<Gpr>,load:Option<Load> },
    Lea { width: Width, dst: Gpr, address: Address },
    Push { src: Value, width: Width },
    Pop { dst: Gpr, width: Width },
    Return {frame:ReturnFrame,release:u16},
    FlagsStack(FlagsStack),
    System(SystemEffect),
}

impl Instruction {
    pub(super) fn meaning(self, pc: u64, next_rip: u64, control: Width) -> Meaning {
        let write = |register, width, value| Some(RegisterWrite {register,width,value});
        if let Self::Direct {displacement,link}=self {
            let target=next_rip.wrapping_add(displacement as u64)&control.mask();
            let (update,store)=if link {
                let (sp,store)=push(control,Value::Immediate(next_rip&control.mask()));
                (Some(sp),Some(store))
            } else { (None,None) };
            return Meaning {pc,next_rip,writes:[update,None],flags:Flags::Preserve,
                load:None,store,flow:Flow::Direct(target),system:None};
        }
        let continuance=|writes,load,store| Meaning {pc,next_rip,writes,load,store,
            flags:Flags::Preserve,flow:Flow::Continue,system:None};
        let (writes,flags) = match self {
            Self::Nop => ([None, None], Flags::Preserve),
            Self::Direct{..}=>unreachable!("direct transfer handled above"),
            Self::Indirect{target,load}=>return Meaning {
                flow:Flow::IndirectNear(target),..continuance([None,None],load,None)
            },
            Self::Branch{displacement,condition}=>return Meaning {pc,next_rip,
                writes:[None,None],flags:Flags::Preserve,load:None,store:None,
                flow:Flow::Conditional{target:next_rip.wrapping_add(displacement as u64)&control.mask(),condition},system:None},
            Self::Move {width,dst,src} => ([write(dst,width,src),None], Flags::Preserve),
            Self::ExtendAccumulator{from,to}=>{
                let rax=Gpr(0);
                ([write(rax,to,Value::SignExtend{register:rax,from}),None],Flags::Preserve)
            },
            Self::FlagsStack(direction) => {
                let address=Address {base:Base::Register(Gpr(4)),index:None,
                    displacement:if direction==FlagsStack::Push { -((control.bits()/8) as i64) } else { 0 }};
                return Meaning {system:Some(SystemEffect::FlagsStack {direction,address,width:control}),
                    ..continuance([None,None],None,None)};
            },
            Self::System(effect)=>return Meaning {
                system:Some(effect),..continuance([None,None],None,None)
            },
            Self::Load{dst,access,fs}=>return Meaning {
                system:fs.then_some(SystemEffect::FsQualifiedLoad),
                ..continuance([write(dst,access.width,Value::Loaded),None],Some(access),None)
            },
            Self::LoadExtended{dst,width,access}=>return continuance(
                [write(dst,width,Value::Loaded),None],Some(access),None),
            Self::Store(store)=>return continuance([None,None],None,Some(store)),
            Self::Exchange {left,right} => ([
                write(left,Width::Qword,Value::Register(right)),
                write(right,Width::Qword,Value::Register(left)),
            ], Flags::Preserve),
            Self::Alu {width,operator,left,right,dst,load} => {
                let (value,flags)=match operator {
                    Operator::Arithmetic(op)=>(Value::Arithmetic{op,left,right},Flags::Arithmetic{op,width,left,right}),
                    Operator::Logic(op)=>{
                        let value=Value::Logic{op,left,right};
                        (value,Flags::Logic{width,value})
                    },
                };
                return Meaning {
                    flags,..continuance([dst.and_then(|dst|write(dst,width,value)),None],load,None)
                };
            }
            Self::Lea {width,dst,address} => (
                [write(dst,width,Value::EffectiveAddress(address)),None],Flags::Preserve),
            Self::Push {src,width} => {
                let (sp,store)=push(width,src);
                return continuance([Some(sp),None],None,Some(store));
            },
            Self::Return{frame,release} => {
                let (load,sp)=pop(control,release);
                if frame==ReturnFrame::Near && control==Width::Qword {
                    // The exact owned read supplies the successor. The
                    // tentative stack update publishes only with the target.
                    return Meaning {flow:Flow::IndirectNear(Operand::Loaded),
                        ..continuance([Some(sp),None],Some(load),None)};
                }
                return Meaning {flow:Flow::Return { frame,stack:load.address,width:control },
                    ..continuance([None,None],None,None)};
            },
            Self::Pop {dst,width} => {
                let (load,advance)=pop(width,0);
                // For POP RSP/ESP the loaded value wins over the increment.
                let advance=(dst!=advance.register).then_some(advance);
                return continuance([write(dst,width,Value::Loaded),advance],Some(load),None);
            }
        };
        Meaning {pc,next_rip,writes,flags,load:None,store:None,flow:Flow::Continue,system:None}
    }
}

fn pop(width:Width,release:u16)->(Load,RegisterWrite) {
    let register=Gpr(4);
    let address=Address{base:Base::Register(register),index:None,displacement:0};
    let displacement=(width.bits()/8) as i64+i64::from(release);
    let advance=RegisterWrite{register,width,value:Value::EffectiveAddress(Address{displacement,..address})};
    (Load{address,width},advance)
}

fn push(width: Width, value: Value) -> (RegisterWrite, Store) {
    let register=Gpr(4);
    let displacement=-((width.bits()/8) as i64);
    let address=Address {base:Base::Register(register),index:None,displacement};
    (RegisterWrite {register,width,value:Value::EffectiveAddress(address)},
     Store {address,width,value})
}

/// The semantic flag formula also defines how a certified delayed
/// observation of the exact prestate operands is materialized.
pub(crate) fn arithmetic_flags(op:Arithmetic,old:u64,left:u64,right:u64,width:Width)->u64 {
    let sign=1u64<<(width.bits()-1);
    let a=left&width.mask();
    let b=right&width.mask();
    let r=op.apply(a,b)&width.mask();
    let (carry,sign_change)=match op {
        Arithmetic::Add=>(r<a,!(a^b)),
        Arithmetic::Subtract=>(a<b,a^b),
    };
    (old&!STATUS)
        | u64::from(carry)
        | (u64::from((r as u8).count_ones()%2==0)<<2)
        | ((a^b^r)&AF)
        | (u64::from(r==0)<<6)
        | (u64::from(r&sign!=0)<<7)
        | (u64::from(sign_change&(a^r)&sign!=0)<<11)
}

/// Model chooses the incoming AF bit as one allowed x86 result, while the
/// caller publishes AF as undefined. This slice has no subsequent flag read.
pub(crate) fn logical_flags(old:u64,result:u64,width:Width)->u64 {
    let r=result&width.mask();
    (old & !(STATUS&!AF))
        | (u64::from((r as u8).count_ones()%2==0)<<2)
        | (u64::from(r==0)<<6)
        | (u64::from(r>>(width.bits()-1)!=0)<<7)
}
